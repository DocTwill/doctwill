"""A file's maker from its source record only, and the table of makers per format (makers.py)."""

import importlib.util
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("claims_makers_test", HERE / "makers.py")
makers = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(makers)


def test_a_files_maker_is_the_publisher_that_its_source_record_names():
    m = makers.maker
    assert m({"maker": "Portland Bureau of Environmental Services"}, "unseen") == (
        "Portland Bureau of Environmental Services",
        "the record's maker",
    )
    # a portal of other people's files is split by the original host that the record gives
    portal = {"url": "https://www.data.qld.gov.au/dataset/x.xlsx", "source": "https://data.gov.tw/"}
    assert m(portal, "government") == ("data.qld.gov.au", "host")
    assert m({"url": "https://raw.githubusercontent.com/Apache/poi/trunk/test-data/a.xlsx"}, "rich") == (
        "apache/poi",
        "project",
    )
    assert m({"url": "https://github.com/dotnet/Open-XML-SDK/raw/main/x.docx"}, "rich") == (
        "dotnet/open-xml-sdk",
        "project",
    )
    assert m({"url": "https://pmc-oa-opendata.s3.amazonaws.com/oa_pdf/a/b.pdf"}, "papers") == (
        "pmc-oa-opendata",
        "bucket",
    )
    assert m({"url": "https://s3.amazonaws.com/some-bucket/x.pdf"}, "fresh") == ("some-bucket", "bucket")
    assert m({"final_url": "http://WWW.Example.ORG:8080/a.pdf"}, "original") == ("example.org", "host")
    # no record, or no address: the collection is one maker; the files that this benchmark made are one maker together
    assert m(None, "earlier-grids") == (makers.OURS, "generated")
    assert m({"seed": 3, "headers": []}, "aligned") == (makers.OURS, "generated")
    assert m(None, "scans") == ("collection scans", "no record: its collection")
    assert m({"title": "a scan"}, "scans") == ("collection scans", "no address: its collection")


def _jsonl(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(r) + "\n" for r in rows))


def test_a_registered_domain_and_a_name_are_compared_after_the_same_normalisation():
    r = makers.registered
    assert r("www.data.qld.gov.au") == "qld.gov.au" and r("WWW.Example.ORG") == "example.org"
    assert r("a.b.example.org.") == "example.org" and r("www.ox.ac.uk") == "ox.ac.uk"
    assert (
        r("foo.bar.co.jp") == "bar.co.jp"
        and r("example.co") == "example.co"
        and r("localhost") == "localhost"
    )
    n = makers.named
    assert n("  The Maker,  Inc. ") == n("the maker inc") == "the maker inc"
    assert n("www.Example.org") == "example org" and n("Ville_de-Paris") == "ville de paris"
    k = makers.keys
    named = {"maker": "City of Somewhere", "page": "https://www.portal.example.net/x"}
    assert k(named, "unseen", "City of Somewhere", "the record's maker") == {
        ("name", "city of somewhere"),
        ("domain", "example.net"),
    }
    assert k({"url": "https://data.qld.gov.au/a.xlsx"}, "government", "data.qld.gov.au", "host") == {
        ("domain", "qld.gov.au")
    }
    assert k({"url": "https://github.com/a/b/raw/x.docx"}, "rich", "a/b", "project") == {("project", "a/b")}
    assert k(None, "aligned", makers.OURS, "generated") == {("ours",)}
    assert k(None, "scans", "collection scans", "no record: its collection") == {("collection", "scans")}


def _jsonl(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(r) + "\n" for r in rows))


