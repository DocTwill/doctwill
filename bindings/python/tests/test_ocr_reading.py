"""How a picture is read: what its answer keeps, when its reading stops, and what is paid for.

Every file is built here. The recognizers are stand-ins in this process that count their calls:
nothing leaves it.
"""

import io
import zlib

import doctwill
import pytest
from doctwill.ocr import OCRSettingError


def page(text, size=(420, 160), ink="black", paper="white", lines=1):
    image = pytest.importorskip("PIL.Image")
    draw = pytest.importorskip("PIL.ImageDraw")
    font = pytest.importorskip("PIL.ImageFont")
    picture = image.new("RGB", size, paper)
    pen = draw.Draw(picture)
    for n in range(lines):
        pen.text(
            (20, 50 + 290 * n),
            f"{text} {n + 1}" if lines > 1 else text,
            fill=ink,
            font=font.load_default(size=32),
        )
    return picture


def png(picture):
    out = io.BytesIO()
    picture.save(out, format="PNG")
    return out.getvalue()


class Reader:
    """Answers each call with `answer(number of the call)`, and counts the calls."""

    provider = "stand-in"
    model = "counted"

    def __init__(self, answer=None, profile=None, markdown=False):
        self.calls = 0
        self.answer = answer or (lambda n: {"text": f"PAGE {n}", "confidence": 95.0})
        self.markdown = markdown
        if profile:
            self.picture_profile = profile

    def recognize(self, picture, neighbors):
        self.calls += 1
        return self.answer(self.calls)


def stream(entries, data):
    return b"<<" + entries.encode() + b"/Length %d>>stream\n" % len(data) + data + b"\nendstream"


def document(objects):
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for n, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += (
            b"%d 0 obj\n" % n + (body if isinstance(body, bytes) else body.encode("latin-1")) + b"\nendobj\n"
        )
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    for offset in offsets:
        out += b"%010d 00000 n \n" % offset
    out += b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, start)
    return bytes(out)


def scanned(pictures):
    """A PDF with one page for each picture, the picture filling its page as a scanner stores it."""
    objects = ["<</Type/Catalog/Pages 2 0 R>>", ""]
    kids = []
    for picture in pictures:
        w, h = picture.size
        n = len(objects) + 1
        kids.append(f"{n} 0 R")
        objects.append(
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 {w} {h}]/Contents {n + 1} 0 R"
            f"/Resources<</XObject<</I {n + 2} 0 R>>>>>>"
        )
        objects.append(stream("", f"q {w} 0 0 {h} 0 0 cm /I Do Q".encode()))
        objects.append(
            stream(
                f"/Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace/DeviceRGB/BitsPerComponent 8"
                "/Filter/FlateDecode",
                zlib.compress(picture.convert("RGB").tobytes()),
            )
        )
    objects[1] = f"<</Type/Pages/Kids[{' '.join(kids)}]/Count {len(pictures)}>>"
    return document(objects)


# What an answer keeps


def test_joiners_stay_in_the_words_they_spell():
    # A Persian word with its zero-width non-joiner, a Malayalam word whose last letter takes its
    # old chillu form through a zero-width joiner, and an emoji sequence held together by one.
    words = "می\u200cخواهم അവന്\u200d 👩\u200d💻"
    # Marks that belong to no spelling: zero-width space, word joiner, byte-order mark, soft hyphen.
    noise = "\u200bمی\u200cخواهم\u2060 അവ\u00adന്\u200d \ufeff👩\u200d💻"
    reader = Reader(lambda n: {"text": noise, "confidence": 95.0})
    doc = doctwill.load_bytes("scan.png", png(page("WORDS")), ocr=reader)
    assert doc.content == words


def test_bold_words_and_line_ends_in_the_cells_of_an_answer_are_no_signs_of_the_text():
    # So a hosted model wrote a table that it read in a picture.
    answer = (
        "| Variables | 0 months | *p* value |\n| --- | ---: | ---: |\n"
        "| **Asthma score** (mean±SD) | 17.36 ± 5.16 | $p=0.002$ |\n"
        "| **Lung function**<br>PEFR (l/min),<br>(mean±SD) | 297 ± 107 | 0.031** |"
    )
    reader = Reader(lambda n: {"text": answer}, markdown=True)
    doc = doctwill.load_bytes("scan.png", png(page("TABLE")), ocr=reader, include_table_cells=True)
    assert "| Asthma score (mean±SD) | 17.36 ± 5.16 | $p=0.002$ |" in doc.content
    assert "| Lung function<br>PEFR (l/min),<br>(mean±SD) | 297 ± 107 |" in doc.content
    (table,) = doc.to_dict()["tables"]
    assert table["headers"] == ["Variables", "0 months", "p value"]
    texts = [cell["text"] for cell in table["cells"] if cell["row"] > 1]
    assert texts == [
        "Asthma score (mean±SD)",
        "17.36 ± 5.16",
        "$p=0.002$",
        "Lung function\nPEFR (l/min),\n(mean±SD)",
        "297 ± 107",
        "0.031**",
    ]


# When a reading stops


