"""Text that a page draws through a form: found whatever stands in the form's dictionary and however the call is written."""

import re
import time

import doctwill
import pytest

FONT = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"


def pdf(objects):
    data, table = "%PDF-1.7\n", ""
    for n, body in enumerate(objects, 1):
        table += f"{len(data):010} 00000 n \n"
        data += f"{n} 0 obj\n{body}\nendobj\n"
    size = len(objects) + 1
    end = f"xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{len(data)}\n%%EOF\n"
    return (data + end).encode("latin-1")


def stream(body, head=""):
    return f"<<{head}/Length {len(body)}>>stream\n{body}\nendstream"


def fill_sign(first="/ADBE_FillSign<</Subtype/page/Type/FillSignData>>"):
    """A date typed with Acrobat Fill & Sign on a turned page: three forms in each other, and before /Subtype/Form
    each dictionary holds one of its own with another /Subtype."""
    box = "/BBox[224.026 460.848 237.676 513.098]"
    inner = "BT /P BMC 0 g /F 10 Tf 1 0 0 1 0 0 Tm (4 May 2021)Tj EMC ET"
    return pdf(
        [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            (
                "<</Type/Page/Parent 2 0 R/MediaBox[0 -5.52 841.92 589.68]/Rotate 270/Contents 4 0 R"
                "/Resources<</XObject<</Fm0 5 0 R>>>>>>"
            ),
            stream("/ADBE_FillSign BMC q /Fm0 Do Q EMC"),
            stream(
                "q /Fm0 Do Q", f"{first}{box}/Resources<</XObject<</Fm0 6 0 R>>>>/Subtype/Form/Type/XObject"
            ),
            stream(
                "q q /Fm0 Do Q Q",
                f"/ADBE_FillSign<</Subtype/fields/Type/FillSignData>>{box}"
                "/Resources<</XObject<</Fm0 7 0 R>>>>/Subtype/Form/Type/XObject",
            ),
            stream(
                inner,
                "/ADBE_FillSign<</AutoWidth true/Size[52.25 13.65]/Subtype/text/Type/FillSignData>>"
                "/BBox[0 -3.25 52.25 10.4]/Matrix[0 -1 1 0 227.276 513.098]/Resources<</Font<</F 8 0 R>>>>"
                "/Subtype/Form/Type/XObject",
            ),
            FONT,
        ]
    )


def test_text_typed_with_fill_and_sign_is_read():
    assert doctwill.load_bytes("form.pdf", fill_sign()).content == "4 May 2021"
    # A subtype inside a string or an array of the dictionary is no subtype of the object either.
    for first in (
        "/Info(/Subtype/Image)",
        "/Data[<</Subtype/Image>>]",
        "/Note<2F537562747970652F496D616765>",
    ):
        assert doctwill.load_bytes("form.pdf", fill_sign(first)).content == "4 May 2021", first


def test_a_picture_is_still_no_form():
    """The quick check keeps pictures out, also when their dictionary holds a form's subtype first."""
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R/Resources<</XObject<</Im0 5 0 R>>>>>>",
        stream("q 200 0 0 200 0 0 cm /Im0 Do Q"),
        stream(
            "BT (no text)Tj ET",
            "/PieceInfo<</Subtype/Form>>/Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8",
        ),
    ]
    doc = doctwill.load_bytes("scan.pdf", pdf(objects))
    assert doc.content == "" and doc.warnings == [
        "No text layer on page 1: only pictures. OCR may be required."
    ]


@pytest.mark.parametrize("call", ["0 TL/Fm0 Do", "0 TL /Fm0 Do", "q/Fm0 Do Q", "[]0 d/Fm0\nDo"])
def test_a_form_call_glued_to_the_operator_before_it_is_followed_on_a_large_page(call):
    """A page whose stream passes 256 KB is scanned for its text first; `TL/Fm0 Do` is legal and Adobe writes it."""
    path = "0 0 m 10.5 3.25 22.75 7.125 31 12 c 40 20 50 30 60 40 c f\n" * 4600
    assert len(path) > 256 * 1024
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</XObject<</Fm0 5 0 R>>>>>>",
        stream(f"q 1 0 0 1 100 200 cm\n{path}Q\nq 0 g 0 G {call} Q"),
        stream(
            "BT /F 16 Tf 242 50 Td (NextPage.example)Tj ET",
            "/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F 6 0 R>>>>",
        ),
        FONT,
    ]
    doc = doctwill.load_bytes("drawing.pdf", pdf(objects))
    assert "NextPage.example" in doc.content, (call, doc.warnings)


