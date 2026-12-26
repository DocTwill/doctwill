use super::*;
use crate::pdf_update::sample::{pages, stream};

const FORM: &str = "/Type/XObject/Subtype/Form/BBox[0 0 10 20]";
const ROOT: &str = "/Resources<</XObject<</top 3 0 R>>>>";

#[test]
fn another_page_repair_keeps_the_original_bookmark_target_across_a_hole() {
    let pdf = crate::pdf_update::sample::open(&[
        "<</Type/Catalog/Pages 2 0 R/Outlines 8 0 R>>".into(),
        "<</Type/Pages/Count 3/Kids[3 0 R null 4 0 R]/MediaBox[0 0 500 700]>>".into(),
        "<</Type/Page/Parent 2 0 R/Contents 5 0 R/Resources<</XObject<</loop 7 0 R>>>>>>".into(),
        "<</Type/Page/Parent 2 0 R/Contents 6 0 R>>".into(),
        stream("", "BT (First row) Tj ET /loop Do"),
        stream("", "BT (Final row) Tj ET"),
        stream(
            &format!("{FORM}/Resources<</XObject<</loop 7 0 R>>>>"),
            "/loop Do",
        ),
        "<</First 9 0 R>>".into(),
        "<</Title(Last section)/Dest[4 0 R /Fit]>>".into(),
    ]);
    let count = pdf.page_count().unwrap();
    let checked = bounded(pdf, count, 1 << 20).unwrap();
    assert!(!checked.partial.is_empty());
    assert!(checked.pdf.missing_page_dictionary(1));
    assert_eq!(
        checked.pdf.get_page_content_data(2).unwrap(),
        b"BT (Final row) Tj ET"
    );
    assert_eq!(checked.pdf.bookmarks(3).first().map(|b| b.page), Some(2));
}

#[test]
fn a_branching_tree_is_counted_without_drawing_it() {
    // The last form does no work. Just visiting all the leaves would
    // require 12^19 calls. A second page names the tree but never draws it.
    let mut objects = vec![];
    for n in 4..23 {
        let resources = format!("{FORM}/Resources<</XObject<</next {n} 0 R>>>>");
        objects.push(stream(&resources, &"/next Do ".repeat(12)));
    }
    objects.push(stream(FORM, "q Q"));
    let text = "BT (Forecast) Tj ET";
    let pdf = pages(
        &[(ROOT.into(), "/top Do".into()), (ROOT.into(), text.into())],
        &objects,
    );
    let checked = bounded(pdf, 2, 1 << 20).unwrap();
    assert_eq!(checked.skipped.len(), 1);
    assert_eq!(checked.skipped[0].0, 0);
    assert_eq!(checked.content, usize::MAX);
    assert!(checked.pdf.get_page_content_data(0).unwrap().is_empty());
    assert_eq!(
        checked.pdf.get_page_content_data(1).unwrap(),
        text.as_bytes()
    );
}

#[test]
fn what_is_kept_of_a_shared_list_is_written_once() {
    // A tree of forms that draws far too much, and many labels
    let tree = |n: usize| {
        let resources = format!("{FORM}/Resources<</XObject<</next {n} 0 R>>>>");
        stream(&resources, &"/next Do ".repeat(12))
    };
    let mut objects: Vec<_> = (4..14).map(tree).collect();
    objects.push(stream(FORM, "q Q"));
    objects.push(stream(FORM, "BT (Label) Tj ET"));
    let labels: String = (0..1000).map(|n| format!("/L{n} 14 0 R")).collect();
    let list = format!("<</top 3 0 R{labels}>>");
    objects.push(list.clone());
    objects.push(format!("<</XObject{list}>>"));
    let content = "BT (Page) Tj ET /top Do /L1 Do";
    for resources in ["<</XObject 15 0 R>>", " 16 0 R"] {
        let page = (format!("/Resources{resources}"), content.to_owned());
        let pdf = pages(&vec![page; 50], &objects);
        let before = pdf.source_bytes.len();
        let found = bounded(pdf, 50, 1 << 20).unwrap();
        assert_eq!((found.partial.len(), found.skipped.len()), (50, 0));
        assert!(found.pdf.source_bytes.len() - before < list.len() + 50 * 400);
        for page in [0, 49] {
            let resources = found.pdf.get_page_resources(page).unwrap();
            let kept = found
                .pdf
                .resolve_object(&resources.as_dict().unwrap()["XObject"]);
            let kept = kept.unwrap().entries().unwrap().clone();
            assert_eq!((kept.len(), kept.contains_key("L1")), (1000, true));
        }
    }
}

#[test]
fn one_bare_form_can_inherit_two_different_namespaces() {
    let draw = |id| {
        let names = format!("{FORM}/Resources<</XObject<</bare 5 0 R/item {id} 0 R>>>>");
        stream(&names, "/bare Do")
    };
    let objects = [
        draw(6),
        draw(7),
        stream(FORM, "/item Do"),
        stream(FORM, "q Q"),
        stream(FORM, "/item Do"),
    ];
    let entries = "/Resources<</XObject<</first 3 0 R/second 4 0 R>>>>";
    let file = |body: &str| pages(&[(entries.into(), body.into())], &objects);
    let good = bounded(file("/first Do /first Do"), 1, 1 << 20).unwrap();
    assert!(good.skipped.is_empty());
    let cycle = bounded(file("/first Do /second Do"), 1, 1 << 20).unwrap();
    assert_eq!(cycle.skipped[0].0, 0);
}

