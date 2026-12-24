"""Microsoft's Office Comprehension Benchmark (OCB) on readers: the makers' harness with other texts in the place of Tika's.

  python -I office_comprehension.py questions MAKERS OUT                   which questions have all their files
  python -I office_comprehension.py read OUT --envs ENVS --home HOME       every reader reads every file once
  python -I office_comprehension.py tika-makers MAKERS OUT --server URL    Tika, through the makers' own parser
  python -I office_comprehension.py requests MAKERS OUT --tokenizer FILE   the requests for the answering model
  python -I office_comprehension.py judge-test MAKERS OUT MODEL            the judge on answers known to be right or wrong
  python -I office_comprehension.py run MAKERS OUT MODEL                   answers and verdicts, file by file
  python -I office_comprehension.py sample MAKERS OUT                      150 verdicts by lot for a person, without names
  python -I office_comprehension.py sample-score MAKERS OUT                the person's marks against the judge's
  python -I office_comprehension.py score MAKERS OUT                       the makers' formula, one table per format

MODEL is --port N --model NAME --key-file FILE: an OpenAI-compatible server on this machine. `judge-test` and `run` save
every answer at once, and a second start goes on where the first one ended.

MAKERS is a checkout of github.com/microsoft/OfficeComprehensionBench. Its programs are not changed. OUT/files holds the
documents, OUT/queries the question files that the makers' generate_query_ndjson.py writes. What this file takes from
the makers: the parser of Tika's answers, the block around a document's text, the system prompt, the user prompt, the
judge's prompt, the function that reads the judge's answer, and the formula of the score. `makers` loads just these
functions from their files, because importing the files would ask for accounts at three providers.

What differs from one reader to the next is the text of the document and nothing else. The rules are in
PUBLIC-BENCHMARKS-RULES.md.
"""

from __future__ import annotations

import argparse
import ast
import concurrent.futures
import csv
import dataclasses
import hashlib
import json
import random
import sys
import time
import urllib.error
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path
from types import SimpleNamespace
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

READERS = ("tika", "tika-makers", "doctwill", "doctwill-ingest", "xberg", "markitdown", "docling")
TOKENS = 100_000  # of one document's text, for every reader
ANSWER = 2048  # tokens of an answer and of a verdict, the makers' own limits
OMITTED = "\n[... remainder of the document omitted ...]"  # the makers' words for a text that Tika broke off
SEED = 20261222
PARTS = ("Excel workbooks", "Excel, CSV files")


def makers(path, *names, **given):
    """The named functions, classes and constants of one of the makers' programs, exactly as they stand there."""
    path = Path(path)
    tree = ast.parse(path.read_text(encoding="utf-8"))
    body = [
        n
        for n in tree.body
        if getattr(n, "name", None) in names
        or (isinstance(n, ast.Assign) and any(isinstance(t, ast.Name) and t.id in names for t in n.targets))
    ]
    space = {"__file__": str(path.resolve()), "__name__": __name__} | given
    code = compile(ast.Module(body, type_ignores=[]), str(path), "exec", annotations.compiler_flag, True)
    exec(code, space)  # noqa: S102 - the makers' own code, which this benchmark is about
    return SimpleNamespace(**{n: space[n] for n in names})


def prompts(repo):
    """The makers' block around a text, their system prompt and their user prompt."""
    block = makers(
        Path(repo) / "tika_parser.py",
        "ParsedDocument",
        "TABULAR_EXTENSIONS",
        dataclass=dataclasses.dataclass,
        field=dataclasses.field,
        Path=Path,
    )
    asking = makers(Path(repo) / "tika_response_generator.py", "SYSTEM_PROMPT", "build_user_prompt")
    return block.ParsedDocument, asking.SYSTEM_PROMPT, asking.build_user_prompt


def judge(repo):
    """The makers' judge without its clients: `format_evaluation_prompt` and `_parse_evaluation_output`."""
    kind = makers(Path(repo) / "multi_llm_evaluator.py", "MultiLLMEvaluator", json=json, Path=Path)
    found = object.__new__(kind.MultiLLMEvaluator)
    found.prompt_template = "domain"
    return found