SPACED = "BT /F 12 Tf 1 0 0 1 72 700 Tm (ga)Tj ET BT /F 12 Tf 1 0 0 1 91.5 700 Tm (te)Tj ET"
ONE = "BT /F 12 Tf 72 700 Td (one)Tj ET"
ONE_TWO = "/X0 Do BT /F 12 Tf 72 650 Td (two)Tj ET"


def showing(forms, pages):
    """Pages that show the same forms, /X0, /X1 and so on."""
    named = "".join(f"/X{n} {4 + n} 0 R" for n in range(len(forms)))
    have = f"/Resources<</Font<</F 3 0 R>>/XObject<<{named}>>>>"
    form = f"/Type/XObject/Subtype/Form/BBox[0 0 612 792]{have}"
    at = 4 + len(forms)
    kids = " ".join(f"{at + 2 * n} 0 R" for n in range(len(pages)))
    objects = ["<</Type/Catalog/Pages 2 0 R>>", f"<</Type/Pages/Kids[{kids}]/Count {len(pages)}>>", FONT]
    objects += [stream(body, form) for body in forms]
    for n, body in enumerate(pages):
        page = f"/Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents {at + 2 * n + 1} 0 R{have}"
        objects += [f"<<{page}>>", stream(body)]
    return pdf(objects)


@pytest.mark.parametrize(
    ("forms", "one", "two"),
    [
        ([SPACED], ("/X0 Do", "ga te"), ("3 Tc /X0 Do", "gate")),
        ([SPACED], ("/X0 Do", "ga te"), ("145 Tz /X0 Do", "gate")),
        ([ONE, ONE_TWO], ("/X0 Do /X1 Do", "one two"), ("/X1 Do", "one two")),
    ],
    ids=["letter spacing", "scale", "a form in a form"],
)
def test_a_page_shows_a_form_in_its_own_way(forms, one, two):
    """A form takes the text state of the page that shows it, not of the page that was read before."""
    for pages in ([one], [two], [one, two], [two, one]):
        doc = doctwill.load_bytes("form.pdf", showing(forms, [page for page, _ in pages]))
        assert doc.content.split() == " ".join(text for _, text in pages).split()


def drawn(pages, forms, spare=""):
    """A file whose pages draw FORMS by their names, each at a place of its own, and behind them a line of the page itself."""
    first = 6 + 2 * len(pages)
    names = "".join(f"/{name} {first + n} 0 R" for n, name in enumerate(forms))
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        f"<</Type/Pages/Kids[{' '.join(f'{6 + 2 * n} 0 R' for n in range(len(pages)))}]/Count {len(pages)}>>",
        FONT,
        f"<</Font<</F 3 0 R>>/XObject<<{names}>>>>",
        stream(spare),
    ]
    for n, page in enumerate(pages):
        objects.append(
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Resources 4 0 R/Contents {7 + 2 * n} 0 R>>"
        )
        spots = [
            f"q 1 0 0 1 {20 + i % 10 * 57} {780 - i // 10 * 5} cm /{name} Do Q" for i, name in enumerate(page)
        ]
        objects.append(stream("\n".join([*spots, word(f"SEEN-last-{'abcdefgh'[n]}", 20, 10)])))
    head = "/Type/XObject/Subtype/Form/BBox[0 -5 600 800]/Resources<</Font<</F 3 0 R>>>>"
    return pdf([*objects, *(stream(body, head) for body in forms.values())])


def word(text, x=0, y=0):
    return f"BT /F 4 Tf {x} {y} Td ({text}) Tj ET"


def words(text):
    return re.findall(r"(?:SEEN|LEAK)[-\w]+", text)


