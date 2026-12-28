//! WordprocessingML 2003 XML (`<w:wordDocument xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml">`).
//!
//! Word 2003 and many reporting engines (SSRS, SAP, BI Publisher) write single-file Word XML
//! documents, often with a `.doc` or `.xml` extension. Routing them through the generic XML
//! data dumper dumps `<w:styles>` and internal attributes as XPaths and leaks vanished text and
//! tracked deletions. This module reads them as structured Word documents — prose, headings,
//! lists, hyperlinks, merged and nested tables (including tables inside paragraphs), active
//! headers/footers, footnotes, endnotes, and comments — while excluding `<w:vanish/>`, tracked
//! deletions, and field instruction text.
use crate::symbol_fonts::{self, Font};
use crate::tree::Node;
use crate::visibility::truth;
use doctwill_core::{
    Builder, Error, Kind, Merge, ParentCell, Result, Source,
    emphasis::{self, Look, Part},
    marks,
    scripts::Script,
};
use std::collections::{BTreeSet, HashMap, HashSet};

pub(crate) const WORDML_NS: &str = "http://schemas.microsoft.com/office/word/2003/wordml";
const MAX_XML_DEPTH: usize = 128;
const MAX_TABLE_DEPTH: usize = 16;

/// Whether `root` is a WordprocessingML 2003 `<w:wordDocument>` element.
pub(crate) fn is_wordml(root: Node<'_, '_>) -> bool {
    root.tag_name().name() == "wordDocument" && root.tag_name().namespace() == Some(WORDML_NS)
}

/// A short wholly bold paragraph directly above a sentence in an exported Word document.
pub(crate) fn hand_titles(out: &mut Builder) {
    let doc = &mut out.doc;
    let mut edits = Vec::new();
    for i in 1..doc.blocks.len() {
        let (a, b) = (&doc.blocks[i - 1], &doc.blocks[i]);
        if a.kind != Kind::Text
            || b.kind != Kind::Text
            || a.reading.is_some()
            || b.reading.is_some()
            || doc.unescaped.contains_key(&(i - 1))
        {
            continue;
        }
        let Some(name) = doc.content[a.start..a.end]
            .strip_prefix("**")
            .and_then(|s| s.strip_suffix("**"))
        else {
            continue;
        };
        let below = &doc.content[b.start..b.end];
        if (2..=9).contains(&name.split_whitespace().count())
            && name.len() <= 100
            && name.starts_with(char::is_uppercase)
            && name.chars().all(|c| c.is_alphabetic() || " -".contains(c))
            && !crate::looks::person(name)
            && !crate::looks::signature(name)
            && below.starts_with(char::is_uppercase)
            && below.split_whitespace().take(12).count() == 12
            && below.ends_with(['.', '!', '?'])
        {
            edits.push((a.start..a.end, format!("# {name}")));
            let block = &mut doc.blocks[i - 1];
            block.kind = Kind::Heading;
            block.level = Some(1);
        }
    }
    crate::pdf_divided::replace(
        doc,
        edits.iter().map(|(r, t)| (r.clone(), t.as_str())).collect(),
    );
}

pub(crate) fn parse(out: &mut Builder, root: Node<'_, '_>) -> Result<()> {
    let mut reader = WordMl::new(root);
    reader.read_metadata(out, root);
    let mut sections: Vec<Node<'_, '_>> = Vec::new();
    let mut headers: Vec<Node<'_, '_>> = Vec::new();
    let mut footers: Vec<Node<'_, '_>> = Vec::new();

    if let Some(body) = child(root, "body") {
        collect_sect_margins(body, reader.even_headers, &mut headers, &mut footers, 0);
        sections.push(body);
    }

    // Emit active headers once (deduplicated, suppressing page-number-only margins).
    let mut seen_margins = HashSet::new();
    for hdr in headers {
        reader.emit_margin(out, hdr, &mut seen_margins)?;
    }

    // Emit body content.
    for body in sections {
        reader.walk_blocks(out, body, 0, 0)?;
    }

    hand_titles(out);
    // Word prints endnotes at the end.
    let endnotes = std::mem::take(&mut reader.endnotes);
    for text in endnotes {
        out.prose(&text, Kind::Text, Source::Document, None)?;
    }

    // Emit active footers once (deduplicated, suppressing page-number-only margins).
    for ftr in footers {
        reader.emit_margin(out, ftr, &mut seen_margins)?;
    }

    crate::visibility::left_out(out, "text", reader.hidden_stretches);
    if let Some(said) = symbol_fonts::left_out(&reader.unknown) {
        out.warn(said);
    }
    Ok(())
}

#[derive(Default)]
struct StyleInfo {
    based_on: Option<String>,
    vanish: Option<bool>,
    heading: Option<u8>,
}

struct FieldState {
    in_instr: bool,
    instr: String,
    hyperlink: Option<String>,
    page_field: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct RunStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    script: Option<Script>,
}

struct Piece {
    text: String,
    style: RunStyle,
    link: Option<String>,
}

struct WordMl {
    styles: HashMap<String, StyleInfo>,
    /// The style of paragraphs that name none.
    default: Option<String>,
    even_headers: bool,
    hidden_stretches: usize,
    in_hidden: bool,
    /// How many foot and endnotes were read, the footnotes and comments of the block being
    /// read, and the endnotes, in Markdown.
    notes: usize,
    aside: Vec<String>,
    endnotes: Vec<String>,
    fields: Vec<FieldState>,
    /// Whether the fonts hold symbols, as the font table says, and those whose signs are left out.
    fonts: HashMap<String, bool>,
    unknown: BTreeSet<String>,
}

