"""A second grader for the answer panel: TypeSafe's Jev decides whether a reply says the same as the expected answer.

grade.py's rules stay. Code decides refusals, questions without an answer, numbers, units, dates and whether a cited
passage holds the answer: Jev cannot turn a wrong number or a wrong unit into a right one. Jev decides only whether a
reply says the same as the expected answer, in other words, another language, another order or with harmless extra
words. It is one Choice question, asked once for each question and reply, for all readers together, of the fixed model
jev-1.14.0.

What is sent, for one reply: the question, the expected answer with its accepted forms and unit, and the reply without
its passage numbers. Nothing else: no passage, document text, file name or hash, reader, scope, project or person. Only
questions whose file has a recorded public address are sent (the corpus manifest and the source lists under
benchmarks/); the others keep the rules alone. The key is read from ~/.config/typesafe/env into the process only, and
the calls run on one machine. Answers and probabilities stay in the JUDGE folder, outside Git.

Before its numbers are used, the judge is proven against labels:
  draw   240 replies drawn by chance over the four cells of the two verdicts (rules and judge both yes, both no, only
         the rules yes, only the judge yes) and over formats and languages, written out shuffled with only the
         question, the expected answer and the reply, for a Claude agent to label before the verdicts are joined.
  again  100 of them asked a second time.
  prove  the threshold for "same" chosen on one half of the labels and measured on the other: agreement, wrongly
         accepted and wrongly refused, for the rules and the judge, overall and per reader, with intervals. The judge
         gives the main number only if it agrees better than the rules, agrees on at least 95 percent, and no
         difference between readers is found for it; otherwise the rules stay the main number and the judge is a
         second opinion.

The second proof is the last. The grader was repaired after faults seen in the first 240 replies, frozen in a commit,
opened once more for six faults found by reading the rules against the questions, and frozen again before the second
draw: the draw records a hash of the grader (grade.py, the reading of words, the gate, the
model and the question put to it), and prove refuses to run if it changed. The second draw takes its pool from every
reply the judge read in the final development panel, less every reply of an earlier draw (by its state as drawn and as
read again, and by its question and reply). It draws by the same cells and strata with the seed SEEDS[1], at most
SIZE replies; a smaller pool is drawn whole and its intervals show what that costs. The drawn rows, the second asking
and the proof stay beside the sample, outside the labeller's folder, which gets blind.md only. The bar stays: 95
percent agreement on the measured half and no difference found between readers, or the rules stay the main number.
There is no third draw. The rules and the gate were opened a third time on 17 December 2026, before any reply to a
held-out question was graded; README.md says why and what changed.

  python -I benchmarks/answers/judge.py ask   PANEL --natural QA/*/dev.jsonl --judge JUDGE
  python -I benchmarks/answers/judge.py draw  PANEL --natural QA/*/dev.jsonl --judge JUDGE --labels LABELS
  python -I benchmarks/answers/judge.py again PANEL --natural QA/*/dev.jsonl --judge JUDGE --labels LABELS
  python -I benchmarks/answers/judge.py prove PANEL --natural QA/*/dev.jsonl --judge JUDGE --labels LABELS
  # the second draw: its sample apart from the labeller's folder, the first draw left out
  python -I benchmarks/answers/judge.py draw  PANEL ... --labels LABELS2 --sample DRAW2/sample.jsonl \
      --exclude LABELS/sample.jsonl
  python -I benchmarks/answers/judge.py again PANEL ... --labels LABELS2 --sample DRAW2/sample.jsonl
  python -I benchmarks/answers/judge.py prove PANEL ... --labels LABELS2 --sample DRAW2/sample.jsonl
"""

from __future__ import annotations

import argparse
import concurrent.futures
import csv
import hashlib
import inspect
import json
import random
import re
import sys
import threading
import time
import urllib.error
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import grade

