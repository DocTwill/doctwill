"""All pictures of a file are collected first and then asked for together. The document is the one that asking at
each place gives, whatever the order in which the answers come back."""

import hashlib
import io
import threading
import time
import zipfile

import doctwill
import pytest
from doctwill.ocr import OCRAgent, OCRConfig
from doctwill.ocr.together import Gate, too_many
from test_ocr_objects import frame, opendocument, scan
from test_ocr_reading import page, scanned


def name(picture):
    """The words of a picture: a number of its own, so that an answer at a wrong place is seen."""
    return hashlib.sha256(picture).hexdigest()[:8]


ANSWER = "# Pump {0}\n\n| Hall | Flow |\n|---|---|\n| North | {0} |\n\nSource: plan {0}\n\n- a\n- b"


class One:
    """Asked for one picture after the other, as every recognizer was before."""

    provider, model = "stand-in", "words"

    def __init__(self, answer=lambda picture: {"text": ANSWER.format(name(picture)), "input_tokens": 7}):
        self.answer, self.seen, self.now, self.most, self.lock = answer, [], 0, 0, threading.Lock()

    def recognize(self, picture, neighbors):
        with self.lock:
            self.seen.append(picture)
            self.now += 1
            self.most = max(self.most, self.now)
        try:
            return self.answer(picture)
        finally:
            with self.lock:
                self.now -= 1


class Many(One):
    max_concurrency = 8

    def __init__(self, *answer):
        super().__init__(*answer)
        given = self.answer

        def late(picture):
            # The later a picture comes, the sooner its answer is there.
            time.sleep(max(0.0, 0.05 - 0.004 * len(self.seen)))
            return given(picture)

        self.answer = late


def docx(pictures, end=""):
    w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    a = "http://schemas.openxmlformats.org/drawingml/2006"
    pic = f"{a}/picture"
    kind = "http://schemas.openxmlformats.org/package/2006"
    words = "".join(
        f'<w:p><w:r><w:t>Before {i}</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:inline><wp:extent cx="3000000" cy="1200000"/>'
        f'<wp:docPr id="{i + 1}" name="p"/><a:graphic><a:graphicData uri="{pic}"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="p"/>'
        f'<pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="i{i}"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData>'
        "</a:graphic></wp:inline></w:drawing></w:r></w:p>"
        for i in range(len(pictures))
    )
    words += f"<w:p><w:r><w:t>{end}</w:t></w:r></w:p>"
    links = "".join(
        f'<Relationship Id="i{i}" Type="{r}/image" Target="media/{i}.png"/>' for i in range(len(pictures))
    )
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as z:
        z.writestr(
            "[Content_Types].xml",
            f'<Types xmlns="{kind}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>'
            '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>',
        )
        z.writestr(
            "_rels/.rels",
            f'<Relationships xmlns="{kind}/relationships"><Relationship Id="d" Type="{r}/officeDocument" Target="word/document.xml"/></Relationships>',
        )
        z.writestr(
            "word/_rels/document.xml.rels",
            f'<Relationships xmlns="{kind}/relationships">{links}</Relationships>',
        )
        z.writestr(
            "word/document.xml",
            f'<w:document xmlns:w="{w}" xmlns:r="{r}" xmlns:a="{a}/main" xmlns:pic="{pic}" '
            f'xmlns:wp="{a}/wordprocessingDrawing"><w:body>{words}</w:body></w:document>',
        )
        for i, picture in enumerate(pictures):
            z.writestr(f"word/media/{i}.png", picture)
    return data.getvalue()


def files():
    shown = [scan(f"FIGURE {i}") for i in range(5)]
    twice = [*shown[:3], shown[1]]
    body = "".join(f"<text:p>Before {i}{frame(f'Pictures/{i}.png')}</text:p>" for i, _ in enumerate(twice))
    return {
        "file.docx": docx(twice),
        "file.odt": opendocument("odt", body, {f"Pictures/{i}.png": p for i, p in enumerate(twice)}),
        "file.pdf": scanned([page(f"PAGE {n}") for n in range(1, 7)]),
        "file.png": shown[0],
    }