impl WordMl {
    fn new(root: Node<'_, '_>) -> Self {
        let mut styles = HashMap::new();
        let mut default = None;
        if let Some(styles_node) = child(root, "styles") {
            for st in styles_node
                .children()
                .filter(|n| n.is_element() && local(*n) == "style")
            {
                let Some(id) = attr(st, "styleId") else {
                    continue;
                };
                if attr(st, "type") == Some("paragraph")
                    && attr(st, "default").and_then(truth) == Some(true)
                {
                    default = Some(id.to_owned());
                }
                let based_on = child(st, "basedOn")
                    .and_then(|n| attr(n, "val"))
                    .map(str::to_owned);
                let vanish = child(st, "rPr").and_then(rpr_vanish);
                let heading = child(st, "pPr")
                    .and_then(ppr_outline_level)
                    .or_else(|| {
                        child(st, "name")
                            .and_then(|n| attr(n, "val"))
                            .and_then(heading_from_name)
                    })
                    .or_else(|| heading_from_name(id));
                styles.insert(
                    id.to_owned(),
                    StyleInfo {
                        based_on,
                        vanish,
                        heading,
                    },
                );
            }
        }
        let even_headers = child(root, "docPr")
            .and_then(|dp| child(dp, "evenAndOddHeaders"))
            .is_some_and(flag_on);
        // The character set of symbols has the number 2.
        let set = |font: Node<'_, '_>| {
            let set = child(font, "charset").and_then(|set| attr(set, "val"))?;
            u8::from_str_radix(set.trim(), 16).ok()
        };
        let fonts = child(root, "fonts").into_iter().flat_map(|n| n.children());
        let fonts = fonts.filter(|n| n.is_element());
        let fonts = fonts.filter_map(|n| Some((attr(n, "name")?.to_owned(), set(n)? == 2)));
        Self {
            fonts: fonts.collect(),
            unknown: BTreeSet::new(),
            styles,
            default,
            even_headers,
            hidden_stretches: 0,
            in_hidden: false,
            notes: 0,
            aside: Vec::new(),
            endnotes: Vec::new(),
            fields: Vec::new(),
        }
    }

