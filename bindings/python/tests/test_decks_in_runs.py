"""A larger deck is read in several runs of its slides at the same time. Nobody can tell that from what it says."""

import io
import json
import os
import re
import subprocess
import sys
import zipfile

import pytest
from PIL import Image
from pptx import Presentation
from pptx.oxml import parse_xml
from pptx.util import Emu, Inches

SLIDES = 24
P = "http://schemas.openxmlformats.org/presentationml/2006/main"
COMMENTS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments"

# Everything that a file gives, on all processors that there are or on one alone.
READ = """
import json, os, sys, warnings
if sys.argv[2] == "one":
    os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})
import doctwill
said = {}
with warnings.catch_warnings(record=True) as heard:
    warnings.simplefilter("always")
    try:
        said["document"] = doctwill.load(sys.argv[1]).to_dict()
        for to in ("text", "markdown", "chunks"):
            said[to] = doctwill.convert(sys.argv[1], to=to)
        for read in doctwill.ingest(sys.argv[1]):
            said["passages"] = [read.status, read.warnings, read.hidden_content, read.chunks, list(read.records())]
    except Exception as error:
        said["error"] = repr(error)
said["heard"] = [str(warning.message) for warning in heard]
print(json.dumps(said, default=repr, sort_keys=True))
"""


