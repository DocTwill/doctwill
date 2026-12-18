"""Comments of slides stay out of the text, like speaker notes, and are counted so that leaving them out is told."""

import io
import json
import re
import zipfile

import doctwill
import pytest
from pptx import Presentation
from test_opendocument import SPACES

P = "http://schemas.openxmlformats.org/presentationml/2006/main"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
P188 = "http://schemas.microsoft.com/office/powerpoint/2018/8/main"
LEGACY = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments"
MODERN = "http://schemas.microsoft.com/office/2018/10/relationships/comments"
TYPES = {
    LEGACY: "application/vnd.openxmlformats-officedocument.presentationml.comments+xml",
    MODERN: "application/vnd.ms-powerpoint.comments+xml",
}


def legacy(*texts):
    """A comments part as ECMA-376 describes it, one comment per text."""
    items = "".join(
        f'<p:cm authorId="0" dt="2026-12-18T10:00:00.000" idx="{i + 1}"><p:pos x="10" y="10"/><p:text>{text}</p:text></p:cm>'
        for i, text in enumerate(texts)
    )
    return f'<p:cmLst xmlns:p="{P}">{items}</p:cmLst>'


def modern(text, reply):
    """A comments part of the newer form, with one reply."""

    def body(words):
        return f"<p188:txBody><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></p188:txBody>"

    answer = f'<p188:reply id="{{3}}" authorId="{{2}}" created="2026-12-18T11:00:00.000">{body(reply)}</p188:reply>'
    return (
        f'<p188:cmLst xmlns:a="{A}" xmlns:p188="{P188}">'
        f'<p188:cm id="{{1}}" authorId="{{2}}" created="2026-12-18T10:00:00.000">'
        f"<p188:replyLst>{answer}</p188:replyLst>{body(text)}</p188:cm></p188:cmLst>"
    )


def deck(names, parts, slides=3, hidden=()):
    """A deck of titled slides; `names` gives the comments parts each slide names, `parts` their content."""
    show = Presentation()
    for i in range(slides):
        slide = show.slides.add_slide(show.slide_layouts[5])
        slide.shapes.title.text = f"Public {i}"
        if i in hidden:
            slide._element.set("show", "0")
    saved = io.BytesIO()
    show.save(saved)
    kinds = {name: kind for links in names.values() for kind, name in links}
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(saved.getvalue())) as old, zipfile.ZipFile(out, "w") as new:
        for item in old.infolist():
            part = old.read(item)
            slide = re.fullmatch(r"ppt/slides/_rels/slide(\d+)\.xml\.rels", item.filename)
            if slide and int(slide[1]) - 1 in names:
                links = "".join(
                    f'<Relationship Id="rIdComments{j}" Type="{kind}" Target="../comments/{name}"/>'
                    for j, (kind, name) in enumerate(names[int(slide[1]) - 1])
                )
                part = part.replace(b"</Relationships>", links.encode() + b"</Relationships>")
            if item.filename == "[Content_Types].xml":
                overrides = "".join(
                    f'<Override PartName="/ppt/comments/{name}" ContentType="{TYPES[kind]}"/>'
                    for name, kind in kinds.items()
                )
                part = part.replace(b"</Types>", overrides.encode() + b"</Types>")
            new.writestr(item, part)
        for name, xml in parts.items():
            new.writestr(f"ppt/comments/{name}", xml)
    return out.getvalue()


def pptx():
    """One remark and a blank comment on the first slide, a remark with its reply on the second, one on the hidden third."""
    names = {
        0: [(LEGACY, "comment1.xml")],
        1: [(MODERN, "modernComment_1.xml")],
        2: [(LEGACY, "comment2.xml")],
    }
    parts = {
        "comment1.xml": legacy("Remark one: check the totals", "   "),
        "modernComment_1.xml": modern("Remark two", "Remark three, a reply"),
        "comment2.xml": legacy("Remark four"),
    }
    return deck(names, parts, hidden={2})


def annotation(*paragraphs):
    texts = "".join(f"<text:p>{text}</text:p>" for text in paragraphs)
    return (
        '<officeooo:annotation xmlns:officeooo="http://openoffice.org/2009/office">'
        f"<dc:creator>Reviewer</dc:creator><dc:date>2026-12-18T10:00:00</dc:date>{texts}</officeooo:annotation>"
    )


def odp():
    """A remark on the first slide; on the second only a comment without words and one on its notes page; one remark
    on the hidden third."""
    pages = [
        annotation("Remark one: check the totals"),
        annotation("  ")
        + f"<presentation:notes>{annotation('Remark on the notes page')}</presentation:notes>",
        annotation("Remark four"),
    ]
    body = ""
    for i, extra in enumerate(pages):
        hidden = ' presentation:visibility="hidden"' if i == 2 else ""
        body += f"<draw:page{hidden}><text:p>Public {i}</text:p>{extra}</draw:page>"
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr("mimetype", "application/vnd.oasis.opendocument.presentation")
        archive.writestr(
            "content.xml",
            f"<office:document-content {SPACES}><office:body><office:presentation>{body}"
            "</office:presentation></office:body></office:document-content>",
        )
    return data.getvalue()


@pytest.mark.parametrize(
    ("ext", "make", "comments"),
    [("pptx", pptx, 4), ("odp", odp, 2)],
)
def test_comments_of_slides_are_counted_and_stay_out_of_the_text(tmp_path, ext, make, comments):
    path = tmp_path / ("slides." + ext)
    path.write_bytes(make())
    expected = {"slides": 1, "comments": comments}
    doc = doctwill.load(path)
    assert doc.metadata.get("hidden_content") == expected
    assert "Public 0" in doc.content and "Public 1" in doc.content and "Public 2" not in doc.content
    result = json.loads(doctwill.convert(path, to="json"))
    assert result["metadata"]["hidden_content"] == expected
    chunks = doctwill.convert(path, to="chunks")
    assert chunks and chunks[0]["packet"]["document"]["hidden_content"] == expected
    (item,) = doctwill.ingest(path)
    assert item.hidden_content == expected
    assert item.status == "ok", item.warnings
    assert "Remark" not in str(doc.to_dict()) + str(result) + str(chunks) + repr(item)


def test_a_comments_part_that_several_slides_name_counts_once():
    names = {0: [(LEGACY, "comment1.xml")], 1: [(LEGACY, "comment1.xml")]}
    data = deck(names, {"comment1.xml": legacy("Remark one", "Remark two")}, slides=2)
    assert doctwill.load_bytes("shared.pptx", data).metadata["hidden_content"] == {"comments": 2}


def test_comments_without_words_are_not_counted():
    data = deck({0: [(LEGACY, "comment1.xml")]}, {"comment1.xml": legacy("  ", "")}, slides=1)
    doc = doctwill.load_bytes("blank.pptx", data)
    assert "hidden_content" not in doc.metadata
    assert "Public 0" in doc.content