@pytest.fixture(scope="module")
def made():
    return files()


def everything(path, reader):
    records = [r for d in doctwill.ingest(path, ocr=reader) for r in d.records()]
    return doctwill.load(path, ocr=reader).to_dict(), doctwill.convert(path, ocr=reader), records


@pytest.mark.parametrize("kind", ["docx", "odt", "pdf", "png"])
def test_the_document_is_the_same_as_when_each_picture_is_asked_for_at_its_place(made, kind, tmp_path):
    path = tmp_path / f"file.{kind}"
    path.write_bytes(made[path.name])
    one, many = One(), Many()
    first, second = everything(path, one), everything(path, many)
    assert first == second
    assert sorted(one.seen) == sorted(many.seen) and one.most == 1
    if kind != "png":
        assert many.most > 1
        assert first[0]["metadata"]["token_usage"]["input_tokens"] == 7 * first[0]["metadata"]["ocr"]["calls"]


def test_no_picture_is_asked_for_before_the_file_is_through():
    """A file that fails behind its pictures costs nothing."""
    data = docx([scan(f"FIGURE {i}") for i in range(3)], end="too long " * 200)
    one, many = One(), Many()
    for reader in (one, many):
        with pytest.raises(doctwill.LimitError):
            doctwill.load_bytes("file.docx", data, ocr=reader, max_output_bytes=1500)
    assert len(one.seen) == 3 and many.seen == []


def test_a_file_without_pictures_is_read_once():
    reader = Many()
    text = doctwill.load_bytes("a.md", b"# A\n\nb", ocr=reader).to_dict()
    assert text["content"].startswith("# A") and reader.seen == [] and text["metadata"]["ocr"]["calls"] == 0


def test_a_failure_stays_with_its_picture(made):
    bad = {name(p) for p in Many_seen(made)[1:3]}

    def answer(picture):
        if name(picture) in bad:
            raise ValueError("private request data")
        return ANSWER.format(name(picture))

    first, second = (
        doctwill.load_bytes("file.pdf", made["file.pdf"], ocr=r(answer)).to_dict() for r in (One, Many)
    )
    assert first == second
    assert [r["status"] for r in second["readings"]] == ["read", "failed", "failed", "read", "read", "read"]
    assert second["readings"][1]["reason"] == "the OCR provider raised ValueError"


def Many_seen(made):
    reader = One()
    doctwill.load_bytes("file.pdf", made["file.pdf"], ocr=reader)
    return reader.seen


class Wrong(Exception):
    setting = True


def test_a_wrong_setting_ends_the_read_after_the_calls_that_were_under_way(made):
    pages = scanned([page(f"PAGE {n}") for n in range(1, 31)])

    def answer(picture):
        time.sleep(0.02)
        raise Wrong("The key is not known.")

    reader = Many(answer)
    with pytest.raises(ValueError, match="The key is not known"):
        doctwill.load_bytes("file.pdf", pages, ocr=reader)
    assert len(reader.seen) <= Many.max_concurrency
    # After answers that were paid for, the document stands and names the others. The calls are those
    # that were made.
    left = threading.Semaphore(3)

    def some(picture):
        if left.acquire(blocking=False):
            return "words"
        raise Wrong("The key is not known.")

    reader = Many(some)
    doc = doctwill.load_bytes("file.pdf", pages, ocr=reader).to_dict()
    assert doc["metadata"]["ocr"]["calls"] == len(reader.seen) <= 3 + 2 * Many.max_concurrency
    states = [r["status"] for r in doc["readings"]]
    assert states.count("read") == 3 and states.count("failed") == 27
    assert {r["reason"] for r in doc["readings"] if r["status"] == "failed"} == {"The key is not known."}


@pytest.mark.parametrize("kind", [KeyboardInterrupt, SystemExit])
def test_a_provider_can_end_the_read(made, kind):
    error = kind("stop")

    def answer(picture):
        raise error

    with pytest.raises(kind) as raised:
        doctwill.load_bytes("file.pdf", made["file.pdf"], ocr=Many(answer))
    assert raised.value is error


