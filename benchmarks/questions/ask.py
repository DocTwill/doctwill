"""Make the requests of the question test from the texts of any reader, with the search and the passages of our panel.

  python benchmarks/questions/ask.py DATA TEXTS OUT --encoder MODEL [--name my-reader] [--plain]
  python benchmarks/questions/ask.py DATA TEXTS OUT --search new --encoder MODEL --reranker MODEL [...]

DATA    a folder that fetch.py filled: sources.jsonl names the files that are searched, questions.jsonl the questions
TEXTS   the reader's text of every file as FILE.txt in UTF-8 (3f8a....pdf.txt); a file without one gives no passage
OUT     receives tasks.jsonl for generate.py, and control.jsonl and questions.jsonl for grade.py

Every question is asked in two ways: `known` searches only the file of the question, `global` every file of
sources.jsonl. A text is cut into windows of 256 words, and pictures give no passage, as OCR was off. --plain says that
the texts are plain text and no Markdown.

The first search (--search first, the default) has the steps of benchmarks/answers/panel.py: a small encoder reads the
windows without the signs that draw a table, and the answer model gets the three nearest windows, each cut at 1,600
characters. MODEL is a folder with config.json, model.safetensors and tokenizer.json of
minishlab/potion-multilingual-128M at commit 73908c3438cf03b6a01bcb9611d62b23d0726f08 (Hugging Face); their hashes are
checked. Needs Python 3.12 or later, numpy and model2vec; the README names the versions of our run.

The second search (--search new) is that of rule 21 of benchmarks/claims/CONDITIONS-040.md; its programs are in
benchmarks/hybrid, whose README names the two models and the packages. Vectors, BM25 and a reranker order the windows,
and the answer model gets the first ones as they are, one after the other, until 8,000 characters are full. It leaves
out the files that our public lists mark "left out", with their questions. What it computes is kept in OUT/work, so a
run that stopped goes on. The text of a reader is searched and handed over exactly as it is (rule 26). --cleaned repeats
the rows made before that rule: marks of HTML and addresses of links leave the text, runs of blanks and dashes are
shortened, and what two windows share stands in a request once. The row of Tika 4.3.0's Markdown was made with
--no-picture-addresses, too (rule 24).
"""

import argparse
import hashlib
import json
import random
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
sys.path[:0] = [str(BASE / "answers"), str(BASE / "chunking/rag")]
SEED = 20261216  # the order of the requests, as in panel.py


def request(name, scope, question, documents, passages, lane):
    """One request as generate.py sends it, and the line that tells grade.py what it was."""
    from panel import INSTRUCTION

    rid = hashlib.sha256(f"{name}\0{scope}\0{question['id']}".encode()).hexdigest()
    message = {
        "問題": question["question"],
        "片段": [{"編號": n, "內容": s} for n, s in enumerate(passages, 1)],
    }
    task = {
        "id": rid,
        "messages": [
            {"role": "system", "content": INSTRUCTION},
            {"role": "user", "content": json.dumps(message, ensure_ascii=False, separators=(",", ":"))},
        ],
    }
    control = {
        "id": rid,
        "arm": name,
        "scope": scope,
        "question_id": question["id"],
        "file": question["file"],
        "format": question["format"],
        "lane": lane,
        "source": "corpus",
        "type": question["type"],
        "answerable": question["answerable"],
        "documents": documents,
        "passages": passages,
        "sent": bool(passages),
    }
    return task, control


def left_out():
    """The files that the public lists mark as left out: no question on them, and nothing of them in the index."""
    lines = [
        line for path in HERE.rglob("files.jsonl") for line in path.read_text(encoding="utf-8").split("\n")
    ]
    rows = [json.loads(line) for line in lines if line.strip()]
    return {r["file"] for r in rows if (r.get("no_url") or "").startswith("left out")}


def first_search(a, panel, texts, files, asked, fmt):
    """scope -> for every question the places of the three nearest windows; how many windows there are; and what makes
    of such places the passages for the model and the file of each."""
    import prepare  # found through rag.py

    model = prepare.load_model(a.encoder)
    windows = panel.text_windows(prepare, texts, not a.plain)
    library = panel.window_library(a.rag, a.name, files, windows, model, None, project=panel.projector())
    ranks = a.rag.search(library, asked, prepare.encode(model, [q["question"] for q in asked]), fmt)[1]
    count, size = panel.BUDGET
    order = {
        scope: [[int(k) for k in row[:count] if k >= 0] for row in ranks[theirs]]
        for scope, theirs in panel.SCOPES.items()
    }
    return (
        order,
        len(windows),
        lambda hits: ([windows[k][1][:size] for k in hits], [windows[k][0] for k in hits]),
    )


