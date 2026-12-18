"""Generated checks, no reader installations or corpus required."""

from __future__ import annotations

import csv
import io
import os
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

import pytest

from . import cases, isolate, reader, report, run, samples, wrap


def test_cases_are_bound_to_bytes(tmp_path):
    original = b"A\n"
    key = cases.store(tmp_path, original)
    assert cases.fetch(tmp_path, key) == original
    (tmp_path / "cache" / key).write_bytes(b"B\n")
    with pytest.raises(ValueError, match="digest"):
        cases.fetch(tmp_path, key)
    with pytest.raises(ValueError, match="invalid"):
        cases.fetch(tmp_path, "../local")
    one = cases.case(tmp_path, "wrap", "example", "txt", b"C", "good", b"C")
    with pytest.raises(ValueError, match="duplicate"):
        cases.write(tmp_path, [one, one])


def test_repeats_errors_and_warnings():
    original = "青空 tea tea"
    words = run.tokens(original)
    base = original, words, run.Counter(words)
    assert words == ["青", "空", "tea", "tea"]
    row = {"source": "wrap", "status": "ok", "warnings": 1, "incomplete": False}
    run.compare(row, "青空 tea coffee", base)
    assert row["loss"] == "silent"
    assert (row["expected"], row["kept"], row["novel"]) == (4, 3, 1)
    assert (row["intact"], row["saved"]) == (4, 3)
    row = {"source": "damage", "status": "ok", "incomplete": True}
    run.compare(row, "tea", base, run.Counter(["tea", "tea", "coffee"]))
    assert (row["loss"], row["intact"], row["saved"]) == ("told", 2, 1)
    row = {"source": "damage", "status": "error"}
    run.compare(row, "", base)
    assert row["loss"] == "error"
    row = {"source": "damage", "status": "unsupported"}
    run.compare(row, "", base)
    assert row["loss"] == "unsupported" and report.how(row) == "refused"
    row = {"source": "damage", "status": "ok"}
    run.compare(row, "tea", None)
    assert "loss" not in row and "expected" not in row
    assert reader.UNSUPPORTED.search("UnsupportedFormatError")
    assert reader.UNSUPPORTED.search("File format not allowed: /work/input.xml")
    assert not reader.UNSUPPORTED.search("bad central directory")
    assert reader.told("failed to read page")
    assert reader.told("The RTF text ends inside of a group and may be incomplete")
    assert reader.told("No text layer on page 3. OCR may be required.")
    assert not reader.told("encoding inferred from bytes")
    assert not reader.told(
        "ocr: the language check for a wrong glyph-to-Unicode mapping could not judge any page"
    )
    assert not reader.told("The xlrd engine is deprecated and will be removed in a future version.")


def test_zip_rewrites_keep_content_and_order_rules():
    parts = {"first.xml": b"<a/>", "second.xml": b"<b/>"}
    for rule in (wrap.stored, wrap.reordered, wrap.descriptors, wrap.unrelated):
        with zipfile.ZipFile(io.BytesIO(rule(parts))) as z:
            assert z.testzip() is None
            assert {name: z.read(name) for name in parts} == parts
            if rule is wrap.descriptors:
                assert all(info.flag_bits & 8 for info in z.infolist())
            if rule is wrap.unrelated:
                assert len(z.namelist()) == len(parts) + 1
            if rule is wrap.stored:
                assert all(info.compress_type == 0 for info in z.infolist())
            if rule is wrap.reordered:
                assert z.namelist() == list(reversed(parts))
    with zipfile.ZipFile(io.BytesIO(wrap.reordered({"mimetype": b"x", **parts}))) as z:
        assert z.namelist()[0] == "mimetype"


def test_generated_xml_has_same_expanded_names_and_values(tmp_path):
    xml = '<t:table xmlns:t="urn:table" z="2" a="1"><t:p>Arbre &amp; forêt</t:p></t:table>'.encode()
    variants = dict(wrap.xml_variants(xml))
    assert len(variants) == len(wrap.XML_RULES)
    for alternate in variants.values():
        assert wrap.infoset(alternate) == wrap.infoset(xml)
    assert wrap.infoset(xml.replace(b"Arbre", b"Tree")) != wrap.infoset(xml)
    with pytest.raises(ValueError, match="DTD"):
        wrap.parse(b'<!DOCTYPE x [<!ENTITY content "z">]><x>&content;</x>')
    items = list(wrap.generate(tmp_path, external=False))
    assert len({row["doc"] for row in items}) == 10
    assert all(row["sha"] != row["doc"] for row in items if row["kind"] != "good")


def test_csv_rewrites_have_the_same_cells():
    for key, data in wrap.csv_variants():
        text = data.decode("utf-16" if key == "utf16" else "utf-8-sig")
        delimiter = {"semicolon": ";", "tab": "\t"}.get(key, ",")
        assert list(csv.reader(io.StringIO(text), delimiter=delimiter)) == samples.ROWS
    assert samples.dxf().splitlines() == dict(wrap.dxf_variants())["crlf"].splitlines()


