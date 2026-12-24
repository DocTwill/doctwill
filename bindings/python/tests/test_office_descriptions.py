"""An Office description describes its drawing. A generated name or path does not."""

import io
import json
import zipfile

import doctwill
import pytest
from test_hidden_pictures import RELATIONSHIP, W, drawing, one_cell, para, run, word
from test_hidden_workbook import picture as png
from test_office_text import deck, picture, replaced, shape
from test_sheet_shapes import book, box

CAPTIONS = (
    "Turbine",
    "蒸気圧",
    "Inspect gasket.png",
    "The test rig is shown in inlet.JpG",
    "See valve.tif for the outlet location",
    "Picture of the valve in section",
    "A picture containing the pressure reading at startup.",
    "C: coarse adjustment",
    "The gauge on 2026-03-04 at 10.55.08",
    "CID: dissociation of ions @ 30 eV",
    "Image result for pump, with the gasket circled.",
    r"\documentclass[12pt]{article} The flow is $\frac{a}{b}$ at the inlet",
    "See https://example.org/pump for the pump",
)
OMITTED = (
    "Image result for pump",
    "https://example.org/Private/valve?size=200",
    "Macintosh HD:Users:Private:valve.png",
    r"Description: C:\Users\Private\valve 2.png",
    r"..\..\Private drawings\valve.gif",
    "img/Private/valve.pdf",
    r"Z:\Private drawings\Inlet.BMP",
    "D:/Private drawings/Inlet.BMP",
    r"\\files\Private drawings\Inlet.PNG",
    "file:///home/Private/valve.png",
    "/home/Private/valve.png",
    "hidden_file.PNG",
    "Plant Q. 5.JPG",
    "入口 乙[２].Png",
    "Balcony View.GIF",
    "image003",
    "A picture containing computer, person, indoor",
    "A compressor\n\nDescription automatically generated",
    "一張含有 文字 的圖片\n\n自動產生的描述",
    "Obsah obrázku mapa\n\nPopis vygenerován s vysokou mírou spolehlivosti",
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==",
    "Bildschirmfoto 2026-03-04 um 10.55.08.png",
    "Picture 16",
    "Bildschirmausschnitt",
    "See the source image",
    "Google Shape;319;p56",
    "cid:image001.jpg@01D2083B.876BD750",
    r"mk:@MSITStore:C:\Private%20files\Help.chm::/pump.png",
    r"\Private drawings\Inlet",
    r"\Private[1]\Inlet",
)


@pytest.mark.parametrize("ext", ["xlsx", "xlsm"])
def test_workbook_picture_alt_text_and_visible_caption(tmp_path, ext):
    import xlsxwriter
    from test_macro_passages import project

    path = tmp_path / f"book.{ext}"
    with xlsxwriter.Workbook(path) as out:
        sheet = out.add_worksheet("Plant")
        sheet.write("A1", "Survey")
        sheet.write("A2", "manual.png")
        if ext == "xlsm":
            out.add_vba_project(io.BytesIO(project("Sub Test()\r\nEnd Sub")), is_stream=True)
        for n, description in enumerate(CAPTIONS + OMITTED):
            sheet.insert_image(n * 5, 1, "asset.png", {"description": description, "image_data": png()})
    with doctwill.read_workbook(path) as wb:
        found = [pic.description for pic in wb.sheets[0].images]
    assert found == [*CAPTIONS, *([None] * len(OMITTED))]
    graph = doctwill.read_layout(path)
    assert [b.text for b in graph.blocks if b.kind == "image"] == [s or "" for s in found]
    (result,) = doctwill.ingest(path)
    assert result.status in ("ok", "partial"), result.warnings
    text = "\n".join(p["text"] for p in result.chunks)
    for caption in (*CAPTIONS, "manual.png"):
        assert caption in text
    views = json.dumps([result.chunks, list(result.layered_records())], ensure_ascii=False)
    for secret in (
        "Private",
        "hidden_file",
        "Plant Q.",
        "入口 乙",
        "Balcony View",
        "image003",
        "person, indoor",
        "compressor",
        "自動產生",
    ):
        assert secret not in views