def test_answers_out_of_the_cache_are_not_asked_for_again(made, tmp_path):
    class Known(Many):
        cache_key = "stand-in words"

    first, second = Known(), Known()
    docs = [
        doctwill.Loader(ocr=r, cache_dir=tmp_path / "cache", max_output_bytes=limit).load_bytes(
            "file.pdf", made["file.pdf"]
        )
        for r, limit in ((first, 10_000_000), (second, 9_999_999))
    ]
    assert len(first.seen) == 6 and second.seen == []
    a, b = (d.to_dict() for d in docs)
    assert a["content"] == b["content"] and a["readings"] == b["readings"]
    assert (a["metadata"]["ocr"]["calls"], a["metadata"]["ocr"]["cached"]) == (6, 0)
    assert (b["metadata"]["ocr"]["calls"], b["metadata"]["ocr"]["cached"]) == (0, 6)


def test_a_recognizer_can_take_the_list_itself(made):
    class List(One):
        def recognize_many(self, pictures, neighbors):
            self.lists = [*getattr(self, "lists", []), len(pictures)]
            return [self.recognize(p, n) for p, n in zip(pictures, neighbors, strict=True)]

    reader = List()
    doc = doctwill.load_bytes("file.pdf", made["file.pdf"], ocr=reader).to_dict()
    assert (
        reader.lists == [6] and doc == doctwill.load_bytes("file.pdf", made["file.pdf"], ocr=One()).to_dict()
    )


class Chat:
    """A chat model that counts how many of its calls are under way."""

    def __init__(self, refuse=0, error=None):
        self.lock, self.now, self.most, self.calls, self.refuse, self.error = (
            threading.Lock(),
            0,
            0,
            0,
            refuse,
            error,
        )

    def invoke(self, prompt):
        with self.lock:
            self.calls += 1
            self.now += 1
            self.most = max(self.most, self.now)
            refused, self.refuse = self.refuse > 0, self.refuse - 1
        time.sleep(0.02)
        with self.lock:
            self.now -= 1
        if refused:
            raise self.error
        return '{"text": "words", "status": "ok"}'


def test_one_number_holds_for_all_files_of_an_agent(made, tmp_path):
    for n in range(4):
        (tmp_path / f"{n}.pdf").write_bytes(scanned([page(f"{n} PAGE {i}") for i in range(8)]))
    chat = Chat()
    agent = OCRAgent(chat, model_id="chat", config=OCRConfig(max_concurrency=5))
    read = list(doctwill.convert_all(tmp_path, ocr=agent, workers=4))
    assert len(read) == 4 and chat.calls == 32 and 2 <= chat.most <= 5
    # A chat model of the caller is called again only after it has answered.
    alone = Chat()
    doctwill.load_bytes("file.pdf", made["file.pdf"], ocr=OCRAgent(alone, model_id="chat"))
    assert alone.calls == 6 and alone.most == 1


class Refused(Exception):
    def __init__(self, seconds=None, message="Too many requests"):
        super().__init__(message)
        self.status_code = 429
        self.response = type("R", (), {"headers": {} if seconds is None else {"retry-after": str(seconds)}})()


def test_too_many_calls_halve_the_number_and_lose_no_picture(made):
    pytest.importorskip("langchain_core")
    chat = Chat(refuse=5, error=Refused(0.05))
    agent = OCRAgent(chat, model_id="chat", config=OCRConfig(max_concurrency=8))
    pages = scanned([page(f"PAGE {n}") for n in range(1, 17)])
    doc = doctwill.load_bytes("file.pdf", pages, ocr=agent).to_dict()
    assert [r["status"] for r in doc["readings"]] == ["read"] * 16
    assert chat.calls == 21 and agent._gate.now in (1, 2, 4)


