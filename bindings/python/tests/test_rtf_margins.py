"""Headers and footers of RTF files."""

import doctwill


def load(body):
    return doctwill.load_bytes("text.rtf", (r"{\rtf1\ansi" + STYLES + body + "}").encode())


STYLES = r"{\stylesheet{\s0 Normal;}{\s1\outlinelevel0 heading 1;}}"


def field(name, result):
    return r"{\field{\*\fldinst { " + name + r" \\* MERGEFORMAT }}{\fldrslt {" + result + "}}}"


def row(*cells):
    edges = "".join(rf"\cellx{2000 * (n + 1)}" for n in range(len(cells)))
    return rf"\trowd{edges}\pard\intbl " + r"\cell ".join(cells) + r"\cell\row\pard "


def test_the_numbers_of_the_pages_stay_out():
    page = field("PAGE", "22")
    bold = r"{\b " + page + "}"
    left = row(bold, "The city") + row("", "Annual plan")
    right = row("The city", page) + row("Annual plan", "")
    first = row(r"Page \chpgn")
    body = (
        rf"{{\header\pard\s1 The plan\par {page}\par}}"
        rf"{{\footer\pard Page {page} of {field('NUMPAGES', '30')}\par}}"
        r"\pard\s1 Scope\par\pard Page 22\par "
        rf"\sect{{\footerf\pard\s1 {page}\par}}"
        rf"{{\footerl {left}\pard\par}}{{\footerr {right}\pard\par}}"
        rf"{{\headerf {first}\pard Edition 7, page {page}\par 2012\par}}"
        r"\pard Text\par"
    )
    assert load(body).content.split("\n\n") == [
        "# Scope",
        "Page 22",
        "Text",
        "The plan",
        "|  | The city |\n| --- | --- |\n|  | Annual plan |",
        "Edition 7, page",
        "2012",
    ]