def on_page(doc, page):
    """The words that load() gives for one page"""
    data = doc.content.encode()
    blocks = [data[b["start"] : b["end"]].decode() for b in doc.blocks if b["source"]["page"] == page]
    return words(" ".join(blocks))


def read(data, tmp_path):
    """What load() gives, and the status and the words of the passages of ingest()"""
    path = tmp_path / "forms.pdf"
    path.write_bytes(data)
    (item,) = doctwill.ingest(path)
    return doctwill.load(path), item.status, words(" ".join(chunk["text"] for chunk in item.chunks))


def test_the_text_of_every_form_of_a_page_is_read(tmp_path):
    """A map or a plan draws each of its labels as a form of its own."""
    labels = {f"L{n}": word(f"SEEN-{n}") for n in range(1200)}
    doc, status, passages = read(drawn([labels], labels), tmp_path)
    expected = {f"SEEN-{n}" for n in range(1200)} | {"SEEN-last-a"}
    assert set(words(doc.content)) == expected and not doc.warnings
    assert set(passages) == expected and status == "ok"


def test_hidden_text_of_the_last_forms_stays_hidden(tmp_path):
    forms = {f"L{n}": word(f"SEEN-{n}") for n in range(700)}
    hidden = {
        "white": "1 g " + word("LEAK-white"),
        "covered": word("LEAK-covered") + " 1 g -1 -2 50 8 re f",
        "clipped": "q 300 300 5 5 re W n " + word("LEAK-clipped") + " Q",
        "outside": word("LEAK-outside", 5000, 0),
    }
    forms |= hidden
    order = [f"L{n}" for n in range(700)]
    for n, name in enumerate(hidden):
        order[600 + 20 * n : 600 + 20 * n] = [name]
    doc, _, passages = read(drawn([order], forms), tmp_path)
    expected = {f"SEEN-{n}" for n in range(700)} | {"SEEN-last-a"}
    assert set(words(doc.content)) == expected
    assert set(passages) == expected


# The text of a form costs its bytes and 1 KiB more, each time it is drawn: 64 KiB for this one.
LONG = word("SEEN-long").ljust(63 << 10)
# A page may do more drawing in a file of more bytes. Keep this bound out of the way.
SPARE = "0" * (150 << 10)


def test_a_page_with_too_much_text_in_forms_says_so(tmp_path):
    forms = {"Long": LONG, "Short": word("SEEN-short")}
    whole, over = ["Long"] * 1023 + ["Short"], ["Long"] * 1024 + ["Short"]
    doc, status, passages = read(drawn([whole, over, ["Short"] * 600], forms, SPARE), tmp_path)
    assert doc.warnings == ["Page 2: over-budget forms omitted."] and doc.metadata["incomplete"]
    pages = [on_page(doc, n) for n in (1, 2, 3)]
    assert [page.count("SEEN-long") for page in pages] == [1023, 1024, 0]
    assert [page.count("SEEN-short") for page in pages] == [1, 0, 600]
    # What the page itself draws behind its forms is still read.
    assert [page[-1] for page in pages] == ["SEEN-last-a", "SEEN-last-b", "SEEN-last-c"]
    assert status == "partial" and "SEEN-last-b" in passages


def test_a_file_with_too_much_text_in_forms_says_so(tmp_path):
    forms = {"Long": LONG} | {f"L{n}": word(f"SEEN-{n}") for n in range(1200)}
    labels = [f"L{n}" for n in range(1200)]
    pages = [["Long"] * 1024] * 4 + [labels, labels[:600]]
    doc, _, _ = read(drawn(pages, forms, SPARE), tmp_path)
    assert doc.warnings == ["Page 5: over-budget forms omitted."]
    last = [on_page(doc, n) for n in (5, 6)]
    assert 900 < len(last[0]) < 1100 and "SEEN-899" in last[0] and "SEEN-last-e" in last[0]
    assert len(last[1]) == 601


