"""No engine import. Inputs are small original examples or freshly drawn PDFs."""

import csv
import json
import shutil
import zlib
from collections import Counter
from hashlib import sha256
from pathlib import Path

import pytest

from benchmarks.qa import pdf


def test_dedupe_and_no_leaked_answers():
    result = pdf.Pool("x.pdf")
    result.add(1, "a", "Value: 55", "field", "Which value is quoted as 55?", "55")
    result.add(1, "a", "Value: 55", "field", "Which value is written?", "56")
    result.add(1, "a", "Value: 55", "field", "Which value is written?", "55")
    result.add(2, "b", "Value: 54", "field", "Which value is written?", "54")
    result.add(2, "b", "Total: 55", "field", "What is the total?", "55")
    assert [r["answer"] for r in result.finish()] == ["55"]
    with pytest.raises(ValueError, match="Source mismatch"):
        result.add(1, "a", "sales 500", "figure", "Which total?", "700", agent=True)


def test_two_tiers_unknown_headers_and_ambiguous_rows():
    layout = """Group A    Group B
Units    Rate    Units    Rate
Blue team    123    57%    291    45%
Green team    339    17%    281    36%
Red team    228    50%    612    88%
Red team    344    12%    290    13%"""
    result = pdf.Pool("x.pdf")
    pdf.fields(result, 1, layout)
    records = result.finish()
    assert len(records) == 8
    assert not any("Red team" in r["question"] for r in records)
    assert any(
        "Green team" in r["question"] and "Group B / Rate" in r["question"] and r["answer"] == "36%"
        for r in records
    )
    wrong = pdf.Pool("x.pdf")
    pdf.fields(wrong, 1, layout.partition("\n")[2])
    assert not wrong.finish()


def test_narrative_expansion_masking_and_footer_controls():
    pool = pdf.Pool("x.pdf")
    pdf.narrative(
        pool,
        3,
        "The National Arts Council (NAC) granted funds to the arts. "
        "The council selected 42 independent museums to take part in the program. "
        "Page 3 of 42 was downloaded from a website in 2022.",
    )
    rows = pool.finish()
    assert sorted(r["answer"] for r in rows) == ["42", "National Arts Council"]
    assert {r["kind"] for r in rows} == {"abbreviation", "masked_measure"}
    assert all(r["answer"] not in r["question"] for r in rows)


def test_page_hash_mismatch_rejected_before_parsing(tmp_path):
    (tmp_path / "files").mkdir()
    name = "a" * 64 + ".pdf"
    (tmp_path / "files" / name).write_bytes(b"wrong")
    with pytest.raises(ValueError, match="digest mismatch"):
        pdf.raw((tmp_path, name, tmp_path))


def test_physical_merged_grid_and_independent_page_replay(tmp_path):
    if shutil.which("pdftotext") is None:
        pytest.skip("Poppler required")
    pytest.importorskip("pymupdf")
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    root = tmp_path / "files"
    root.mkdir()
    path = tmp_path / "grid.pdf"
    c = canvas.Canvas(str(path), pagesize=(320, 200), invariant=1)
    for x, y, w, code in [
        (30, 130, 140, "Y9314"),
        (170, 130, 70, "J2048"),
        (30, 80, 70, "V1188"),
        (100, 80, 70, "E8722"),
        (170, 80, 70, "D1234"),
    ]:
        c.rect(x, y, w, 50)
        c.drawCentredString(x + w / 2, y + 19, code)
    c.showPage()
    c.save()
    name = sha256(path.read_bytes()).hexdigest() + ".pdf"
    path.rename(root / name)
    count, _ = pdf.raw((tmp_path, name, tmp_path))
    assert count == 1
    assert len(json.loads(zlib.decompress((tmp_path / (name + ".z")).read_bytes()))[0]) == 1
    first = pdf.build((root / name, tmp_path, []))
    assert first == pdf.build((root / name, tmp_path, []))
    records = first[2]
    assert len(records) == 5
    (merged,) = [r for r in records if r["kind"] == "spanning_cell"]
    assert merged["answer"] == "Y9314"
    assert merged["locator"] == "page=1;r1c1:r1c2"
    assert all(r["raw_sha256"] == name[:-4] and r["origin"] == "rule" for r in records)


def test_reviewed_questions_are_distinct_and_short():
    counts = Counter()
    seen = set()
    for name in ["pdf_review.tsv", "pdf_visual.tsv"]:
        with Path(__file__).with_name(name).open(encoding="utf-8") as f:
            for row in csv.DictReader(f, delimiter="\t"):
                k = (row["file"], pdf.key(row["question"]))
                assert k not in seen
                assert pdf.key(row["answer"]) not in k[1]
                seen.add(k)
                counts[row["file"]] += 1
    assert counts and max(counts.values()) <= 50


def test_coverage_agrees_with_both_review_ledgers():
    base = Path(__file__).parent
    counts = Counter()
    for name in ("pdf_review.tsv", "pdf_visual.tsv"):
        with (base / name).open(encoding="utf-8") as f:
            counts.update(row["file"] for row in csv.DictReader(f, delimiter="\t"))
    with (base / "pdf_coverage.csv").open(encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    assert len({r["file"] for r in rows}) == len(rows)
    assert counts.keys() <= {r["file"] for r in rows}
    for r in rows:
        assert int(r["agent"]) == counts[r["file"]]
        assert 0 <= int(r["total"]) <= 50
        assert int(r["total"]) == sum(int(r[k]) for k in ("agent", "rule_direct", "rule_masked"))


def test_references_use_real_numbers_and_reject_truncated_links():
    from benchmarks.qa.pdf_scholar import citations

    pool = pdf.Pool("x.pdf")
    source = (
        "7. Bauer PJ, Ward LJ. A study of regional museums. Arts. 2019;6:7-11. 10.9999/museum.2019.33\n"
        "8. Vega LR. Funding decisions in public libraries. Public. 2021;5:1-9. 10.9999/archive-\n"
    )
    ids = set()
    for body in (True, False):
        citations(pool, 8, source, pdf.clean, body=body, used=ids)
    assert {(r["kind"], r["answer"]) for r in pool.finish()} == {
        ("citation_doi", "10.9999/museum.2019.33"),
        ("citation_author", "Vega"),
    }
    assert ids == {7, 8}
    empty = pdf.Pool("none.pdf")
    citations(empty, 1, "1. Foundation reports, 2006\n2. Analysis 2007", pdf.clean)
    assert not empty.finish()


def test_signed_article_roles_exclude_contact_information():
    from benchmarks.qa.pdf_scholar import extras

    pool = pdf.Pool("x.pdf")
    page = """TYPE Original Research
DOI 10.9999/art.0123232
RECEIVED 16 May 2023
EDITED BY
Ingrid Foss,
University of Westland, Sweden
*CORRESPONDENCE
Alex Hart
contact@example.org"""
    extras(pool, [page], [page], pdf.clean)
    records = pool.finish()
    assert {r["answer"] for r in records} == {
        "Original Research",
        "10.9999/art.0123232",
        "16 May 2023",
        "Ingrid Foss",
        "Alex Hart",
    }
    assert "contact@example.org" not in json.dumps(records)


@pytest.mark.parametrize("term", ["staining", "PCR", "supernatant", "buffer", "microscopy"])
def test_procedural_source_filter_uses_word_boundaries(term):
    assert pdf.SKIP.search(f"Paragraph about {term} and other topics")
    assert not pdf.SKIP.search("The council published quarterly customer feedback totals.")
