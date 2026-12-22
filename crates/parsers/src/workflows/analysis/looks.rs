//! How a macro makes cells look, and how it sorts them step by step as the macro recorder writes
//! it. A colour often says what a rule found, so that its words belong to the rule.
use super::*;

/// The order that a macro puts together before it sorts with `Apply`.
#[derive(Default)]
pub(super) struct Ordering {
    keys: Vec<String>,
    uses: Vec<String>,
    range: Option<Place>,
    heading: &'static str,
    /// Branches and loops around the first part. A part under another one leaves the order open.
    depth: usize,
    open: bool,
}

/// A colour in words: its name by hue and lightness, with the numbers that the code gives.
fn colour(red: u8, green: u8, blue: u8) -> String {
    let (r, g, b) = (f32::from(red), f32::from(green), f32::from(blue));
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (light, spread) = ((most + least) / 510.0, most - least);
    let name = if spread < 24.0 {
        match light {
            l if l > 0.97 => "white".to_owned(),
            l if l < 0.06 => "black".to_owned(),
            l if l > 0.7 => "light grey".to_owned(),
            l if l < 0.35 => "dark grey".to_owned(),
            _ => "grey".to_owned(),
        }
    } else {
        let hue = if most == r {
            (60.0 * (g - b) / spread + 360.0) % 360.0
        } else if most == g {
            60.0 * (b - r) / spread + 120.0
        } else {
            60.0 * (r - g) / spread + 240.0
        };
        let name = match hue {
            h if !(15.0..345.0).contains(&h) => "red",
            h if h < 45.0 => "orange",
            h if h < 70.0 => "yellow",
            h if h < 165.0 => "green",
            h if h < 200.0 => "turquoise",
            h if h < 260.0 => "blue",
            h if h < 300.0 => "purple",
            _ => "pink",
        };
        match light {
            l if l > 0.75 => format!("light {name}"),
            l if l < 0.3 => format!("dark {name}"),
            _ => name.to_owned(),
        }
    };
    format!("{name} (RGB {red}, {green}, {blue})")
}

/// `the colour red`, but no second word for what is called a colour already.
fn shade(colour: &str) -> String {
    match colour.contains("colour ") {
        true => colour.to_owned(),
        false => format!("the colour {colour}"),
    }
}

