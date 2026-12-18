"""What each reader's text holds of a workbook's program: facts of the frozen bank, and VBA or formulas at all.

  python -I benchmarks/claims/facts.py convert OUT --envs ENVS --home HOME [--engines tika-macros] [--formats xlsm]
  python -I benchmarks/claims/facts.py score OUT --run RUN --ingest RUN_INGEST... [--formats xlsm] [--split dev]

`convert` reads the split's files of the given formats with extra configurations through the timing worker, such as
`tika-macros`, Tika with its off-by-default macro extraction, and keeps their text in OUT/text/<engine>/.

`score` reads every source of text of those files: the recorded output of the five other readers, DocTwill's load()
text (RUN/text), DocTwill's ingest() passages (RUN_INGEST/ingest/packets; one folder for each split that was ingested
alone, all by one build) and every converted configuration. Each source is checked twice against the frozen facet
bank (rag-0.2.0.dev8/facets-bank.jsonl.gz):

- with the bank's own checker (chunking/rag/facets/evidence.py, as score.py uses it). It reads Markdown tables and
  counts formula or macro facts only in text that shows formula text (`=B73+D73`) or a VBA declaration (`Sub X(`).
- with plain presence tests (PRESENCE below), one per kind of fact, that ask whether the text holds the fact in any
  form: the procedure's name, the formula's expression, the formula's cell with the cells it reads, a defined name
  with its reference, a chart's data range, a control's name. They show what a reader gives at all, not how well.

It also counts the files whose text shows any VBA declaration (VBA). A file count of formula-like text was tried and
dropped: in VBA source, assignments such as `.Color = RGB(255, 255, 255)` look like formulas. Writes
OUT/facts.csv (source, file, facet, facts, matched), OUT/presence.csv (source, file, test, facts, present),
OUT/capability.csv, OUT/capability-files.csv (source, file, with_text, with_vba: what the page counts over its split)
and OUT/identity.json (benchmarks/identity.py). No workbook is run.
"""

from __future__ import annotations

import argparse
import csv
import functools
import gzip
import importlib.util
import json
import re
import sys
import zlib
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
sys.path[:0] = [str(BASE), str(BASE / "chunking/rag/facets")]
RECORDED = ("tika", "xberg", "docling", "markitdown", "pymupdf4llm")
DEV = frozenset("0123")
# A VBA procedure declaration on its own line: Sub, Function or Property, optionally Public, Private or Friend.
VBA = re.compile(
    r"(?im)^[ \t>|*-]*(?:(?:public|private|friend)[ \t]+)?(?:static[ \t]+)?"
    r"(?:sub|function|property[ \t]+(?:get|let|set))[ \t]+[a-z_]\w*[ \t]*\("
)
CELL = re.compile(r"(?<![a-z0-9_])\$?([a-z]{1,3})\$?([0-9]+)(?![a-z0-9_(])")


def norm(value):
    return bank().norm(value)