MODEL = "jev-1.14.0"
ENDPOINT = "https://api.typesafe.ai/v1/systemone"
KEY_FILE = Path.home() / ".config/typesafe/env"
LISTS = (Path.home() / "code/doctwill/dist/real-world-1000/manifest.jsonl", HERE.parent)
NAME = "same_answer"
SAME = "same"
QUESTION = {
    "type": "choice",
    "instructions": (
        "Does `reply` give the same answer to `question` as `expected_answer`? The reply may use other words, another "
        "language or another order, and may add words that change nothing. `accepted_forms` are other ways to write "
        "the expected answer, and `unit` is the unit of its number, when it has one."
    ),
    "criteria": {
        SAME: (
            "The reply gives the expected answer: every part that the question asks for, with the same facts, in any "
            "words, language or order, perhaps with extra words or details that neither change it nor offer another "
            "answer."
        ),
        "part": (
            "The reply gives only a part of the expected answer: at least one part that the question asks for is "
            "missing, though what the reply gives agrees with the expected answer."
        ),
        "several": (
            "The reply offers more than one candidate answer, or hedges between possibilities, so that it does not "
            "commit to the expected answer alone."
        ),
        "other": (
            "The reply gives an answer that differs from or contradicts the expected answer, or does not answer the "
            "question at all."
        ),
    },
}
SIZE = 240  # replies to label
AGAIN = 100  # of them asked a second time
GOAL = 0.95  # agreement the judge needs to give the main number
THRESHOLDS = [round(0.05 * i, 2) for i in range(1, 20)]
SEED = 20261216
SEEDS = (SEED, 20261217)  # the first draw and the second, the last
HASH = re.compile(r"[0-9a-f]{64}")
FORBIDDEN = re.compile(r"doctwill|[0-9a-f]{64}", re.IGNORECASE)
ADDRESS = ("url", "final_url", "source")
CELLS = ("both yes", "both no", "only the rules yes", "only the judge yes")


# ------------------------------------------------------------------------------------------------ what is sent


def list_files(paths):
    """The JSON-lines and CSV lists among `paths`: files as they are, folders searched for them."""
    for path in map(Path, paths):
        if path.is_dir():
            yield from sorted(p for p in path.rglob("*") if p.suffix in (".jsonl", ".csv") and p.is_file())
        elif path.exists():
            yield path


def public_files(paths=LISTS):
    """Hashes of the files with a recorded public address: list rows that name a file by its SHA-256 (`sha256`, or a
    `file` called by its hash) and give an http(s) address (`url`, `final_url` or `source`)."""
    found = set()
    for path in list_files(paths):
        if path.suffix == ".csv":
            with path.open(newline="", encoding="utf-8", errors="replace") as f:
                rows = list(csv.DictReader(f))
        else:
            rows = []
            for line in path.read_text(encoding="utf-8", errors="replace").split("\n"):
                if line.strip():
                    try:
                        rows.append(json.loads(line))
                    except json.JSONDecodeError:
                        continue
        for row in rows:
            if not isinstance(row, dict):
                continue
            if not any(
                isinstance(row.get(k), str) and row[k].startswith(("http://", "https://")) for k in ADDRESS
            ):
                continue
            for k in ("sha256", "file"):
                value = row.get(k)
                if isinstance(value, str):
                    name = value.rsplit("/", 1)[-1].split(".")[0]
                    if HASH.fullmatch(name):
                        found.add(name)
    return found


def state_of(q, answer):
    """What the judge reads about one reply, and nothing more."""
    state = {
        "question": q["question"],
        "expected_answer": q.get("answer") or "",
        "accepted_forms": [f for f in dict.fromkeys(q.get("accept") or []) if f],
    }
    if (q.get("unit") or "").strip():
        state["unit"] = q["unit"].strip()
    state["reply"] = answer
    return state


def not_sendable(state, q):
    """Why a state may not leave the machine, or ''."""
    text = json.dumps(state, ensure_ascii=False)
    if FORBIDDEN.search(text) or q["file"].split(".")[0][:12] in text:
        return "it names the project or a file"
    return ""


def key_of(state):
    """One key per model, question wording and state: the same question and reply are asked once."""
    text = json.dumps(
        {"model": MODEL, "question": QUESTION, "state": state}, ensure_ascii=False, sort_keys=True
    )
    return hashlib.sha256(text.encode()).hexdigest()