impl Line<'_> {
    /// A colour that the code gives as a number, by a name of the language or by its parts.
    fn colour(&self, t: &Words, index: bool) -> Option<(String, Vec<String>)> {
        let number = |t: &Words| self.state.places.values.number(t);
        if t.key(0) == "rgb" && t.key(1) == "(" && t.after(1) == t.len() {
            let args = t[1..].arguments().0;
            let part = |name, at| u8::try_from(number(args.arg(name, at))?).ok();
            let (r, g, b) = (part("red", 0)?, part("green", 1)?, part("blue", 2)?);
            return Some((colour(r, g, b), vec![]));
        }
        let named = match t.key(0) {
            "vbblack" => Some((0, 0, 0)),
            "vbred" => Some((255, 0, 0)),
            "vbgreen" => Some((0, 255, 0)),
            "vbyellow" => Some((255, 255, 0)),
            "vbblue" => Some((0, 0, 255)),
            "vbmagenta" => Some((255, 0, 255)),
            "vbcyan" => Some((0, 255, 255)),
            "vbwhite" => Some((255, 255, 255)),
            _ => None,
        };
        if let Some((r, g, b)) = named.filter(|_| t.len() == 1) {
            return Some((colour(r, g, b), vec![]));
        }
        if let Some(n) = number(t).and_then(|n| u32::try_from(n).ok()) {
            if index {
                // The first colours of the palette that Excel starts with. A workbook can change it.
                let names = [
                    "black",
                    "white",
                    "red",
                    "bright green",
                    "blue",
                    "yellow",
                    "pink",
                ];
                let name = names.get((n as usize).wrapping_sub(1));
                let name = name.map(|name| format!(" ({name})")).unwrap_or_default();
                return Some((format!("colour {n} of the palette{name}"), vec![]));
            }
            let [r, g, b, _] = n.to_le_bytes();
            return (n < 1 << 24).then(|| (colour(r, g, b), vec![]));
        }
        let (text, uses) = self.say(t)?;
        Some((format!("the colour {text}"), uses))
    }

    /// One statement about the looks of cells. The same words for the same cells stand once.
    fn looks(&mut self, text: String, uses: Vec<String>, p: &Place) {
        let mut uses = uses;
        uses.extend(p.uses.iter().cloned());
        uses.extend(p.somewhere().then(|| ACTIVE.to_owned()));
        let depth = self.state.depth();
        let same =
            |step: &Step| step.action == "format" && step.text == text && step.depth == depth;
        if !self.proc.steps.last().is_some_and(same) {
            self.tell("format", text, uses);
        }
    }

    /// Fill, font, borders and the like of cells. `t` begins at the point behind them.
    pub(super) fn format(&mut self, p: &Place, t: &Words) -> bool {
        if t.key(0) != "." || p.is_sheet() || p.workbook || p.vague {
            return false;
        }
        let (part, prop, at) = match &p.facet {
            Some(facet) => (facet.as_str(), t.key(1), 2),
            None => ("", t.key(1), 2),
        };
        let value = t
            .get(at + 1..)
            .filter(|_| t.key(at) == "=")
            .unwrap_or_default();
        let none = matches!(
            value.key(0),
            "xlnone" | "xlcolorindexnone" | "xlpatternnone"
        ) || value.key(0) == "-" && value.key(1) == "4142";
        let cells = p.words();
        let (text, uses) = match (part, prop) {
            ("interior", "color" | "colorindex" | "pattern") if none => {
                (format!("takes the fill colour from {cells}"), vec![])
            }
            ("interior", "color" | "colorindex") if !value.is_empty() => {
                match self.colour(value, prop == "colorindex") {
                    Some((colour, uses)) => (format!("fills {cells} with {colour}"), uses),
                    None => {
                        self.proc.untold.insert(self.number);
                        (format!("fills {cells} with a colour"), vec![])
                    }
                }
            }
            ("interior", "themecolor") => {
                (format!("fills {cells} with a colour of the theme"), vec![])
            }
            // What the recorder writes beside the colour.
            ("interior", _) => return !value.is_empty(),
            ("font", "color" | "colorindex") if value.key(0).starts_with("xl") => (
                format!("gives the text in {cells} its usual colour"),
                vec![],
            ),
            ("font", "color" | "colorindex") if !value.is_empty() => {
                match self.colour(value, prop == "colorindex") {
                    Some((colour, uses)) => (
                        format!("gives the text in {cells} {}", shade(&colour)),
                        uses,
                    ),
                    None => {
                        self.proc.untold.insert(self.number);
                        (format!("gives the text in {cells} a colour"), vec![])
                    }
                }
            }
            ("font", "bold") if matches!(value.key(0), "true" | "false") => (
                match value.key(0) {
                    "true" => format!("makes the text in {cells} bold"),
                    _ => format!("makes the text in {cells} no longer bold"),
                },
                vec![],
            ),
            ("font", _) if !value.is_empty() => (format!("changes the font of {cells}"), vec![]),
            ("borders", _) => (format!("changes the borders of {cells}"), vec![]),
            ("", "borderaround") => (format!("changes the borders of {cells}"), vec![]),
            ("", "numberformat") if !value.is_empty() => {
                let mask = value.raw(0).trim_matches('"');
                let plain = |c: char| "yYmMdDhHnNsS0#?.,:/- %@_()".contains(c);
                let shown = value.len() == 1 && value.key(0) == "string literal";
                match shown && !mask.is_empty() && mask.chars().all(plain) {
                    true => (format!("shows {cells} in the form {mask}"), vec![]),
                    false => (format!("changes the number format of {cells}"), vec![]),
                }
            }
            ("", "horizontalalignment" | "verticalalignment" | "wraptext" | "orientation")
            | ("", "indentlevel" | "shrinktofit" | "addindent" | "readingorder")
                if !value.is_empty() =>
            {
                (format!("changes the alignment of {cells}"), vec![])
            }
            ("", "columnwidth" | "rowheight") if !value.is_empty() => {
                (format!("changes the width or height of {cells}"), vec![])
            }
            ("", "autofit") => (format!("fits the width or height of {cells}"), vec![]),
            ("", "merge") => (format!("merges {cells}"), vec![]),
            ("", "unmerge") => (format!("takes {cells} apart again"), vec![]),
            ("", "mergecells") if matches!(value.key(0), "true" | "false") => (
                match value.key(0) {
                    "true" => format!("merges {cells}"),
                    _ => format!("takes {cells} apart again"),
                },
                vec![],
            ),
            _ => return false,
        };
        self.looks(text, uses, p);
        if p.dynamic {
            self.proc.dynamic_lines.insert(self.number);
        }
        true
    }

    /// `Sort.SortFields.Add`, `SetRange`, `Header` and at last `Apply`, with or without `With`.
    /// Only the last one sorts, so that it tells what the others prepared.
    pub(super) fn sorting(&mut self, t: &Words) -> bool {
        let (key, rest) = match self.state.sorts_with.last() {
            Some(Some(key)) if t.key(0) == "." => (key.clone(), t),
            _ => {
                let Some((key, n)) = self.sorted(t) else {
                    return false;
                };
                (key, &t[n..])
            }
        };
        let depth = self.state.levels.len();
        let mut order = self.state.sorts.remove(&key).unwrap_or_else(|| Ordering {
            open: true,
            ..Ordering::default()
        });
        order.open |= order.depth != depth;
        match (rest.key(1), rest.key(3)) {
            ("sortfields", "clear") => {
                order = Ordering {
                    depth,
                    ..Ordering::default()
                };
            }
            ("sortfields", "add" | "add2") => {
                let args = arguments(&rest[4..]);
                let key = args.arg("key", 0);
                let found = self.state.places.path(key, self.context);
                let column = found.filter(|(_, n)| *n == key.len());
                let way = match args.arg("order", 2).key(0) {
                    "" | "xlascending" | "1" => Some("smallest first"),
                    "xldescending" | "2" => Some("largest first"),
                    _ => None,
                };
                let plain = matches!(args.arg("sorton", 1).key(0), "" | "xlsortonvalues" | "0");
                match (
                    column.and_then(|(p, _)| Some((p.one_column()?, p.uses))),
                    way,
                ) {
                    (Some((column, uses)), Some(way)) if plain => {
                        order.keys.push(format!("{column}, {way}"));
                        order.uses.extend(uses);
                    }
                    _ => order.open = true,
                }
            }
            ("setrange", _) => {
                let args = arguments(&rest[2..]);
                let found = self.state.places.path(args, self.context);
                order.range = found.filter(|(_, n)| *n == args.len()).map(|(p, _)| p);
                order.open |= order.range.is_none();
            }
            ("header", _) => match rest.key(3) {
                "xlyes" | "1" => order.heading = ", with a heading in the first row",
                "xlno" | "2" => order.heading = "",
                _ => order.open = true,
            },
            ("orientation", _) => order.open |= !matches!(rest.key(3), "xltoptobottom" | "1"),
            ("matchcase" | "sortmethod", _) => (),
            ("apply", _) => {
                let place = order.range.clone();
                let what = place.as_ref().map_or_else(|| key.clone(), Place::words);
                let mut text = format!("sorts {what}");
                let mut uses = order.uses.clone();
                if let Some(place) = &place {
                    uses.extend(place.uses.iter().cloned());
                    uses.extend(place.somewhere().then(|| ACTIVE.to_owned()));
                }
                if order.open || order.keys.is_empty() {
                    self.proc.untold.insert(self.number);
                } else {
                    let keys = order.keys.join(", then by ");
                    text.push_str(&format!(" by {keys}{}", order.heading));
                }
                self.tell("sort", text, uses);
            }
            _ => {
                self.state.sorts.insert(key, order);
                return false;
            }
        }
        if self.state.sorts.len() < DEPTH {
            self.state.sorts.insert(key, order);
        }
        true
    }
    /// The sheet or the table whose order `t` names, and where that part of the statement ends.
    pub(super) fn sorted(&self, t: &Words) -> Option<(String, usize)> {
        let (place, n) = self.state.places.path(t, self.context)?;
        let table = place
            .label
            .as_ref()
            .is_some_and(|s| s.starts_with("table "));
        let sort = t.key(n) == "." && t.key(n + 1) == "sort";
        (sort && (place.is_sheet() || table) && matches!(t.key(n + 2), "." | ""))
            .then(|| (place.display(), n + 2))
    }
}