def text_of(path, exact):
    """The reader's text as it stands in the file. Before rule 26 its line ends were read as line feeds, as Python does
    unasked, whatever they were."""
    text = path.read_bytes().decode("utf-8", errors="replace")
    return text if exact else re.sub(r"\r\n?", "\n", text)


def no_picture_addresses(text):
    """The text without the addresses of pictures, as in ![](embedded:image4.png) and ![a house](img/house.png). The
    description in the brackets stays."""
    text = re.sub(r"(?<=\])\(embedded:[^()\n]{1,4096}\)", "", text)
    return re.sub(r"(!\[[^\]\n]*\])\([^()\n]+\)", r"\1", text)


def new_search(a, panel, texts, files, asked, fmt):
    """The same from benchmarks/hybrid: every place that its search finds, best first."""
    import prepare

    sys.path.insert(0, str(BASE / "hybrid"))
    import find
    import fusion
    import joined

    read = {f: t for f, t in texts.items() if f.rsplit(".", 1)[-1] not in panel.IMAGE}
    if a.cleaned:
        ready = no_picture_addresses if a.no_picture_addresses else str
        read = {f: prepare.text_clean(ready(t), not a.plain) for f, t in read.items()}
    windows = joined.Windows(read, fusion.short if a.cleaned else str)
    place = {f: i for i, f in enumerate(files)}
    owners = [place[f] for f in windows.files]
    order = find.find(windows.passages, owners, files, asked, a.encoder, a.reranker, a.out / "work")
    return order, len(windows.passages), windows.together if a.cleaned else windows.given


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("data", type=Path, metavar="DATA")
    p.add_argument("texts", type=Path, metavar="TEXTS")
    p.add_argument("out", type=Path, metavar="OUT")
    p.add_argument("--search", choices=("first", "new"), default="first", help="which of our two searches")
    p.add_argument("--encoder", type=Path, required=True, metavar="MODEL")
    p.add_argument("--reranker", type=Path, metavar="MODEL", help="for --search new: Qwen3-Reranker-4B")
    p.add_argument("--name", default="my-reader", help="the reader's name in the tables")
    p.add_argument("--plain", action="store_true", help="the texts are plain text, not Markdown")
    p.add_argument("--cleaned", action="store_true", help="for --search new: as before rule 26")
    p.add_argument(
        "--no-picture-addresses", action="store_true", help="with --cleaned: for Markdown of Tika 4.3.0"
    )
    a = p.parse_args()
    if a.cleaned and a.search != "new" or a.no_picture_addresses and not a.cleaned:
        p.error("--cleaned belongs to --search new, and --no-picture-addresses to --cleaned")
    if (a.search == "new") != bool(a.reranker):
        p.error("--search new needs --reranker, and the first search has none")

    import panel

    a.rag = panel.load_rag(BASE / "loop/rag.py")
    gone = left_out() if a.search == "new" else set()
    fmt = {r["file"]: r["format"] for r in panel.jsonl(a.data / "sources.jsonl") if r["file"] not in gone}
    files = sorted(fmt)
    asked = [q for q in panel.jsonl(a.data / "questions.jsonl") if q["file"] in fmt]
    if not asked:
        raise SystemExit(f"No question in {a.data / 'questions.jsonl'}")
    texts = {
        f: text_of(a.texts / f"{f}.txt", exact=a.search == "new" and not a.cleaned)
        for f in files
        if (a.texts / f"{f}.txt").exists()
    }
    order, windows, given = (new_search if a.search == "new" else first_search)(
        a, panel, texts, files, asked, fmt
    )
    requests = []
    for scope in panel.SCOPES:
        for q, hits in zip(asked, order[scope]):
            passages, documents = given(hits)
            requests.append(request(a.name, scope, q, documents, passages, a.data.resolve().name))
    random.Random(SEED).shuffle(requests)
    requests.sort(
        key=lambda r: not r[1]["sent"]
    )  # grade.py takes its columns from the first line: a sent request

    a.out.mkdir(parents=True, exist_ok=True)
    for name, lines in (
        ("tasks", [t for t, c in requests if c["sent"]]),
        ("control", [c for _, c in requests]),
        ("questions", asked),
    ):
        with (a.out / f"{name}.jsonl").open("w", encoding="utf-8") as f:
            f.writelines(json.dumps(r, ensure_ascii=False) + "\n" for r in lines)
    print(f"{len(texts):,} texts of {len(files):,} files, {windows:,} windows")
    print(
        f"{len(asked):,} questions, {sum(c['sent'] for _, c in requests):,} requests in {a.out / 'tasks.jsonl'}"
    )


if __name__ == "__main__":
    main()