def test_forms_beside_a_hidden_layer_are_read_too(tmp_path):
    """The file is written again without its layer: what each page may read of its forms goes with it."""
    labels = {f"L{n}": word(f"SEEN-{n}") for n in range(1200)}
    data = drawn([labels], labels).decode("latin-1")
    group = "/Properties<</Off 5 0 R>>"
    layer = "/OCProperties<</OCGs[5 0 R]/D<</OFF[5 0 R]>>>>"
    objects = [body.split(" obj\n", 1)[1] for body in data.split("\nendobj\n")[:-1]]
    objects[0] = objects[0].replace("/Pages 2 0 R", "/Pages 2 0 R" + layer)
    objects[3] = objects[3].replace("/XObject", group + "/XObject")
    objects[4] = "<</Type/OCG/Name(Draft)>>"
    page = objects[6].split("stream\n", 1)[1].rsplit("\nendstream", 1)[0]
    objects[6] = stream("/OC /Off BDC " + word("LEAK-draft", 300, 790) + " EMC\n" + page)
    doc, status, passages = read(pdf(objects), tmp_path)
    expected = {f"SEEN-{n}" for n in range(1200)} | {"SEEN-last-a"}
    assert set(words(doc.content)) == expected == set(passages)
    assert not doc.warnings and status == "ok"


def sharing(forms, listed):
    """A page that draws FORMS, pairs of resources and content; what they can share stands in LISTED, from object 4 on."""
    first = 6 + len(listed)
    names = "".join(f"/L{n} {first + n} 0 R" for n in range(len(forms)))
    page = "\n".join(
        f"q 1 0 0 1 {20 + n % 10 * 57} {780 - n // 10 * 5} cm /L{n} Do Q" for n in range(len(forms))
    )
    head = "/Type/XObject/Subtype/Form/BBox[0 -500 600 800]/Resources"
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        f"<</Type/Pages/Kids[{first - 1} 0 R]/Count 1>>",
        FONT,
        *listed,
        stream(page),
        f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Resources<</XObject<<{names}>>>>/Contents {first - 2} 0 R>>",
    ]
    return pdf([*objects, *(stream(body, head + own) for own, body in forms)])


def test_forms_that_share_a_list_keep_names_of_their_own(tmp_path):
    """Forms can share their fonts or their forms, and one name can still stand for something else in each."""
    form = "/Type/XObject/Subtype/Form/BBox[0 -500 600 800]/Resources"
    listed = [
        FONT.replace("/WinAnsiEncoding", "<</BaseEncoding/WinAnsiEncoding/Differences[49/x/y/z]>>"),  # 4
        "<</F 3 0 R>>",  # 5: fonts of many forms
        "<</X 8 0 R>>",  # 6: forms of many forms
        "<</ProcSet[/PDF]>>",  # 7: resources without a font: that of the form around it counts
        stream(word("SEEN-shared-123"), form + "<</Font 5 0 R>>"),  # 8
        stream(word("SEEN-own-123"), form + "<</Font 5 0 R>>"),  # 9
        stream(word("SEEN-one-123"), form + " 7 0 R"),  # 10
        stream(word("SEEN-other-123"), form + " 7 0 R"),  # 11
    ]
    gray = "/ColorSpace<</C[/Indexed/DeviceRGB 1<{}>]>>"
    forms = [
        ("<</Font 5 0 R/XObject 6 0 R>>", word("SEEN-a-123") + " 1 0 0 1 0 -100 cm /X Do"),
        ("<</Font 5 0 R/XObject<</X 9 0 R>>>>", word("SEEN-b-123") + " 1 0 0 1 0 -100 cm /X Do"),
        ("<</Font<</F 4 0 R>>/XObject 6 0 R>>", word("SEEN-c-123") + " 1 0 0 1 0 -100 cm /X Do"),
        ("<</Font<</F 4 0 R>>/XObject<</X 10 0 R>>>>", "/X Do"),
        ("<</Font 5 0 R/XObject<</X 11 0 R>>>>", "/X Do"),
        ("<</Font 5 0 R/ExtGState<</G<</ca 0>>>>>>", "/G gs " + word("LEAK-clear")),
        ("<</Font 5 0 R/ExtGState<</G<</ca 1>>>>>>", "/G gs " + word("SEEN-solid")),
        (f"<</Font 5 0 R{gray.format('FFFFFF000000')}>>", "/C cs 0 sc " + word("LEAK-white")),
        (f"<</Font 5 0 R{gray.format('000000FFFFFF')}>>", "/C cs 0 sc " + word("SEEN-black")),
    ]
    expected = "a-123 shared-123 b-123 own-123 c-xyz shared-123 one-xyz other-123 solid black"
    expected = sorted(f"SEEN-{text}" for text in expected.split())
    # Whichever form comes first
    for order in (forms, forms[::-1]):
        doc, status, passages = read(sharing(order, listed), tmp_path)
        assert sorted(words(doc.content)) == expected == sorted(passages)
        assert not doc.warnings and status == "ok"