@functools.cache
def bank():
    """The facet bank's probes.py, loaded by its path: benchmarks/complete has a probes.py too."""
    spec = importlib.util.spec_from_file_location("facets_probes", BASE / "chunking/rag/facets/probes.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules["facets_probes"] = module
    spec.loader.exec_module(module)
    return module


def _word(token):
    return re.compile(r"(?<![\w])" + re.escape(token) + r"(?![\w])")


def _plain(text):
    """Lines in the bank's normal form, with $ and quotes dropped so 'Sheet 1'!$A$1 and Sheet 1!A1 compare equal."""
    return [norm(line).replace("$", "").replace("'", "") for line in text.splitlines() if line.strip()]


def _squeezed(value):
    return re.sub(r"\s+", "", norm(value).replace("$", "").replace("'", ""))


def cells(expression):
    """The cell addresses an expression reads, without $; quoted strings are skipped."""
    bare = re.sub(r'"(?:[^"]|"")*"', " ", norm(expression).replace("$", ""))
    return sorted({col + row for col, row in CELL.findall(bare)})


def presence(facets, text):
    """For each presence test, (facts, present) over one file's bank facts and one source's text."""
    lines = _plain(text)
    flat = _squeezed(text)
    words = "\n".join(lines)
    out = {}

    def count(test, items, hit):
        if items:
            out[test] = (len(items), sum(1 for item in items if hit(item)))

    count(
        "procedure_named",
        facets.get("module_procedure", []),
        lambda f: bool(_word(norm(f[0][2])).search(words)),
    )
    formulas = facets.get("formula_binding", []) + facets.get("cross_sheet_formula", [])
    count("formula_text", formulas, lambda f: _squeezed(f[0][2]) in flat)

    def linked(fact):
        sheet, address, expression = (norm(v).replace("$", "").replace("'", "") for v in fact[0])
        needed = [_word(sheet), _word(address), *(_word(c) for c in cells(expression) if c != address)]
        return any(all(p.search(line) for p in needed) for line in lines)

    count("formula_inputs", formulas, linked)

    def named(fact):
        name, reference = fact[0][0], _squeezed(fact[0][1])
        return any(_word(norm(name)).search(line) and reference in line.replace(" ", "") for line in lines)

    count("defined_name", facets.get("defined_range", []), named)
    count("chart_range", facets.get("chart_range", []), lambda f: _squeezed(f[0][2]) in flat)
    count(
        "control_named", facets.get("drawing_bounds", []), lambda f: bool(_word(norm(f[0][1])).search(words))
    )
    return out


def speed_runner():
    """benchmarks/speed/run.py, loaded by path: benchmarks/run.py has the same module name."""
    spec = importlib.util.spec_from_file_location("speed_run", BASE / "speed/run.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules["speed_run"] = module
    spec.loader.exec_module(module)
    return module


def jsonl(path):
    return [json.loads(s) for s in Path(path).read_text(encoding="utf-8").split("\n") if s.strip()]


def chosen_files(corpus, formats, split):
    return {
        c["file"]: c["format"]
        for c in jsonl(corpus / "manifest.jsonl")
        if c["format"] in formats and (split == "all" or c["file"][0] in DEV)
    }


def convert(a, corpus):
    speed = speed_runner()

    files = chosen_files(corpus, a.formats, a.split)
    worker_args = argparse.Namespace(
        envs=a.envs, home=a.home, docling_device="cpu", offline=True, memory_gib=32, startup_timeout=600
    )
    for engine in a.engines:
        target = a.out / "text" / engine
        target.mkdir(parents=True, exist_ok=True)
        log = a.out / f"{engine}.log"
        worker = speed.Worker(worker_args, engine, log)
        statuses = defaultdict(int)
        for name in sorted(files):
            save = target / (name + ".txt")
            try:
                reply = worker.ask_saving(corpus / "files" / name, a.timeout, save)
            except (TimeoutError, EOFError, MemoryError) as exc:
                reply = {"status": type(exc).__name__}
                worker.stop()
                worker = speed.Worker(worker_args, engine, log)
            if reply.get("status") != "ok" and save.exists():
                save.unlink()
            statuses[reply.get("status")] += 1
        worker.stop()
        print(engine, dict(statuses), flush=True)


def sources(a, corpus, files):
    """Yield (source, file, text) for every source of text of the chosen files; text is None when there is none."""
    outputs = corpus.parent / "output"
    for engine in RECORDED:
        for name in files:
            stored = outputs / engine / (name + ".z")
            yield engine, name, zlib.decompress(stored.read_bytes()).decode() if stored.exists() else None
    for name in files:
        stored = a.run / "text" / (name + ".z")
        yield "doctwill", name, zlib.decompress(stored.read_bytes()).decode() if stored.exists() else None
    for name in files:
        stored = next(
            (p for run in a.ingest if (p := run / "ingest/packets" / (name + ".z")).exists()),
            None,
        )
        if stored:
            items = [
                json.loads(s) for s in zlib.decompress(stored.read_bytes()).decode().split("\n") if s.strip()
            ]
            yield "doctwill-ingest", name, "\n\n".join(item["text"] for item in items)
        else:
            yield "doctwill-ingest", name, None
    for folder in sorted((a.out / "text").glob("*")) if (a.out / "text").is_dir() else []:
        for name in files:
            stored = folder / (name + ".txt")
            yield folder.name, name, stored.read_text(encoding="utf-8") if stored.exists() else None


def about(path):
    """What a run says of itself (run.json); nothing for a run that has none."""
    return json.loads(path.read_text()) if path.exists() else {}


def score(a, corpus):
    # As a module of its package, so that its `from .probes import norm` takes the probes.py beside it, never another
    # module named probes that a test loaded first (benchmarks/complete has one); chunking/rag/cad has an evidence.py.
    Match = importlib.import_module("chunking.rag.facets.evidence").Match

    files = chosen_files(corpus, a.formats, a.split)
    ingests = [about(run / "ingest/run.json") for run in a.ingest]
    if len({x.get("commit") for x in ingests}) > 1:
        raise SystemExit("The folders of --ingest were made by different commits")
    ingested = ingests[0]
    sys.path.insert(0, str(BASE))
    from local_data import root

    with gzip.open(root() / "rag-0.2.0.dev8/facets-bank.jsonl.gz", "rt") as f:
        bank = {r["file"]: r for r in map(json.loads, f) if r["file"] in files}
    facts_rows, present_rows, capability = [], [], defaultdict(lambda: defaultdict(int))
    per_file = []
    for source, name, text in sources(a, corpus, files):
        facets = bank.get(name, {}).get("facets", {})
        found = Match(facets).run(text, files[name]) if text and facets else {}
        empty = {test: (n, 0) for test, (n, _) in presence(facets, "").items()}
        for test, (n, hit) in (presence(facets, text) if text else empty).items():
            present_rows.append({"source": source, "file": name, "test": test, "facts": n, "present": hit})
        for facet, items in facets.items():
            facts_rows.append(
                {
                    "source": source,
                    "file": name,
                    "format": files[name],
                    "facet": facet,
                    "facts": len(items),
                    "matched": int(found.get(facet) or 0),
                }
            )
        c = capability[source]
        c["files"] += 1
        c["with_text"] += bool(text and text.strip())
        c["with_vba"] += bool(text and VBA.search(text))
        per_file.append(
            {
                "source": source,
                "file": name,
                "with_text": int(bool(text and text.strip())),
                "with_vba": int(bool(text and VBA.search(text))),
            }
        )
    a.out.mkdir(parents=True, exist_ok=True)
    used = {}
    for key, name, info in (
        ("load()", a.run.name, about(a.run / "run.json")),
        ("ingest()", " and ".join(run.name for run in a.ingest), ingested),
    ):
        commit = (info.get("commit") or "")[:8]
        reader = "" if commit else info.get("doctwill", "")
        used[key] = name + (f", commit {commit}" if commit else (f", reader {reader}" if reader else ""))
    (a.out / "facts.json").write_text(json.dumps(used, indent=1) + "\n")
    with (a.out / "facts.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(facts_rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(facts_rows)
    with (a.out / "presence.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(present_rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(present_rows)
    with (a.out / "capability.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, ["source", "files", "with_text", "with_vba"], lineterminator="\n")
        writer.writeheader()
        for source, c in sorted(capability.items()):
            writer.writerow({"source": source, **c})
    with (a.out / "capability-files.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, ["source", "file", "with_text", "with_vba"], lineterminator="\n")
        writer.writeheader()
        writer.writerows(per_file)
    import identity

    texts = a.out / "text"
    identity.write(
        a.out,
        "facts.py",
        a.split,
        files,
        corpus=identity.sha256(corpus / "manifest.jsonl"),
        texts=identity.texts(corpus.parent / "output"),
        doctwill=identity.build(a.run),
        references={
            "bank": root() / "rag-0.2.0.dev8/facets-bank.jsonl.gz",
            **({"texts of facts.py convert": texts} if texts.is_dir() else {}),
        },
        rows="capability-files.csv",
        checks={"ingest": ingested.get("commit", "")} if ingested else {},
    )
    totals = defaultdict(lambda: defaultdict(lambda: [0, 0]))
    for r in facts_rows:
        totals[r["source"]][r["facet"]][0] += r["matched"]
        totals[r["source"]][r["facet"]][1] += r["facts"]
    present = defaultdict(lambda: defaultdict(lambda: [0, 0]))
    for r in present_rows:
        present[r["source"]][r["test"]][0] += r["present"]
        present[r["source"]][r["test"]][1] += r["facts"]
    for source in sorted(totals):
        checker = ", ".join(f"{k} {m}/{n}" for k, (m, n) in sorted(totals[source].items()))
        plain = ", ".join(f"{k} {m}/{n}" for k, (m, n) in sorted(present[source].items()))
        print(f"{source}: {dict(capability[source])}\n  presence: {plain}\n  checker: {checker}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("command", choices=("convert", "score"))
    p.add_argument("out", type=Path)
    p.add_argument("--corpus", type=Path)
    p.add_argument("--formats", nargs="+", default=["xlsm"])
    p.add_argument("--split", choices=("dev", "all"), default="dev")
    p.add_argument("--envs", type=Path)
    p.add_argument("--home", type=Path)
    p.add_argument("--engines", nargs="+", default=["tika-macros"])
    p.add_argument("--timeout", type=float, default=300)
    p.add_argument("--run", type=Path, help="read.py run of the DocTwill build")
    p.add_argument(
        "--ingest", type=Path, nargs="+", help="rag.py ingest runs of the same build, one per split"
    )
    a = p.parse_args()
    from local_data import root

    corpus = a.corpus or root() / "benchmark-0.2.0.dev7/corpus"
    (convert if a.command == "convert" else score)(a, corpus)


if __name__ == "__main__":
    main()
