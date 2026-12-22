//! The signs that the symbol fonts of Office draw in place of letters, in the text of Office files.
//!
//! A deck keeps such a sign as its code in the private use area (U+F020 to U+F0FF), which shows
//! nothing outside the font, or as the letter with that code: `DM/M` where the slide shows `ΔM/M`.
pub(crate) use doctwill_pdf::fonts::symbol_fonts::{Font, is_code};
use office_oxide::ir::{Element, InlineContent, List};
use std::collections::BTreeSet;

/// Whether the shared reader of Word files knows the signs of a font by this name.
pub(crate) fn known_to_word(name: &str) -> bool {
    const NAMES: [&str; 5] = [
        "symbol",
        "wingdings",
        "wingdings2",
        "wingdings3",
        "webdings",
    ];
    let letters = || name.chars().filter(|c| !c.is_whitespace());
    let same = |known: &str| letters().map(|c| c.to_ascii_lowercase()).eq(known.chars());
    NAMES.into_iter().any(same)
}

/// Whether there is a symbol font of exactly this name, which draws its signs for letters too. For any
/// other name, such as `Wingdings2`, Word takes another font. That one has letters, unless the file says
/// that it holds symbols.
pub(crate) fn exists(name: &str) -> bool {
    const NAMES: [&str; 11] = [
        "Symbol",
        "Wingdings",
        "Wingdings 2",
        "Wingdings 3",
        "Webdings",
        "WP TypographicSymbols",
        "WP MathA",
        "ZapfDingbats",
        "Zapf Dingbats",
        "ITC Zapf Dingbats",
        "Monotype Sorts",
    ];
    NAMES.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// What a code shows in a font that is not listed here. A font of letters has a letter there, but the
/// bullets and the arrowhead of lists keep the look of Symbol and Wingdings when somebody changes the font.
/// Of the signs of another symbol font only the blank is known.
pub(crate) fn unlisted(code: u8, letters: bool) -> Option<char> {
    match code {
        0x20 => Some(' '),
        _ if !letters => None,
        0xa7 | 0xb7 => Some('•'),
        0xd8 => Some('►'),
        _ => Some(char::from(code)).filter(|c| !c.is_control()),
    }
}

/// Whether a `<` or `>` that is underlined by itself is a limit, by the text on both sides of it, read
/// away from the sign. It is none in an arrow such as `->` or in a pair around a word such as `<b>`.
pub(crate) fn is_limit(
    sign: char,
    mut before: impl Iterator<Item = char>,
    mut behind: impl Iterator<Item = char>,
) -> bool {
    let line = |c| matches!(c, '-' | '=' | '<' | '>' | '\u{2010}'..='\u{2015}' | '−');
    let ends = |c: &char| matches!(c, '<' | '>') || c.is_whitespace() || c.is_control();
    let (last, first) = (before.next(), behind.next());
    if last.is_some_and(line) || matches!(first, Some('=' | '<' | '>')) {
        return false;
    }
    let mut word = first.into_iter().chain(behind);
    match sign {
        '<' if first.is_some_and(line) => word.nth(1).is_some_and(|c| c.is_numeric()),
        '<' => word.find(ends) != Some('>'),
        _ => last.into_iter().chain(before).find(ends) != Some('<'),
    }
}

/// A notice on the signs of these fonts, which are left out: nobody has listed what they show.
pub(crate) fn left_out(fonts: &BTreeSet<String>) -> Option<String> {
    const FONTS: usize = 8;
    const NAME: usize = 40;
    let short = |name: &String| {
        let letters = name.chars().filter(|c| !c.is_control());
        letters.take(NAME).collect::<String>()
    };
    let names: Vec<_> = fonts.iter().take(FONTS).map(short).collect();
    let more = match fonts.len().saturating_sub(FONTS) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let names = names.join(", ");
    (!fonts.is_empty()).then(|| {
        format!("Left out the signs of symbol fonts whose characters are not known: {names}{more}.")
    })
}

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
