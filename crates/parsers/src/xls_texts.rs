//! The texts of the workbooks of Excel 97 to 2003, which can go on in the next record, and the letters
//! in them that stand higher or lower than the others.
use super::xls_records::{CONTINUE, record, word};
use doctwill_core::scripts::{Script, plain};
use std::collections::HashMap;

/// Where letters of a text begin that have a font of their own, and its number.
pub(super) type Run = [u16; 2];

/// The runs of a text in a chart (MS-XLS 2.4.12). Their record stands in front of the text.
pub(super) fn runs(data: &[u8]) -> Vec<Run> {
    let count = word(data, 0).unwrap_or_default();
    let runs = data.get(2..).unwrap_or_default().as_chunks::<4>().0.iter();
    let runs = runs.map(|&[a, b, c, d]| [[a, b], [c, d]].map(u16::from_le_bytes));
    runs.take(count.into()).collect()
}

/// For each font of a workbook whether its letters stand higher or lower.
#[derive(Default)]
pub(super) struct Fonts(Vec<Option<Script>>);

impl Fonts {
    /// Takes in a FONT record (MS-XLS 2.4.122).
    pub fn add(&mut self, data: &[u8]) {
        self.0.push(match word(data, 8) {
            Some(1) => Some(Script::Raised),
            Some(2) => Some(Script::Lowered),
            _ => None,
        });
    }

    fn of(&self, font: u16) -> Option<Script> {
        self.0.get(font_place(font)).copied().flatten()
    }

    /// A text with marks around its raised and lowered letters, or nothing if it has none.
    pub fn marked(&self, text: &str, runs: &[Run]) -> Option<String> {
        // A cell with raised blanks and nothing else stays empty.
        if runs.iter().all(|&[_, font]| self.of(font).is_none()) || text.trim().is_empty() {
            return None;
        }
        let mut out = String::with_capacity(text.len() + 16);
        let mut runs = runs.iter().peekable();
        let (mut script, mut units) = (None::<Script>, 0);
        for letter in text.chars() {
            let last = script;
            while let Some(&[_, font]) = runs.next_if(|run| usize::from(run[0]) <= units) {
                script = self.of(font);
            }
            if last != script {
                out.extend(last.map(|script| script.marks()[1]));
                out.extend(script.map(|script| script.marks()[0]));
            }
            out.push(letter);
            units += letter.len_utf16();
        }
        out.extend(script.map(|script| script.marks()[1]));
        Some(out)
    }

    /// A text where no tag can stand, such as `10³`.
    pub fn plain(&self, text: String, runs: &[Run]) -> String {
        match self.marked(&text, runs) {
            Some(marked) => plain(&marked).into_owned(),
            None => text,
        }
    }

    /// Whether a text that cells share has raised or lowered letters.
    pub fn raise(&self, table: Pieces<'_>) -> bool {
        !self.shared(table).is_empty()
    }

    /// The numbers of the texts that cells share and that have raised or lowered letters, each with
    /// marks around these.
    pub fn shared(&self, mut table: Pieces<'_>) -> HashMap<u32, String> {
        let mut found = HashMap::new();
        if self.0.iter().all(Option::is_none) || table.skip(8).is_none() {
            return found;
        }
        for number in 0.. {
            let Some((text, runs)) = table.rich() else {
                break;
            };
            found.extend(self.marked(&text, &runs).map(|text| (number, text)));
        }
        found
    }
}

/// The place of a font among the records. Font 4 does not exist, so the fonts after it are numbered
/// one higher.
pub(super) fn font_place(font: u16) -> usize {
    usize::from(if font >= 4 { font - 1 } else { font })
}

/// A record of any length: its own content and that of the records that continue it.
pub(super) struct Pieces<'a> {
    list: Vec<&'a [u8]>,
    /// The bytes that are left of the first one.
    now: &'a [u8],
    next: usize,
}

impl<'a> Pieces<'a> {
    pub fn new(stream: &'a [u8], at: &mut usize, data: &'a [u8]) -> Self {
        let mut list = Vec::new();
        while word(stream, *at) == Some(CONTINUE)
            && let Some((_, more)) = record(stream, at)
        {
            list.push(more);
        }
        Self {
            list,
            now: data,
            next: 0,
        }
    }

    /// Goes to the next record when this one is read. False at the end.
    fn more(&mut self) -> bool {
        while self.now.is_empty() {
            let Some(&next) = self.list.get(self.next) else {
                return false;
            };
            self.now = next;
            self.next += 1;
        }
        true
    }