def items(panel, natural, lists=LISTS, final=False):
    """The replies the judge reads, one per question and reply, with the readers and requests that gave them, and
    the count of every request by what decides it. Grades nothing."""
    questions = {q["id"]: q for q in grade.jsonl(panel / "questions.jsonl")}
    controls = grade.jsonl(panel / "control.jsonl")
    if natural:
        questions, controls, _ = grade.current(questions, controls, natural, final)
    receipts = {r["id"]: r for r in grade.jsonl(panel / "receipts.jsonl")}
    public = public_files(lists)
    found, counts = {}, Counter()
    for c in controls:
        q = questions[c["question_id"]]
        receipt = receipts.get(c["id"])
        if not c["sent"]:
            counts["nothing sent: code decides"] += 1
            continue
        if receipt is None or receipt.get("finish") != "stop":
            counts["no usable reply: code decides"] += 1
            continue
        if not q.get("answerable", True):
            counts["question without an answer: code decides"] += 1
            continue
        answer, _, refused = grade.reply_of(q, receipt.get("text", ""))
        if refused or not answer:
            counts["refusal: code decides"] += 1
            continue
        if q["file"].split(".")[0] not in public:
            counts["no public address: the rules alone"] += 1
            continue
        state = state_of(q, answer)
        if not_sendable(state, q):
            counts["not sent, it names the project or a file: the rules alone"] += 1
            continue
        key = key_of(state)
        item = found.setdefault(
            key,
            {
                "key": key,
                "state": state,
                "question_id": q["id"],
                "lane": c.get("lane") or q.get("lane", ""),
                "format": q["format"],
                "language": q.get("language", ""),
                "arms": [],
                "requests": 0,
            },
        )
        if c["arm"] not in item["arms"]:
            item["arms"].append(c["arm"])
        item["requests"] += 1
        counts["read by the judge"] += 1
    counts["questions"] = len({c["question_id"] for c in controls})
    counts["questions with a public address"] = len(
        {c["question_id"] for c in controls if questions[c["question_id"]]["file"].split(".")[0] in public}
    )
    return found, counts, questions


# ------------------------------------------------------------------------------------------------ asking


def load_key(path=KEY_FILE):
    """The API key, from `TYPESAFE_API_KEY=...` in the key file. It stays in this process and is never printed."""
    for line in path.read_text().splitlines():
        name, _, value = line.strip().removeprefix("export ").partition("=")
        if name.strip() == "TYPESAFE_API_KEY" and value.strip():
            return value.strip().strip("'\"")
    raise SystemExit(f"No TYPESAFE_API_KEY in {path}")


def call(state, key, attempts=8, opener=urllib.request.urlopen):
    """Ask the judge about one state. Retries what the service asks to retry, with growing waits."""
    body = json.dumps(
        {"model": MODEL, "state": state, "questions": {NAME: QUESTION}}, ensure_ascii=False
    ).encode()
    for attempt in range(attempts):
        request = urllib.request.Request(
            ENDPOINT,
            data=body,
            headers={"Authorization": f"Bearer {key}", "Content-Type": "application/json"},
        )
        started = time.monotonic()
        try:
            with opener(request, timeout=120) as response:
                data = json.loads(response.read())
        except urllib.error.HTTPError as e:
            if e.code in (408, 429, 500, 502, 503, 504, 529) and attempt + 1 < attempts:
                time.sleep(min(float(e.headers.get("retry-after") or 2**attempt), 60))
                continue
            raise RuntimeError(
                f"TypeSafe answered {e.code}: {e.read()[:300].decode(errors='replace')}"
            ) from None
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
            if attempt + 1 < attempts:
                time.sleep(2**attempt)
                continue
            raise RuntimeError(f"TypeSafe could not be reached: {e}") from None
        if data.get("model") != MODEL:
            raise RuntimeError(f"Answered by {data.get('model')}, not {MODEL}")
        answer = data["answers"][NAME]
        return {
            "model": data["model"],
            "choice": answer["choice"],
            "confidence": answer["confidence"],
            "probabilities": answer["probabilities"],
            "usage": data.get("usage", {}),
            "seconds": round(time.monotonic() - started, 2),
        }
    raise RuntimeError("unreachable")


def read_answers(path):
    """The judge's answers by key; the last one counts when a key was asked twice into one file."""
    return {r["key"]: r for r in grade.jsonl(path)} if Path(path).exists() else {}


def ask_many(todo, path, ask, workers=8):
    """Ask every state of `todo` (key -> state) and append each answer to `path` as it comes, so a stopped run
    continues where it stopped."""
    lock = threading.Lock()
    path.parent.mkdir(parents=True, exist_ok=True)
    done = 0
    with path.open("a", encoding="utf-8") as f, concurrent.futures.ThreadPoolExecutor(workers) as pool:
        futures = {pool.submit(ask, state): key for key, state in todo.items()}
        for future in concurrent.futures.as_completed(futures):
            row = {"key": futures[future], **future.result(), "asked": time.strftime("%Y-%m-%dT%H:%M:%S%z")}
            with lock:
                f.write(json.dumps(row, ensure_ascii=False) + "\n")
                f.flush()
            done += 1
            if done % 250 == 0:
                print(f"{done} of {len(todo)} asked", file=sys.stderr)
    return done


# ------------------------------------------------------------------------------------------------ verdicts


