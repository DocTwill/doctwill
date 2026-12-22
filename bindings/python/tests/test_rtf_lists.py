"""Lists of RTF files."""

import doctwill
import pytest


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


@pytest.mark.parametrize(
    ("body", "text"),
    [
        (
            r"By {\b 28}{\b\super th}{\b  May}, in {\i the 21}{\i\super st}{\i  century}.",
            "By **28th May**, in *the 21st century*.",
        ),
        (r"By {\b 28{\super th} May, {\i the {\sub 2}nd}}.", "By **28th May,** ***the <sub>2</sub>nd***."),
        # Raised letters of another kind, and a raised sign that is no letter
        (r"{\b 10 m}{\super 2}{\b  of land}", "**10 m**<sup>2</sup> **of land**"),
        (r"{\b Mill{\super\'ae} of 1902}", "**Mill® of 1902**"),
    ],
)
def test_a_raised_letter_does_not_split_a_bold_text(body, text):
    page = rf"{{\rtf1\ansi {body}\par}}".encode()
    assert doctwill.load_bytes("a.rtf", page).content.strip() == text


def test_a_label_that_does_not_show_stays_out():
    body = r"{\rtf1\ansi{\listtext\pard\plain\v LEAK\tab}\pard\ls1 SEEN\par{\listtext\pard\plain 2.\tab}\pard\ls1 SEEN\par}"
    assert doctwill.load_bytes("text.rtf", body.encode()).content == "SEEN\n\n2. SEEN"