@pytest.mark.parametrize("own", ["<</Font 4 0 R/XObject 5 0 R>>", " 6 0 R"], ids=["lists", "resources"])
def test_a_long_list_that_forms_share_costs_time_once(own, tmp_path):
    """1,500 forms that name the same 6,000 fonts and forms: a file of 400 KB took seconds and a gigabyte."""

    def seconds(names):
        listed = ["/F{} 3 0 R", "/X{} 7 0 R"]
        listed = ["<<" + "".join(name.format(n) for n in range(names)) + ">>" for name in listed]
        listed = [listed[0].replace("/F0 ", "/F "), listed[1], "<</Font 4 0 R/XObject 5 0 R>>"]
        listed.append(
            stream(word("SEEN-in"), "/Type/XObject/Subtype/Form/BBox[0 -500 600 800]/Resources 6 0 R")
        )
        forms = [(own, word(f"SEEN-{n}") + " 1 0 0 1 28 0 cm /X1 Do") for n in range(1500)]
        start = time.process_time()
        doc, status, passages = read(sharing(forms, listed), tmp_path)
        expected = {f"SEEN-{n}" for n in range(1500)} | {"SEEN-in"}
        assert set(words(doc.content)) == expected == set(passages) and status == "ok"
        return time.process_time() - start

    few, many = seconds(5), seconds(6000)
    assert many < 4 * few + 1, (few, many)


def book(pages, fonts, forms, place):
    """Pages that name the same fonts and forms. A form has resources of its own or uses those of what draws it."""
    first = 7 + len(forms)
    named = "".join(f"/{name} {7 + n} 0 R" for n, name in enumerate(forms))
    lists = [f"<<{fonts}>>", f"<<{named}>>"]
    whole = f"<</Font{lists[0]}/XObject{lists[1]}>>"
    have = {"lists": "/Resources<</Font 5 0 R/XObject 6 0 R>>", "object": "/Resources 4 0 R", "node": ""}[
        place
    ]
    kids = " ".join(f"{first + 2 * n} 0 R" for n in range(len(pages)))
    node = f"/Resources{whole}" if place == "node" else ""
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        f"<</Type/Pages/Kids[{kids}]/Count {len(pages)}/MediaBox[0 0 600 800]{node}>>",
        FONT,
        whole,
        *lists,
    ]
    for body, own in forms.values():
        head = "/Type/XObject/Subtype/Form/BBox[0 -500 600 800]" + ("/Resources 4 0 R" if own else "")
        objects.append(stream(body, head))
    for n, body in enumerate(pages):
        objects += [f"<</Type/Page/Parent 2 0 R/Contents {first + 2 * n + 1} 0 R{have}>>", stream(body)]
    return pdf(objects)


