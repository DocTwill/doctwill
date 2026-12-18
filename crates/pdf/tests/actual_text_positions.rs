//! A positioning movement before the first drawn code belongs to the gap.
//! Verify both public geometry views independently of Markdown layout.
use doctwill_pdf::extractors::TextExtractor;

#[test]
fn leading_moves_precede_the_replacement_in_both_views() {
    // Without a font resource each glyph advances half an em. At 16 pt
    // and 50% horizontal scale the lead is 2 pt and the glyph is 4 pt.
    let ops = b"BT /F 16 Tf 50 Tz 80 640 Td \
                /Span << /ActualText (fi) >> BDC [<> -500 () 250 (x)] TJ EMC ET";
    let chars = TextExtractor::new().extract(ops).unwrap();
    assert_eq!(chars.len(), 2);
    assert_eq!((chars[0].char, chars[0].origin_x), ('f', 82.));
    assert_eq!((chars[1].char, chars[1].origin_x), ('i', 84.));
    assert_eq!(chars[1].origin_x + chars[1].advance_width, 86.);
    let spans = TextExtractor::new().extract_text_spans(ops).unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].text, "fi");
    assert_eq!((spans[0].bbox.x, spans[0].bbox.width), (82., 4.));
}

#[test]
fn a_second_show_in_the_same_replacement_keeps_its_internal_move() {
    let ops = b"BT /F 8 Tf 80 640 Td \
                /Span << /ActualText (xy) >> BDC [(a)] TJ [<> -250 (b)] TJ EMC ET";
    let chars = TextExtractor::new().extract(ops).unwrap();
    assert_eq!(chars.len(), 2);
    assert_eq!((chars[0].origin_x, chars[1].origin_x), (80., 85.));
    let spans = TextExtractor::new().extract_text_spans(ops).unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].bbox.x, spans[0].bbox.width), (80., 10.));
}
