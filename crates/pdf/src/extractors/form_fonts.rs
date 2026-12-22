// Generated PDFs. Each font maps the same three bytes to a different word.
use crate::document::{tree_tests::from_objects, PdfDocument};

fn stream(entries: &str, data: &str) -> String {
    format!(
        "<<{entries}/Length {}>>\nstream\n{data}\nendstream",
        data.len()
    )
}

fn form(resources: &str, data: &str) -> String {
    stream(
        &format!("/Type/XObject/Subtype/Form/BBox[0 0 600 800]{resources}"),
        data,
    )
}

fn font(family: &str, letters: &str) -> String {
    format!("<</Type/Font/Subtype/Type1/BaseFont/{family}/Encoding<</Type/Encoding/BaseEncoding/WinAnsiEncoding/Differences[65{letters}]>>>>")
}

const LOCAL: &str = "/Resources<</Font<</F 6 0 R>>>>";

fn pages(content: &str, outer: String, inner: String) -> PdfDocument {
    let page = |f| {
        format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Resources<</Font<</F {f} 0 R/G 7 0 R>>/XObject<</X 8 0 R>>>>/Contents 4 0 R>>")
    };
    from_objects(&[
        "<</Type/Catalog/Pages 2 0 R>>".into(),
        "<</Type/Pages/Count 2/Kids[3 0 R 10 0 R]>>".into(),
        page(5),
        stream("", content),
        font("Helvetica", "/c/a/t"),
        font("Times-Roman", "/d/o/g"),
        font("Courier", "/h/e/n"),
        outer,
        inner,
        page(7),
    ])
}

fn check(pdf: &PdfDocument, page: usize, expected: &str) {
    let spans = pdf.extract_spans(page).unwrap();
    let chars = pdf.extract_chars(page).unwrap();
    let text: String = chars.iter().map(|ch| ch.char).collect();
    assert_eq!(text, expected);
    let text: String = spans.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(text, expected);
    for span in &spans {
        let family = match span.text.as_str() {
            "cat" => "Helvetica",
            "dog" => "Times-Roman",
            "hen" => "Courier",
            other => panic!("unexpected span {other:?}"),
        };
        assert_eq!(span.font_name, family);
        assert!(span.provenance.is_some());
    }
}

#[test]
fn form_and_page_select_different_fonts_with_the_same_alias_and_size() {
    let doc = pages(
        "BT /F 12 Tf 40 700 Td (ABC) Tj ET /X Do BT 40 500 Td (ABC) Tj ET \
         BT /F 12 Tf 40 400 Td (ABC) Tj ET",
        form(LOCAL, "BT /F 12 Tf 40 600 Td [(A) (BC)] TJ ET"),
        "null".into(),
    );
    check(&doc, 0, "catdogcatcat");
}

#[test]
fn restore_in_a_form_recovers_the_callers_font() {
    let doc = pages(
        "BT /F 12 Tf ET /X Do",
        form(
            LOCAL,
            "q BT /F 18 Tf 40 600 Td (ABC) Tj ET Q BT 40 500 Td [(ABC)] TJ ET",
        ),
        "null".into(),
    );
    check(&doc, 0, "dogcat");
}

#[test]
fn nested_forms_restore_each_font_in_turn() {
    let doc = pages(
        "BT /F 12 Tf ET /X Do BT 40 300 Td (ABC) Tj ET",
        form(
            "/Resources<</Font<</F 6 0 R>>/XObject<</Y 9 0 R>>>>",
            "BT /F 12 Tf 40 600 Td (ABC) Tj ET /Y Do BT 40 400 Td (ABC) Tj ET",
        ),
        form(
            "/Resources<</Font<</F 7 0 R>>>>",
            "BT /F 12 Tf 40 500 Td (ABC) Tj ET",
        ),
    );
    check(&doc, 0, "doghendogcat");
}

#[test]
fn inherited_font_is_independent_of_the_forms_resource_dictionary() {
    for resources in ["", "/Resources<<>>", LOCAL] {
        let doc = pages(
            "BT /F 12 Tf ET /X Do",
            form(resources, "BT 40 600 Td (ABC) Tj ET"),
            "null".into(),
        );
        check(&doc, 0, "cat");
        check(&doc, 1, "hen");
    }
}