    fn read_metadata(&self, out: &mut Builder, root: Node<'_, '_>) {
        let Some(props) = root
            .children()
            .find(|n| n.is_element() && local(*n) == "DocumentProperties")
        else {
            return;
        };
        for (tag, key) in [
            ("Title", "title"),
            ("Author", "author"),
            ("Subject", "subject"),
        ] {
            if let Some(val) = props
                .children()
                .find(|n| n.is_element() && local(*n) == tag)
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                out.field(key, val);
            }
        }
    }

    fn style_vanish(&self, id: &str) -> Option<bool> {
        let mut cur = id;
        for _ in 0..32 {
            let info = self.styles.get(cur)?;
            if info.vanish.is_some() {
                return info.vanish;
            }
            cur = info.based_on.as_deref()?;
        }
        None
    }

    fn style_heading(&self, id: &str) -> Option<u8> {
        let mut cur = id;
        for _ in 0..32 {
            let info = self.styles.get(cur)?;
            if info.heading.is_some() {
                return info.heading;
            }
            cur = info.based_on.as_deref()?;
        }
        None
    }

    fn record_hidden(&mut self, text: &str) {
        if !text.trim().is_empty() && !self.in_hidden {
            self.hidden_stretches += 1;
            self.in_hidden = true;
        }
    }

    fn record_visible(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.in_hidden = false;
        }
    }

    fn emit_margin(
        &mut self,
        out: &mut Builder,
        margin: Node<'_, '_>,
        seen: &mut HashSet<String>,
    ) -> Result<()> {
        // A field that is not closed ends with its header or footer.
        self.fields.clear();
        // Render margin text/tables only if they contain real content beyond page-number fields.
        let mut lines = Vec::new();
        let mut saw_page_field = false;
        self.collect_margin_text(margin, &mut lines, &mut saw_page_field, 0);
        let joined = lines.join("\n");
        let trimmed = joined.trim();
        if trimmed.is_empty() || (saw_page_field && lines.iter().all(|l| is_page_separator_only(l)))
        {
            return Ok(());
        }
        if !seen.insert(trimmed.to_owned()) {
            return Ok(());
        }
        self.fields.clear();
        self.walk_blocks(out, margin, 0, 0)?;
        self.fields.clear();
        Ok(())
    }

    fn collect_margin_text(
        &mut self,
        node: Node<'_, '_>,
        lines: &mut Vec<String>,
        saw_page_field: &mut bool,
        depth: usize,
    ) {
        if depth > MAX_XML_DEPTH {
            return;
        }
        for child_node in node.children().filter(Node::is_element) {
            match word(child_node) {
                "p" => {
                    let mut pieces = Vec::new();
                    let para_vanish = self.para_style_vanish(child_node);
                    self.collect_inlines_for_margin(
                        child_node,
                        para_vanish,
                        None,
                        &mut pieces,
                        saw_page_field,
                        depth + 1,
                    );
                    let text = format_pieces(&pieces);
                    let t = text.trim();
                    if !t.is_empty() {
                        lines.push(t.to_owned());
                    }
                }
                name if matches!(name, "tbl" | "tr" | "tc") || wraps(child_node) => {
                    self.collect_margin_text(child_node, lines, saw_page_field, depth + 1);
                }
                _ => {}
            }
        }
    }

    fn collect_inlines_for_margin(
        &mut self,
        node: Node<'_, '_>,
        para_vanish: bool,
        link: Option<&str>,
        pieces: &mut Vec<Piece>,
        saw_page_field: &mut bool,
        depth: usize,
    ) {
        if depth > MAX_XML_DEPTH {
            return;
        }
        for child_node in node.children().filter(Node::is_element) {
            match word(child_node) {
                "hlink" => {
                    let dest = attr(child_node, "dest").and_then(external_url);
                    self.collect_inlines_for_margin(
                        child_node,
                        para_vanish,
                        dest.or(link),
                        pieces,
                        saw_page_field,
                        depth + 1,
                    );
                }
                "fldSimple" => {
                    let instr = attr(child_node, "instr").unwrap_or_default();
                    if is_page_instr(instr) {
                        *saw_page_field = true;
                    }
                    let dest = parse_hyperlink_instr(instr).and_then(external_url);
                    self.collect_inlines_for_margin(
                        child_node,
                        para_vanish,
                        dest.or(link),
                        pieces,
                        saw_page_field,
                        depth + 1,
                    );
                }
                "r" => {
                    let before_page = self.fields.iter().any(|f| f.page_field);
                    self.collect_run(child_node, para_vanish, link, pieces, false);
                    if before_page || self.fields.iter().any(|f| f.page_field) {
                        *saw_page_field = true;
                    }
                }
                _ if wraps(child_node) => {
                    self.collect_inlines_for_margin(
                        child_node,
                        para_vanish,
                        link,
                        pieces,
                        saw_page_field,
                        depth + 1,
                    );
                }
                _ => {}
            }
        }
    }

    fn walk_blocks(
        &mut self,
        out: &mut Builder,
        container: Node<'_, '_>,
        depth: usize,
        table_depth: usize,
    ) -> Result<()> {
        if depth > MAX_XML_DEPTH {
            return Ok(());
        }
        for node in container.children().filter(Node::is_element) {
            match word(node) {
                "p" => self.emit_paragraph(out, node, depth + 1, table_depth)?,
                "tbl" => {
                    if let Some(cell) = frame(node) {
                        if table_depth > MAX_TABLE_DEPTH {
                            return Err(Error::Limit("table nesting", MAX_TABLE_DEPTH));
                        }
                        if out.limits.max_cells == 0 {
                            return Err(Error::Limit("max_cells", 0));
                        }
                        self.walk_blocks(out, cell, depth + 1, table_depth + 1)?;
                    } else {
                        self.emit_table(out, node, None, table_depth)?;
                    }
                }
                "annotation" if is_comment(node) => self.record_comment(node),
                _ if wraps(node) => self.walk_blocks(out, node, depth + 1, table_depth)?,
                _ => {}
            }
            self.write_aside(out)?;
        }
        Ok(())
    }

    /// Word shows footnotes and comments beside the text that refers to them.
    fn write_aside(&mut self, out: &mut Builder) -> Result<()> {
        for text in std::mem::take(&mut self.aside) {
            out.prose(&text, Kind::Text, Source::Document, None)?;
        }
        Ok(())
    }

    fn para_style_vanish(&self, p: Node<'_, '_>) -> bool {
        child(p, "pPr")
            .and_then(|ppr| child(ppr, "pStyle"))
            .and_then(|s| attr(s, "val"))
            .or(self.default.as_deref())
            .and_then(|id| self.style_vanish(id))
            .unwrap_or(false)
    }

    fn para_heading(&self, p: Node<'_, '_>) -> Option<u8> {
        let ppr = child(p, "pPr")?;
        if let Some(lvl) = ppr_outline_level(ppr) {
            return Some(lvl);
        }
        let id = child(ppr, "pStyle").and_then(|s| attr(s, "val"))?;
        self.style_heading(id)
    }

    fn para_list_prefix(&self, p: Node<'_, '_>) -> Option<String> {
        let ppr = child(p, "pPr")?;
        let list_pr = child(ppr, "listPr")?;
        let raw = list_pr
            .children()
            .find(|n| n.is_element() && local(*n) == "t")
            .and_then(|n| attr(n, "val"))?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        // Word writes a sign that it cannot name as a question mark.
        let sign = child(list_pr, "font").and_then(|f| attr(f, "val").and_then(Font::named));
        if sign.is_some() || trimmed == "o" || !trimmed.chars().any(char::is_alphanumeric) {
            Some("- ".into())
        } else {
            Some(format!("{trimmed} "))
        }
    }

    fn emit_paragraph(
        &mut self,
        out: &mut Builder,
        p: Node<'_, '_>,
        depth: usize,
        table_depth: usize,
    ) -> Result<()> {
        if depth > MAX_XML_DEPTH {
            return Ok(());
        }
        let heading = self.para_heading(p);
        let list_prefix = self.para_list_prefix(p);
        let list_prefix = list_prefix.filter(|label| heading.is_none() || label != "- ");
        let para_vanish = self.para_style_vanish(p);
        let mut pieces: Vec<Piece> = Vec::new();
        let mut textboxes: Vec<Node<'_, '_>> = Vec::new();
        let mut prefix_used = false;
        self.walk_para_children(
            out,
            p,
            para_vanish,
            None,
            &mut pieces,
            &mut textboxes,
            heading,
            list_prefix.as_deref(),
            &mut prefix_used,
            depth + 1,
            table_depth,
        )?;
        self.flush_pieces(
            out,
            &mut pieces,
            heading,
            if prefix_used {
                None
            } else {
                list_prefix.as_deref()
            },
            p.id().get_usize(),
        )?;
        self.write_aside(out)?;
        for txbx in textboxes {
            self.walk_blocks(out, txbx, depth + 1, table_depth)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_para_children<'a>(
        &mut self,
        out: &mut Builder,
        node: Node<'a, 'a>,
        para_vanish: bool,
        link: Option<&str>,
        pieces: &mut Vec<Piece>,
        textboxes: &mut Vec<Node<'a, 'a>>,
        heading: Option<u8>,
        list_prefix: Option<&str>,
        prefix_used: &mut bool,
        depth: usize,
        table_depth: usize,
    ) -> Result<()> {
        if depth > MAX_XML_DEPTH {
            return Ok(());
        }
        for ch in node.children().filter(Node::is_element) {
            match word(ch) {
                "tbl" => {
                    // WordprocessingML 2003 can embed `<w:tbl>` inside `<w:p>`.
                    let pref = if *prefix_used { None } else { list_prefix };
                    if self.flush_pieces(out, pieces, heading, pref, node.id().get_usize())? {
                        *prefix_used = true;
                    }
                    self.emit_table(out, ch, None, table_depth)?;
                }
                "hlink" => {
                    let dest = attr(ch, "dest").and_then(external_url);
                    self.walk_para_children(
                        out,
                        ch,
                        para_vanish,
                        dest.or(link),
                        pieces,
                        textboxes,
                        heading,
                        list_prefix,
                        prefix_used,
                        depth + 1,
                        table_depth,
                    )?;
                }
                "fldSimple" => {
                    let instr = attr(ch, "instr").unwrap_or_default();
                    let dest = parse_hyperlink_instr(instr).and_then(external_url);
                    self.walk_para_children(
                        out,
                        ch,
                        para_vanish,
                        dest.or(link),
                        pieces,
                        textboxes,
                        heading,
                        list_prefix,
                        prefix_used,
                        depth + 1,
                        table_depth,
                    )?;
                }
                "annotation" if is_comment(ch) => self.record_comment(ch),
                "r" => {
                    self.collect_run_with_boxes(ch, para_vanish, link, pieces, textboxes, true);
                }
                "pict" => collect_visible_textboxes(ch, textboxes),
                _ if wraps(ch) => {
                    self.walk_para_children(
                        out,
                        ch,
                        para_vanish,
                        link,
                        pieces,
                        textboxes,
                        heading,
                        list_prefix,
                        prefix_used,
                        depth + 1,
                        table_depth,
                    )?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn collect_run(
        &mut self,
        r: Node<'_, '_>,
        para_vanish: bool,
        outer_link: Option<&str>,
        pieces: &mut Vec<Piece>,
        count_hidden: bool,
    ) {
        let mut ignored = Vec::new();
        self.collect_run_with_boxes(
            r,
            para_vanish,
            outer_link,
            pieces,
            &mut ignored,
            count_hidden,
        );
    }

    fn collect_run_with_boxes<'a>(
        &mut self,
        r: Node<'a, 'a>,
        para_vanish: bool,
        outer_link: Option<&str>,
        pieces: &mut Vec<Piece>,
        textboxes: &mut Vec<Node<'a, 'a>>,
        count_hidden: bool,
    ) {
        let rpr = child(r, "rPr");
        let char_style_vanish = rpr
            .and_then(|p| child(p, "rStyle"))
            .and_then(|s| attr(s, "val"))
            .and_then(|id| self.style_vanish(id));
        let direct_vanish = rpr.and_then(rpr_vanish);
        // What one style hides, only the run itself shows again.
        let hides = para_vanish || char_style_vanish == Some(true);
        let vanished = direct_vanish.unwrap_or(hides);
        let style = rpr.map(parse_run_style).unwrap_or_default();

        for ch in r.children().filter(Node::is_element) {
            match word(ch) {
                "fldChar" => match attr(ch, "fldCharType") {
                    Some("begin") => self.fields.push(FieldState {
                        in_instr: true,
                        instr: String::new(),
                        hyperlink: None,
                        page_field: false,
                    }),
                    Some("separate") => {
                        if let Some(top) = self.fields.last_mut() {
                            top.in_instr = false;
                            top.page_field = is_page_instr(&top.instr);
                            top.hyperlink = parse_hyperlink_instr(&top.instr)
                                .and_then(external_url)
                                .map(str::to_owned);
                        }
                    }
                    Some("end") => {
                        self.fields.pop();
                    }
                    _ => {}
                },
                "instrText" => {
                    if let Some(top) = self.fields.last_mut()
                        && let Some(t) = ch.text()
                    {
                        top.instr.push_str(t);
                        if is_page_instr(&top.instr) {
                            top.page_field = true;
                        }
                    }
                }
                "t" => {
                    if self.fields.iter().any(|f| f.in_instr) {
                        continue;
                    }
                    let text = ch.text().unwrap_or_default();
                    if vanished {
                        if count_hidden {
                            self.record_hidden(text);
                        }
                        continue;
                    }
                    if count_hidden {
                        self.record_visible(text);
                    }
                    let link = outer_link
                        .map(str::to_owned)
                        .or_else(|| self.fields.iter().rev().find_map(|f| f.hyperlink.clone()));
                    // A symbol font draws signs for letters.
                    let font = rpr.and_then(|rpr| child(rpr, "rFonts"));
                    let name = font
                        .and_then(|font| attr(font, "ascii"))
                        .unwrap_or_default();
                    let text = match Font::named(name) {
                        None => text.to_owned(),
                        signs => {
                            let symbols = || self.fonts.get(name) == Some(&true);
                            let draws = symbol_fonts::exists(name) || symbols();
                            symbol_fonts::drawn(text, signs.filter(|_| draws), signs)
                        }
                    };
                    pieces.push(Piece { text, style, link });
                }
                "tab" | "ptab" if !vanished && !self.fields.iter().any(|f| f.in_instr) => {
                    pieces.push(Piece {
                        text: "\t".into(),
                        style: RunStyle::default(),
                        link: None,
                    });
                }
                "br" | "cr" if !vanished && !self.fields.iter().any(|f| f.in_instr) => {
                    pieces.push(Piece {
                        text: "\n".into(),
                        style: RunStyle::default(),
                        link: None,
                    });
                }
                "noBreakHyphen" if !vanished && !self.fields.iter().any(|f| f.in_instr) => {
                    pieces.push(Piece {
                        text: "\u{2011}".into(),
                        style,
                        link: outer_link.map(str::to_owned),
                    });
                }
                "sym" if !vanished && !self.fields.iter().any(|f| f.in_instr) => {
                    let name = attr(ch, "font").unwrap_or_default();
                    let code = attr(ch, "char").and_then(|c| u32::from_str_radix(c, 16).ok());
                    if let Some(sign) = code.and_then(|code| self.sign(name, code)) {
                        pieces.push(Piece {
                            text: sign,
                            style,
                            link: outer_link.map(str::to_owned),
                        });
                    }
                }
                // Word keeps a comment in the run of its mark.
                "annotation" if is_comment(ch) && count_hidden => {
                    if vanished {
                        self.hidden_stretches += 1;
                    } else {
                        self.record_comment(ch);
                    }
                }
                kind @ ("footnote" | "endnote") if !vanished => {
                    let mut lines = Vec::new();
                    self.collect_plain_subtree(ch, &mut lines, 0);
                    if !lines.is_empty() {
                        self.notes += 1;
                        let id = self.notes;
                        let note = crate::office::note(&format!("[^{id}]"), &lines.join("\n\n"));
                        if kind == "endnote" {
                            self.endnotes.push(note);
                        } else {
                            self.aside.push(note);
                        }
                        pieces.push(Piece {
                            text: marks::own(&format!("[^{id}]")),
                            style: RunStyle::default(),
                            link: None,
                        });
                    }
                }
                "pict" if !vanished => collect_visible_textboxes(ch, textboxes),
                _ => {}
            }
        }
    }

    /// What a symbol shows. The code of a font of letters is that of a letter, and nothing is known
    /// of the signs of a symbol font that is not listed.
    fn sign(&mut self, name: &str, code: u32) -> Option<String> {
        let sign = char::from_u32(code)?;
        let font = Font::named(name);
        let byte = code.checked_sub(0xF000).and_then(|c| u8::try_from(c).ok());
        let Some(byte) = byte.filter(|_| font.is_none()) else {
            return Some(symbol_fonts::drawn(&sign.to_string(), font, font));
        };
        let sign = symbol_fonts::unlisted(byte, self.fonts.get(name) == Some(&false));
        if sign.is_none() {
            self.unknown.insert(name.to_owned());
        }
        sign.map(String::from)
    }

    fn record_comment(&mut self, ann: Node<'_, '_>) {
        let marker = crate::office::comment_marker(attr(ann, "author").unwrap_or_default());
        let content_node = ann
            .children()
            .find(|n| n.is_element() && local(*n) == "content")
            .unwrap_or(ann);
        let mut lines = Vec::new();
        self.collect_plain_subtree(content_node, &mut lines, 0);
        if !lines.is_empty() {
            self.aside.push(format!("{marker} {}", lines.join("\n\n")));
        }
    }

    /// The paragraphs of a note or a comment, also those in the cells of a table.
    fn collect_plain_subtree(&mut self, node: Node<'_, '_>, lines: &mut Vec<String>, depth: usize) {
        if depth > MAX_XML_DEPTH {
            return;
        }
        for ch in node.children().filter(Node::is_element) {
            match word(ch) {
                "p" => {
                    let mut pieces = Vec::new();
                    let pv = self.para_style_vanish(ch);
                    self.collect_plain_para(ch, pv, None, &mut pieces, depth + 1);
                    let line = format_pieces(&pieces);
                    if !line.trim().is_empty() {
                        lines.push(line.trim().to_owned());
                    }
                }
                name if matches!(name, "tbl" | "tr" | "tc") || wraps(ch) => {
                    self.collect_plain_subtree(ch, lines, depth + 1);
                }
                _ => {}
            }
        }
    }

    fn collect_plain_para(
        &mut self,
        node: Node<'_, '_>,
        para_vanish: bool,
        link: Option<&str>,
        pieces: &mut Vec<Piece>,
        depth: usize,
    ) {
        if depth > MAX_XML_DEPTH {
            return;
        }
        for ch in node.children().filter(Node::is_element) {
            match word(ch) {
                "hlink" => {
                    let dest = attr(ch, "dest").and_then(external_url);
                    self.collect_plain_para(ch, para_vanish, dest.or(link), pieces, depth + 1);
                }
                "r" => self.collect_run(ch, para_vanish, link, pieces, true),
                name if name == "fldSimple" || wraps(ch) => {
                    self.collect_plain_para(ch, para_vanish, link, pieces, depth + 1);
                }
                _ => {}
            }
        }
    }

    fn flush_pieces(
        &self,
        out: &mut Builder,
        pieces: &mut Vec<Piece>,
        heading: Option<u8>,
        list_prefix: Option<&str>,
        element_id: usize,
    ) -> Result<bool> {
        if pieces.is_empty() {
            return Ok(false);
        }
        let body = format_pieces(pieces);
        pieces.clear();
        let trimmed = body.trim();
        if trimmed.is_empty() {
            return Ok(false);
        }
        let source = Source::Element {
            element: element_id,
        };
        let text = marks::own(list_prefix.unwrap_or_default()) + trimmed;
        let page = list_prefix.is_none() && crate::looks::page_number(&text);
        if let Some(level) = heading.filter(|_| !page) {
            let hashes = "#".repeat(usize::from(level.clamp(1, 6))) + " ";
            out.prose(&(marks::own(&hashes) + &text), Kind::Heading, source, None)?;
        } else {
            out.prose(&text, Kind::Text, source, None)?;
        }
        Ok(true)
    }

    fn emit_table(
        &mut self,
        out: &mut Builder,
        tbl: Node<'_, '_>,
        parent: Option<ParentCell>,
        table_depth: usize,
    ) -> Result<()> {
        if table_depth > MAX_TABLE_DEPTH {
            return Err(Error::Limit("table nesting", MAX_TABLE_DEPTH));
        }
        let mut raw_rows = Vec::new();
        parts(tbl, "tr", &mut raw_rows, 0);
        if raw_rows.is_empty() {
            return Ok(());
        }
        let height = raw_rows.len();
        let mut grid: Vec<Vec<String>> = vec![Vec::new(); height];
        // Track active vertical merges per column: (origin_row, origin_col, colspan, rowspan).
        struct VMerge {
            row: usize,
            col: usize,
            colspan: usize,
            rowspan: usize,
        }
        let mut active_vmerge: Vec<Option<VMerge>> = Vec::new();
        let mut merges: Vec<Merge> = Vec::new();
        let mut nested: Vec<(usize, usize, Node<'_, '_>)> = Vec::new();
        let mut total_cols = 0usize;

        for (r, tr) in raw_rows.iter().enumerate() {
            let mut col = 0usize;
            let mut cells = Vec::new();
            parts(*tr, "tc", &mut cells, 0);
            for tc in cells {
                let tcpr = child(tc, "tcPr");
                let colspan = tcpr
                    .and_then(|p| child(p, "gridSpan"))
                    .and_then(|g| attr(g, "val"))
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .max(1);
                let vmerge_node = tcpr.and_then(|p| {
                    p.children()
                        .find(|n| n.is_element() && local(*n).eq_ignore_ascii_case("vMerge"))
                });
                let vmerge_kind = vmerge_node.map(|n| attr(n, "val").unwrap_or("continue"));
                let end_col = col.saturating_add(colspan);
                if height.saturating_mul(end_col) > out.limits.max_cells {
                    return Err(Error::Limit("max_cells", out.limits.max_cells));
                }
                total_cols = total_cols.max(end_col);
                if active_vmerge.len() < end_col {
                    active_vmerge.resize_with(end_col, || None);
                }

                // Collect text & nested tables inside this `<w:tc>`.
                let mut cell_lines = Vec::new();
                self.collect_cell(tc, &mut cell_lines, &mut nested, (r + 1, col + 1), 0);
                let cell_text = cell_lines.join("\n");

                if matches!(vmerge_kind, Some(v) if !v.eq_ignore_ascii_case("restart")) {
                    // Continuation of vertical merge from row above.
                    if let Some(vm) = active_vmerge[col].as_mut() {
                        vm.rowspan += 1;
                    }
                    grid[r].resize(end_col, String::new());
                } else {
                    // Close any prior vmerge ending at this column span.
                    for slot in &mut active_vmerge[col..end_col] {
                        if let Some(vm) = slot.take()
                            && (vm.rowspan > 1 || vm.colspan > 1)
                        {
                            merges.push(Merge {
                                row: vm.row + 1,
                                column: vm.col + 1,
                                rowspan: vm.rowspan,
                                colspan: vm.colspan,
                            });
                        }
                    }
                    if matches!(vmerge_kind, Some(v) if v.eq_ignore_ascii_case("restart")) {
                        active_vmerge[col] = Some(VMerge {
                            row: r,
                            col,
                            colspan,
                            rowspan: 1,
                        });
                    } else if colspan > 1 {
                        merges.push(Merge {
                            row: r + 1,
                            column: col + 1,
                            rowspan: 1,
                            colspan,
                        });
                    }
                    grid[r].resize(col, String::new());
                    grid[r].push(cell_text);
                    grid[r].resize(end_col, String::new());
                }
                col = end_col;
            }
            // Close any active vmerge in columns past the end of this row.
            for slot in active_vmerge.iter_mut().skip(col) {
                if let Some(vm) = slot.take()
                    && (vm.rowspan > 1 || vm.colspan > 1)
                {
                    merges.push(Merge {
                        row: vm.row + 1,
                        column: vm.col + 1,
                        rowspan: vm.rowspan,
                        colspan: vm.colspan,
                    });
                }
            }
        }
        // Flush remaining open vertical merges.
        for slot in active_vmerge.into_iter().flatten() {
            if slot.rowspan > 1 || slot.colspan > 1 {
                merges.push(Merge {
                    row: slot.row + 1,
                    column: slot.col + 1,
                    rowspan: slot.rowspan,
                    colspan: slot.colspan,
                });
            }
        }

        if total_cols == 0 || grid.iter().flatten().all(|c| c.is_empty()) && nested.is_empty() {
            return Ok(());
        }
        for row in &mut grid {
            row.resize(total_cols, String::new());
        }
        let source = Source::Element {
            element: tbl.id().get_usize(),
        };
        let table_index = out.doc.tables.len();
        doctwill_renderers::grid(out, &grid, merges, source)?;
        if let Some(table) = out.doc.tables.get_mut(table_index) {
            table.parent_cell = parent;
        }
        for (row, column, child_tbl) in nested {
            let child_parent = Some(ParentCell {
                table_index,
                row,
                column,
            });
            self.emit_table(out, child_tbl, child_parent, table_depth + 1)?;
        }
        Ok(())
    }

    /// The paragraphs of a table cell and the tables inside it.
    fn collect_cell<'a>(
        &mut self,
        cell: Node<'a, 'a>,
        lines: &mut Vec<String>,
        nested: &mut Vec<(usize, usize, Node<'a, 'a>)>,
        (row, col): (usize, usize),
        depth: usize,
    ) {
        if depth > MAX_XML_DEPTH {
            return;
        }
        for ch in cell.children().filter(Node::is_element) {
            match word(ch) {
                "p" => {
                    let mut pieces = Vec::new();
                    let pv = self.para_style_vanish(ch);
                    self.collect_cell_para(ch, pv, None, &mut pieces, nested, row, col, depth + 1);
                    let line = format_pieces(&pieces);
                    if !line.trim().is_empty() {
                        lines.push(line.trim().to_owned());
                    }
                }
                "tbl" => nested.push((row, col, ch)),
                _ if wraps(ch) => self.collect_cell(ch, lines, nested, (row, col), depth + 1),
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_cell_para<'a>(
        &mut self,
        node: Node<'a, 'a>,
        para_vanish: bool,
        link: Option<&str>,
        pieces: &mut Vec<Piece>,
        nested: &mut Vec<(usize, usize, Node<'a, 'a>)>,
        row: usize,
        col: usize,
        depth: usize,
    ) {
        if depth > MAX_XML_DEPTH {
            return;
        }
        for ch in node.children().filter(Node::is_element) {
            match word(ch) {
                "tbl" => nested.push((row, col, ch)),
                "annotation" if is_comment(ch) => self.record_comment(ch),
                "hlink" => {
                    let dest = attr(ch, "dest").and_then(external_url);
                    self.collect_cell_para(
                        ch,
                        para_vanish,
                        dest.or(link),
                        pieces,
                        nested,
                        row,
                        col,
                        depth + 1,
                    );
                }
                "fldSimple" => {
                    let instr = attr(ch, "instr").unwrap_or_default();
                    let dest = parse_hyperlink_instr(instr).and_then(external_url);
                    self.collect_cell_para(
                        ch,
                        para_vanish,
                        dest.or(link),
                        pieces,
                        nested,
                        row,
                        col,
                        depth + 1,
                    );
                }
                "r" => self.collect_run(ch, para_vanish, link, pieces, true),
                _ if wraps(ch) => {
                    self.collect_cell_para(
                        ch,
                        para_vanish,
                        link,
                        pieces,
                        nested,
                        row,
                        col,
                        depth + 1,
                    );
                }
                _ => {}
            }
        }
    }
}

fn local<'a>(node: Node<'a, 'a>) -> &'a str {
    node.tag_name().name()
}

/// The name of an element of Word, or of its annotations. Other elements can have the same names.
fn word<'a>(node: Node<'a, 'a>) -> &'a str {
    let name = local(node);
    let known = node.tag_name().namespace() == Some(WORDML_NS) || name == "annotation";
    if known { name } else { "" }
}

/// Whether an element only stands around text on show. Word puts insertions into `aml:content` and
/// paragraphs with one border into `wx:pBdrGroup`. A smart tag has the name of what it marks,
/// such as `st1:City`, and an element of a customer's own XML any name at all.
fn wraps(node: Node<'_, '_>) -> bool {
    // Of the annotations only an insertion does. Others hold deleted text, a comment or an old look.
    if local(node) == "annotation" {
        return attr(node, "type") == Some("Word.Insertion");
    }
    node.tag_name().namespace() != Some(WORDML_NS)
        || matches!(
            local(node),
            "ins" | "smartTag" | "customXml" | "sdt" | "sdtContent" | "txbxContent"
        )
}

/// Word 2003 XML also uses a one-cell table as a frame. Keep the
/// paragraphs and tables inside it in order. A merge, an explicit header
/// or a cell with no ordinary paragraphs does not establish a frame.
fn frame<'a>(table: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
    let mut rows = Vec::new();
    parts(table, "tr", &mut rows, 0);
    let [row] = rows.as_slice() else { return None };
    if child(*row, "trPr")
        .and_then(|props| child(props, "tblHeader"))
        .is_some()
    {
        return None;
    }
    let mut cells = Vec::new();
    parts(*row, "tc", &mut cells, 0);
    let [cell] = cells.as_slice() else {
        return None;
    };
    if child(*cell, "tcPr").is_some_and(|props| {
        ["vMerge", "hMerge", "gridSpan"]
            .iter()
            .any(|name| child(props, name).is_some())
    }) {
        return None;
    }
    cell.children().any(|n| word(n) == "p").then_some(*cell)
}

/// The rows of a table or the cells of a row.
fn parts<'a>(node: Node<'a, 'a>, name: &str, found: &mut Vec<Node<'a, 'a>>, depth: usize) {
    if depth > MAX_XML_DEPTH {
        return;
    }
    for ch in node.children().filter(Node::is_element) {
        if word(ch) == name {
            found.push(ch);
        } else if wraps(ch) {
            parts(ch, name, found, depth + 1);
        }
    }
}

fn child<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    node.children()
        .find(|n| n.is_element() && local(*n) == name)
}

fn attr<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

fn flag_on(node: Node<'_, '_>) -> bool {
    attr(node, "val").is_none_or(|v| truth(v) != Some(false))
}

fn rpr_vanish(rpr: Node<'_, '_>) -> Option<bool> {
    child(rpr, "vanish").map(flag_on)
}

fn parse_run_style(rpr: Node<'_, '_>) -> RunStyle {
    let bold = child(rpr, "b").is_some_and(flag_on);
    let italic = child(rpr, "i").is_some_and(flag_on);
    let strike =
        child(rpr, "strike").is_some_and(flag_on) || child(rpr, "dstrike").is_some_and(flag_on);
    let valign = child(rpr, "vertAlign").and_then(|n| attr(n, "val"));
    RunStyle {
        bold,
        italic,
        strike,
        script: match valign {
            Some("superscript") => Some(Script::Raised),
            Some("subscript") => Some(Script::Lowered),
            _ => None,
        },
    }
}

fn ppr_outline_level(ppr: Node<'_, '_>) -> Option<u8> {
    let v = child(ppr, "outlineLvl")
        .and_then(|n| attr(n, "val"))
        .and_then(|s| s.parse::<u8>().ok())?;
    (v < 9).then(|| (v + 1).min(6))
}

fn heading_from_name(name: &str) -> Option<u8> {
    let lower = name.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("heading")?.trim();
    let n: u8 = rest.parse().ok()?;
    (1..=9).contains(&n).then(|| n.min(6))
}

fn is_comment(ann: Node<'_, '_>) -> bool {
    attr(ann, "type").is_some_and(|t| t == "Word.Comment")
}

fn external_url(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        Some(trimmed)
    } else {
        None
    }
}