def test_every_file_gets_one_maker_and_the_table_says_which_formats_can_reach_the_floor(tmp_path):
    """B (the floor): the fourth reading's makers, and an unseen maker that meets a held-out maker by name or registered
    domain counts as that one. A (a hurdle): one group per name or registered domain, joined over every file."""
    held = [f"a{i:063x}" for i in range(30)]
    dev = "0" * 64
    made = [f"b{i:063x}" for i in range(2)]
    xls = "c" * 64
    corpus = [{"sha256": s, "file": f"{s}.pdf", "format": "pdf", "group": "government"} for s in [*held, dev]]
    corpus += [{"sha256": s, "file": f"{s}.pdf", "format": "pdf", "group": "earlier-grids"} for s in made]
    corpus += [{"sha256": xls, "file": f"{xls}.xls", "format": "xls", "group": "government"}]
    _jsonl(tmp_path / makers.CORPUS, corpus)
    sources = [{"sha256": s, "url": f"https://host{i % 10}.example.org/{i}.pdf"} for i, s in enumerate(held)]
    sources += [{"file": f"{dev}.pdf", "url": "https://host0.example.org/dev.pdf"}]
    sources += [{"sha256": xls, "url": "https://sheets.example.org/a.xls"}]
    _jsonl(tmp_path / "sources.jsonl", sources)
    unseen = [
        {
            "file": f"u{i}.pdf",
            "format": "pdf",
            "maker": f"Maker {i % 5}",
            "page": "https://portal.example.net/",
        }
        for i in range(10)
    ]
    # two unseen files from a host of the held-out files: B counts their maker as a held-out maker
    unseen += [
        {"file": f"u{i}.pdf", "format": "pdf", "maker": "Host Three", "page": "https://host3.example.org/"}
        for i in (10, 11)
    ]
    _jsonl(tmp_path / makers.UNSEEN, unseen)
    fresh = [
        {"file": "f1.dxf", "format": "dxf", "maker": "Somebody", "url": "https://cad.example.com/f1.dxf"}
    ]
    _jsonl(tmp_path / makers.FRESH, fresh)
    rows = makers.makers_of(tmp_path, ("dist:sources.jsonl",))
    assert len(rows) == len(corpus) + len(unseen) + len(fresh)
    by = {r["file"]: r for r in rows}
    assert by[f"{held[3]}.pdf"] == {
        "file": f"{held[3]}.pdf",
        "format": "pdf",
        "split": "held",
        "maker": "host3.example.org",
        "basis": "host",
        "joined": by["u10.pdf"]["joined"],
        "address": ["domain:example.org"],
    }
    assert by[f"{dev}.pdf"]["split"] == "dev" and by[f"{made[0]}.pdf"]["maker"] == makers.OURS
    assert by["u2.pdf"]["split"] == "unseen" and by["u2.pdf"]["maker"] == "Maker 2"
    assert (
        by["u10.pdf"]["maker"] == "host0.example.org"
    )  # met: the first of the held-out makers of example.org
    # A: the ten hosts and the maker of u10 are one group (example.org); the five unseen makers another (example.net)
    assert len({by[f"{s}.pdf"]["joined"] for s in held} | {by["u10.pdf"]["joined"]}) == 1
    assert (
        {by[f"u{i}.pdf"]["joined"] for i in range(10)}
        == {by["u0.pdf"]["joined"]}
        != {by["u10.pdf"]["joined"]}
    )
    assert by["f1.dxf"]["split"] == "fresh" and by["f1.dxf"]["maker"] == "Somebody"
    table = makers.table(rows)
    # PDF: 32 held-out files from 11 makers (10 hosts, and this benchmark); 12 unseen files from 6 makers, one of them
    # a held-out maker, fetched from 2 domains; 16 makers together; groups of A: 2 held-out, 2 unseen, 3 together
    assert "| PDF | 32 | 11 | 9% | 12 | 6 | 1 | 2 | 16 | 2 / 2 / 3 | yes |" in table
    assert (
        "| XLS | 1 | 1 | 100% | 0 | 0 | 0 | 0 | 1 | 1 / 0 / 1 | too few held-out files; too few makers; no unseen "
        "files |" in table
    )


def test_the_page_takes_the_makers_that_makers_py_wrote_and_refuses_others(tmp_path, monkeypatch):
    import pytest

    rows = [{"file": "a.pdf", "format": "pdf", "split": "held", "maker": "example.org", "basis": "host"}]
    out = tmp_path / "makers"
    with pytest.raises(SystemExit, match="has no makers: run benchmarks/claims/makers.py"):
        makers.load(out)
    record = makers.save(out, rows)
    assert makers.load(out) == (record, rows) and record["files"] == 1 and record["script"] == makers.script()
    monkeypatch.setattr(makers, "script", lambda: "0" * 64)
    with pytest.raises(SystemExit, match="was made by another makers.py"):
        makers.load(out)
    monkeypatch.undo()
    (out / "makers.jsonl").write_text(json.dumps({**rows[0], "maker": "elsewhere.org"}) + "\n")
    with pytest.raises(SystemExit, match="is not the one that makers.py wrote"):
        makers.load(out)