def rows(path):
    with open(path, encoding="utf-8") as f:
        return [json.loads(line) for line in f if line.strip()]


def write(path, found):
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.writelines(json.dumps(r, ensure_ascii=False) + "\n" for r in found)


def write_table(path, found):
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", newline="", encoding="utf-8") as f:
        table = csv.DictWriter(f, found[0])
        table.writeheader()
        table.writerows(found)


def read_table(path):
    with open(path, newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


# ------------------------------------------------------------------ the questions and the texts


def questions(a):
    """The File Fidelity questions whose file is in OUT/files, with a number for each file in an order by lot."""
    split = makers(a.makers / "tika_response_generator.py", "normalize_filenames", Any=Any, List=list)
    here = {p.name for p in (a.out / "files").iterdir() if not p.name.startswith(".")}
    kept, count, claims = [], Counter(), Counter()
    for path in sorted((a.out / "queries").glob("*.ndjson")):
        for r in rows(path):
            files = split.normalize_filenames(r["filepath"])
            track = "Domain" if r["track"] == "Domain" else "File Fidelity"
            state = (
                "not asked" if track == "Domain" else "asked" if set(files) <= here else "without their file"
            )
            count[state, track, r["app_type"]] += 1
            claims[state, track, r["app_type"]] += len(r["gold"])
            if state != "asked":
                continue
            if len(files) != 1:
                raise SystemExit(f"question {r['id']} has {len(files)} files")
            kept.append(
                {
                    "id": r["id"],
                    "format": r["app_type"],
                    "feature": r.get("feature"),
                    "file": files[0],
                    "question": r["query"],
                    "claims": r["gold"],
                }
            )
    names = sorted({r["file"] for r in kept})
    random.Random(SEED).shuffle(names)
    number = {name: f"{i:04d}" for i, name in enumerate(names)}
    kept.sort(key=lambda r: (number[r["file"]], int(r["id"])))
    write(a.out / "questions.jsonl", kept)
    write(
        a.out / "files.jsonl",
        [
            {
                "number": number[name],
                "name": name,
                "format": next(r["format"] for r in kept if r["file"] == name),
                "bytes": (a.out / "files" / name).stat().st_size,
                "sha256": hashlib.sha256((a.out / "files" / name).read_bytes()).hexdigest(),
            }
            for name in names
        ],
    )
    for state, track, fmt in sorted(count):
        n = len({r["file"] for r in kept if r["format"] == fmt}) if state == "asked" else 0
        print(
            f"{state}: {track}, {fmt}: {count[state, track, fmt]} questions, {claims[state, track, fmt]} claims"
            + (f", {n} files" if n else "")
        )


def reading(f, save, status, chars=0, ms=0, error="", **_):
    """One row of the table of readings. A reader that failed has the empty text."""
    if status not in ("ok", "empty"):
        save.parent.mkdir(parents=True, exist_ok=True)
        save.write_text(json.dumps({"text": "", "facts": {}, "chars": 0}), encoding="utf-8")
    return {
        "number": f["number"],
        "name": f["name"],
        "status": status,
        "chars": chars,
        "ms": ms,
        "error": " ".join(str(error).split())[:240],
    }


def read(a):
    """Every reader reads every file once, through the guarded processes of public_readers.py."""
    from public_readers import Readers

    files = rows(a.out / "files.jsonl")
    for engine in a.engines:
        table = a.out / "read" / f"{engine}.csv"
        if table.exists():
            raise SystemExit(f"{table} exists: a reader reads the files once")
        pool = Readers(engine, "office", a.envs, a.home, a.out / "logs", a.processes)

        def one(f, engine=engine, pool=pool):
            save = a.out / "read" / engine / f"{f['number']}.json"
            answer = pool.read((a.out / "files" / f["name"]).resolve(), save.resolve())
            return reading(f, save, **answer)

        with concurrent.futures.ThreadPoolExecutor(a.processes) as threads:
            found = list(threads.map(one, files))
        pool.stop()
        write_table(table, found)
        print(engine, dict(Counter(r["status"] for r in found)), flush=True)


def tika_makers(a):
    """Tika's text as the makers' harness prepares it, from a Tika server of the version of our other runs."""
    sys.path.insert(0, str(a.makers))
    from tika_parser import TikaParser

    table = a.out / "read/tika-makers.csv"
    if table.exists():
        raise SystemExit(f"{table} exists: a reader reads the files once")

    def one(f):
        save = a.out / "read/tika-makers" / f"{f['number']}.json"
        save.parent.mkdir(parents=True, exist_ok=True)
        began = time.perf_counter()
        # Tika breaks off behind the characters that public_worker.py keeps of the others; the cut at TOKENS is shorter.
        parser = TikaParser(server_url=a.server, cache_dir=None, timeout=300.0, write_limit=1_000_000)
        try:
            doc = parser.parse(a.out / "files" / f["name"])
            text = doc.text.removesuffix(OMITTED) if doc.truncated else doc.text
            found = {"text": text, "facts": doc.metadata, "chars": len(text), "more": doc.truncated}
            save.write_text(json.dumps(found, ensure_ascii=False), encoding="utf-8")
            answer = {"status": "ok" if text.strip() else "empty", "chars": len(text)}
        except Exception as exc:  # noqa: BLE001 - every failure is counted
            answer = {"status": "error", "error": f"{type(exc).__name__}: {exc}"}
        return reading(f, save, ms=round((time.perf_counter() - began) * 1000, 1), **answer)

    with concurrent.futures.ThreadPoolExecutor(a.processes) as threads:
        found = list(threads.map(one, rows(a.out / "files.jsonl")))
    write_table(table, found)
    print("tika-makers", dict(Counter(r["status"] for r in found)))


def cut(text, tokenizer, more=False, limit=TOKENS):
    """(text, was it cut, its tokens). A text of more than `limit` tokens ends at its last whole line within them, as
    the makers' own cut does, with the makers' words behind it. The rule is the same for every reader."""
    found = tokenizer.encode(text, add_special_tokens=False)
    if len(found.ids) <= limit and not more:
        return text, False, len(found.ids)
    if len(found.ids) > limit:
        text = text[: found.offsets[limit - 1][1]]
        line = text.rfind("\n")
        text = text[:line] if line > len(text) // 2 else text
    return text + OMITTED, True, min(len(found.ids), limit)


def requests(a):
    """One request for each question and reader: file by file, and on a file reader by reader, so that the server reads
    each text once. The document comes first and the question last, as in the makers' prompt. A reader that gave no text
    for a file gets no request, and its questions count as wrong."""
    from tokenizers import Tokenizer

    tokenizer = Tokenizer.from_file(str(a.tokenizer))
    document, system, user = prompts(a.makers)
    folder = a.out / "requests"
    (folder / "texts").mkdir(parents=True)
    asked = defaultdict(list)
    for r in rows(a.out / "questions.jsonl"):
        asked[r["file"]].append(r["id"])
    table, tasks = [], []
    for f in rows(a.out / "files.jsonl"):
        for engine in a.engines:
            saved = json.loads((a.out / "read" / engine / f"{f['number']}.json").read_text(encoding="utf-8"))
            more = saved.get("more") or saved["chars"] > len(saved["text"])
            text, short, tokens = cut(saved["text"], tokenizer, more)
            given = bool(saved["text"].strip())
            row = {"engine": engine, "number": f["number"], "name": f["name"], "format": f["format"]}
            table.append(row | {"text": int(given), "tokens": tokens, "cut": int(short)})
            if not given:
                continue
            block = document(filename=f["name"], text=text, metadata=saved["facts"], truncated=short)
            name = f"{len(table):05d}"  # no reader's name beside a request
            (folder / "texts" / f"{name}.txt").write_text(block.as_prompt_block(), encoding="utf-8")
            for k in asked[f["name"]]:
                row = {
                    "id": f"a{len(tasks):05d}",
                    "engine": engine,
                    "file": f["number"],
                    "text": name,
                    "question": k,
                }
                tasks.append(row)
    write(folder / "tasks.jsonl", tasks)
    write_table(a.out / "texts.csv", table)
    (folder / "system.txt").write_text(system, encoding="utf-8")
    # The makers' words around the text and the question, with marks in the places of both.
    around = user([SimpleNamespace(as_prompt_block=lambda: "\x00text\x00")], "\x00question\x00")
    (folder / "user.txt").write_text(around, encoding="utf-8")
    for engine in a.engines:
        own = [t for t in table if t["engine"] == engine]
        print(
            f"{engine}: {sum(t['text'] for t in own)} texts, {sum(t['cut'] for t in own)} of them cut,"
            f" {sum(t['tokens'] for t in own):,} tokens"
        )
    print(len(tasks), "requests")


# ------------------------------------------------------------------ the model


class Model:
    """An OpenAI-compatible server on this machine. Temperature 0, no thinking."""

    def __init__(self, a):
        self.url = f"http://127.0.0.1:{a.port}/v1/chat/completions"
        self.name, self.key = a.model, a.key_file.read_text().strip()
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def ask(self, messages):
        """The model's answer. An empty one is asked for again, up to three times in all. A server that does not answer
        is waited for, up to an hour, and is never counted against a reader."""
        body = {
            "model": self.name,
            "messages": messages,
            "temperature": 0,
            "max_tokens": ANSWER,
            "chat_template_kwargs": {"enable_thinking": False},
            "stream": False,
        }
        headers = {"Content-Type": "application/json", "Authorization": f"Bearer {self.key}"}
        request = urllib.request.Request(self.url, data=json.dumps(body).encode(), headers=headers)
        waited, empty, wait = 0, 0, 5
        while True:
            began = time.perf_counter()
            try:
                with self.opener.open(request, timeout=900) as response:
                    found = json.load(response)
                choice = found["choices"][0]
                text = (choice["message"].get("content") or "").strip()
                empty += not text
                if text or empty == 3:
                    return {
                        "text": text,
                        "finish": choice["finish_reason"],
                        "usage": found.get("usage", {}),
                        "ms": round((time.perf_counter() - began) * 1000),
                        "empty": empty,
                    }
                continue
            except urllib.error.HTTPError as exc:
                said = exc.read(300).decode(errors="replace").replace(self.key, "")
                if exc.code < 500 and exc.code not in (408, 429):
                    raise SystemExit(f"The server refuses the request: {exc.code} {said}") from None
                trouble = f"HTTP {exc.code} {said}"
            except (OSError, ValueError, KeyError, IndexError) as exc:
                trouble = f"{type(exc).__name__}: {exc}"
            if waited >= 3600:
                raise SystemExit(f"The server has not answered for an hour: {trouble}")
            print(f"{time.strftime('%H:%M:%S')} waiting for the server: {trouble}"[:200], flush=True)
            time.sleep(wait)
            waited, wait = waited + wait, min(wait * 2, 120)


def send(tasks, path, model, build, parallel=1):
    """Ask what `path` does not hold yet, and save each answer at once. Returns all answers by their ids."""
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():  # a break in the middle of a line leaves half of it
        data = path.read_bytes()
        if data and not data.endswith(b"\n"):
            path.write_bytes(data[: data.rfind(b"\n") + 1])
    done = {r["id"]: r for r in rows(path)} if path.exists() else {}
    left = [t for t in tasks if t["id"] not in done]
    with (
        open(path, "a", buffering=1, encoding="utf-8") as f,
        concurrent.futures.ThreadPoolExecutor(parallel) as threads,
    ):
        for row in threads.map(lambda t: {"id": t["id"]} | model.ask(build(t)), left):
            print(json.dumps(row, ensure_ascii=False), file=f)
            done[row["id"]] = row
    return done


def verdict_task(prompt):
    """A request for the judge. Its id comes from its words, so the reader's name is nowhere, and equal requests are
    sent once: at temperature 0 the same words get the same verdict."""
    return {"id": "v" + hashlib.sha256(prompt.encode()).hexdigest()[:20], "prompt": prompt}


def as_messages(task):
    return [{"role": "user", "content": task["prompt"]}]


def marked(makers_judge, row):
    """(does the judge accept the claim, was its answer valid JSON), read by the makers' function."""
    if not row["text"]:
        return False, False
    found = makers_judge._parse_evaluation_output(row["text"])
    return found.get("score") == 1, not str(found.get("reasoning", "")).lstrip().startswith(("{", "```"))


def judge_test(a):
    """The judge on 79 questions with 100 claims, drawn by lot before the first answer (office_judge_test.jsonl). Each
    claim is judged on three answers: the right one, written by hand in other words than the claim's; a wrong one, the
    same but for the fact that decides; and the right answer to another question of the same format."""
    makers_judge = judge(a.makers)
    asked = {r["id"]: r for p in (a.out / "queries").glob("*.ndjson") for r in rows(p)}
    known = rows(HERE / "office_judge_test.jsonl")
    lot = random.Random(SEED)
    tasks, key = {}, []
    for fmt in sorted({k["format"] for k in known}):
        some = [k for k in known if k["format"] == fmt]
        lot.shuffle(some)
        for k, other in zip(some, some[1:] + some[:1], strict=True):
            r = asked[k["id"]]
            for kind, answer in (("right", k["right"]), ("wrong", k["wrong"]), ("other", other["right"])):
                for claim in r["gold"]:
                    task = verdict_task(makers_judge.format_evaluation_prompt(r["query"], answer, claim))
                    tasks[task["id"]] = task
                    key.append({"id": task["id"], "kind": kind, "claim": claim, "answer": answer})
    order = [tasks[i] for i in sorted(tasks)]
    path = a.out / f"judge-test-{a.parallel}.jsonl"
    found = send(order[: a.limit], path, Model(a), as_messages, a.parallel)
    for kind in ("right", "wrong", "other"):
        some = [k for k in key if k["kind"] == kind and k["id"] in found]
        marks = [marked(makers_judge, found[k["id"]]) for k in some]
        print(
            f"{kind}: {sum(m for m, _ in marks)} of {len(some)} accepted, {sum(not v for _, v in marks)} not valid JSON"
        )
        for k, (mark, _) in zip(some, marks, strict=True):
            if mark != (kind == "right"):
                print(f"  against the key: {k['claim'][:150]!r} on {k['answer'][:110]!r}")
    for path in sorted(a.out.glob("judge-test-*.jsonl")):
        other = {r["id"]: r for r in rows(path)}
        both = [i for i in other if i in found]
        same = sum(marked(makers_judge, other[i])[0] == marked(makers_judge, found[i])[0] for i in both)
        words = sum(other[i]["text"] == found[i]["text"] for i in both)
        spent = sum(r["ms"] for r in other.values()) / 1000 / len(other)
        print(
            f"{path.name}: {spent:.1f} s for a request; {same} of {len(both)} verdicts and {words} texts as in this run"
        )


def run(a):
    """The answers and the verdicts, file by file in the order of the lot: all readers on a file, then the judge on
    these answers, so that a break at any time leaves the same files done for every reader."""
    model, makers_judge = Model(a), judge(a.makers)
    folder = a.out / "requests"
    system = (folder / "system.txt").read_text(encoding="utf-8")
    front, rest = (folder / "user.txt").read_text(encoding="utf-8").split("\x00text\x00")
    middle, end = rest.split("\x00question\x00")
    asked = {r["id"]: r for r in rows(a.out / "questions.jsonl")}
    groups = defaultdict(list)
    for t in rows(folder / "tasks.jsonl"):
        groups[t["file"]].append(t)

    def build(t):
        text = (folder / "texts" / f"{t['text']}.txt").read_text(encoding="utf-8")
        user = front + text + middle + asked[t["question"]]["question"] + end
        return [{"role": "system", "content": system}, {"role": "user", "content": user}]

    started = time.time()
    for i, group in enumerate(groups.values(), 1):
        answers = send(group, a.out / "answers.jsonl", model, build)
        wanted = {}
        for t in group:
            r = asked[t["question"]]
            for claim in r["claims"]:
                text = answers[t["id"]]["text"]
                task = verdict_task(makers_judge.format_evaluation_prompt(r["question"], text, claim))
                wanted[task["id"]] = task
        send([wanted[k] for k in sorted(wanted)], a.out / "verdicts.jsonl", model, as_messages, a.parallel)
        spent = (time.time() - started) / 60
        print(
            f"{time.strftime('%H:%M:%S')} file {i} of {len(groups)}, {spent:.0f} minutes since the start",
            flush=True,
        )


# ------------------------------------------------------------------ the scores


def results(a):
    """What the judge said: {(reader, question): [is claim n met?]}, for the files on which every request is answered."""
    makers_judge = judge(a.makers)
    asked = {r["id"]: r for r in rows(a.out / "questions.jsonl")}
    answers = {r["id"]: r for r in rows(a.out / "answers.jsonl")}
    verdicts = {r["id"]: marked(makers_judge, r) for r in rows(a.out / "verdicts.jsonl")}
    number = {f["name"]: f["number"] for f in rows(a.out / "files.jsonl")}
    met, half, used = {}, set(), {}
    for t in rows(a.out / "requests/tasks.jsonl"):
        r = asked[t["question"]]
        ids = []
        if t["id"] in answers:
            text = answers[t["id"]]["text"]
            made = (makers_judge.format_evaluation_prompt(r["question"], text, c) for c in r["claims"])
            ids = [verdict_task(m)["id"] for m in made]
        if not ids or any(i not in verdicts for i in ids):
            half.add(t["file"])
            continue
        met[t["engine"], t["question"]] = [verdicts[i][0] for i in ids]
        used[t["engine"], t["question"]] = {"answer": answers[t["id"]], "verdicts": ids}
    asked = {k: r for k, r in asked.items() if number[r["file"]] not in half}
    for engine in {e for e, _ in met}:
        for k, r in asked.items():
            met.setdefault((engine, k), [False] * len(r["claims"]))  # the reader gave no text
    met = {k: v for k, v in met.items() if k[1] in asked}
    used = {k: v for k, v in used.items() if k[1] in asked}
    valid = [verdicts[i][1] for u in used.values() for i in u["verdicts"]]
    print(f"{len(asked)} questions on files that are done, {len(half)} files not done")
    print(f"{len(valid)} verdicts, {len(valid) - sum(valid)} of them not valid JSON")
    return asked, met, used


def sample(a):
    """150 verdicts by lot, equal parts of every reader and format as far as they go: the question, the claim and the
    answer for a person to judge, without the reader's name and without the judge's verdict. The key lies apart."""
    asked, met, used = results(a)
    lot = random.Random(SEED)
    cells = defaultdict(list)
    for (engine, k), u in used.items():
        cells[engine, asked[k]["format"]] += [
            {
                "engine": engine,
                "question": k,
                "claim": n,
                "verdict": u["verdicts"][n],
                "met": met[engine, k][n],
            }
            for n in range(len(asked[k]["claims"]))
        ]
    for some in cells.values():
        lot.shuffle(some)
    order = sorted(cells)
    lot.shuffle(order)
    drawn = [cells[c][i] for i in range(150) for c in order if i < len(cells[c])][:150]
    lot.shuffle(drawn)
    write(a.out / "sample.key.jsonl", [{"n": n} | d for n, d in enumerate(drawn, 1)])
    shown = []
    for n, d in enumerate(drawn, 1):
        r = asked[d["question"]]
        answer = used[d["engine"], d["question"]]["answer"]["text"]
        shown.append({"n": n, "question": r["question"], "claim": r["claims"][d["claim"]], "answer": answer})
    write(a.out / "sample.jsonl", shown)
    print(len(drawn), "drawn")


def sample_score(a):
    """The judge against the person: OUT/sample.marks has a line `number 0|1` for each verdict of the sample."""
    marks = dict(
        line.split()[:2] for line in (a.out / "sample.marks").read_text().splitlines() if line.strip()
    )
    key = rows(a.out / "sample.key.jsonl")
    wrong = [k for k in key if k["met"] != (marks[str(k["n"])] == "1")]
    accepted = sum(k["met"] for k in wrong)
    print(
        f"{len(wrong)} of {len(key)} differ: {accepted} accepted wrongly, {len(wrong) - accepted} refused wrongly"
    )
    print("by reader", dict(Counter(k["engine"] for k in wrong)), "numbers", [k["n"] for k in wrong])


def score(a):
    formula = makers(
        a.makers / "evaluation.py",
        "EvaluationResult",
        "calculate_categorized_accuracy_metrics",
        dataclass=dataclasses.dataclass,
        field=dataclasses.field,
    )
    asked, met, used = results(a)
    engines = [e for e in READERS if any(k[0] == e for k in met)]
    excel = {
        k: r | {"format": part_of("Excel", r["file"])} for k, r in asked.items() if r["format"] == "Excel"
    }
    found = {}
    for engine in engines:
        rated = [
            formula.EvaluationResult(
                id=k,
                criteria="",
                rationale="",
                score=sum(met[engine, k]) / len(r["claims"]),
                evaluation_success=True,
                total_assertions=len(r["claims"]),
                passed_assertions=sum(met[engine, k]),
            )
            for k, r in asked.items()
        ]
        about = [
            {"id": k, "format": r["format"], "feature": f"{r['format']}: {r['feature']}"}
            for k, r in asked.items()
        ]
        found[engine] = formula.calculate_categorized_accuracy_metrics(rated, about)["by_category"]
        some = [x for x in rated if x.id in excel]
        if some:  # Excel in two parts, by the same formula
            about = [{"id": x.id, "format": excel[x.id]["format"]} for x in some]
            parts = formula.calculate_categorized_accuracy_metrics(some, about)["by_category"]
            found[engine]["format"] |= parts["format"]
    spread = intervals(asked, met, engines) | intervals(excel, met, engines)
    (a.out / "scores.json").write_text(json.dumps({"scores": found, "intervals": spread}, indent=1))
    texts = read_table(a.out / "texts.csv")
    for fmt in ("Word", "Excel", *PARTS, "PowerPoint"):
        some = found[engines[0]]["format"].get(fmt)
        if not some:
            continue
        files = len(
            {r["file"] for r in asked.values() if fmt in (r["format"], part_of(r["format"], r["file"]))}
        )
        print(
            f"\n### {fmt}: {some['total_evaluated']} questions, {some['total_assertions']} claims, {files} files\n"
        )
        print(
            "| reader | score | 95% interval | load() minus this reader | ingest() minus this reader"
            " | all claims met | claims met | cut | no text |"
        )
        print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
        for engine in sorted(engines, key=lambda e: -found[e]["format"][fmt]["accuracy"]):
            m, s = found[engine]["format"][fmt], spread[fmt][engine]
            leads = [s.get(name) if base != engine else None for base, name in LEADS.items()]
            leads = [f"{x[0]:+.1f} ({x[1]:+.1f} to {x[2]:+.1f})" if x else "" for x in leads]
            own = [
                t
                for t in texts
                if t["engine"] == engine and fmt in (t["format"], part_of(t["format"], t["name"]))
            ]
            print(
                f"| {engine} | {100 * m['accuracy']:.1f} | {s['own'][0]:.1f} to {s['own'][1]:.1f}"
                f" | {leads[0]} | {leads[1]}"
                f" | {m['passed_evaluations']} | {m['passed_assertions']} | {sum(t['cut'] == '1' for t in own)}"
                f" | {sum(t['text'] == '0' for t in own)} |"
            )
    print("\nscore by feature")
    for feature in sorted(found[engines[0]]["feature"]):
        n = found[engines[0]]["feature"][feature]["total_evaluated"]
        each = ", ".join(f"{e} {100 * found[e]['feature'][feature]['accuracy']:.0f}" for e in engines)
        print(f"{feature} ({n}): {each}")
    print(
        "\nanswers at the limit of tokens:",
        dict(Counter(e for (e, _), u in used.items() if u["answer"]["finish"] == "length")),
    )


def part_of(fmt, file):
    """The part of the Excel files that a file belongs to, a workbook or a CSV file. Nothing for the other formats."""
    return PARTS[Path(file).suffix.lower() == ".csv"] if fmt == "Excel" else None


# DocTwill's two texts, and the name that the lead of each over another reader has in the intervals
LEADS = {"doctwill": "gap", "doctwill-ingest": "gap_ingest"}


def intervals(asked, met, engines, draws=10_000):
    """95% intervals from drawing the files of a format again with replacement: questions on one file stay together.
    One for the score of each reader, and one for the lead of each of DocTwill's texts over it."""
    found = {}
    for fmt in sorted({r["format"] for r in asked.values()}):
        groups = defaultdict(list)
        for k, r in asked.items():
            if r["format"] == fmt:
                groups[r["file"]].append(k)
        size = [len(g) for g in groups.values()]
        share = {
            e: [sum(100 * sum(met[e, k]) / len(met[e, k]) for k in g) for g in groups.values()]
            for e in engines
        }
        lot = random.Random(SEED)
        means = {e: [] for e in engines}
        for _ in range(draws):
            picks = lot.choices(range(len(size)), k=len(size))
            total = sum(size[i] for i in picks)
            for e in engines:
                means[e].append(sum(share[e][i] for i in picks) / total)

        def ends(values):
            values = sorted(values)
            return values[int(0.025 * draws)], values[int(0.975 * draws) - 1]

        full = {e: sum(share[e]) / sum(size) for e in engines}
        found[fmt] = {}
        for e in engines:
            found[fmt][e] = {"own": ends(means[e])}
            for base, name in LEADS.items():
                if base in means:
                    apart = [x - y for x, y in zip(means[base], means[e], strict=True)]
                    found[fmt][e][name] = (full[base] - full[e], *ends(apart))
    return found


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)

    def whole(s):
        return Path(s).absolute()

    commands = {
        "questions": questions,
        "tika-makers": tika_makers,
        "requests": requests,
        "judge-test": judge_test,
        "run": run,
        "sample": sample,
        "sample-score": sample_score,
        "score": score,
    }
    for name in commands:
        q = sub.add_parser(name)
        q.add_argument("makers", type=whole)
        q.add_argument("out", type=whole)
        if name == "tika-makers":
            q.add_argument("--server", default="http://127.0.0.1:9998")
            q.add_argument("--processes", type=int, default=4)
        if name == "requests":
            q.add_argument("--tokenizer", type=whole, required=True)
            q.add_argument("--engines", nargs="+", default=list(READERS))
        if name in ("judge-test", "run"):
            q.add_argument("--port", type=int, required=True)
            q.add_argument("--model", required=True)
            q.add_argument("--key-file", type=whole, required=True)
            q.add_argument("--parallel", type=int, default=1, help="verdicts in flight")
        if name == "judge-test":
            q.add_argument("--limit", type=int)
    q = sub.add_parser("read")
    q.add_argument("out", type=whole)
    q.add_argument("--envs", type=whole, required=True)
    q.add_argument("--home", type=whole, required=True)
    q.add_argument("--engines", nargs="+", default=[e for e in READERS if e != "tika-makers"])
    q.add_argument("--processes", type=int, default=3)
    a = p.parse_args()
    (commands | {"read": read})[a.command](a)


if __name__ == "__main__":
    main()