fn parse_hyperlink_instr(instr: &str) -> Option<&str> {
    let trimmed = instr.trim();
    let rest = trimmed
        .strip_prefix("HYPERLINK")
        .or_else(|| trimmed.strip_prefix("hyperlink"))?
        .trim_start();
    if let Some(after) = rest.strip_prefix('"') {
        let end = after.find('"')?;
        return Some(&after[..end]);
    }
    rest.split_whitespace().next()
}

fn is_page_instr(instr: &str) -> bool {
    let head = instr.split_whitespace().next().unwrap_or("");
    head.eq_ignore_ascii_case("PAGE")
        || head.eq_ignore_ascii_case("NUMPAGES")
        || head.eq_ignore_ascii_case("SECTIONPAGES")
}

fn is_page_separator_only(s: &str) -> bool {
    s.chars().all(|c| {
        c.is_ascii_digit() || c.is_whitespace() || matches!(c, '/' | '-' | '|' | '–' | '—')
    })
}

fn collect_visible_textboxes<'a>(pict: Node<'a, 'a>, out: &mut Vec<Node<'a, 'a>>) {
    for node in pict.descendants().filter(Node::is_element) {
        if local(node) == "txbxContent" {
            let hidden = node.ancestors().any(|anc| {
                attr(anc, "style").is_some_and(|s| {
                    let l = s.to_ascii_lowercase();
                    l.contains("display:none")
                        || l.contains("display: none")
                        || l.contains("visibility:hidden")
                        || l.contains("visibility: hidden")
                })
            });
            if !hidden {
                out.push(node);
            }
        }
    }
}