def test_the_gate_waits_as_long_as_the_server_says_and_grows_again(monkeypatch):
    clock = [1000.0]
    monkeypatch.setattr("doctwill.ocr.together.time.monotonic", lambda: clock[0])
    gate = Gate(16)
    with gate as first, gate as second:
        gate.slower(first, 5)
        gate.slower(second, 5)  # both were under way together
        assert gate.now == 8 and gate._not_before == 1005
    clock[0] = 1005
    with gate as third:
        gate.slower(third, 0)
        assert gate.now == 4
    clock[0] = 1100
    with gate:
        assert gate.now == 8


@pytest.mark.parametrize(
    "error,turn,seconds",
    [
        (Refused(7), 0, 7),
        (Refused(), 3, 8),
        (Refused(3600), 0, None),
        (Refused(message="429 You exceeded your quota. retry_delay {\n  seconds: 34\n}"), 0, 34),
        (Refused(message="Error code: 429 - {'code': 'insufficient_quota'}"), 0, None),
        (ValueError("no"), 0, None),
    ],
)
def test_what_a_refusal_says_about_the_wait(error, turn, seconds):
    assert too_many(error, turn) == seconds


def test_the_words_of_a_figure_stand_where_it_does_on_the_page():
    fitz = pytest.importorskip("pymupdf")
    doc = fitz.open()
    sheet = doc.new_page(width=400, height=600)
    sheet.insert_text(
        (50, 60), "The text of the page goes on for some lines, so that nobody takes it for a scan."
    )
    sheet.insert_image(fitz.Rect(50, 200, 350, 314), stream=scan("FIGURE"))
    read = doctwill.load_bytes("a.pdf", doc.tobytes(), ocr=One()).to_dict()
    boxes = read["metadata"]["block_boxes"]
    (reading,) = read["readings"]
    for block in range(reading["start_block"], reading["end_block"]):
        assert boxes[str(block)] == pytest.approx([50, 200, 350, 314], abs=1)


def test_all_pieces_of_a_picture_count_when_one_of_them_is_refused():
    """A long picture goes in several pieces. They are under way together, so each one was paid for."""
    image = pytest.importorskip("PIL.Image")
    draw = pytest.importorskip("PIL.ImageDraw")
    font = pytest.importorskip("PIL.ImageFont")
    long = image.new("RGB", (700, 9000), "white")
    for i in range(200):
        draw.Draw(long).text(
            (20, 20 + 44 * i), f"line {i} of the list", fill="black", font=font.load_default(size=26)
        )
    data = io.BytesIO()
    long.save(data, "PNG")

    class Compatible(Many):
        picture_profile = "openai-compatible"

    reader = Compatible(
        lambda picture: {"text": "words", "refused": True, "input_tokens": 5, "output_tokens": 1}
    )
    doc = doctwill.load_bytes("long.png", data.getvalue(), ocr=reader).to_dict()
    assert len(reader.seen) > 1 and doc["readings"][0]["status"] == "refused"
    assert doc["metadata"]["ocr"]["calls"] == len(reader.seen)
    assert doc["metadata"]["token_usage"]["input_tokens"] == 5 * len(reader.seen)


@pytest.mark.parametrize("workers", [1, 4])
def test_a_provider_can_end_a_batch(made, tmp_path, workers):
    """The calls that are under way end by themselves. No further file and no further picture is begun."""
    paths = []
    for n in range(12):
        paths.append(tmp_path / f"{n}.pdf")
        paths[-1].write_bytes(scanned([page(f"{n} PAGE {i}") for i in range(12)]))
    error, count, lock = KeyboardInterrupt("stop"), [0], threading.Lock()

    def answer(picture):
        with lock:
            count[0] += 1
            last = count[0] == 10
        time.sleep(0.02)
        if last:
            raise error
        return "words"

    reader = Many(answer)
    with pytest.raises(KeyboardInterrupt) as raised:
        list(doctwill.convert_all(paths, ocr=reader, workers=workers))
    assert raised.value is error
    asked = len(reader.seen)
    assert asked < 10 + 2 * workers * Many.max_concurrency
    time.sleep(0.3)
    assert len(reader.seen) <= asked + workers * Many.max_concurrency
