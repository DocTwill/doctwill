"""The hand-over to the public benchmarks, on made-up answers: python -m pytest benchmarks/independent/test_public_benchmarks.py"""

import hashlib
import importlib.util
import json
import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))


def module(name):
    spec = importlib.util.spec_from_file_location(name, HERE / f"{name}.py")
    found = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(found)
    return found


bench = module("parsebench2")
worker = module("public_worker")


@pytest.mark.parametrize(
    ("rotation", "expected"),
    [
        (0, (0.1, 0.1, 0.2, 0.05)),
        (90, (0.85, 0.1, 0.05, 0.2)),
        (180, (0.7, 0.85, 0.2, 0.05)),
        (270, (0.1, 0.7, 0.05, 0.2)),
    ],
)
def test_a_box_turns_with_its_page(rotation, expected):
    assert bench.turned([10, 20, 30, 30], 100, 200, rotation) == pytest.approx(expected)


def test_rows_of_one_table_are_one_piece_and_two_tables_stay_apart():
    first, second = "| a | ü |\n| --- | --- |\n| 1 | 2 |", "| b |\n| --- |\n| 3 |"
    content = f"# Übersicht\n\n{first}\n\n{second}"
    raw = content.encode()
    blocks, at = [{"kind": "heading", "start": 0, "end": len("# Übersicht".encode())}], 0
    for table in (first, second):
        at = raw.index(table.encode())
        head = at + table.encode().index(b"\n| ", table.encode().index(b"---"))
        blocks.append({"kind": "table_header", "start": at, "end": head})
        blocks.append({"kind": "table_row", "start": head + 1, "end": at + len(table.encode())})
    found = worker.doctwill_blocks(content, blocks, {"0": [1, 2, 3, 4], "1": [5, 5, 9, 9], "2": [5, 5, 9, 9]})
    assert [f["kind"] for f in found] == ["heading", "table", "table"]
    assert [f["text"] for f in found] == ["# Übersicht", first, second]
    assert [f["box"] for f in found] == [[1, 2, 3, 4], [5, 5, 9, 9], None]


def test_pieces_of_both_readers_land_on_the_same_place():
    frame = [(30, 40, 230, 440, 90)]  # a page of 200 by 400, cropped out of a larger one and turned
    ours = {
        "blocks": [
            {"kind": "text", "text": "- a", "box": [10, 20, 60, 40]},
            {"kind": "text", "text": "b", "box": None},
        ]
    }
    theirs = {"elements": [{"kind": "list_item", "text": "a", "page": 1, "box": [40, 400, 90, 420]}]}
    (a,), (b,) = bench.pieces("doctwill", ours, frame), bench.pieces("xberg", theirs, frame)
    assert a[:3] == (1, "List-item", "- a") and b[:3] == (1, "List-item", "a")
    assert a[3] == pytest.approx(b[3])
    assert a[3] == pytest.approx((360 / 400, 10 / 200, 20 / 400, 50 / 200))


def test_the_four_means_are_read_wherever_they_stand(tmp_path):
    found = module("opendataloader_bench")
    path = tmp_path / "evaluation.json"
    path.write_text(json.dumps({"metrics": {"score": dict.fromkeys(found.MEANS, 0.5)}, "documents": []}))
    assert found.means(path) == dict.fromkeys(found.MEANS, 0.5)


office = module("office_comprehension")


class Words:
    """A tokenizer that counts words, for the cut."""

    def encode(self, text, add_special_tokens):
        import re

        found = list(re.finditer(r"\S+", text))
        return type("Found", (), {"ids": found, "offsets": [m.span() for m in found]})


def test_every_text_is_cut_at_the_same_number_of_tokens_and_at_the_end_of_a_line():
    text = "\n".join("one two three" for _ in range(100))
    assert office.cut(text, Words(), limit=300) == (text, False, 300)
    short, was_cut, tokens = office.cut(text, Words(), limit=200)
    assert was_cut and tokens == 200
    assert short == "\n".join("one two three" for _ in range(66)) + office.OMITTED
    assert office.cut("a b", Words(), more=True) == (
        "a b" + office.OMITTED,
        True,
        2,
    )  # Tika broke off by itself


def test_only_the_named_parts_of_the_makers_program_are_loaded(tmp_path):
    path = tmp_path / "theirs.py"
    path.write_text(
        "import no_such_package\nWORDS = 'a'\nraise SystemExit\ndef twice(x: Nothing) -> No:\n    return WORDS + x\n"
    )
    assert office.makers(path, "WORDS", "twice").twice("b") == "ab"


class Server:
    """A model that answers with the last word, and counts how often it is asked."""

    def __init__(self):
        self.asked = 0

    def ask(self, messages):
        self.asked += 1
        return {"text": messages[-1]["content"].split()[-1], "finish": "stop"}


def test_a_second_start_goes_on_behind_the_last_whole_answer(tmp_path):
    path, server = tmp_path / "answers.jsonl", Server()
    tasks = [{"id": f"v{i}", "prompt": f"say {i}"} for i in range(5)]
    office.send(tasks[:3], path, server, office.as_messages)
    with open(path, "a") as f:
        f.write('{"id": "v3", "te')  # the machine stopped in the middle of a line
    found = office.send(tasks, path, server, office.as_messages, parallel=2)
    assert [found[t["id"]]["text"] for t in tasks] == list("01234")
    assert server.asked == 5 and len(office.rows(path)) == 5


def test_equal_requests_for_the_judge_are_one_and_name_no_reader():
    a, b = office.verdict_task("the same words"), office.verdict_task("the same words")
    assert a == b and set(a) == {"id", "prompt"} and a["id"] != office.verdict_task("others")["id"]