#[test]
fn a_damaged_form_does_not_end_the_count_of_the_others() {
    let names = "/Resources<</XObject<</bad 3 0 R/top 4 0 R>>>>";
    let file = |form: &str| {
        let bad = stream(&format!("{FORM}/Filter/FlateDecode"), "no packed stream");
        let objects = [bad, stream(&format!("{FORM}{names}"), form)];
        let body = "BT (Forecast) Tj ET /bad Do /top Do";
        bounded(pages(&[(names.into(), body.into())], &objects), 1, 1 << 20).unwrap()
    };
    // A form that draws itself stands behind one that nobody can unpack.
    let cycle = file("/top Do");
    assert_eq!(
        (cycle.skipped.len(), cycle.partial),
        (0, vec![(0, OMITTED)])
    );
    // Where the others are no work, the reader recovers what it can of the page.
    let good = file("0 0 9 9 re f");
    assert!(good.skipped.is_empty() && good.partial.is_empty() && good.actual);
}

#[test]
fn a_form_counts_among_the_instructions_each_time_that_it_is_painted() {
    let (twice, once, form) = ("/X Do /X Do", "/X Do", "0 0 9 9 re f");
    let page = |body: &str| ("/Resources<</XObject<</X 3 0 R>>>>".into(), body.into());
    let doc = pages(&[page(twice), page(once)], &[stream(FORM, form)]);
    let found = bounded(doc, 2, 1 << 20).unwrap().content;
    let least = twice.len() + once.len() + 3 * form.len();
    // A blank may stand between two streams.
    assert!((least..least + 8).contains(&found), "{found} {least}");
}

#[test]
fn work_and_storage_have_distinct_bounds() {
    for size in [4 << 10, 10 << 20] {
        let allowed = budget(size);
        let bytes = allowed / 8;
        let mut cost = Cost {
            bytes,
            ..Cost::default()
        };
        assert_eq!(cost.work(), allowed);
        cost.bytes += 1;
        assert!(cost.work() > allowed);
        let mut placed = Cost {
            forms: allowed / 1024,
            ..Cost::default()
        };
        assert_eq!(placed.work(), allowed);
        placed.forms += 1;
        assert!(placed.work() > allowed);
    }
    assert_eq!(budget(usize::MAX), CEILING);
    let mut lines = Cost::stream(b"BT (Reading) Tj ET");
    lines.bytes += 80 << 20;
    assert!(lines.work() < budget(37 << 20));
    assert!(lines.work() > budget(4 << 10));
}

#[test]
fn paths_preserve_clips_state_and_operator_names_in_text() {
    let body = b"q 0 0 80 80 re W n 1 2 m 3 4 l S BT (0 0 m 4 5 l S) Tj ET Q";
    let kept = reduce::paths(body).unwrap();
    let s = std::str::from_utf8(&kept).unwrap();
    assert_eq!(
        s.split_whitespace().collect::<Vec<_>>().join(" "),
        "q 0 0 80 80 re W n BT (0 0 m 4 5 l S) Tj ET Q"
    );
    assert!(reduce::paths(b"q 0 0 80 80 re W n Q").is_none());
    assert!(reduce::paths(b"0 m 1 2 l S").is_none());
}

#[test]
fn lzw_charges_expanded_codes_and_obeys_clear() {
    let codes = [256u16, 65, 258, 259, 256, 66, 257];
    let packed = codes
        .into_iter()
        .fold(0u64, |all, c| (all << 9) + u64::from(c))
        << 1;
    for early in [0, 1] {
        assert_eq!(lzw(&packed.to_be_bytes(), early, 7), Ok(()));
        assert_eq!(lzw(&packed.to_be_bytes(), early, 6), Err(LARGE));
    }
    assert_eq!(reduce::runs(&[255, b'x', 128], 2), Ok(()));
    assert_eq!(reduce::runs(&[255, b'x', 128], 1), Err(LARGE));
    assert_eq!(reduce::runs(&[1, b'x'], 9), Err(BROKEN));
}

#[test]
fn encrypted_content_stays_readable_with_every_supported_key() {
    use crate::pdf_update::sample::encrypted;
    use doctwill_pdf::encryption::Algorithm;
    for algorithm in [
        Algorithm::RC4_40,
        Algorithm::Rc4_128,
        Algorithm::Aes128,
        Algorithm::Aes256,
    ] {
        let text = "BT /F 12 Tf 40 80 Td (Verified) Tj ET";
        let data = encrypted(
            algorithm,
            "/Resources<</Font<</F 5 0 R>>>>",
            text,
            &[(5, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>")],
            &[],
        );
        let doc = PdfDocument::from_bytes(data).unwrap();
        assert!(doc.authenticate(b"").unwrap());
        assert!(Update::new(&doc).is_some());
        let checked = bounded(doc, 1, 1 << 20).unwrap();
        assert!(checked.skipped.is_empty() && checked.partial.is_empty());
        assert_eq!(
            checked.pdf.get_page_content_data(0).unwrap(),
            text.as_bytes()
        );
    }
}

#[test]
fn dense_text_has_spaces_and_line_ends_only_at_real_gaps() {
    // The last letter of the first batch and the first of the next
    // belong to the same word. Each letter advances exactly six points.
    let mut text = String::new();
    for n in 0..260 {
        let x = 10 + n * 6;
        text.push_str(&format!("BT /F 10 Tf {x} 300 Td (x) Tj ET\n"));
    }
    text.push_str("BT /F 10 Tf 1580 300 Td (more) Tj ET\nBT /F 10 Tf 50 280 Td (next) Tj ET");
    let font = "<</Type/Font/Subtype/Type1/BaseFont/Courier>>".to_owned();
    let pdf = pages(
        &[("/Resources<</Font<</F 3 0 R>>>>".into(), text.clone())],
        &[font],
    );
    let output = reduce::dense(&pdf, 0, text.as_bytes(), 1 << 20).unwrap();
    assert_eq!(output, format!("{} more\nnext", "x".repeat(260)));
}