@pytest.mark.parametrize("place", ["lists", "object", "node"])
def test_pages_that_share_a_list_show_a_form_in_their_own_ways(place, tmp_path):
    """A form is written once for each part of it that shows, and all pages find the right one in their list."""
    both = word("SEEN-left") + " " + word("SEEN-right", 200)
    forms = {
        "Both": (both, True),
        "Bare": (word("SEEN-bare", 0, -20) + " /Both Do", False),
        "Outer": (word("SEEN-outer", 0, -40) + " /Bare Do", True),
        "Deep": ("/Bare Do", False),
    }
    left, right = "0 0 200 800 re W n", "200 0 400 800 re W n"
    pages = {
        f"q {left} 1 0 0 1 20 500 cm /Both Do Q": "left",
        f"q {right} 1 0 0 1 20 500 cm /Both Do Q": "right",
        "q 1 0 0 1 20 500 cm /Both Do Q": "left right",
        f"q {left} 1 0 0 1 20 500 cm /Outer Do Q": "outer bare left",
        f"q {right} 1 0 0 1 20 500 cm /Outer Do Q": "right",
        f"q {left} 1 0 0 1 20 300 cm /Deep Do Q": "bare left",
        f"q {left} 1 0 0 1 20 500 cm /Deep Do Q q 1 0 0 1 20 200 cm /Deep Do Q": "bare left bare left right",
        "q 1 0 0 1 20 500 cm /Outer Do Q": "outer bare left right",
    }
    for order in (list(pages), list(pages)[::-1]):
        contents = [f"{word(f'SEEN-page-{n}', 20, 50 + 80 * n)} {page}" for n, page in enumerate(order)]
        doc, status, _ = read(book(contents, "/F 3 0 R", forms, place), tmp_path)
        assert not doc.warnings and status == "ok"
        for n, page in enumerate(order):
            expected = [f"SEEN-page-{n}", *(f"SEEN-{name}" for name in pages[page].split())]
            assert sorted(on_page(doc, n + 1)) == sorted(expected), (n, page)


def test_a_page_that_is_its_own_list_keeps_its_hidden_text_hidden(tmp_path):
    """The page is written without its hidden word and, as the list of its forms, with a new name: only one can be."""
    page = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 6 0 R/Resources 4 0 R"
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[4 0 R]/Count 1>>",
        FONT,
        page + "/Font<</F 3 0 R>>/XObject<</X 5 0 R>>>>",
        stream(
            word("SEEN-form") + " 1 g " + word("LEAK-form", 0, 50),
            "/Type/XObject/Subtype/Form/BBox[0 0 600 800]/Resources 4 0 R",
        ),
        stream(word("SEEN-page", 20, 500) + " 1 g " + word("LEAK-page", 20, 400) + " /X Do"),
    ]
    path = tmp_path / "own.pdf"
    path.write_bytes(pdf(objects))
    try:
        found = doctwill.load(path)
        found = found.content + " ".join(map(str, found.warnings))
    except doctwill.DocTwillError as error:
        found = str(error)
    assert "LEAK" not in found and "hidden text could not be left out" in found


@pytest.mark.parametrize("place", ["lists", "object", "node"])
def test_a_long_list_that_pages_share_costs_time_once(place, tmp_path):
    """400 pages that name the same 3,000 fonts and forms, with a hidden word in a form of a form: this took seconds
    and gigabytes."""

    def seconds(names):
        fonts = "/F 3 0 R" + "".join(f"/F{n} 3 0 R" for n in range(names))
        forms = {"In": (word("SEEN-in", 0, -20) + " 1 g " + word("LEAK-in", 0, -40), True)}
        forms |= {f"X{n}": (word(f"SEEN-form-{n % 7}") + " /In Do", True) for n in range(names)}
        pages = [
            f"{word(f'SEEN-page-{n}', 300, 60 + n * 37 % 600)} q 1 0 0 1 20 {60 + n * 53 % 600} cm /X{n % 5} Do Q"
            for n in range(400)
        ]
        start = time.process_time()
        doc, status, passages = read(book(pages, fonts, forms, place), tmp_path)
        expected = {f"SEEN-page-{n}" for n in range(400)} | {f"SEEN-form-{n}" for n in range(5)} | {"SEEN-in"}
        assert set(words(doc.content)) == expected == set(passages) and status == "ok"
        return time.process_time() - start

    few, many = seconds(5), seconds(3000)
    assert many < 4 * few + 1, (few, many)