#[test]
fn identical_placement_under_a_new_font_is_a_distinct_invocation() {
    let doc = pages(
        "BT /F 12 Tf ET /X Do BT /G 12 Tf ET /X Do",
        form(LOCAL, "BT 40 600 Td (ABC) Tj ET"),
        "null".into(),
    );
    let mut words: Vec<_> = doc
        .extract_spans(0)
        .unwrap()
        .into_iter()
        .map(|s| s.text)
        .collect();
    words.sort();
    assert_eq!(words, ["cat", "hen"]);
}

#[test]
fn direct_fonts_are_not_interchangeable_by_alias() {
    let doc = pages(
        "/X Do",
        form(
            &format!(
                "/Resources<</Font<</F {}>>/XObject<</Y 9 0 R>>>>",
                font("Times-Roman", "/d/o/g")
            ),
            "BT /F 12 Tf 40 600 Td (ABC) Tj ET /Y Do",
        ),
        form(
            &format!("/Resources<</Font<</F {}>>>>", font("Courier", "/h/e/n")),
            "BT /F 12 Tf 40 500 Td (ABC) Tj ET",
        ),
    );
    check(&doc, 0, "doghen");
}

#[test]
fn no_unfinished_text_or_saved_state_escapes_the_form() {
    let doc = pages(
        "BT /F 12 Tf ET /X Do BT 40 300 Td (ABC) Tj ET",
        form(LOCAL, "q BT /F 12 Tf 40 600 Td (ABC) Tj"),
        "null".into(),
    );
    check(&doc, 0, "dogcat");
}

#[test]
fn inherited_type3_charproc_is_resolved_where_the_font_was_selected() {
    use crate::rendering::{PageRenderer, RenderOptions};

    // The page's A is a solid square. The form's A paints nothing.
    let type3 = |proc| {
        format!("<</Type/Font/Subtype/Type3/FontBBox[0 0 500 500]/FontMatrix[.001 0 0 .001 0 0]/CharProcs<</A {proc} 0 R>>/Encoding<</Type/Encoding/Differences[65 /A]>>/FirstChar 65/LastChar 65/Widths[500]/Resources<<>>>>")
    };
    let doc = from_objects(&[
        "<</Type/Catalog/Pages 2 0 R>>".into(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 80 80]/Resources<</Font<</F 5 0 R>>/XObject<</X 7 0 R>>>>/Contents 4 0 R>>".into(),
        stream("", "BT /F 20 Tf ET /X Do"),
        type3(8),
        type3(9),
        form(LOCAL, "BT 10 20 Td (A) Tj ET BT /F 20 Tf 40 20 Td (A) Tj ET"),
        stream("", "500 0 d0 0 0 500 500 re f"),
        stream("", "500 0 d0"),
    ]);
    let options = RenderOptions {
        dpi: 72,
        ..RenderOptions::default()
    };
    let image = PageRenderer::new(options.as_raw())
        .render_page(&doc, 0)
        .unwrap();
    let channel = |x: usize| image.data[4 * (55 * image.width as usize + x)];
    assert_eq!(channel(15), 0);
    assert_eq!(channel(45), 255);
}

#[test]
fn a_page_ends_at_the_same_form_however_often_it_is_read() {
    // Each place costs 4 KiB for its bytes and 1 KiB more. The page may draw
    // 500 forms, and then as many as fit into the work that it is given.
    let draw: String = (0..600)
        .map(|n| {
            format!(
                "q 1 0 0 1 {} {} cm /X Do Q ",
                n % 20 * 25,
                780 - n / 20 * 20
            )
        })
        .collect();
    let text = format!("{:4096}", "BT /F 6 Tf (ABC) Tj ET");
    let read = |work: Option<usize>| {
        let doc = pages(&draw, form(LOCAL, &text), "null".into());
        if let Some(work) = work {
            doc.allow_forms(0, work);
        }
        let count = || doc.extract_spans(0).unwrap().len();
        let counts = [count(), count()];
        assert_eq!(counts[0], counts[1]);
        let left_out = doc.left_out_forms(0);
        (counts[0], left_out)
    };
    assert_eq!(read(None), (500, true));
    assert_eq!(read(Some(550 * 5 * 1024)), (550, true));
    assert_eq!(read(Some(600 * 5 * 1024)), (600, false));
}

#[test]
fn forms_without_text_cost_nothing() {
    let draw = "/X Do ".repeat(5000);
    let doc = pages(
        &format!("{draw} BT /F 12 Tf 40 700 Td (ABC) Tj ET"),
        form("", &format!("{:4096}", "0 0 m 9 9 l S")),
        "null".into(),
    );
    check(&doc, 0, "cat");
    assert!(!doc.left_out_forms(0));
}