@pytest.mark.parametrize("ext", ["docx", "pptx"])
def test_office_descriptions_share_worksheet_rules(tmp_path, ext):
    path = tmp_path / f"system.{ext}"
    values = [s.replace("\n", "&#10;") for s in CAPTIONS + OMITTED]
    if ext == "pptx":
        data = deck(shape("Intake") + "".join(picture(s) for s in values))
    else:
        data = word(
            [para(run(drawing(i, s))) for i, s in enumerate(values, 1)],
            {i: png().getvalue() for i in range(1, len(values) + 1)},
        )
    path.write_bytes(data)
    (item,) = doctwill.ingest(path)
    for text in (doctwill.load(path).content, "\n".join(p["text"] for p in item.chunks)):
        for value in CAPTIONS:
            assert value in text
        for value in (
            "Private",
            "hidden_file",
            "Plant Q.",
            "入口 乙",
            "Balcony View",
            "image003",
            "person, indoor",
            "compressor",
            "自動產生",
        ):
            assert value not in text


def test_a_comment_on_a_picture_follows_the_picture_and_its_caption():
    # Its mark stands in the paragraph of the picture, which has no words.
    body = [
        para(run(drawing(1, "Turbine")), run('<w:commentReference w:id="4"/>')),
        para(run("<w:t>Figure 1: The mill</w:t>")),
        para(run("<w:t>After it.</w:t>")),
    ]
    link = f'<Relationship Id="c" Type="{RELATIONSHIP}/comments" Target="comments.xml"/></Relationships>'
    data = replaced(
        word(body, {1: png().getvalue()}),
        "word/_rels/document.xml.rels",
        lambda text: text.replace("</Relationships>", link),
    )
    out = io.BytesIO(data)
    with zipfile.ZipFile(out, "a") as package:
        remark = para(run("<w:t>Too dark.</w:t>"))
        package.writestr(
            "word/comments.xml",
            f'<w:comments {W}><w:comment w:id="4" w:author="Ada">{remark}</w:comment></w:comments>',
        )
    doc = doctwill.load_bytes("mill.docx", out.getvalue())
    remark = "**Comment (Ada):** Too dark."
    assert doc.content.split("\n\n") == ["*Turbine*", "Figure 1: The mill", remark, "After it."]


def test_chart_descriptions_are_not_series_or_titles(tmp_path):
    import xlsxwriter

    path = tmp_path / "costs.xlsx"
    with xlsxwriter.Workbook(path) as out:
        sheet = out.add_worksheet("Analysis")
        sheet.write_row("A1", [25, 30, 44])
        for i, description in enumerate(
            [
                "See report.png",
                "report.png",
                r"X:\Private\report.png",
                "Ertrag",
                "Description automatically generated",
            ]
        ):
            chart = out.add_chart({"type": "column"})
            chart.add_series({"name": "Cost", "values": "=Analysis!$A$1:$C$1"})
            chart.set_title({"name": "Manual.svg"})
            sheet.insert_chart(i * 20, 4, chart, {"description": description})
    (doc,) = doctwill.ingest(path)
    for text in (doctwill.load(path).content, "\n".join(p["text"] for p in doc.chunks)):
        assert "See report.png" in text and "Ertrag" in text
        assert "Manual.svg" in text and "Cost" in text
        assert "Private" not in text and "automatically generated" not in text
        assert text.count("report.png") == 1


def test_a_sheet_shape_keeps_visible_text_and_its_own_description(tmp_path):
    def described(description, text="", hidden=False):
        return box(text, hide="1" if hidden else "").replace('id="2"', f'id="2" descr="{description}"')

    path = tmp_path / "text.xlsx"
    path.write_bytes(
        book(
            [
                one_cell(1, 1, described("Flow direction")),
                one_cell(2, 1, described("This text stays hidden", hidden=True)),
                one_cell(3, 1, described(r"Z:\Private\pump.emf", "actual.bmp")),
                one_cell(4, 1, described("See pump.png", "Pressure 827")),
                one_cell(5, 1, described("Same words", "Same words")),
            ]
        )
    )
    (item,) = doctwill.ingest(path)
    for text in (doctwill.load(path).content, "\n".join(p["text"] for p in item.chunks)):
        for phrase in ("Flow direction", "actual.bmp", "Pressure 827", "See pump.png", "Same words"):
            assert phrase in text
        assert "Private" not in text and "hidden" not in text
        assert text.count("Same words") == 1


