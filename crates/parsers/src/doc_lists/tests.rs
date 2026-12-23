//! Generate a compound Word document, including its piece table and PAPXs.
//! No installed office suite or binary fixtures required.
use super::{lighter::lighten, records::long};
use doctwill_core::{Document, Options};
use std::{
    io::{Cursor, Write},
    path::Path,
};

fn put(bytes: &mut [u8], at: usize, n: usize) {
    bytes[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
}

fn lvl(n: u32, code: u8, text: &str) -> Vec<u8> {
    let mut bytes = vec![0; 30];
    put(&mut bytes, 0, n as usize);
    bytes[4] = code;
    let mut slot = 6;
    let units = text.encode_utf16();
    bytes[28..30].copy_from_slice(&(units.clone().count() as u16).to_le_bytes());
    for (i, ch) in units.enumerate() {
        if ch < 9 {
            bytes[slot] = (i + 1) as u8;
            slot += 1;
        }
        bytes.extend(ch.to_le_bytes());
    }
    bytes
}

fn change(depth: u8, start: Option<u32>, level: Option<Vec<u8>>) -> Vec<u8> {
    let mut record = vec![0; 8];
    let value = if level.is_some() {
        u32::MAX
    } else {
        start.unwrap_or_default()
    };
    put(&mut record, 0, value as usize);
    record[4] = depth | if start.is_some() { 16 } else { 0 };
    if let Some(level) = level {
        record[4] |= 32;
        record.extend(level);
    }
    record
}

fn append(doc: &mut [u8], table: &mut Vec<u8>, pair: usize, data: &[u8]) {
    put(doc, pair, table.len());
    put(doc, pair + 4, data.len());
    table.extend(data);
}

fn make(rows: &[(&str, i16, u8, bool)], levels: Vec<Vec<u8>>, changes: &[Vec<u8>]) -> Vec<u8> {
    make_with(rows, levels, changes, |_, _| {})
}

fn make_with(
    rows: &[(&str, i16, u8, bool)],
    levels: Vec<Vec<u8>>,
    changes: &[Vec<u8>],
    extra: impl FnOnce(&mut [u8], &mut Vec<u8>),
) -> Vec<u8> {
    let mut doc = vec![0; 4096];
    doc[..4].copy_from_slice(&[0xec, 0xa5, 0xc1, 0]);
    doc[6] = 9;
    doc[7] = 4;
    let mut table = vec![0; 8];
    let mut page = [0; 512];
    let mut pos = 2048;
    let n = rows.len();
    page[511] = n as u8;
    for (i, &(text, ilfo, depth, heading)) in rows.iter().enumerate() {
        put(&mut page, 4 * i, pos);
        for unit in text.encode_utf16().chain([13]) {
            doc[pos..pos + 2].copy_from_slice(&unit.to_le_bytes());
            pos += 2;
        }
        let off = 496 - i * 16;
        assert!(off > 4 + 17 * n);
        page[4 * (n + 1) + 13 * i] = (off / 2) as u8;
        let mut block = vec![0, 0, 0x0b, 0x46];
        block.extend(ilfo.to_le_bytes());
        block.extend([10, 0x26, depth]);
        if heading {
            block.extend([0x40, 0x26, 0]);
            block.insert(0, 6);
            block.insert(0, 0);
        } else {
            block.insert(0, 5);
        }
        page[off..off + block.len()].copy_from_slice(&block);
    }
    put(&mut page, 4 * n, pos);
    doc[3072..3584].copy_from_slice(&page);
    let mut bte = [0; 12];
    put(&mut bte, 0, 2048);
    put(&mut bte, 4, pos);
    put(&mut bte, 8, 6);
    append(&mut doc, &mut table, 0x102, &bte);
    let length = (pos - 2048) / 2;
    put(&mut doc, 0x4c, length);
    let mut clx = [0; 21];
    clx[0] = 2;
    put(&mut clx, 1, 16);
    put(&mut clx, 9, length);
    put(&mut clx, 15, 2048);
    append(&mut doc, &mut table, 0x1a2, &clx);
    let mut header = [0; 30];
    header[0] = 1;
    header[2] = 53;
    for id in header[10..28].as_chunks_mut::<2>().0 {
        id.copy_from_slice(&0xfffu16.to_le_bytes());
    }
    header[28] = u8::from(levels.len() == 1);
    append(&mut doc, &mut table, 0x2e2, &header);
    let count = if levels.len() == 1 { 1 } else { 9 };
    for (i, level) in levels
        .into_iter()
        .map(Some)
        .chain(std::iter::repeat_with(|| None))
        .take(count)
        .enumerate()
    {
        table.extend(level.unwrap_or_else(|| lvl(1, 0, &format!("{}.", char::from(i as u8)))));
    }
    let mut lfo = vec![0; 4 + 16 * changes.len()];
    put(&mut lfo, 0, changes.len());
    for (i, change) in changes.iter().enumerate() {
        lfo[4 + 16 * i] = 53;
        lfo[16 + 16 * i] = u8::from(!change.is_empty());
        lfo.extend([0xff; 4]);
        lfo.extend(change);
    }
    append(&mut doc, &mut table, 0x2ea, &lfo);
    extra(&mut doc, &mut table);
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (name, data) in [("WordDocument", doc), ("0Table", table)] {
        file.create_stream(name).unwrap().write_all(&data).unwrap();
    }
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn load(bytes: Vec<u8>) -> Document {
    crate::Services::default()
        .load(Path::new("outline.doc"), bytes, Options::default())
        .unwrap()
}

fn lines(doc: &Document) -> Vec<&str> {
    doc.content
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_start_matches("- "))
        .collect()
}

#[test]
fn a_list_crosses_prose_and_carries_the_heading_number_into_each_clause() {
    let doc = load(make(
        &[
            ("範圍", 1, 0, true),
            ("frais", 1, 1, false),
            ("抹茶", 1, 2, false),
            ("自由", 1, 12, false),
            ("間", 0, 0, false),
            ("voyage", -1, 1, false),
            ("後", -2047, 0, false),
            ("條件", 1, 0, true),
            ("期限", 1, 1, false),
        ],
        vec![
            lvl(3, 0, "\0."),
            lvl(2, 0, "\0.\u{1}"),
            lvl(1, 0, "\0.\u{1}.\u{2}"),
        ],
        &[vec![]],
    ));
    assert_eq!(
        lines(&doc),
        [
            "# 3. 範圍",
            "3.2 frais",
            "3.2.1 抹茶",
            "自由",
            "間",
            "3.3 voyage",
            "後",
            "# 4. 條件",
            "4.2 期限"
        ]
    );
    assert!(
        doc.blocks
            .iter()
            .any(|b| doc.block_text(b) == Some("# 4. 條件"))
    );
}

#[test]
fn the_same_template_continues_until_an_override_restarts_it() {
    let doc = load(make(
        &[
            ("一", 1, 0, false),
            ("二", 2, 0, false),
            ("三", 3, 0, false),
            ("四", 3, 0, false),
            ("五", 4, 0, false),
            ("六", 4, 0, false),
            ("七", 5, 0, false),
        ],
        vec![lvl(6, 0, "\0.")],
        &[
            vec![],
            vec![],
            change(0, Some(11), None),
            change(0, Some(1), Some(lvl(1, 4, "(\0)"))),
            change(0, None, Some(lvl(20, 1, "\0)"))),
        ],
    ));
    assert_eq!(
        lines(&doc),
        [
            "6. 一",
            "7. 二",
            "11\\. 三",
            "12. 四",
            "(a) 五",
            "(b) 六",
            "III) 七"
        ]
    );
}

#[test]
fn mixed_levels_keep_bullets_and_respect_their_own_restart_and_follow_rules() {
    let mut child = lvl(1, 4, "(\u{1})");
    child[5] = 8;
    child[15] = 2;
    let mut legal = lvl(1, 0, "\0.\u{2}");
    legal[5] = 4;
    let doc = load(make(
        &[
            ("X", 1, 0, false),
            ("Y", 1, 1, false),
            ("Z", 1, 2, false),
            ("項", 1, 3, false),
            ("U", 1, 0, false),
            ("V", 1, 1, false),
            ("W", 1, 2, false),
            ("S", 1, 4, false),
        ],
        vec![
            lvl(4, 1, "\0."),
            child,
            legal,
            lvl(1, 0x17, "•"),
            lvl(1, 0xff, ""),
        ],
        &[vec![]],
    ));
    assert_eq!(
        lines(&doc),
        ["IV. X", "(a)Y", "4.1 Z", "項", "V. U", "(b)V", "5.1 W", "S"]
    );
    assert!(doc.content.contains("- 項"));
}

#[test]
fn hidden_and_unreadable_labels_leave_the_text_without_counter_guesses() {
    let mut hidden = lvl(2, 0, "\0.");
    hidden[24] = 3;
    hidden.splice(28..28, [0x3c, 8, 1]);
    let mut damaged = lvl(1, 0, "\0.");
    damaged[6] = 25;
    let doc = load(make(
        &[
            ("masqué", 1, 0, false),
            ("inconnu", 1, 1, false),
            ("cassé", 1, 2, false),
            ("absent", 9, 0, false),
        ],
        vec![hidden, lvl(8, 0x2f, "\u{1}."), damaged],
        &[vec![]],
    ));
    assert_eq!(lines(&doc), ["masqué", "inconnu", "cassé", "absent"]);
    assert_eq!(
        doc.warnings
            .iter()
            .filter(|w| w.contains("list labels"))
            .count(),
        1
    );
}

#[test]
fn numbers_use_the_same_forms_as_xml() {
    for (code, n, expect) in [
        (0x0b, 101, "百一"),
        (0x27, 24, "二十四"),
        (0x22, 12, "壹拾貳"),
        (5, 22, "22nd"),
        (2, 9, "ix"),
        (3, 28, "BB"),
    ] {
        let doc = load(make(
            &[("頁", 1, 0, false)],
            vec![lvl(n, code, "📖\0%")],
            &[vec![]],
        ));
        assert_eq!(doc.content, format!("📖{expect}% 頁"));
    }
}

#[test]
fn jumping_over_a_level_starts_it_but_a_different_parent_resets_it() {
    let doc = load(make(
        &[
            ("saut", 1, 2, false),
            ("suite", 1, 1, false),
            ("partie", 1, 0, true),
            ("début", 1, 1, false),
        ],
        vec![
            lvl(1, 0, "\0."),
            lvl(1, 0, "\0.\u{1}"),
            lvl(1, 0, "\0.\u{1}.\u{2}"),
        ],
        &[vec![]],
    ));
    assert_eq!(
        lines(&doc),
        ["1.1.1 saut", "1.2 suite", "# 2. partie", "2.1 début"]
    );
}

#[test]
fn a_cut_override_never_falls_back_to_sequential_digits() {
    let doc = load(make(
        &[("甲", 1, 0, false), ("乙", 1, 0, false)],
        vec![lvl(12, 0, "\0.")],
        &[vec![0; 5]],
    ));
    assert!(!doc.content.contains(|c: char| c.is_ascii_digit()));
    assert_eq!(lines(&doc), ["甲", "乙"]);
    assert!(doc.warnings.iter().any(|w| w.contains("list labels")));
}

#[test]
fn a_list_table_can_count_its_levels_in_its_size_or_be_missing() {
    let omitted = |doc: &Document| doc.warnings.iter().any(|w| w.contains("list labels"));
    let level = || vec![lvl(1, 0, "\0.")];
    let rows = [("One", 1, 0, false), ("Two", 1, 0, false)];
    let doc = load(make_with(&rows, level(), &[vec![]], |doc, _| {
        let [lists, overrides] = [0x2e2, 0x2ea].map(|at| long(doc, at).unwrap() as usize);
        put(doc, 0x2e6, overrides - lists);
    }));
    assert_eq!(lines(&doc), ["1. One", "2. Two"]);
    assert!(!omitted(&doc));

    // Without lists there is no list table, only an empty table of overrides.
    let missing = |ilfo| {
        let rows = [("One", ilfo, 0, false)];
        load(make_with(&rows, level(), &[], |doc, _| put(doc, 0x2e6, 0)))
    };
    assert!(!omitted(&missing(0)));
    assert!(omitted(&missing(1)));
}

#[test]
fn an_invisible_counter_can_set_the_parent_number_without_printing_a_line() {
    let doc = load(make_with(
        &[("甲", 1, 0, false), ("", 1, 0, false), ("乙", 1, 1, false)],
        vec![lvl(7, 0, "\0."), lvl(1, 0, "\0.\u{1}")],
        &[vec![]],
        |doc, table| {
            let mut page = [0; 512];
            for (i, at) in [2048, 2052, 2054, 2058].into_iter().enumerate() {
                put(&mut page, i * 4, at);
            }
            page[511] = 3;
            page[17] = 200;
            page[400..404].copy_from_slice(&[3, 0x3c, 8, 1]);
            doc[3584..].copy_from_slice(&page);
            let mut bte = [0; 12];
            put(&mut bte, 0, 2048);
            put(&mut bte, 4, 2058);
            put(&mut bte, 8, 7);
            append(doc, table, 0xfa, &bte);
        },
    ));
    assert_eq!(lines(&doc), ["7. 甲", "8.1 乙"]);
}

#[test]
fn the_end_of_a_section_alone_takes_no_number() {
    let build = |text: &str| {
        let rows = [
            ("One", 1, 0, false),
            (text, 1, 0, false),
            ("Two", 1, 0, false),
        ];
        let end = 5 + text.len();
        let levels = vec![lvl(1, 0, "\0.")];
        load(make_with(&rows, levels, &[vec![]], |doc, table| {
            // The mark of the second paragraph ends the first of two sections.
            doc[2048 + 2 * (end - 1)] = 12;
            let mut sections = [0xff; 36];
            for (i, cp) in [0, end, end + 4].into_iter().enumerate() {
                put(&mut sections, 4 * i, cp);
            }
            append(doc, table, 0xca, &sections);
        }))
    };
    assert_eq!(lines(&build("")), ["1. One", "2. Two"]);
    assert_eq!(lines(&build("Last")), ["1. One", "2. Last", "3. Two"]);
}

#[test]
fn separate_stories_never_consume_the_body_counter_or_each_others() {
    let record = |tag: u16, data: &[u8]| {
        let size = (data.len() as u32).to_le_bytes();
        [&[15, 0][..], &tag.to_le_bytes(), &size, data].concat()
    };
    let shape = |id: u8, flags: u8| record(0xf004, &record(0xf00a, &[id, 0, 0, 0, flags, 0, 0, 0]));
    let doc = load(make_with(
        &[
            // The shape of the box is anchored to the first character.
            ("\u{8}本", 1, 0, false),
            ("注", 1, 0, false),
            ("評", 1, 0, false),
            ("枠", 1, 0, false),
        ],
        vec![lvl(2, 4, "(\0)")],
        &[vec![]],
        |doc, table| {
            for (field, length) in [(0x4c, 3), (0x50, 2), (0x5c, 2), (0x64, 2)] {
                put(doc, field, length);
            }
            let page = &mut doc[3584..];
            put(page, 0, 2048);
            put(page, 4, 2050);
            (page[8], page[511]) = (200, 1);
            page[400..404].copy_from_slice(&[3, 0x55, 8, 1]);
            let index = [2048u32, 2050, 7].map(u32::to_le_bytes).concat();
            append(doc, table, 0xfa, &index);
            let mut place = [0; 34];
            put(&mut place, 4, 3);
            put(&mut place, 8, 7);
            append(doc, table, 0x1da, &place);
            let mut texts = [0; 56];
            put(&mut texts, 4, 2);
            put(&mut texts, 8, 3);
            put(&mut texts, 12 + 14, 7);
            append(doc, table, 0x25a, &texts);
            let drawing = record(
                0xf002,
                &record(0xf003, &[shape(1, 5), shape(7, 0)].concat()),
            );
            let drawings = [record(0xf000, &[]), vec![0], drawing].concat();
            append(doc, table, 0x22a, &drawings);
        },
    ));
    assert_eq!(
        lines(&doc),
        ["(b) 本", "(b) 枠", "(b) 注", "**Comment:** (b) 評"]
    );
}

#[test]
fn a_formatting_override_cannot_read_another_levels_placeholder_or_overrun_its_record() {
    for level in [
        lvl(2, 1, "\u{1}."),
        lvl(0x8000, 0, "\0."),
        lvl(2, 4, "\0.")[..29].to_vec(),
    ] {
        let doc = load(make(
            &[("chaîne", 1, 0, false)],
            vec![lvl(1, 0, "\0.")],
            &[change(0, None, Some(level))],
        ));
        assert_eq!(doc.content, "chaîne");
        assert!(doc.warnings.iter().any(|w| w.contains("list labels")));
    }
}

#[path = "picture_tests.rs"]
mod picture_tests;

#[test]
fn a_full_character_page_still_excludes_deletions_and_hidden_words() {
    for n in [63, 64, 80, 96] {
        let text = format!("甲{}乙", "X".repeat(n - 3));
        let doc = load(make_with(
            &[(&text, 1, 0, false)],
            vec![lvl(5, 0, "\0.")],
            &[vec![]],
            |doc, table| {
                let mut page = [0; 512];
                for i in 0..=n {
                    put(&mut page, i * 4, 2048 + 2 * i);
                }
                page[511] = n as u8;
                let start = (n + 1) * 4;
                for i in 1..n - 2 {
                    page[start + i] = if i < n / 2 { 247 } else { 250 };
                }
                page[494..498].copy_from_slice(&[3, 0x3c, 8, 1]);
                page[500..504].copy_from_slice(&[3, 0, 8, 1]);
                doc[3584..].copy_from_slice(&page);
                let mut index = [0; 12];
                put(&mut index, 0, 2048);
                put(&mut index, 4, 2048 + 2 * n);
                put(&mut index, 8, 7);
                append(doc, table, 0xfa, &index);
            },
        ));
        assert_eq!(doc.content, "5. 甲乙", "{n} runs");
    }
}

/// The runs of one page can cover those of another in a damaged file, and then it counts how many there
/// are.
#[test]
fn runs_become_fewer_only_where_all_pages_follow_each_other() {
    for (second, fewer) in [(2056, true), (2050, false)] {
        make_with(
            &[("Words", 0, 0, false)],
            vec![lvl(1, 0, "\0.")],
            &[],
            |doc, table| {
                // Two pages, each with a run in English and one in German.
                for (number, borders) in [(3, [2048, 2052, 2056]), (7, [second, 2058, 2060])] {
                    let page = &mut doc[512 * number..][..512];
                    for (i, border) in borders.into_iter().enumerate() {
                        put(page, 4 * i, border);
                    }
                    page[12..14].copy_from_slice(&[250, 247]);
                    page[500..505].copy_from_slice(&[4, 0x6d, 0x48, 9, 4]);
                    page[494..499].copy_from_slice(&[4, 0x6d, 0x48, 7, 4]);
                    page[511] = 2;
                }
                let mut index = [0; 20];
                for (i, value) in [2048, 2056, 2060, 3, 7].into_iter().enumerate() {
                    put(&mut index, 4 * i, value);
                }
                append(doc, table, 0xfa, &index);
                let mut light = doc.to_vec();
                let changes = lighten(&mut light, table, false).unwrap_or_default();
                assert_eq!(!changes.is_empty(), fewer);
                assert_eq!(light != doc, fewer);
                if fewer {
                    assert_eq!([light[2047], light[4095]], [1; 2]);
                }
                // A stream that ends within its first page has no pages.
                assert!(
                    lighten(&mut doc[..500].to_vec(), table, false)
                        .is_some_and(|all| all.is_empty())
                );
            },
        );
    }
}

#[test]
fn style_visibility_is_resolved_at_the_mark_for_every_story() {
    let styled = |style, direct, part: u8| {
        load(make_with(
            &[("甲乙丙", 0, 0, false), ("Fin", 0, 0, false)],
            vec![],
            &[],
            |doc, table| {
                doc[0x2e2..0x2f2].fill(0);
                let mut sheet = vec![4, 0, 4, 0, 10, 0, 0, 0];
                for (kind, flag) in [(0xfff1u16, 1), (0x11, 0x80), (0xfff2, 1)] {
                    let mut e = vec![0; 14];
                    e[2..4].copy_from_slice(&kind.to_le_bytes());
                    e[4] = 1;
                    if kind & 15 == 1 {
                        e[4] = 2;
                        e.extend([2, 0, 0, 0]);
                    }
                    e.extend([3, 0, 0x3c, 8, flag, 0]);
                    sheet.extend((e.len() as u16).to_le_bytes());
                    sheet.extend(e);
                }
                append(doc, table, 0xa2, &sheet);
                doc[3072 + 497] = style;
                if part == 1 {
                    put(doc, 0x4c, 4);
                    put(doc, 0x50, 4);
                    doc[3072 + 481] = 1;
                } else if part == 2 {
                    doc[2054] = 7;
                    doc[3072 + 499..3072 + 502].copy_from_slice(&[0x16, 0x24, 1]);
                }
                let page = &mut doc[3584..];
                for i in 0..=5 {
                    put(page, 4 * i, 2048 + 2 * i);
                }
                page[511] = 5;
                page[25] = 200;
                page[27] = 205;
                page[400..408].copy_from_slice(&[7, 0x30, 0x4a, 3, 0, 0x3c, 8, direct]);
                page[410..414].copy_from_slice(&[3, 0x3c, 8, 1]);
                let mut index = [0; 12];
                put(&mut index, 0, 2048);
                put(&mut index, 4, 2058);
                put(&mut index, 8, 7);
                append(doc, table, 0xfa, &index);
            },
        ))
    };
    for value in [0, 0x81] {
        let doc = styled(2, value, 0);
        assert_eq!(lines(&doc), ["乙", "Fin"]);
        assert_eq!(doc.metadata.fields["hidden_content"]["text"], 2);
    }
    let doc = styled(0, 0, 0);
    assert_eq!(lines(&doc), ["甲乙丙", "Fin"]);
    assert!(!doc.metadata.fields.contains_key("hidden_content"));
    assert_eq!(lines(&styled(0, 0x80, 0)), ["甲丙", "Fin"]);
    // The mark ends the only cell of a table, whose text is read without it.
    let cell = styled(2, 0, 2);
    assert!(cell.tables.is_empty(), "{:?}", cell.content);
    assert!(cell.content.contains('乙') && !cell.content.contains(['甲', '丙']));
    let doc = styled(1, 0x80, 1);
    assert!(doc.content.is_empty());
    assert_eq!(doc.metadata.fields["hidden_content"]["text"], 2);
    assert_eq!(doc.warnings.len(), 1);
}

#[test]
fn shared_compressed_pieces_preserve_a_visible_copy_in_either_order() {
    for hidden in [0, 1] {
        let doc = load(make_with(
            &[("one", 0, 0, false), ("two", 0, 0, false)],
            vec![],
            &[],
            |doc, table| {
                doc[0x2e2..0x2f2].fill(0);
                doc[2048..2052].copy_from_slice(b"red\r");
                let mut clx = [0; 33];
                clx[0] = 2;
                put(&mut clx, 1, 28);
                put(&mut clx, 9, 4);
                put(&mut clx, 13, 8);
                for i in [0, 1] {
                    put(&mut clx, 19 + i * 8, 0x40001000);
                }
                clx[23 + 8 * hidden..25 + 8 * hidden].copy_from_slice(&[0xb8, 1]);
                append(doc, table, 0x1a2, &clx);
            },
        ));
        assert!(doc.content.contains("red"), "{:?}", doc.content);
        assert!(doc.warnings.iter().any(|w| w.contains("Hidden DOC text")));
        assert!(!doc.metadata.fields.contains_key("hidden_content"));
    }
}

/// A style sheet whose second style, a paragraph style, hides its text.
const HIDDEN_STYLE: [u8; 34] = [
    4, 0, 2, 0, 10, 0, 0, 0, 24, 0, 0, 0, 0xf1, 0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 3,
    0, 0x3c, 8, 1, 0,
];

#[test]
fn a_damaged_property_record_says_that_hidden_words_may_remain() {
    for (numbered, hidden) in [(false, true), (true, true), (false, false), (true, false)] {
        let doc = load(make_with(
            &[("visible", 0, 0, false), ("secret", 0, 0, false)],
            vec![],
            &[],
            |doc, table| {
                if !numbered {
                    doc[0x2e2..0x2f2].fill(0);
                }
                if hidden {
                    append(doc, table, 0xa2, &HIDDEN_STYLE);
                    doc[3072 + 481] = 1;
                }
                // The second paragraph of the page starts before the first.
                put(doc, 3072 + 4, 2046);
            },
        ));
        assert!(doc.content.contains("visible"), "{:?}", doc.content);
        assert!(!doc.metadata.fields.contains_key("hidden_content"));
        let told = doc
            .warnings
            .iter()
            .filter(|w| w.contains("Hidden DOC text"))
            .count();
        assert_eq!(told, usize::from(hidden), "{numbered} {:?}", doc.warnings);
    }
}

#[test]
fn an_unwritable_doc_reports_the_hidden_text_and_preserves_the_words() {
    let mut bytes = make_with(
        &[("visible", 0, 0, false), ("secret", 0, 0, false)],
        vec![],
        &[],
        |doc, table| {
            append(doc, table, 0xa2, &HIDDEN_STYLE);
            doc[3072 + 481] = 1;
        },
    );
    assert!(!load(bytes.clone()).content.contains("secret"));
    // A directory entry whose color is invalid is still readable by office_oxide.
    let pos = bytes.windows(8).position(|v| v == b"W\0o\0r\0d\0").unwrap();
    bytes[pos + 67] = 9;
    assert!(cfb::CompoundFile::open(Cursor::new(&bytes)).is_err());
    let doc = load(bytes);
    assert!(doc.content.contains("visible"));
    assert!(!doc.metadata.fields.contains_key("hidden_content"));
    assert_eq!(
        doc.warnings
            .iter()
            .filter(|s| s.contains("Hidden DOC text"))
            .count(),
        1
    );
}

#[test]
fn doc_headers_and_footers_respect_facing_pages_and_title_page() {
    let build = |even: bool, title: bool| {
        // Body followed by 6 fixed separator stories and 6 section stories:
        // even header, odd/default header, even footer, odd/default footer,
        // first-page header, first-page footer ([MS-DOC] "Plcfhdd").
        let stories = [
            "Body text.",
            "",
            "",
            "",
            "",
            "",
            "",
            "Even header",
            "Default header",
            "Even footer",
            "Default footer",
            "First header",
            "First footer",
        ];
        let rows: Vec<_> = stories.iter().map(|&s| (s, 0, 0, false)).collect();
        load(make_with(&rows, vec![], &[], |doc, table| {
            doc[0x2e2..0x2f2].fill(0);
            let body_len = stories[0].encode_utf16().count() + 1;
            let mut hdd_cps = Vec::with_capacity(stories.len());
            let mut cp = 0usize;
            for story in &stories[1..] {
                hdd_cps.push(cp);
                cp += story.encode_utf16().count() + 1;
            }
            hdd_cps.push(cp);
            // Trailing guard CP of PlcfHdd ([MS-DOC] "Plcfhdd": 14 CPs = 56 bytes for 1 section).
            hdd_cps.push(cp);
            put(doc, 0x4c, body_len);
            put(doc, 0x54, cp);

            let mut plcf_hdd = Vec::with_capacity(hdd_cps.len() * 4);
            for pos in hdd_cps {
                plcf_hdd.extend((pos as u32).to_le_bytes());
            }
            append(doc, table, 0xf2, &plcf_hdd);

            let mut dop = [0u8; 84];
            dop[0] = u8::from(even);
            append(doc, table, 0x192, &dop);

            // Single section in PlcfSed pointing at a Sepx with sprmSFTitlePage (0x300A).
            let sepx_at = 1900usize;
            doc[sepx_at..sepx_at + 5].copy_from_slice(&[3, 0, 0x0a, 0x30, u8::from(title)]);
            let mut sed = [0u8; 20];
            put(&mut sed, 0, 0);
            put(&mut sed, 4, body_len);
            put(&mut sed, 10, sepx_at);
            append(doc, table, 0xca, &sed);
        }))
    };

    let plain = build(false, false);
    assert_eq!(
        lines(&plain),
        ["Default header", "Body text.", "Default footer"]
    );
    assert_eq!(
        plain.blocks.first().map(|b| &b.source),
        Some(&doctwill_core::Source::Header { section: 1 })
    );
    assert_eq!(
        plain.blocks.last().map(|b| &b.source),
        Some(&doctwill_core::Source::Footer { section: 1 })
    );

    let facing = build(true, false);
    assert_eq!(
        lines(&facing),
        [
            "Default header",
            "Even header",
            "Body text.",
            "Default footer",
            "Even footer",
        ]
    );

    let both = build(true, true);
    assert_eq!(
        lines(&both),
        [
            "First header",
            "Default header",
            "Even header",
            "Body text.",
            "First footer",
            "Default footer",
            "Even footer",
        ]
    );
}

#[test]
fn word6_single_byte_codepage_follows_font_charset_and_run_language() {
    let build = |text: &[u8], chs: u8, chpx_grp: &[u8]| {
        let mut doc = vec![0u8; 2048];
        // Word 6.0 / Word 95 FIB: wIdent=0xA5DC, nFib=0x0068, lid=0x0409 (en-US).
        doc[0..2].copy_from_slice(&0xa5dcu16.to_le_bytes());
        doc[2..4].copy_from_slice(&0x0068u16.to_le_bytes());
        doc[6..8].copy_from_slice(&0x0409u16.to_le_bytes());
        let fc_min = 512usize;
        let fc_mac = fc_min + text.len() + 1;
        put(&mut doc, 0x18, fc_min);
        put(&mut doc, 0x1c, fc_mac);
        put(&mut doc, 0x34, text.len() + 1);
        doc[fc_min..fc_min + text.len()].copy_from_slice(text);
        doc[fc_min + text.len()] = b'\r';

        // Word 6 Sttbfffn at 0xD0: [u16 cbTotal], font 0 (chs=0), font 1 (chs).
        let mut ffn = Vec::new();
        ffn.extend_from_slice(&0u16.to_le_bytes());
        for (c, name) in [(0u8, b"Times\0".as_slice()), (chs, b"Local\0".as_slice())] {
            let mut rec = vec![0u8; 5];
            rec[3] = c;
            rec.extend_from_slice(name);
            ffn.push(rec.len() as u8);
            ffn.extend_from_slice(&rec);
        }
        let len = ffn.len() as u16;
        ffn[0..2].copy_from_slice(&len.to_le_bytes());
        let ffn_at = 700usize;
        doc[ffn_at..ffn_at + ffn.len()].copy_from_slice(&ffn);
        put(&mut doc, 0xd0, ffn_at);
        put(&mut doc, 0xd4, ffn.len());

        // Word 6 CHPX FKP on page 2 (offset 1024) + PlcBteChpx at offset 800.
        let mut page = [0u8; 512];
        put(&mut page, 0, fc_min);
        put(&mut page, 4, fc_mac);
        page[8] = 200; // CHPX at byte offset 400
        page[400] = chpx_grp.len() as u8;
        page[401..401 + chpx_grp.len()].copy_from_slice(chpx_grp);
        page[511] = 1;
        doc[1024..1536].copy_from_slice(&page);

        let bte_at = 800usize;
        put(&mut doc, bte_at, fc_min);
        put(&mut doc, bte_at + 4, fc_mac);
        doc[bte_at + 8..bte_at + 10].copy_from_slice(&2u16.to_le_bytes());
        put(&mut doc, 0xb8, bte_at);
        put(&mut doc, 0xbc, 10);

        let mut bytes = Vec::new();
        {
            let mut file = cfb::CompoundFile::create(Cursor::new(&mut bytes)).unwrap();
            file.create_stream("/WordDocument")
                .unwrap()
                .write_all(&doc)
                .unwrap();
        }
        load(bytes)
    };

    // CP1251 "Привет" with sprmCFtc=1 -> font[1].chs=0xCC (RUSSIAN_CHARSET).
    let ru = build(&[0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2], 0xcc, &[0x5d, 1, 0]);
    assert_eq!(lines(&ru), ["Привет"]);
    assert!(!ru.metadata.fields.contains_key("hidden_content"));

    // CP1250 "před" with sprmCLid=0x0405 (Czech).
    let cz = build(&[b'p', 0xf8, b'e', b'd'], 0x00, &[0x61, 0x05, 0x04]);
    assert_eq!(lines(&cz), ["před"]);

    // CP1252 "Café" stays Windows-1252 when no non-Western charset/lid applies.
    let fr = build(&[b'C', b'a', b'f', 0xe9], 0x00, &[0x5d, 1, 0]);
    assert_eq!(lines(&fr), ["Café"]);
}

#[test]
fn resultless_eq_and_macrobutton_fields_show_their_display_text() {
    let ruby =
        "\x13EQ \\* jc2 \\* \"Font:MS Mincho\" \\* hps11 \\o\\ad(\\s\\up 10(とうきょう),東京)\x15";
    let eq = "\x13 EQ x = \\f(a + b, 2) \x15";
    let btn = "\x13 MACROBUTTON NoMacro [Document Title] \x15";
    let nested = "\x13 IF \x13 EQ \\f(1,2)\x15 = 1 \"y\" \"n\" \x14kept\x15";
    let secret = "\x13 MACROBUTTON NoMacro SECRET_VANISHED \x15";
    let doc = load(make_with(
        &[
            (ruby, 0, 0, false),
            (eq, 0, 0, false),
            (btn, 0, 0, false),
            (nested, 0, 0, false),
            (secret, 0, 0, false),
        ],
        vec![],
        &[],
        |doc, table| {
            doc[0x2e2..0x2f2].fill(0);
            // Mark the 5th paragraph (secret MACROBUTTON) as sprmCFVanish=1.
            let mut off = 2048usize;
            for row in [ruby, eq, btn, nested] {
                off += (row.encode_utf16().count() + 1) * 2;
            }
            let secret_end = off + (secret.encode_utf16().count() + 1) * 2;
            let mut page = [0u8; 512];
            put(&mut page, 0, 2048);
            put(&mut page, 4, off);
            put(&mut page, 8, secret_end);
            page[511] = 2;
            page[13] = 200; // CHPX for run 1 (off..secret_end) at offset 400
            page[400..404].copy_from_slice(&[3, 0x3c, 0x08, 1]);
            doc[3584..4096].copy_from_slice(&page);
            let mut bte = [0u8; 12];
            put(&mut bte, 0, 2048);
            put(&mut bte, 4, secret_end);
            put(&mut bte, 8, 7);
            append(doc, table, 0xfa, &bte);
        },
    ));
    assert_eq!(
        lines(&doc),
        [
            "東京(とうきょう)",
            "x = (a + b)/2",
            "[Document Title]",
            "kept"
        ]
    );
    assert!(!doc.content.contains("SECRET_VANISHED"));
}