@pytest.mark.parametrize("door", ["note", "mask"])
@pytest.mark.parametrize("count", [1, 30])
def test_forms_without_an_end_take_no_time_in_a_note_or_a_mask(count, door, tmp_path):
    """The forms of a page are counted before it is read, those of a note or of a soft mask are not: one that draws
    itself, or thirty of which each draws the next one twice, took for ever."""
    names = "".join(f"/X{n} {8 + n} 0 R" for n in range(count))
    lists = f"/Resources<</Font<</F 5 0 R>>/XObject<<{names}>>/ExtGState<</E 6 0 R>>>>"
    box = "/Type/XObject/Subtype/Form/Group<</S/Transparency/CS/DeviceGray>>/BBox[0 0 600 800]"
    annots, content, own = (
        "/Annots[6 0 R]",
        word("SEEN-page"),
        "<</Type/Annot/Subtype/FreeText/F 4/Rect[60 100 300 200]/AP<</N 7 0 R>>>>",
    )
    if door == "mask":
        annots, content = "", f"{word('SEEN-page')} /E gs {word('SEEN-lit', 0, 20)}"
        own = "<</SMask<</S/Luminosity/G 7 0 R/BC[1]>>>>"
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R{annots}{lists}>>",
        stream(content),
        FONT,
        own,
        stream(f"{word('SEEN-note', 10, 10)} /X0 Do", box + lists),
    ]
    for n in range(count):
        times = 2 if n + 1 < count or count == 1 else 0
        objects.append(stream(f"/X{(n + 1) % count} Do " * times, box + lists))
    start = time.process_time()
    doc, _, _ = read(pdf(objects), tmp_path)
    assert "SEEN-page" in words(doc.content)
    assert time.process_time() - start < 20


@pytest.mark.parametrize("place", ["lists", "object", "node"])
def test_pages_that_draw_too_much_share_what_they_keep(place, tmp_path):
    """400 pages draw a form that stands for a billion others, and name 3,000 labels: each page read all the labels
    and kept a list of its own."""

    def seconds(names):
        forms = {f"T{n}": (f"/T{n + 1} Do " * 12, True) for n in range(9)} | {"T9": ("0 0 1 1 re f", True)}
        forms |= {f"X{n}": (word(f"SEEN-form-{n % 7}"), True) for n in range(names)}
        pages = [
            f"{word(f'SEEN-page-{n}', 300, 60 + n * 37 % 600)} q 1 0 0 1 20 {60 + n * 53 % 600} cm /X{n % 5} Do Q /T0 Do"
            for n in range(400)
        ]
        start = time.process_time()
        doc, status, passages = read(book(pages, "/F 3 0 R", forms, place), tmp_path)
        expected = {f"SEEN-page-{n}" for n in range(400)} | {f"SEEN-form-{n}" for n in range(5)}
        assert set(words(doc.content)) == expected == set(passages) and status == "partial"
        assert doc.warnings[0] == "Page 1: over-budget forms omitted."
        return time.process_time() - start

    few, many = seconds(5), seconds(3000)
    assert many < 4 * few + 1, (few, many)


def test_what_a_damaged_file_lost_does_not_turn_up_as_something_else(tmp_path):
    """A file without its table names forms that are gone. A page that is written again without its hidden word
    must not take their numbers."""
    lost = range(9, 60)
    names = "".join(f"/Lost{n} {n} 0 R" for n in lost)
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[4 0 R 6 0 R]/Count 2/MediaBox[0 0 600 800]>>",
        FONT,
        "<</Type/Page/Parent 2 0 R/Contents 5 0 R/Resources<</Font<</F 3 0 R>>/XObject<</X 8 0 R>>>>>>",
        stream(word("SEEN-page-1", 20, 500) + " q 1 0 0 1 20 300 cm /X Do Q"),
        f"<</Type/Page/Parent 2 0 R/Contents 7 0 R/Resources<</Font<</F 3 0 R>>/XObject<<{names}>>>>>>",
        stream(word("SEEN-page-2", 20, 500) + " 1 0 0 1 20 300 cm " + " ".join(f"/Lost{n} Do" for n in lost)),
        stream(
            word("SEEN-form") + " 1 g " + word("LEAK-form", 0, -20),
            "/Type/XObject/Subtype/Form/BBox[0 -500 600 800]/Resources<</Font<</F 3 0 R>>>>",
        ),
    ]
    data = pdf(objects)
    for file in (data, data[: data.rindex(b"xref\n0")]):
        doc, _, passages = read(file, tmp_path)
        assert on_page(doc, 1) == ["SEEN-page-1", "SEEN-form"]
        assert on_page(doc, 2) == ["SEEN-page-2"]
        assert sorted(passages) == ["SEEN-form", "SEEN-page-1", "SEEN-page-2"]