def gate(q, answer):
    """Code's part of the judge's verdict: may this reply be right at all? Its unit must pass grade.py's unit rule (a unit
    that neither the answer nor the question has is left to the judge: "574 mm" for an answer that is only "574"), and
    the numbers and dates of some form of the answer must be in it, with no number, date or code that neither the answer
    nor the question explains. Numbers, dates and codes are read as the rules read them (grade.fit): in the question's
    language, rounded only as a measure allows, a sum shown before its result by its result, the rest of a form with a
    date beside that date. A form without digits leaves the decision to the judge only when no number of the reply is
    left unexplained by every form and by the question: "5" is never right for "four". Words, and a code that the reply
    says in words, are for the judge."""
    forms = [q.get("answer") or "", *(q.get("accept") or [])]
    check = grade.unit_check(answer, q, forms)
    if check == "wrong unit" or (check in grade.BARE and not grade.bare_allowed(q, forms)):
        return False
    question = q.get("question", "")
    if grade.matches(answer, forms, question, q):
        return True
    reply_dates = grade.dates(answer)
    for form in forms:
        if not form:
            continue
        form_dates = grade.dates(form)
        if form_dates and not (reply_dates & form_dates):
            continue
        if grade.fit(answer, form, forms, question, q).open:
            return True
    return False


def verdicts(panel, natural, judge_dir, lists=LISTS, final=False):
    """Every reply the judge read, with the rules' verdict, code's gate and the judge's probability of "same"."""
    found, counts, questions = items(panel, natural, lists, final)
    answered = read_answers(Path(judge_dir) / "answers.jsonl")
    missing = [k for k in found if k not in answered]
    if missing:
        raise SystemExit(f"{len(missing)} replies were not asked yet: run `judge.py ask` first")
    rows = []
    for key, item in found.items():
        q = questions[item["question_id"]]
        answer = item["state"]["reply"]
        rule, _, _ = grade.rules_verdict(q, answer)
        rows.append(
            {
                **item,
                "rules": int(bool(rule)),
                "gate": int(gate(q, answer)),
                "p_same": float(answered[key]["probabilities"][SAME]),
                "choice": answered[key]["choice"],
            }
        )
    return rows, counts


def judged(row, threshold):
    return int(bool(row["gate"]) and row["p_same"] >= threshold)


def cell(row, threshold=0.5):
    rules, judge = row["rules"], judged(row, threshold)
    return (
        CELLS[0] if rules and judge else CELLS[1] if not (rules or judge) else CELLS[2] if rules else CELLS[3]
    )


# ------------------------------------------------------------------------------------------------ the draw


