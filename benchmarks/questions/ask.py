"""Make the requests of the question test from the texts of any reader, with the search and the passages of our panel.

  python benchmarks/questions/ask.py DATA TEXTS OUT --encoder MODEL [--name my-reader] [--plain]

DATA    a folder that fetch.py filled: sources.jsonl names the files that are searched, questions.jsonl the questions
TEXTS   the reader's text of every file as FILE.txt in UTF-8 (3f8a....pdf.txt); a file without one gives no passage
OUT     receives tasks.jsonl for generate.py, and control.jsonl and questions.jsonl for grade.py
MODEL   a folder with config.json, model.safetensors and tokenizer.json of minishlab/potion-multilingual-128M at
        commit 73908c3438cf03b6a01bcb9611d62b23d0726f08 (Hugging Face); their hashes are checked

The steps are those of benchmarks/answers/panel.py: a text is cut into windows of 256 words, the encoder reads them
without the signs that draw a table, and the answer model gets the three nearest windows, each cut at 1,600 characters.
Every question is asked in two ways: `known` searches only the file of the question, `global` every file of
sources.jsonl. Pictures give no passage, as OCR was off. --plain says that the texts are plain text and no Markdown.
Needs Python 3.12 or later, numpy and model2vec; the README names the versions of our run.
"""

import argparse
import hashlib
import json
import random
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


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("data", type=Path, metavar="DATA")
    p.add_argument("texts", type=Path, metavar="TEXTS")
    p.add_argument("out", type=Path, metavar="OUT")
    p.add_argument("--encoder", type=Path, required=True, metavar="MODEL")
    p.add_argument("--name", default="my-reader", help="the reader's name in the tables")
    p.add_argument("--plain", action="store_true", help="the texts are plain text, not Markdown")
    a = p.parse_args()

    import panel

    rag = panel.load_rag(BASE / "loop/rag.py")
    import prepare  # found through rag.py

    fmt = {r["file"]: r["format"] for r in panel.jsonl(a.data / "sources.jsonl")}
    files = sorted(fmt)
    asked = [q for q in panel.jsonl(a.data / "questions.jsonl") if q["file"] in fmt]
    if not asked:
        raise SystemExit(f"No question in {a.data / 'questions.jsonl'}")
    texts = {
        f: (a.texts / f"{f}.txt").read_text(encoding="utf-8", errors="replace")
        for f in files
        if (a.texts / f"{f}.txt").exists()
    }
    model = prepare.load_model(a.encoder)
    windows = panel.text_windows(prepare, texts, not a.plain)
    library = panel.window_library(rag, a.name, files, windows, model, None, project=panel.projector())
    ranks = rag.search(library, asked, prepare.encode(model, [q["question"] for q in asked]), fmt)[1]
    count, size = panel.BUDGET
    requests = []
    for scope, theirs in panel.SCOPES.items():
        for i, q in enumerate(asked):
            hits = [int(k) for k in ranks[theirs][i, :count] if k >= 0]
            documents = [files[int(library.owners[k])] for k in hits]
            passages = [library.texts[k][:size] for k in hits]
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
    print(f"{len(texts):,} texts of {len(files):,} files, {len(library.texts):,} windows")
    print(
        f"{len(asked):,} questions, {sum(c['sent'] for _, c in requests):,} requests in {a.out / 'tasks.jsonl'}"
    )


if __name__ == "__main__":
    main()
