"""Lists of RTF files."""

import doctwill


def test_the_letter_that_stands_for_a_bullet(tmp_path):
    def entry(level, label, text):
        indent = rf"\fi-360\li{720 * (level + 1)}\ls1\ilvl{level}"
        return rf"{{\listtext\pard\plain{label}\tab}}\pard{indent} {text}\par "

    body = (
        entry(0, r"\f3\'b7", "Pumps")
        + entry(1, r"\f1 o", "Two old ones")
        + entry(2, r"\f0 o.", "Lettered")
        + entry(0, r"\f3\'b7", "Valves")
    )
    text = "- Pumps\n    - Two old ones\n        o. Lettered\n- Valves"
    path = tmp_path / "text.rtf"
    path.write_text(r"{\rtf1\ansi{\fonttbl{\f0 Arial;}{\f1 Courier New;}{\f3 Symbol;}}" + body + "}")
    assert doctwill.load(path).content == text
    # The passages show the levels, too.
    (item,) = doctwill.ingest([path])
    assert [chunk["text"] for chunk in item.chunks] == [text]


def test_a_raised_letter_does_not_split_a_bold_date():
    page = rb"{\rtf1\ansi By {\b 28}{\b\super th}{\b  May}, in {\i the 21}{\i\super st}{\i  century}.\par}"
    text = doctwill.load_bytes("a.rtf", page).content
    assert text.strip() == "By **28^{th} May**, in *the 21^{st} century*."


def test_a_label_that_does_not_show_stays_out():
    body = r"{\rtf1\ansi{\listtext\pard\plain\v LEAK\tab}\pard\ls1 SEEN\par{\listtext\pard\plain 2.\tab}\pard\ls1 SEEN\par}"
    assert doctwill.load_bytes("text.rtf", body.encode()).content == "SEEN\n\n2. SEEN"