@pytest.mark.parametrize("target", ["file:///Users/Private/fan.png", "https://example.org/fan.png"])
def test_linked_image_cannot_reintroduce_a_local_path(tmp_path, target):
    from test_office_text import replaced

    path = tmp_path / "linked.pptx"
    data = deck(shape("Weather") + picture("Wind speed"))
    data = replaced(data, "ppt/slides/slide1.xml", lambda x: x.replace("r:embed=", "r:link="))
    data = replaced(
        data,
        "ppt/slides/_rels/slide1.xml.rels",
        lambda x: x.replace('Target="../media/image1.png"', f'Target="{target}" TargetMode="External"'),
    )
    path.write_bytes(data)
    (item,) = doctwill.ingest(path)
    for text in (doctwill.load(path).content, "\n".join(p["text"] for p in item.chunks)):
        assert "Wind speed" in text
        assert (target in text) == target.startswith("https:")
        assert "Private" not in text


def test_a_described_shape_does_not_rename_its_button(tmp_path):
    words = box("Visible Button", macro="[0]!Run").replace('id="2"', 'id="2" descr="Click here to run"')
    path = tmp_path / "macro.xlsx"
    path.write_bytes(book([one_cell(2, 3, words)]))
    doc = doctwill.load(path, include_workflows=True)
    assert doc.metadata["workflows"]["controls"][0]["label"] == "Visible Button"
    assert "Click here to run" in doc.content


@pytest.mark.parametrize("ext", ["docx", "pptx"])
def test_decorative_office_pictures_omit_alt_text(tmp_path, ext):
    def adec(val):
        return (
            '<a:extLst><a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}">'
            f'<adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="{val}"/>'
            "</a:ext></a:extLst>"
        )

    path = tmp_path / f"decor.{ext}"
    if ext == "pptx":
        decor_pic = picture("DECOR_OMIT").replace(
            'descr="DECOR_OMIT"/>', f'descr="DECOR_OMIT">{adec("1")}</p:cNvPr>'
        )
        non_decor_pic = picture("EXPLICIT_KEEP").replace(
            'descr="EXPLICIT_KEEP"/>', f'descr="EXPLICIT_KEEP">{adec("0")}</p:cNvPr>'
        )
        plain_pic = picture("REGULAR_KEEP")
        data = deck(shape("Slide prose") + decor_pic + non_decor_pic + plain_pic)
    else:
        d1 = drawing(1, "DECOR_OMIT").replace(
            'descr="DECOR_OMIT"/>', f'descr="DECOR_OMIT">{adec("1")}</wp:docPr>'
        )
        d2 = drawing(2, "EXPLICIT_KEEP").replace(
            'descr="EXPLICIT_KEEP"/>', f'descr="EXPLICIT_KEEP">{adec("0")}</wp:docPr>'
        )
        d3 = drawing(3, "REGULAR_KEEP")
        data = word(
            [para(run(d1)), para(run(d2)), para(run(d3))],
            {1: png().getvalue(), 2: png().getvalue(), 3: png().getvalue()},
        )
    path.write_bytes(data)
    (item,) = doctwill.ingest(path)
    for text in (doctwill.load(path).content, "\n".join(p["text"] for p in item.chunks)):
        assert "DECOR_OMIT" not in text
        assert "EXPLICIT_KEEP" in text
        assert "REGULAR_KEEP" in text


def test_a_generated_search_description_does_not_displace_a_caption():
    text = "Image result for dock gate"
    caption = "Image result for an open gate, showing the lower hinge."
    data = word(
        [para(run(drawing(1, text))), para(run(drawing(2, caption)))],
        {i: png().getvalue() for i in (1, 2)},
    )
    shown = doctwill.load_bytes("survey.docx", data).content
    assert text not in shown and caption in shown
