"""Audio and video inventory, with no decoder, network or model required to load a document."""

import base64
import io
import shutil
import subprocess
import wave
import zipfile

import doctwill
import pytest
from test_hidden_pictures import (
    HIDDEN_ROWS,
    archive,
    one_cell,
    opendocument,
    relationships,
    two_cell,
    workbook,
)
from test_office_text import DRAWING, OFFICE, WORD, deck, package, shape


def tone():
    data = io.BytesIO()
    with wave.open(data, "wb") as stream:
        stream.setparams((1, 2, 8000, 0, "NONE", ""))
        stream.writeframes(b"\x80\x11\x80\xff" * 4000)
    return data.getvalue()


def parts(data):
    with zipfile.ZipFile(io.BytesIO(data)) as source:
        return {k: source.read(k) for k in source.namelist()}


def recording(number, tag="videoFile", key="v", *, hidden=False, dual=False):
    flag = ' hidden="1"' if hidden else ""
    extra = (
        '<p:extLst><p:ext uri="movie"><p14:media xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" r:embed="m"/></p:ext></p:extLst>'
        if dual
        else ""
    )
    return (
        f'<p:pic><p:nvPicPr><p:cNvPr id="{number}" name="Poster"{flag}/><p:cNvPicPr/>'
        f'<p:nvPr><a:{tag} r:link="{key}"/>{extra}</p:nvPr></p:nvPicPr><p:spPr/></p:pic>'
    )


def movie_deck(movie, *slides, hide=(), sound=None):
    files = parts(deck(*(slides or [recording(2, dual=True)])))
    files["ppt/media/bogus.txt"] = movie
    files["ppt/media/unused.mov"] = b"do not read this"
    files["ppt/media/sound.mp4"] = tone() if sound is None else sound
    rows = [
        ("v", "video", "../media/bogus.txt"),
        ("m", "media", "../media/bogus.txt"),
        ("s", "audio", "../media/sound.mp4"),
        ("l", "slideLayout", "../slideLayouts/slideLayout1.xml"),
    ]
    for i in range(1, len(slides or [1]) + 1):
        target = (
            f'<Relationship Id="x" Type="{OFFICE}/video" TargetMode="External" Target="../media/bogus.txt"/>'
        )
        files[f"ppt/slides/_rels/slide{i}.xml.rels"] = relationships(rows).replace(
            "</Relationships>", target + "</Relationships>"
        )
        if i in hide:
            path = f"ppt/slides/slide{i}.xml"
            files[path] = files[path].replace(b"<p:sld ", b'<p:sld show="0" ')
    return archive(files)


def test_placements_are_per_shape_and_media_never_rewrites_text(monkeypatch):
    monkeypatch.setenv("OPENAI_API_KEY", "ignored")
    monkeypatch.setenv("GEMINI_API_KEY", "ignored")
    first = recording(7, dual=True) + recording(8, "audioFile", "s")
    data = movie_deck(
        b"not a video",
        shape("第一場") + first,
        shape("Next") + recording(7, "quickTimeFile") + recording(2, key="x"),
        recording(44, dual=True),
        recording(55, hidden=True),
        hide=[3],
    )
    doc = doctwill.load_bytes("lecture.pptx", data)
    assert doc.content.split() == ["第一場", "Next"]
    assert "readings" not in doc.to_dict()
    video, sound, same, linked, hidden, group = doc.metadata["media"]
    assert video["source"] == {"type": "slide", "slide": 1} and video["shape"] == "7"
    assert video["format"] is None and video["kind"] == "video" and not video["linked"]
    assert sound["kind"] == "audio" and sound["format"] == "wav" and sound["duration_seconds"] == 1
    assert sound["bytes"] == len(tone()) and sound["width"] is None
    assert same["source"]["slide"] == 2 and same["bytes"] == video["bytes"]
    assert linked["linked"] and linked["bytes"] is None and linked["format"] is None
    assert group == hidden == {"hidden": True}
    assert "media" not in doctwill.load_bytes("text.pptx", movie_deck(tone(), shape("film.mp4"))).metadata