def test_the_interval_of_a_difference_is_narrow_when_readers_fail_on_the_same_files():
    asked = {str(i): {"format": "Word", "file": str(i // 2)} for i in range(200)}
    met = {("doctwill", k): [int(k) % 4 < 2] for k in asked}
    met |= {("tika", k): [int(k) % 4 < 2 and int(k) > 9] for k in asked}
    found = office.intervals(asked, met, ["doctwill", "tika"], draws=500)["Word"]
    low, high = found["tika"]["own"]
    assert low < 47 < high and high - low > 15
    gap, low, high = found["tika"]["gap"]
    assert gap == pytest.approx(3) and 0 <= low < 3 < high < 8


def test_each_text_of_doctwill_gets_its_own_lead():
    asked = {str(i): {"format": "Word", "file": str(i // 2)} for i in range(200)}
    met = {("doctwill", k): [int(k) % 4 < 2] for k in asked}
    met |= {("doctwill-ingest", k): [int(k) % 5 < 2] for k in asked}
    found = office.intervals(asked, met, ["doctwill", "doctwill-ingest"], draws=200)["Word"]
    lead, low, high = found["doctwill-ingest"]["gap"]
    assert lead == pytest.approx(10) and low < 10 < high
    assert found["doctwill"]["gap_ingest"] == pytest.approx((-lead, -high, -low))
    assert found["doctwill"]["gap"] == (0, 0, 0)


def test_pages_of_one_document_are_drawn_together():
    pytest.importorskip("numpy")
    found = module("public_intervals")
    names = {
        "SERFF_CA_random_pages 1_page2526": "SERFF_CA_random_pages 1",
        "2025-annual-report_page46": "2025-annual-report",
        "1a458e0324657e28_p16": "1a458e0324657e28",
        "ppt4-2026-08-14_page1": "ppt4-2026-08-14",
        "report_p10_page1": "report",
        "filled__australia--03_Form80--p14__typed": "filled__australia--03_Form80",
        "text_multicolumns__2col": "text_multicolumns__2col",
        "dense_table_238": "dense_table_238",
    }
    assert {n: found.document(n) for n in names} == names


def test_a_draw_takes_whole_documents_and_leaves_out_what_the_benchmark_does_not_count():
    np = pytest.importorskip("numpy")
    found = module("public_intervals")
    times = found.drawn(["a", "a", "b", "c"], np.random.default_rng(1))
    assert (times[:, 0] == times[:, 1]).all() and (times[:, 1:].sum(axis=1) == 3).all()
    values = np.array([1.0, np.nan, 0.0, 0.5])
    assert found.means(values) == pytest.approx(0.5)
    assert found.means(values, np.array([[2, 2, 1, 0]], dtype=np.float32)) == pytest.approx(2 / 3)


def test_an_office_file_is_kept_only_with_our_checksum(tmp_path, monkeypatch):
    files, asked = module("office_files"), []
    monkeypatch.setattr(files, "PAUSE", 0)

    def download(url, path):
        asked.append(url)
        path.write_bytes(url.rsplit("/", 1)[-1].encode())
        return "gone" not in url, "HTTP 404" if "gone" in url else None

    row = {"file": "a.docx", "sha256": hashlib.sha256(b"ours").hexdigest(), "archived": ""}
    for _ in range(2):
        assert files.fetch(row, "https://x/ours", download, tmp_path) is None
    assert asked == ["https://x/ours"]  # a file that is there is only checked
    assert "checksum" in files.fetch(row | {"file": "b.docx"}, "https://x/newer", download, tmp_path)
    assert files.fetch(row | {"file": "c.docx"}, "https://x/gone", download, tmp_path) == "HTTP 404"
    archived = row | {"file": "d.docx", "archived": "20250101000000"}
    assert files.fetch(archived, "https://x/ours", download, tmp_path) is None
    assert asked[-1] == "https://web.archive.org/web/20250101000000id_/https://x/ours"
    assert sorted(p.name for p in tmp_path.iterdir()) == ["a.docx", "d.docx"]


def test_every_page_with_a_table_has_one_kind_of_fault():
    faults = module("public_faults")
    head = "<tr><th>Region</th><th>Sales</th></tr>"
    body = [f"<tr><td>Town {i}</td><td>{100 + i}</td></tr>" for i in range(9)]
    reference = f"<table>{head}{''.join(body)}</table>"
    plain = "Region Sales " + " ".join(f"Town {i} {100 + i}" for i in range(9))
    cut = f"<table>{head}{body[0]}</table>" + " ".join(f"Town {i} {100 + i}" for i in range(1, 9))
    joined = f"<table>{head}<tr><td>{' '.join(f'Town {i}' for i in range(9))}</td><td>{' '.join(str(100 + i) for i in range(9))}</td></tr></table>"

    def kind(points, text, characters=500, codes=0.0):
        return faults.kind(points, text, reference, characters, codes)

    assert kind(0.0, "", characters=3) == "no text layer"
    assert kind(0.0, "", codes=faults.nameless("(cid:12)(cid:7) ab")) == "letters without name"
    assert kind(0.0, plain) == "no table"
    assert kind(0.1, cut) == "part as text"
    assert kind(0.1, joined) == "rows joined"
    assert kind(0.4, reference) == "other fault"
    assert kind(0.8, reference) == "small fault"
    assert kind(1.0, reference) == "right"


def test_excel_is_counted_again_as_workbooks_and_csv_files():
    kinds = [office.part_of("Excel", name) for name in ("a.xlsx", "b/c.XLSM", "d.CSV")]
    assert kinds == ["Excel workbooks", "Excel workbooks", "Excel, CSV files"]
    assert office.part_of("Word", "a.docx") is None