def test_a_refused_cut_or_unsure_piece_ends_the_reading_of_its_picture():
    tall = png(page("LINE", size=(1000, 9000), lines=30))
    # The picture is long, so this reader's limits cut it into pieces.
    whole = Reader(lambda n: {"text": f"LINE {n}", "confidence": 95.0}, profile="openai-compatible")
    d = doctwill.load_bytes("tall.png", tall, ocr=whole).to_dict()
    assert whole.calls > 1 and len(d["readings"][0]["sent"]) == whole.calls
    answers = {
        "refused": {"text": "", "refused": True},
        "cut": {"text": "LINE 1", "cut": True},
        "low_confidence": {"text": "LINE 1", "confidence": 10.0},
    }
    for status, answer in answers.items():
        reader = Reader(lambda n, answer=answer: answer, profile="openai-compatible")
        doc = doctwill.load_bytes("tall.png", tall, ocr=reader)
        (reading,) = doc.to_dict()["readings"]
        # The whole picture is refused, cut or withheld at its first such piece: no further piece is paid for.
        assert (reader.calls, reading["status"], len(reading["sent"])) == (1, status, 1)
        assert doc.content == "" and doc.metadata["ocr"]["calls"] == 1


REJECTED = "The stand-in API refused the credentials (401): check the key."


def test_a_rejection_after_answers_keeps_the_pages_already_read():
    pages = scanned([page(f"PAGE {n}") for n in range(1, 5)])

    def answer(n):
        if n == 3:
            raise OCRSettingError(REJECTED)
        return {"text": f"PAGE {n}", "confidence": 95.0, "input_tokens": 100, "output_tokens": 10}

    reader = Reader(answer)
    doc = doctwill.load_bytes("pages.pdf", pages, ocr=reader)
    d = doc.to_dict()
    # Pages 1 and 2 were paid for and stay; page 3 is named with the sentence, and page 4 is never sent.
    assert reader.calls == 3
    assert [(r["source"]["page"], r["status"], r.get("reason")) for r in d["readings"]] == [
        (1, "read", None),
        (2, "read", None),
        (3, "failed", REJECTED),
        (4, "failed", REJECTED),
    ]
    assert [doc.content[b["start"] : b["end"]] for b in d["blocks"]] == ["PAGE 1", "PAGE 2"]
    assert doc.metadata["token_usage"] == {"input_tokens": 200, "output_tokens": 20, "total_tokens": 220}
    assert doc.metadata["ocr"]["calls"] == 3 and doc.metadata["incomplete"]
    assert any("page 3" in w and "page 4" in w and REJECTED in w for w in doc.warnings), doc.warnings

    # Rejected before any answer, the read stops with the sentence: nothing was paid for yet.
    def reject(n):
        raise OCRSettingError(REJECTED)

    first = Reader(reject)
    with pytest.raises(ValueError, match="refused the credentials"):
        doctwill.load_bytes("pages.pdf", pages, ocr=first)
    assert first.calls == 1


# Which pictures are sent


def test_a_faint_picture_is_sent_and_only_a_picture_of_one_shade_is_not():
    # Words a shade lighter than a black ground, as a PDF picture shows when its shape is in its mask.
    faint = Reader(lambda n: {"text": "FAINT WORDS", "confidence": 95.0})
    doc = doctwill.load_bytes(
        "faint.png", png(page("FAINT WORDS", ink=(6, 6, 6), paper=(0, 0, 0))), ocr=faint
    )
    assert faint.calls == 1 and doc.content == "FAINT WORDS"
    plain = Reader()
    doc = doctwill.load_bytes("plain.png", png(page("", paper=(120, 120, 120))), ocr=plain)
    (reading,) = doc.to_dict()["readings"]
    assert plain.calls == 0 and (reading["status"], reading["reason"]) == (
        "no_text",
        "Not sent: it has one shade.",
    )


# Bounds


def test_one_broken_picture_drawn_a_hundred_thousand_times_makes_bounded_readings():
    drawings = b"BT /F 12 Tf 20 700 Td (Pump list) Tj ET\n" + b"q 2 0 0 1 10 10 cm /I Do Q\n" * 100_000
    data = document(
        [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            (
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
                "/Resources<</XObject<</I 5 0 R>>/Font<</F 6 0 R>>>>>>"
            ),
            stream("/Filter/FlateDecode", zlib.compress(drawings)),
            stream(
                "/Type/XObject/Subtype/Image/Width 64/Height 32/ColorSpace/DeviceRGB/BitsPerComponent 8"
                "/Filter/DCTDecode",
                b"not a picture",
            ),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        ]
    )
    reader = Reader()
    doc = doctwill.load_bytes("drawn.pdf", data, ocr=reader, max_entries=50)
    readings = doc.to_dict()["readings"]
    assert reader.calls == 0 and "Pump list" in doc.content
    assert len(readings) == 50 and {(r["status"], r["reason"]) for r in readings} == {
        ("failed", "page image decode failed")
    }
    assert "99950 more pictures were not read: a document reads at most 50 (max_entries)." in doc.warnings


# Where the text of a page stands


def test_every_block_of_a_page_read_by_ocr_has_the_page_box():
    answer = "# Report\n\nFirst paragraph\n\nSecond paragraph"
    reader = Reader(lambda n: {"text": answer, "confidence": 95.0}, markdown=True)
    doc = doctwill.load_bytes("report.pdf", scanned([page("REPORT")]), ocr=reader)
    d = doc.to_dict()
    assert [b["kind"] for b in d["blocks"]] == ["heading", "text", "text"]
    assert all(b["reading"] == 0 for b in d["blocks"])
    assert doc.metadata["block_boxes"] == {str(i): [0.0, 0.0, 420.0, 160.0] for i in range(3)}