def test_media_limits_and_short_containers_do_not_lose_the_slide():
    data = movie_deck(tone(), shape("Caption") + recording(3, dual=True))
    doc = doctwill.load_bytes("cost.pptx", data, max_media_bytes=12)
    assert doc.content.strip() == "Caption"
    (clip,) = doc.metadata["media"]
    assert clip["bytes"] == len(tone()) and clip["duration_seconds"] == 1
    # An unpacked part can be inspected in place even past this budget.
    compressed = io.BytesIO()
    with zipfile.ZipFile(compressed, "w", compression=zipfile.ZIP_DEFLATED) as package_file:
        for name, body in parts(data).items():
            package_file.writestr(name, body)
    doc = doctwill.load_bytes("cost.pptx", compressed.getvalue(), max_media_bytes=12)
    assert "max_media_bytes" in doc.metadata["media"][0]["reason"]
    for damaged in [
        b"\x00\x00\x00\x01ftyp" + b"\xff" * 8,
        b"\x1aE\xdf\xa3\x00",
        b"RIFF0000AVI \xff",
        b"FLV\x01",
    ]:
        doc = doctwill.load_bytes("broken.pptx", movie_deck(damaged, shape("Kept") + recording(1)))
        assert doc.content.strip() == "Kept" and doc.metadata["media"][0]["duration_seconds"] is None


def odp():
    plugin = '<draw:frame draw:name="player"><draw:plugin draw:mime-type="application/vnd.sun.star.media" xlink:href="Pictures/4.png"/></draw:frame>'
    inline = f'<draw:plugin draw:mime-type="audio/wav"><office:binary-data>{base64.b64encode(tone()).decode()}</office:binary-data></draw:plugin>'
    return opendocument(
        "odp",
        f'<draw:page>{plugin}{inline}<presentation:sound xlink:href="https://example.invalid/audio.wav"/></draw:page>'
        f'<draw:page presentation:visibility="hidden">{plugin}</draw:page>',
        {4: tone()},
    )


def test_odp_plugin_sound_and_inline():
    placed, inline, external, hidden = doctwill.load_bytes("sound.odp", odp()).metadata["media"]
    assert placed["format"] == inline["format"] == "wav"
    assert placed["shape"] == "player" and placed["source"]["slide"] == 1
    assert external["linked"] and external["kind"] == "audio" and hidden == {"hidden": True}


def word_sound():
    drawing = '<w:drawing><wp:inline><wp:docPr id="6" name="Clip"/><a:audioFile r:link="r1"/></wp:inline></w:drawing>'
    content = (
        f'<w:document xmlns:w="{WORD}" xmlns:r="{OFFICE}" xmlns:a="{DRAWING}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">'
        f"<w:body><w:p><w:r><w:t>Introduction</w:t></w:r></w:p><w:p><w:r>{drawing}</w:r>"
        f"<w:r><w:rPr><w:vanish/></w:rPr>{drawing}</w:r></w:p></w:body></w:document>"
    )
    return package(
        "word/document.xml",
        "wordprocessingml.document",
        {"word/document.xml": content, "word/media/data": tone()},
        {"word/document.xml": [("r1", "audio", "media/data")]},
    )


def test_word_sound_at_its_paragraph():
    sound, hidden = doctwill.load_bytes("word.docx", word_sound()).metadata["media"]
    assert sound["source"] == {"type": "element", "element": 2} and sound["shape"] == "6"
    assert sound["format"] == "wav" and hidden == {"hidden": True}


@pytest.mark.parametrize(
    ("before", "after"),
    [
        (b'/audio"', b'/audi&#111;"'),  # an escape in the type
        (b'"rels/audio"', b"'rels/audio'"),
        (b"", b"\xef\xbb\xbf"),  # a byte order mark
    ],
)
def test_word_sound_whatever_its_relationship_looks_like(before, after):
    files = parts(word_sound())
    path = "word/_rels/document.xml.rels"
    links = files[path].replace(OFFICE.encode(), b"rels").replace(b'"media/', b'"/word/media/')
    assert before in links and b"/word/media/data" in links
    files[path] = links.replace(before, after, 1)
    sound, hidden = doctwill.load_bytes("word.docx", archive(files)).metadata["media"]
    assert sound["format"] == "wav" and hidden == {"hidden": True}