def draw(rows, size=SIZE, seed=SEED):
    """`size` replies by chance: as even as possible over the four cells, and within a cell, in turn over its formats
    and languages. Returns the drawn rows with the size of their cell in the whole and in the draw."""
    rng = random.Random(seed)
    by_cell = defaultdict(list)
    for row in sorted(rows, key=lambda r: r["key"]):
        by_cell[cell(row)].append(row)
    quota, left = {}, size
    open_cells = [c for c in CELLS if by_cell[c]]
    while open_cells and left:
        share = max(1, left // len(open_cells))
        for c in list(open_cells):
            take = min(share, len(by_cell[c]) - quota.get(c, 0), left)
            quota[c] = quota.get(c, 0) + take
            left -= take
            if quota[c] == len(by_cell[c]):
                open_cells.remove(c)
            if not left:
                break
    drawn = []
    for c in CELLS:
        strata = defaultdict(list)
        for row in by_cell[c]:
            strata[row["format"], row["language"]].append(row)
        order = sorted(strata)
        rng.shuffle(order)
        for name in order:
            rng.shuffle(strata[name])
        chosen = []
        while len(chosen) < quota.get(c, 0):
            for name in order:
                if strata[name] and len(chosen) < quota[c]:
                    chosen.append(strata[name].pop())
        drawn += [{**row, "cell": c, "cell_size": len(by_cell[c]), "cell_drawn": quota[c]} for row in chosen]
    rng.shuffle(drawn)
    for i, row in enumerate(drawn, 1):
        row["label_id"] = f"L{i:03d}"
    return drawn


def drawn_before(paths):
    """A test for replies of earlier draws: the same state as drawn or as read again, or the same question and reply."""
    keys, pairs = set(), set()
    for path in paths:
        for row in grade.jsonl(path):
            s = row["state"]
            for reply in (s["reply"], grade.read_reply(s["reply"])[0]):
                keys.add(key_of({**s, "reply": reply}))
                pairs.add((row["question_id"], reply))
    return lambda r: r["key"] in keys or (r["question_id"], r["state"]["reply"]) in pairs


def grader_hash():
    """The grader as it decides: grade.py, the reading of words it imports, the gate, the model and its question."""
    h = hashlib.sha256()
    for path in (Path(grade.__file__), Path(grade.norm.__code__.co_filename)):
        h.update(path.read_bytes())
    h.update(inspect.getsource(gate).encode())
    h.update(json.dumps({"model": MODEL, "question": QUESTION}, sort_keys=True).encode())
    return h.hexdigest()


def as_labelled(drawn, questions, answered):
    """The drawn replies as the labeller saw them: the question, expected answer, accepted forms and unit of the
    draw, even when a checker changed the question later. The reply is read again by the reader as it is now, so a
    fault fixed in reading replies after the draw reaches the proof. Verdicts come from the grader's code as it is now
    and from the judge's answer for that state. A reply keeps its place in the draw (its cell and the readers that gave
    it). `questions`: id -> question, for the fields the state does not hold."""
    out = []
    for row in drawn:
        s = row["state"]
        state = {**s, "reply": grade.read_reply(s["reply"])[0]}
        key = key_of(state)
        if key not in answered:
            raise SystemExit(
                f"{row['label_id']}: the judge was not asked about this reply: run `judge.py ask`"
            )
        q = {
            **questions[row["question_id"]],
            "question": s["question"],
            "answer": s["expected_answer"],
            "accept": s["accepted_forms"],
            "unit": s.get("unit", ""),
        }
        rule, _, _ = grade.rules_verdict(q, state["reply"])
        out.append(
            {
                **row,
                "key": key,
                "state": state,
                "rules": int(bool(rule)),
                "gate": int(gate(q, state["reply"])),
                "p_same": float(answered[key]["probabilities"][SAME]),
                "choice": answered[key]["choice"],
                "read_again": int(state["reply"] != s["reply"]),
            }
        )
    return out


def blind(drawn):
    """The labelling sheet: the question, the expected answer and the reply, nothing that tells a verdict or a reader."""
    lines = [
        "# Replies to label",
        "",
        "For each: right or wrong, from the question, the expected answer and the reply alone.",
        "",
    ]
    for row in sorted(drawn, key=lambda r: r["label_id"]):
        s = row["state"]
        unit = f" (unit: {s['unit']})" if s.get("unit") else ""
        lines += [
            f"## {row['label_id']}",
            f"- question: {s['question']}",
            f"- expected answer: {s['expected_answer']}{unit}",
            f"- reply: {s['reply']}",
            "",
        ]
    return "\n".join(lines)


# ------------------------------------------------------------------------------------------------ the proof


def weighted(rows, value, weight):
    total = sum(weight(r) for r in rows)
    return sum(weight(r) * value(r) for r in rows) / total if total else None


def measures(rows, verdict, weight):
    """Agreement with the labels, wrongly accepted (a share of the wrong replies) and wrongly refused (a share of the
    right ones), each weighted back to the whole."""
    right = [r for r in rows if r["label"]]
    wrong = [r for r in rows if not r["label"]]
    return {
        "agreement": weighted(rows, lambda r: verdict(r) == r["label"], weight),
        "wrongly_accepted": weighted(wrong, verdict, weight),
        "wrongly_refused": weighted(right, lambda r: 1 - verdict(r), weight),
        "replies": len(rows),
    }


def bootstrap(rows, function, samples=2000, seed=SEED):
    """A 95% interval of `function` over resamples of the replies, within their cells."""
    rng = random.Random(seed)
    by_cell = defaultdict(list)
    for r in rows:
        by_cell[r["cell"]].append(r)
    values = []
    for _ in range(samples):
        resample = [x for group in by_cell.values() for x in rng.choices(group, k=len(group))]
        value = function(resample)
        if value is not None:
            values.append(value)
    if not values:
        return None, None
    values.sort()
    return values[int(0.025 * len(values))], values[max(0, int(0.975 * len(values)) - 1)]


def halves(rows, seed=SEED):
    """Two halves by chance, each with its share of every cell."""
    rng = random.Random(seed + 1)
    first, second = [], []
    by_cell = defaultdict(list)
    for r in sorted(rows, key=lambda r: r["label_id"]):
        by_cell[r["cell"]].append(r)
    for c in CELLS:
        group = by_cell[c]
        rng.shuffle(group)
        first += group[: len(group) // 2]
        second += group[len(group) // 2 :]
    return first, second


def cell_weight(rows):
    """Each reply stands for its cell's replies in the whole, so shares are those of the whole, not of the draw."""
    drawn = Counter(r["cell"] for r in rows)
    sizes = {r["cell"]: r["cell_size"] for r in rows}
    return lambda r: sizes[r["cell"]] / drawn[r["cell"]]


def choose_threshold(rows):
    """The threshold for "same" with the best weighted agreement; of equals, the one nearest 0.5."""
    weight = cell_weight(rows)
    scored = [
        (weighted(rows, lambda r, t=t: judged(r, t) == r["label"], weight), -abs(t - 0.5), t)
        for t in THRESHOLDS
    ]
    return max(scored)[2]


def bias(rows, verdict, weight):
    """How much a grader would raise a score over the labels: its share of yes minus the labels' share of yes."""
    return weighted(rows, lambda r: verdict(r) - r["label"], weight)


def unequal(rows, verdict, readers, samples=2000, seed=SEED):
    """Readers whose bias differs from the overall bias with 95% confidence for all readers together (Bonferroni):
    their 1 - 0.05/len(readers) interval of the difference excludes zero."""
    weight = cell_weight(rows)
    rng = random.Random(seed + 2)
    by_cell = defaultdict(list)
    for r in rows:
        by_cell[r["cell"]].append(r)
    found = {}
    tail = 0.05 / len(readers) / 2
    for reader in readers:
        values = []
        for _ in range(samples):
            resample = [x for group in by_cell.values() for x in rng.choices(group, k=len(group))]
            mine = [r for r in resample if reader in r["arms"]]
            if not mine:
                continue
            values.append(bias(mine, verdict, weight) - bias(resample, verdict, weight))
        if not values:
            continue
        values.sort()
        low, high = values[int(tail * len(values))], values[max(0, int((1 - tail) * len(values)) - 1)]
        found[reader] = {"low": round(low, 4), "high": round(high, 4), "unequal": low > 0 or high < 0}
    return found


def prove(labelled, again_rows=None):
    """Threshold on the first half, every measure on the second. `labelled`: drawn rows with `label` (1 right, 0
    wrong). `again_rows`: key -> the second answer."""
    first, second = halves(labelled)
    threshold = choose_threshold(first)
    weight = cell_weight(second)
    graders = {"rules": lambda r: r["rules"], "judge": lambda r, t=threshold: judged(r, t)}
    out = {
        "model": MODEL,
        "threshold": threshold,
        "first_half": len(first),
        "second_half": len(second),
        "graders": {},
    }
    for name, verdict in graders.items():
        m = measures(second, verdict, weight)
        for key in ("agreement", "wrongly_accepted", "wrongly_refused"):
            # resampling within cells keeps each cell's count, so cell_weight gives the half's own weights
            low, high = bootstrap(
                second, lambda rows, key=key, verdict=verdict: measures(rows, verdict, cell_weight(rows))[key]
            )
            m[key + "_low"], m[key + "_high"] = low, high
        readers = sorted({a for r in second for a in r["arms"]})
        m["per_reader"] = {
            reader: measures([r for r in second if reader in r["arms"]], verdict, weight)
            for reader in readers
        }
        m["bias"] = bias(second, verdict, weight)
        m["unequal"] = unequal(second, verdict, readers)
        out["graders"][name] = m
    judge, rules = out["graders"]["judge"], out["graders"]["rules"]
    reasons = []
    if judge["agreement"] < GOAL:
        reasons.append(f"the judge agrees on {judge['agreement']:.1%}, under {GOAL:.0%}")
    if judge["agreement"] <= rules["agreement"]:
        reasons.append("the judge agrees no better than the rules")
    treated = sorted(r for r, v in judge["unequal"].items() if v["unequal"])
    if treated:
        reasons.append("a difference between readers was found for the judge: " + ", ".join(treated))
    out["main"] = "rules" if reasons else "judge"
    out["why"] = reasons or [
        "the judge agrees better than the rules, on at least 95%, and no difference between readers was found for it"
    ]
    if again_rows:
        by_key = {r["key"]: r for r in labelled}
        changed_choice = changed_verdict = 0
        largest = 0.0
        for key, second_answer in again_rows.items():
            row = by_key[key]
            p = float(second_answer["probabilities"][SAME])
            changed_choice += second_answer["choice"] != row["choice"]
            changed_verdict += judged(row, threshold) != judged({**row, "p_same": p}, threshold)
            largest = max(largest, abs(p - row["p_same"]))
        out["again"] = {
            "asked": len(again_rows),
            "choice_changed": changed_choice,
            "verdict_changed": changed_verdict,
            "largest_change_of_p_same": round(largest, 4),
        }
    return out


def proof_md(out, counts):
    lines = [
        "# Is the judge good enough?",
        "",
        *(
            [
                (
                    f"Draw {d['round']}: {d['drawn']} replies from a pool of {d['pool']} (seed {d['seed']}, at most "
                    f"{d['cap']}; {d['left_out']} replies of earlier draws left out). Grader hash `{d['grader'][:16]}`, "
                    "unchanged since the draw."
                ),
                "",
            ]
            if (d := out.get("draw"))
            else []
        ),
        (
            f'Model `{MODEL}`, one Choice question. Labels by a Claude agent, no human. Threshold for "same" chosen '
            f"on {out['first_half']} labelled replies: **{out['threshold']}**. Measured on the other "
            f"{out['second_half']}, weighted back to the whole."
        ),
        "",
        "| grader | agreement (95%) | wrongly accepted (95%) | wrongly refused (95%) | bias |",
        "|---|---|---|---|---:|",
    ]

    def show(m, key):
        value, low, high = m[key], m[key + "_low"], m[key + "_high"]
        if value is None:
            return ""
        return f"{value:.1%} ({low:.1%}–{high:.1%})" if low is not None else f"{value:.1%}"

    for name, m in out["graders"].items():
        lines.append(
            f"| {name} | {show(m, 'agreement')} | {show(m, 'wrongly_accepted')} | {show(m, 'wrongly_refused')} | "
            f"{m['bias']:+.1%} |"
        )
    lines += [
        "",
        "Per reader: agreement (replies), and the grader's bias for the reader less its bias for all, with its interval",
        "(Bonferroni over the readers). The rule for the main number asks this of the judge; it is shown for both.",
        '"No difference found" is not "the same": with few replies the interval is wide, and the replies and the',
        "interval stand beside it.",
        "",
        "| reader | rules | judge | rules: the reader against all | judge: the reader against all |",
    ]
    lines.append("|---|---|---|---|---|")
    rules, judge = out["graders"]["rules"], out["graders"]["judge"]

    def differs(grader, reader):
        n = grader["per_reader"][reader]["replies"]
        u = grader["unequal"].get(reader)
        if not u:
            return f"not measured ({n} replies)"
        found = "difference found" if u["unequal"] else "no difference found"
        return f"{found} ({n} replies, {u['low']:+.2f} to {u['high']:+.2f})"

    for reader in sorted(judge["per_reader"]):
        r, j = rules["per_reader"][reader], judge["per_reader"][reader]
        lines.append(
            f"| {reader} | {r['agreement']:.1%} ({r['replies']}) | {j['agreement']:.1%} ({j['replies']}) | "
            f"{differs(rules, reader)} | {differs(judge, reader)} |"
        )
    if out.get("read_again"):
        lines += [
            "",
            (
                f"{out['read_again']} drawn replies were read again after the draw, when the grader learned to take "
                "off a passage number after a bar, a full stop 。 or a line break; they keep their place in the draw "
                "and take the verdicts of the fixed reading."
            ),
        ]
    if "again" in out:
        a = out["again"]
        lines += [
            "",
            (
                f"Asked again: {a['asked']} replies; the choice changed on {a['choice_changed']}, the verdict on "
                f"{a['verdict_changed']}; the largest change of p(same) was {a['largest_change_of_p_same']}."
            ),
        ]
    lines += ["", f"**Main number: {out['main']}.** " + "; ".join(out["why"]) + ".", "", "Requests:", ""]
    lines += [f"- {k}: {v}" for k, v in sorted(counts.items())]
    return "\n".join(lines) + "\n"


# ------------------------------------------------------------------------------------------------ commands


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("command", choices=["ask", "draw", "again", "prove"])
    p.add_argument("panel", type=Path)
    p.add_argument("--natural", nargs="*", type=Path, default=[])
    p.add_argument("--judge", type=Path, required=True, help="the judge's folder, outside Git")
    p.add_argument("--labels", type=Path, help="the labelling folder, outside Git")
    p.add_argument(
        "--lists", nargs="*", type=Path, default=list(LISTS), help="lists that record public addresses"
    )
    p.add_argument(
        "--sample",
        type=Path,
        help="the drawn replies with their verdicts, outside the labeller's folder (default: LABELS/sample.jsonl)",
    )
    p.add_argument(
        "--exclude",
        nargs="*",
        type=Path,
        default=[],
        help="samples of earlier draws: their replies are left out",
    )
    p.add_argument("--workers", type=int, default=8)
    p.add_argument("--final", action="store_true", help="allow held-out question files (the final run only)")
    a = p.parse_args()
    a.judge.mkdir(parents=True, exist_ok=True)
    if a.command == "ask":
        found, counts, _ = items(a.panel, a.natural, a.lists, a.final)
        answered = read_answers(a.judge / "answers.jsonl")
        todo = {k: v["state"] for k, v in found.items() if k not in answered}
        key = load_key()
        asked = ask_many(todo, a.judge / "answers.jsonl", lambda state: call(state, key), a.workers)
        (a.judge / "counts.json").write_text(json.dumps(dict(counts), indent=1) + "\n")
        print(f"{len(found)} replies to judge, {asked} asked now, {len(found) - len(todo)} known before")
        for k, v in sorted(counts.items()):
            print(f"  {k}: {v}")
        return
    if a.labels is None:
        raise SystemExit("--labels is needed")
    a.labels.mkdir(parents=True, exist_ok=True)
    sample = a.sample or a.labels / "sample.jsonl"
    beside = (
        sample.parent
    )  # the draw's record, the second asking and the proof: never in the labeller's folder alone
    beside.mkdir(parents=True, exist_ok=True)
    if a.command == "draw":
        if sample.exists():
            raise SystemExit(f"{sample} exists: a draw is made once")
        if len(a.exclude) >= len(SEEDS):
            raise SystemExit(f"{len(SEEDS)} draws are all there is: no third round")
        if a.exclude and sample.parent.resolve() == a.labels.resolve():
            raise SystemExit("--sample must lie outside the labeller's folder")
        rows, counts = verdicts(a.panel, a.natural, a.judge, a.lists, a.final)
        before = drawn_before(a.exclude)
        pool = [r for r in rows if not before(r)]
        seed = SEEDS[len(a.exclude)]
        drawn = draw(pool, SIZE, seed)
        with sample.open("w", encoding="utf-8") as f:
            for row in drawn:
                f.write(json.dumps(row, ensure_ascii=False) + "\n")
        record = {
            "round": len(a.exclude) + 1,
            "pool": len(pool),
            "left_out": len(rows) - len(pool),
            "seed": seed,
            "cap": SIZE,
            "drawn": len(drawn),
            "cells": dict(Counter(r["cell"] for r in drawn)),
            "grader": grader_hash(),
        }
        (beside / "draw.json").write_text(json.dumps(record, indent=1) + "\n")
        (a.labels / "blind.md").write_text(blind(drawn), encoding="utf-8")
        print(
            f"{len(drawn)} replies drawn from a pool of {len(pool)} ({record['left_out']} left out as drawn before): "
            + str(record["cells"])
        )
        return
    record = json.loads((beside / "draw.json").read_text()) if (beside / "draw.json").exists() else None
    if record and record["grader"] != grader_hash():
        raise SystemExit("the grader changed after the draw: a draw proves only the grader it was drawn with")
    _, counts, now = items(a.panel, a.natural, a.lists, a.final)
    questions = {q["id"]: q for q in grade.jsonl(a.panel / "questions.jsonl")} | now
    answered = read_answers(a.judge / "answers.jsonl")
    drawn = as_labelled(grade.jsonl(sample), questions, answered)
    if a.command == "again":
        chosen = random.Random(SEED + 3).sample(
            sorted(drawn, key=lambda r: r["label_id"]), min(AGAIN, len(drawn))
        )
        key = load_key()
        path = beside / "again.jsonl"
        if path.exists():
            raise SystemExit(f"{path} exists: the second asking is made once")
        ask_many({r["key"]: r["state"] for r in chosen}, path, lambda state: call(state, key), a.workers)
        print(f"{len(chosen)} replies asked a second time")
        return
    labels = {r["label_id"]: r for r in grade.jsonl(a.labels / "labels.jsonl")}
    if set(labels) != {r["label_id"] for r in drawn}:
        raise SystemExit("Every drawn reply needs exactly one label")
    labelled = [{**r, "label": int(labels[r["label_id"]]["label"] == "right")} for r in drawn]
    again_rows = read_answers(beside / "again.jsonl")
    out = prove(labelled, again_rows)
    out["read_again"] = sum(r["read_again"] for r in drawn)
    out["requests"] = dict(counts)
    out["question_files"] = {str(f): hashlib.sha256(f.read_bytes()).hexdigest() for f in a.natural}
    if record:
        out["draw"] = record
    with (beside / "proof-rows.jsonl").open("w", encoding="utf-8") as f:
        for row in labelled:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
    (beside / "proof.json").write_text(json.dumps(out, indent=1) + "\n")
    (beside / "proof.md").write_text(proof_md(out, counts), encoding="utf-8")
    print(proof_md(out, counts))


if __name__ == "__main__":
    main()