def deck():
    """Slides of different length with titles, notes, pictures and a table. Their layouts bear texts of their own, one of
    them on several, and come in one after the other."""
    show = Presentation()
    for n, layout in enumerate(show.slide_layouts):
        for words in (f"Layout {n}", "On every layout"):
            box = layout.shapes._spTree
            box.append(shape(90 + len(words), words))
    picture = io.BytesIO()
    Image.effect_noise((60, 40), 80).convert("RGB").save(picture, "PNG")
    for n in range(SLIDES):
        slide = show.slides.add_slide(show.slide_layouts[5 if n < SLIDES // 2 else 6])
        if slide.shapes.title is not None:
            slide.shapes.title.text = f"Title {n}"
        for part in range(4):
            box = slide.shapes.add_textbox(Inches(1), Inches(1 + part), Inches(5), Inches(1))
            for line in range(12 + n % 5 * 6):
                paragraph = box.text_frame.add_paragraph()
                paragraph.text = f"Slide {n} says in part {part} on line {line} what nobody else says."
        if n % 3 == 0:
            slide.shapes.add_picture(picture, Inches(6), Inches(1), Emu(900000))
        if n % 4 == 0:
            slide.notes_slide.notes_text_frame.text = f"Aloud on slide {n}"
        if n % 7 == 0:
            table = slide.shapes.add_table(3, 2, Inches(1), Inches(5), Inches(4), Inches(1)).table
            for at, cell in enumerate(table.iter_cells()):
                cell.text = f"cell {n}.{at}"
        if n in (4, 17):
            slide._element.set("show", "0")
        if n == 9:
            slide._element.set("showMasterSp", "0")
    saved = io.BytesIO()
    show.save(saved)
    return saved.getvalue()


def shape(number, words):
    """A text on a layout that is no placeholder."""
    a = "http://schemas.openxmlformats.org/drawingml/2006/main"
    return parse_xml(
        f'<p:sp xmlns:p="{P}" xmlns:a="{a}"><p:nvSpPr><p:cNvPr id="{number}" name="Own"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>'
        f"<p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></p:txBody></p:sp>"
    )


def change(data, parts, more=()):
    """The package with changed parts, each by a function of its text, and with more parts."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as old, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as new:
        for name in old.namelist():
            text = old.read(name)
            if name in parts:
                changed = parts[name](text.decode())
                assert changed != text.decode(), name
                text = changed.encode()
            new.writestr(name, text)
        for name, text in more:
            new.writestr(name, text)
    return out.getvalue()


def commented(text):
    link = f'<Relationship Id="rId77" Type="{COMMENTS}" Target="../comments/comment1.xml"/></Relationships>'
    return text.replace("</Relationships>", link)


def slide(n):
    return f"ppt/slides/slide{n}.xml"


def layouts(name):
    """Every slide names its layout in another way."""

    def change(text):
        return re.sub(r"\.\./slideLayouts/slideLayout(\d+)\.xml", name, text)

    return {f"ppt/slides/_rels/slide{n}.xml.rels": change for n in range(1, SLIDES + 1)}, ()


def half(text):
    return text[: len(text) // 2]


def hiding(n):
    """A long layout with a text that it hides. Two of the layouts have a second tree of shapes, which nobody can follow."""

    def change(text):
        lines = "".join(f"<a:p><a:r><a:t>Secret {n}.{line}</a:t></a:r></a:p>" for line in range(900))
        hidden = '<p:sp><p:nvSpPr><p:cNvPr id="70" name="Own" hidden="1"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>'
        hidden += f"<p:txBody><a:bodyPr/>{lines}</p:txBody></p:sp></p:spTree>"
        if n in (3, 7):
            hidden += "<p:spTree/>"
        return text.replace("</p:spTree>", hidden)

    return change


CASES = {
    "sound": ({}, ()),
    "broken off": ({slide(9): half}, ()),
    "layouts from the root": layouts(r"/ppt/slideLayouts/slideLayout\1.xml"),
    "layouts in capitals": layouts(r"../SLIDELAYOUTS/slideLayout\1.xml"),
    "layouts with percent signs": layouts(r"../slideLayouts/slide%4Cayout\1.xml"),
    "layouts that are not there": layouts(r"../slideLayouts/slideLayout9\1.xml"),
    "layout broken off": ({"ppt/slideLayouts/slideLayout6.xml": half}, ()),
    "layouts that hide": ({f"ppt/slideLayouts/slideLayout{n}.xml": hiding(n) for n in range(1, 12)}, ()),
    "master broken off": ({"ppt/slideMasters/slideMaster1.xml": half}, ()),
    "no markup": ({slide(20): lambda text: "nothing"}, ()),
    "listed twice": ({"ppt/presentation.xml": lambda text: again(text)}, ()),
    "part missing": (
        {"ppt/_rels/presentation.xml.rels": lambda text: text.replace("slide11.xml", "slide99.xml")},
        (),
    ),
    "without links": (
        {"ppt/presentation.xml": lambda text: re.sub(r'(<p:sldId [^>]*) r:id="[^"]*"', r"\1", text)},
        (),
    ),
    "one comment on two slides": (
        {f"ppt/slides/_rels/slide{n}.xml.rels": commented for n in (2, 23)},
        [
            (
                "ppt/comments/comment1.xml",
                f'<p:cmLst xmlns:p="{P}"><p:cm authorId="0" idx="1"><p:text>Why?</p:text></p:cm></p:cmLst>',
            )
        ],
    ),
}


def again(text):
    """The first slide stands in the list a second time, at its end."""
    first = re.search(r"<p:sldId [^>]*>", text)[0]
    return text.replace("</p:sldIdLst>", f"{first}</p:sldIdLst>")


def read(path, on):
    run = subprocess.run(
        [sys.executable, "-c", READ, str(path), on], capture_output=True, text=True, timeout=100, check=True
    )
    return json.loads(run.stdout)


@pytest.mark.skipif(
    not hasattr(os, "sched_setaffinity"), reason="a process cannot be bound to one processor here"
)
@pytest.mark.parametrize("case", CASES)
def test_a_deck_says_the_same_on_one_processor(tmp_path, case):
    path = tmp_path / "deck.pptx"
    data = deck()
    with zipfile.ZipFile(io.BytesIO(data)) as package:
        markup = sum(
            item.file_size for item in package.infolist() if item.filename.startswith("ppt/slides/slide")
        )
    assert markup > 200_000
    parts, more = CASES[case]
    path.write_bytes(change(data, parts, more))
    one, all_ = read(path, "one"), read(path, "all")
    assert one == all_ and "error" not in one
    if case == "sound":
        text = one["text"]
        assert text.count("On every layout") == 1
        order = [text.index(words) for words in ("Title 0", "Slide 23 says", "Layout 5", "Layout 6")]
        assert order == sorted(order)
        assert "Slide 4 says" not in text and "Slide 5 says" in text
    if case == "layouts that hide":
        assert "Secret" not in str(one) and "Layout 5" in one["text"]
        lost = [words for words in one["passages"][1] if words.startswith("Left out")]
        assert lost == [f"Left out ppt/slideLayouts/slideLayout{n}.xml: it cannot be read." for n in (3, 7)]