    pub fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        for byte in &mut bytes {
            if !self.more() {
                return None;
            }
            (*byte, self.now) = self.now.split_first().map(|(&byte, rest)| (byte, rest))?;
        }
        Some(bytes)
    }

    fn word(&mut self) -> Option<u16> {
        self.bytes().map(u16::from_le_bytes)
    }

    pub fn skip(&mut self, mut count: usize) -> Option<()> {
        while count > 0 {
            if !self.more() {
                return None;
            }
            let step = count.min(self.now.len());
            self.now = &self.now[step..];
            count -= step;
        }
        Some(())
    }

    /// Letters of one or two bytes. Each further record says anew which of the two it has (MS-XLS
    /// 2.5.293).
    fn letters(&mut self, mut count: usize, mut wide: bool) -> Option<String> {
        let mut text = String::new();
        let mut units = Vec::new();
        while count > 0 {
            if self.now.is_empty() {
                if !self.more() {
                    return None;
                }
                wide = self.bytes::<1>()?[0] & 1 != 0;
                continue;
            }
            let here = count.min(self.now.len() >> u8::from(wide));
            if here == 0 {
                // Half a letter in front of the next record
                self.now = &[];
                continue;
            }
            let (data, rest) = self.now.split_at(here << u8::from(wide));
            self.now = rest;
            count -= here;
            if wide {
                let pairs = data.as_chunks::<2>().0;
                units.extend(pairs.iter().map(|&pair| u16::from_le_bytes(pair)));
            } else if units.is_empty() {
                text.extend(data.iter().copied().map(char::from));
            } else {
                units.extend(data.iter().copied().map(u16::from));
            }
        }
        // Both halves of a letter outside the first plane can stand in different records.
        if !units.is_empty() {
            text.push_str(&String::from_utf16_lossy(&units));
        }
        Some(text)
    }

    /// A text with its length in front (MS-XLS 2.5.293).
    pub fn string(&mut self) -> Option<String> {
        self.rich().map(|(text, _)| text)
    }

    /// The same with its runs of letters that have a font of their own. The reading of Japanese words
    /// follows them.
    pub fn rich(&mut self) -> Option<(String, Vec<Run>)> {
        let count = self.word()?;
        let [flags] = self.bytes()?;
        let runs = if flags & 8 != 0 { self.word()? } else { 0 };
        let extra = match flags & 4 != 0 {
            true => u32::from_le_bytes(self.bytes()?),
            false => 0,
        };
        let text = self.letters(count.into(), flags & 1 != 0)?;
        let runs = (0..runs).map(|_| Some([self.word()?, self.word()?]));
        let runs = runs.collect::<Option<_>>()?;
        self.skip(extra as usize)?;
        Some((text, runs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six fonts, of which the last two are raised and lowered. A text calls them 5 and 6.
    fn fonts() -> Fonts {
        let mut fonts = Fonts::default();
        for look in [0, 0, 0, 0, 1, 2] {
            fonts.add(&[200, 0, 0x7fff, 400, look].map(u16::to_le_bytes).concat());
        }
        fonts
    }

    /// `^` and `~` for the marks of raised and lowered text
    fn shown(text: &str) -> String {
        let [up, down] = [Script::Raised, Script::Lowered].map(Script::marks);
        let text = up
            .iter()
            .fold(text.to_owned(), |s, mark| s.replace(mark, "^"));
        down.iter().fold(text, |s, mark| s.replace(mark, "~"))
    }

    #[test]
    fn a_run_begins_at_a_letter_of_utf_16() {
        let fonts = fonts();
        for (text, runs, expected) in [
            ("103 kg", &[[2, 5], [3, 0]][..], Some("10^3^ kg")),
            (
                "SO42- and",
                &[[2, 6], [3, 5], [5, 1]],
                Some("SO~4~^2-^ and"),
            ),
            ("1 Of all", &[[0, 5], [1, 0]], Some("^1^ Of all")),
            // A letter outside of the first plane counts twice.
            ("𝑥2", &[[2, 5]], Some("𝑥^2^")),
            // Two runs with one look, a run behind the end, and one with a font that is not there
            ("1012", &[[2, 5], [3, 5]], Some("10^12^")),
            ("12", &[[2, 5]], Some("12")),
            ("12", &[[1, 99]], None),
            ("12", &[[1, 4]], None),
            ("  ", &[[1, 5]], None),
            ("12", &[], None),
        ] {
            let marked = fonts.marked(text, runs);
            assert_eq!(marked.as_deref().map(shown).as_deref(), expected, "{text}");
        }
        assert_eq!(fonts.plain("103".into(), &[[2, 5]]), "10³");
        assert_eq!(fonts.plain("103".into(), &[[2, 1]]), "103");
    }

    #[test]
    fn the_runs_of_a_shared_text_can_go_on_in_the_next_record() {
        let run = |run: Run| run.map(u16::to_le_bytes).concat();
        // The number of texts twice, then `103` with two runs, `ab`, and `m2` with one
        let first = [&[0; 8][..], &[3, 0, 8, 2, 0], b"103", &run([2, 5])].concat();
        let text = [&[2, 0, 0][..], b"ab"].concat();
        let last = [&[2, 0, 8, 1, 0][..], b"m2", &run([1, 5])].concat();
        for cut in 0..=4 {
            let second = run([3, 0]);
            let pieces = [
                [&first[..], &second[..cut]].concat(),
                [&second[cut..], &text, &last].concat(),
            ];
            let mut stream = Vec::new();
            for (tag, data) in [0x00fc, CONTINUE].iter().zip(&pieces) {
                stream.extend(tag.to_le_bytes());
                stream.extend((data.len() as u16).to_le_bytes());
                stream.extend(data);
            }
            let mut at = 0;
            let (_, data) = record(&stream, &mut at).unwrap();
            let table = fonts().shared(Pieces::new(&stream, &mut at, data));
            let mut table: Vec<_> = table.iter().map(|(n, s)| (*n, shown(s))).collect();
            table.sort();
            assert_eq!(table, [(0, "10^3^".into()), (2, "m^2^".into())]);
        }
    }
}
