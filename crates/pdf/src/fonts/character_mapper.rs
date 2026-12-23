// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! PostScript glyph names and Unicode.
use super::adobe_glyph_list::ADOBE_GLYPH_LIST;

/// Adobe Glyph List specification §6. A suffix names a variant. Each
/// underscore-separated component must resolve, and a uni name may
/// contain several BMP scalars. Never keep just the first known letter.
pub(crate) fn glyph_name_to_unicode(name: &str) -> Option<String> {
    // ISO 32000-1 Annex C bounds the decoded PDF name, including any
    // suffix. Check before expanding a multi-character production name.
    if name.len() > 127 {
        return None;
    }
    let base = name.split('.').next()?;
    let mut result = String::new();
    for part in base.split('_') {
        if let Some(&ch) = ADOBE_GLYPH_LIST.get(part) {
            // Adobe assigned private codes to variants in its Expert set.
            // Only an actual list entry can declare such a variant. Keep
            // standard Unicode assignments, including raised and lowered
            // digits, and resolve a private variant through its base name.
            result.push(if private(ch) { expert_base(part)? } else { ch });
        } else if let Some(sign) = super::symbol_fonts::registered(part) {
            result.push(sign);
        } else if let Some(hex) = part.strip_prefix("uni") {
            let (units, rest) = hex.as_bytes().as_chunks::<4>();
            if units.is_empty() || !rest.is_empty() {
                return None;
            }
            for unit in units {
                result.push(scalar(std::str::from_utf8(unit).ok()?)?);
            }
        } else {
            let hex = part.strip_prefix('u')?;
            if !(4..=6).contains(&hex.len()) {
                return None;
            }
            result.push(scalar(hex)?);
        }
    }
    Some(result)
}

fn private(ch: char) -> bool {
    matches!(ch, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}')
}

fn expert_base(name: &str) -> Option<char> {
    // The two design variants of each legal mark have a single
    // Unicode spelling. Dotless j received U+0237 in Unicode 4.1.
    match name {
        "registerserif" | "registersans" => return Some('®'),
        "copyrightserif" | "copyrightsans" => return Some('©'),
        "trademarkserif" | "trademarksans" => return Some('™'),
        "dotlessj" => return Some('ȷ'),
        _ => {}
    }
    let stem = ["oldstyle", "small", "superior", "inferior", "fitted"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))?;
    ADOBE_GLYPH_LIST
        .get(stem)
        .copied()
        .filter(|&ch| !private(ch))
}

fn scalar(hex: &str) -> Option<char> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    char::from_u32(u32::from_str_radix(hex, 16).ok()?).filter(|&c| !c.is_control() && !private(c))
}

#[cfg(test)]
mod tests {
    use super::glyph_name_to_unicode as name;

    #[test]
    fn expert_figures_have_public_unicode_spellings() {
        for (i, digit) in [
            "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
        ]
        .iter()
        .enumerate()
        {
            for (suffix, forms) in [
                ("oldstyle", "0123456789"),
                ("superior", "⁰¹²³⁴⁵⁶⁷⁸⁹"),
                ("inferior", "₀₁₂₃₄₅₆₇₈₉"),
            ] {
                assert_eq!(
                    name(&format!("{digit}{suffix}")),
                    forms.chars().nth(i).map(String::from)
                );
            }
        }
        assert_eq!(name("Asmall_Aacutesmall_AEsmall").as_deref(), Some("AÁÆ"));
        assert_eq!(
            name("asuperior_onefitted_commainferior").as_deref(),
            Some("a1,")
        );
        assert_eq!(name("one.oldstyle").as_deref(), Some("1"));
        assert_eq!(name("A.sc").as_deref(), Some("A"));
        assert_eq!(name("a.smcp").as_deref(), Some("a"));
        assert_eq!(name("two.taboldstyle").as_deref(), Some("2"));
    }

    #[test]
    fn private_assignments_and_unlisted_variants_cannot_supply_letters() {
        for glyph in [
            "parenlefttp",
            "braceex",
            "apple",
            "A_apple",
            "Aoldstyle",
            "uniE000",
            "uF0000",
            "u10FFFD",
            "uni0391F731",
        ] {
            assert_eq!(name(glyph), None, "{glyph}");
        }
        for glyph in super::ADOBE_GLYPH_LIST.keys() {
            if let Some(text) = name(glyph) {
                assert!(!text.chars().any(super::private), "{glyph}");
            }
        }
    }

    #[test]
    fn production_name_limit_includes_variant_suffix() {
        let valid = format!("uni{}", "03B1".repeat(31));
        assert_eq!(valid.len(), 127);
        assert_eq!(name(&valid), Some("α".repeat(31)));
        assert_eq!(name(&(valid + ".")), None);
        assert_eq!(name(&format!("A.{}", "s".repeat(126))), None);
    }

    #[test]
    fn partial_names_and_surrogate_units_are_not_text() {
        assert_eq!(name("uni0E010E32_u1F30E.alt").as_deref(), Some("กา🌎"));
        for bad in [
            "A_unknown",
            "uni0041D800",
            "u+123",
            "uni03B",
            ".notdef",
            "uni0日",
        ] {
            assert_eq!(name(bad), None);
        }
    }
}