fn collect_sect_margins<'a>(
    node: Node<'a, 'a>,
    even_headers: bool,
    headers: &mut Vec<Node<'a, 'a>>,
    footers: &mut Vec<Node<'a, 'a>>,
    depth: usize,
) {
    if depth > MAX_XML_DEPTH {
        return;
    }
    for ch in node.children().filter(Node::is_element) {
        match word(ch) {
            "sectPr" => {
                let title_pg = child(ch, "titlePg").is_some_and(flag_on);
                for m in ch.children().filter(Node::is_element) {
                    let kind = local(m);
                    if kind != "hdr" && kind != "ftr" {
                        continue;
                    }
                    let ty = attr(m, "type").unwrap_or("odd");
                    let active = match ty {
                        "first" => title_pg,
                        "even" => even_headers,
                        _ => true,
                    };
                    if active {
                        if kind == "hdr" {
                            headers.push(m);
                        } else {
                            footers.push(m);
                        }
                    }
                }
            }
            name if matches!(name, "p" | "pPr") || wraps(ch) => {
                collect_sect_margins(ch, even_headers, headers, footers, depth + 1);
            }
            _ => {}
        }
    }
}

/// The text of a paragraph with its marks.
fn format_pieces(pieces: &[Piece]) -> String {
    let mut parts = Vec::with_capacity(pieces.len());
    for group in pieces.chunk_by(|one, two| one.link == two.link) {
        let before = parts.len();
        for piece in group {
            if marks::marked(&piece.text) {
                parts.push(Part::Mark(marks::parts(&piece.text).0));
                continue;
            }
            let from = parts.len();
            let look = Look {
                bold: piece.style.bold,
                italic: piece.style.italic,
                strike: piece.style.strike,
            };
            parts.push(Part::Words(piece.text.as_str().into(), look));
            if let Some([open, close]) = piece.style.script.map(Script::tags) {
                emphasis::wrap(&mut parts, from, open, close);
            }
        }
        if let Some(url) = &group[0].link {
            let label: String = group.iter().map(|piece| piece.text.as_str()).collect();
            if label.trim() != url.trim() {
                emphasis::wrap(&mut parts, before, "[", format!("]({url})"));
            }
        }
    }
    emphasis::join(parts)
}
