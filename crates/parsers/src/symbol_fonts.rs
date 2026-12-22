//! The signs that the symbol fonts of Office draw in place of letters, in the text of Office files.
//!
//! A deck keeps such a sign as its code in the private use area (U+F020 to U+F0FF), which shows
//! nothing outside the font, or as the letter with that code: `DM/M` where the slide shows `ΔM/M`.
pub(crate) use doctwill_pdf::fonts::symbol_fonts::{Font, is_code};
use office_oxide::ir::{Element, InlineContent, List};

/// The text as the slide shows it: codes in the font for signs and letters in the font for letters,
/// if these are symbol fonts. A code or letter without a sign stays as it is.
pub(crate) fn drawn(text: &str, letters: Option<Font>, signs: Option<Font>) -> String {
    let draw = |c: char| match u32::from(c) {
        code @ 0xF020..=0xF0FF => signs.or(letters)?.sign(code - 0xF000),
        // A space without a break is one in every font.
        code @ (0x21..=0x7E | 0xA1..=0xFF) => letters?.sign(code),
        _ => None,
    };
    text.chars().map(|c| draw(c).unwrap_or(c)).collect()
}

/// The mark of a font name that is none: what follows is shown in place of the text.
const SHOWS: char = '\u{FDD0}';

/// A font name with which `draw` shows other words in place of the text.
pub(crate) fn showing(words: &str) -> String {
    format!("{SHOWS}{words}")
}

/// What a text in the font of this name shows in place of its characters, if it is one of these.
pub(crate) fn shown(text: &str, name: &str) -> Option<String> {
    let words = name.strip_prefix(SHOWS).map(str::to_owned);
    words.or_else(|| Font::named(name).map(|font| drawn(text, Some(font), None)))
}

/// Draw the signs of every text that names a symbol font, and what fields show.
pub(crate) fn draw(elements: &mut [Element]) {
    for element in elements {
        match element {
            Element::Heading(heading) => draw_text(&mut heading.content),
            Element::Paragraph(paragraph) => draw_text(&mut paragraph.content),
            Element::List(list) => draw_list(list),
            Element::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    draw(&mut cell.content);
                }
            }
            _ => {}
        }
    }
}

fn draw_list(list: &mut List) {
    for item in &mut list.items {
        draw(&mut item.content);
        if let Some(nested) = &mut item.nested {
            draw_list(nested);
        }
    }
}

fn draw_text(content: &mut [InlineContent]) {
    for item in content {
        let InlineContent::Text(span) = item else {
            continue;
        };
        let name = span.font_name.as_deref();
        if let Some(text) = name.and_then(|name| shown(&span.text, name)) {
            span.text = text;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_drawn_in_the_font_for_symbols_and_letters_in_their_own() {
        let (symbol, wingdings) = (Font::named("Symbol"), Font::named("Wingdings"));
        assert_eq!(drawn("m \u{f0e0} à", None, wingdings), "m → à");
        assert_eq!(
            drawn("m \u{f0e0} m\u{a0}–", symbol, wingdings),
            "μ → μ\u{a0}–"
        );
        assert_eq!(drawn("\u{f0b3} 2", symbol, None), "≥ 2");
        assert_eq!(drawn("\u{f0b3} 2", None, None), "\u{f0b3} 2");
    }
}