def test_a_folder_named_media_makes_no_picture_a_recording():
    files = parts(word_sound())
    path = "word/_rels/document.xml.rels"
    files[path] = files[path].replace(b'/audio"', b'/image"')
    assert b"media/data" in files[path]
    assert "media" not in doctwill.load_bytes("word.docx", archive(files)).metadata


def sheet_sound():
    pic = '<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="23" name="Clip"/><a:audioFile r:link="rId1"/></xdr:nvPicPr></xdr:pic>'
    data = workbook(
        "xlsx", [one_cell(7, 2, pic), two_cell((4, 1), (5, 2), pic)], {1: tone()}, rows=HIDDEN_ROWS
    )
    files = parts(data)
    path = "xl/drawings/_rels/drawing1.xml.rels"
    files[path] = files[path].replace(b'/image"', b'/audio"')
    return archive(files)


def test_sheet_sound_uses_the_anchor():
    sound, hidden = doctwill.load_bytes("sheet.xlsx", sheet_sound()).metadata["media"]
    assert (
        sound["source"] == {"type": "cell", "sheet": "Shown", "row": 8, "column": 3}
        and sound["shape"] == "23"
    )
    assert sound["format"] == "wav" and hidden == {"hidden": True}


CODECS = {
    "mp4": ("libx264", "aac"),
    "mov": ("libx264", "aac"),
    "3gp": ("mpeg4", "aac"),
    "avi": ("mpeg4", "mp3"),
    "wmv": ("wmv2", "wmav2"),
    "flv": ("flv", "mp3"),
    "webm": ("libvpx", "libopus"),
    "mpeg": ("mpeg1video", "mp2"),
}


def film(tmp_path, fmt="mp4", *, size="320x180", fps=25, duration=1, codec=None):
    if not shutil.which("ffmpeg"):
        pytest.skip("Generating films with sound requires the ffmpeg executable")
    path = tmp_path / f"test.{fmt}"
    video, audio = CODECS[fmt]
    subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            f"color=c=blue:size={size}:rate={fps},drawtext=text='Scene 42':fontcolor=white:fontsize=24:x=10:y=12",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440",
            "-t",
            str(duration),
            "-threads",
            "2",
            "-c:v",
            codec or video,
            "-c:a",
            audio,
            str(path),
        ],
        check=True,
        timeout=30,
    )
    return path.read_bytes()


@pytest.mark.parametrize("fmt", CODECS)
def test_generated_films_are_recognized_by_content(tmp_path, fmt):
    data = film(tmp_path, fmt)
    (clip,) = doctwill.load_bytes("films.pptx", movie_deck(data)).metadata["media"]
    assert clip["format"] == fmt and clip["kind"] == "video" and clip["bytes"] == len(data)
    assert (clip["width"], clip["height"]) == (320, 180)
    if fmt != "mpeg":  # A program stream has a clock, no file-level duration.
        assert 0.9 <= clip["duration_seconds"] <= 1.2


def python_deck(data):
    from pptx import Presentation
    from pptx.util import Inches

    pres = Presentation()
    for number in range(3):
        slide = pres.slides.add_slide(pres.slide_layouts[6])
        slide.shapes.add_textbox(0, 0, Inches(2), Inches(1)).text = f"Slide {number + 1}"
        slide.shapes.add_movie(io.BytesIO(data), 0, Inches(1), Inches(5), Inches(3), mime_type="video/mp4")
        if number == 2:
            slide._element.set("show", "0")
    result = io.BytesIO()
    pres.save(result)
    return result.getvalue()


def test_python_pptx_does_not_double_count_compatibility_references(tmp_path):
    data = film(tmp_path)
    doc = doctwill.load_bytes("presentation.pptx", python_deck(data))
    first, second, hidden = doc.metadata["media"]
    assert first["format"] == second["format"] == "mp4"
    assert first["source"]["slide"] == 1 and second["source"]["slide"] == 2
    assert hidden == {"hidden": True} and "Slide 3" not in doc.content