def test_isolation_and_fresh_processes(tmp_path):
    if sys.platform != "linux":
        with pytest.raises(SystemExit):
            cases.require_isolated()
        return
    # The sandbox is not optional: without bwrap on the PATH a script refuses to start and says how to install it.
    bare = tmp_path / "bin"
    bare.mkdir()
    refused = subprocess.run(
        [sys.executable, "-I", run.__file__],
        env={**os.environ, "PATH": str(bare)},
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert refused.returncode == 1
    assert refused.stderr.splitlines()[-1] == isolate.BUBBLEWRAP
    assert "bubblewrap" in isolate.BUBBLEWRAP and "sudo apt install bubblewrap" in isolate.BUBBLEWRAP
    if shutil.which("bwrap") is None:
        with pytest.raises(SystemExit, match="bwrap is not on the PATH"):
            isolate.scope(Path(sys.prefix), tmp_path, command=["true"])
        return
    command = [
        "/venv/bin/python",
        "-I",
        "-c",
        (
            "import socket,sys,os; "
            "assert sys.flags.isolated and len(os.sched_getaffinity(0))==1; "
            "assert [name for _,name in socket.if_nameindex()]==['lo']; "
            "assert not os.path.exists('/home') or not os.path.exists(os.path.join('/home', 'private'))"
        ),
    ]
    _, args = isolate.scope(Path(sys.prefix), tmp_path, command=command)
    subprocess.run(args, check=True, timeout=60)
    raw = samples.docx(["Olive", "秋"])
    one = cases.case(tmp_path, "wrap", "synthetic", "docx", raw, "good", raw)
    cases.write(tmp_path, [one])
    target = tmp_path / "reads.jsonl"
    subprocess.run(
        [sys.executable, "-I", run.__file__, tmp_path, "doctwill", target, "--revision", "test"],
        check=True,
        timeout=180,
    )
    rows = list(cases.load(target))
    assert len(rows) == 6 and {row["threads"] for row in rows} == {1, 2}
    assert len({row["text_sha"] for row in rows}) == 1
    assert all(row["status"] == "ok" and row["words"] == 2 for row in rows)


def test_report_counts_the_words_still_in_the_file():
    """Six readings of two damaged inputs: one keeps what is left and says nothing, one loses it silently."""
    rows = []
    for kind, saved, notices in (("cut-50", 4, []), ("change-1", 1, []), ("zero-512", 2, ["page 2 failed"])):
        for threads in (1, 2):
            for repeat in range(3):
                rows.append(
                    {
                        "doc": "d",
                        "kind": kind,
                        "project": "p",
                        "format": "txt",
                        "status": "ok",
                        "threads": threads,
                        "repeat": repeat,
                        "notices": notices,
                        "text_sha": kind + str(repeat == 2 and kind == "change-1"),
                        "expected": 8,
                        "kept": saved,
                        "intact": 4,
                        "saved": saved,
                        "new_words": {"piece": 1, "other": 1},
                        "mode": None,
                    }
                )
    v = report.summarize(rows)
    assert (v["inputs"], v["rest_inputs"], v["rest_lost"], v["rest_silent"], v["rest_told"]) == (
        3,
        3,
        2,
        1,
        1,
    )
    assert v["rest_kept_share"] == round(7 / 12, 6) and v["rest_silent_words"] == 3
    assert (v["inventing"], v["inventing_silent"], v["pieces_share"]) == (3, 2, 0.5)
    assert (v["repeated"], v["repeated_differ"], v["ended"], v["ended_bound"]) == (3, 1, 0, None)
    many = [dict(rows[0], doc=f"d{n}", kind="good") for n in range(30)]
    assert report.summarize(many)["ended_bound"] == 0.1
    assert report.summarize(many + [dict(many[0], doc="x", status="crash")])["ended_bound"] is None
    joined = dict(rows[0], kind="concatenated", saved=0, new_words={"second": 5, "other": 2})
    v = report.summarize(rows[:1] + [joined])
    assert (v["joined"], v["joined_second"], v["rest_inputs"]) == (1, 1, 1)
    assert (v["compared"], v["inventing"]) == (
        1,
        1,
    )  # the joined copy holds a second file: its words are no invention


def test_a_format_of_which_no_intact_file_is_read_is_not_supported():
    def rows(*status):
        return [{"kind": "good", "format": "json", "status": s} for s in status] + [
            {"kind": "cut", "format": "json", "status": "error"}
        ]

    none, one, few = rows("error", "error", "error"), rows("ok", "error", "error"), rows("error", "error")
    for got in (none, one, few):
        report.unsupported(got)
    assert {r["status"] for r in none} == {"unsupported"}
    assert [r["status"] for r in one] == ["ok", "error", "error", "error"]
    assert {r["status"] for r in few} == {"error"}
