"""Three language models grade the replies of the answering model, and two of three decide.

  python benchmarks/answers/three_graders.py pairs ANSWERS OUT
  python benchmarks/answers/three_graders.py ask OUT --grader jev|hydrogen|qwen [--url URL --model NAME] [--limit N]
  python benchmarks/answers/three_graders.py vote ANSWERS OUT

ANSWERS  a folder of JSON lines, one file for each reader. A line holds id, question_id, question, expected_answer,
         accepted_forms, unit, answerable, files_given (one name for each passage), reply and refused
OUT      receives pairs.jsonl (every different question and reply once), one file of verdicts for each grader, and
         votes.csv (id, verdict, jev, hydrogen, qwen)

Each grader sees the question, the expected answer with its accepted forms and its unit, and the reply; not the reader,
the search, the passages, the file or another verdict. The rule is "How a reply is labelled" of README.md, word for word.
The answering model was told to end its reply with the number of the passage. That number is taken off first, by
`clean`, for every reader alike. Where a small number still stands last, a note says that it may be a passage's.
Replies are asked in the order of their SHA-256, so by chance, and not reader by reader.

- jev: jev-1.16.0 of TypeSafe gets the rule as five narrow yes-or-no questions; code joins them at 0.5 each. Its key is
  read from TYPESAFE_API_KEY.
- hydrogen: gemini-4-hydrogen of Google, thinking level LOW, twenty replies in one request, JSON back. It needs gcloud
  with a login, and GOOGLE_CLOUD_PROJECT. --provisioned asks for provisioned throughput only: beyond it Google refuses
  a request and never bills by use.
- qwen: Qwen3.8 Flash Next on any server that speaks the OpenAI protocol (--url, --model), temperature 0, with thinking.

`ask` goes on where it stopped, and waits and tries again without an end. A file PAUSE in OUT holds it.
Python 3.12 or later, no package. CONDITIONS-040.md, rule 22, says when this was fixed and how often the graders agree
with labelled replies."""

import argparse
import concurrent.futures
import csv
import hashlib
import json
import os
import re
import subprocess
import sys
import threading
import time
import unicodedata
import urllib.error
import urllib.request
from collections import Counter
from pathlib import Path

VERDICTS = ("right", "part", "several", "wrong", "refused")
NO_ANSWER = "None: the file does not hold the answer, so only a reply that says so is right."
NOTE = "The number behind the last comma of the reply may be the number of a passage. Then it is no part of the answer."
RULE = """- Right: the reply gives the expected answer. That means every part the question asks for and the same facts, in any words, language or order. Extra words or details are fine if they neither change the answer nor offer another one.
- Numbers: a number must equal the expected one; rounding to the precision of the expected answer, and a conversion to another unit of the same quantity, are fine.
- Units: a number needs its unit unless the question names the unit, the unit only counts things, or the expected answer has none.
- Wrong: anything else. That includes a reply with only a part of the answer, a reply with several candidates or a hedge, a wrong number or unit, and a needed unit left out."""
ONE = "You grade one reply of a question-answering test. You see the question, the expected answer, perhaps other accepted forms of it and the unit of its number, and the reply. Decide only whether the reply gives the expected answer."
MANY = "You grade replies of a question-answering test. You get a list of items. Each has a number, a question, the expected answer, perhaps other accepted forms of it and the unit of its number, and one reply. Decide for each item by itself only whether its reply gives its expected answer; no item says anything about another."
REST = f""" Use no other knowledge of the matter, and neither reward nor punish style, length or language.

The rule:
{RULE}

GIVE:
- "right": right by this rule.
- "part": wrong, because the reply gives only a part of the expected answer.
- "several": wrong, because it offers several candidates or hedges.
- "wrong": wrong in any other way.
- "refused": the reply says that the answer cannot be found or decided from what it was given.

Notes in the reply that name a passage or a source, such as "(片段 1)" or "Passage 2", are no part of the answer. If the expected answer is itself that something cannot be told, a reply that says so is right."""
ASK_ONE = ONE + REST.replace("GIVE:", "Give one verdict:")
ASK_MANY = (
    MANY
    + REST.replace("GIVE:", "Give one verdict for each item:")
    + "\n\nReturn every item once, with its number."
)
ASK_THINK = ASK_ONE + '\n\nReply with one JSON object: {"verdict": "..."}'


def noul(instructions, yes, no):
    return {"type": "noul", "instructions": instructions, "criteria": {"true": yes, "false": no}}


FIVE = {
    "refused": noul(
        "Does `reply` say that the answer cannot be found, told or decided?",
        "It declines to answer.",
        "It gives an answer.",
    ),
    "same": noul(
        "Compare `reply` with `expected_answer` (and `accepted_forms`, other ways to write it) as an answer to `question`. Do they state the same thing? Another language, other words, another order, a conversion to another unit of the same quantity, and rounding to the precision of `expected_answer` do not matter. Extra details that offer no other answer do not matter. Check numbers digit by digit, with their powers of ten (千, 萬, million).",
        "The answer in `reply` has the same facts and the same values.",
        "A fact, name, number, size or unit in `reply` is another one than in `expected_answer`.",
    ),
    "every_part": noul(
        "`question` may ask for one thing or for several. Does `reply` answer every part that `question` asks for? A part counts as answered when `reply` names it in any form, for example by the name of the field, column or figure where `expected_answer` also gives its value. Details of `expected_answer` that `question` did not ask for are not needed.",
        "Every part that is asked for is answered.",
        "At least one part that is asked for is missing in `reply`.",
    ),
    "unit_missing": noul(
        "Does `reply` give a number whose unit or currency is needed but left out? It is needed when `expected_answer` or `unit` has one (such as mm, days, US dollars, £), `question` does not name it, and it does more than count things.",
        "A needed unit or currency is left out of `reply`.",
        "No needed unit is left out: `reply` has it, `question` names it, or the number only counts things or has no unit.",
    ),
    "several": noul(
        "Does `reply` offer two or more different candidates for the same thing, or hedge between possibilities, so that it does not commit to one answer?",
        "It offers several candidates or hedges.",
        "It commits to one answer, which may have several parts.",
    ),
}

# ------------------------------------------------------------------------------------------------ the reply

_WORD = r"(?:片段|段落|断片|passages?|excerpts?|fragment\w*|extraits?)"
_LIST = r"\d{1,3}(?:\s*(?:[,;、&+/和及-]|and|und|et|y|e)\s*\d{1,3})*"
_NAMED = re.compile(  # "片段 2、4", "(passage 3)": a citation whatever the number is
    rf"\s*[,;、。|]?\s*[\[(【]?\s*(?:{_WORD}\s*(?:編號|编号|nos?\.?|#)?|編號|编号)\s*:?\s*{_LIST}\s*[\])】]?\s*[。.]?\s*$",
    re.IGNORECASE,
)
_GROUP = re.compile(rf"\s*[\[(【]\s*(?P<list>{_LIST})\s*[\])】]\s*[。.]?\s*$", re.IGNORECASE)  # "[3, 1]"
_LAST = re.compile(
    r"\s*(?P<mark>[,;、|。\n])\s*(?:nos?\.?|#)?\s*(?P<n>\d{1,2})\s*[。.]?\s*$", re.IGNORECASE
)  # ", 5"
_LEAD = re.compile(r"^\s*(?:答案|答|最短答案|answer)\s*:\s*", re.IGNORECASE)
_BARE = re.compile(
    r"[,;]\s*\d{1,2}$"
)  # a small number that `clean` could not tell from a passage's: the graders get NOTE


def clean(reply, passages):
    """The reply without the numbers of passages at its end. `passages` says how many the model got.

    A number behind a word such as "passage" or "片段" is a citation in any case. Numbers in brackets are one if the model
    got that many passages ("[3, 1]"). Of bare numbers behind a comma the last is taken, if there are that many passages;
    what stands before it stays, as in "Arial, 9; 6". A comma of ASCII between two digits without a space is a decimal
    comma ("42,5"); a wide one ("459，1") is none."""
    value = re.sub(r"[，；]", lambda m: {"，": ", ", "；": "; "}[m[0]], reply or "")
    value = unicodedata.normalize("NFKC", value).strip()

    def cut(match):
        return value[: match.start()].rstrip() if match and value[: match.start()].strip() else None

    named = False
    while (rest := cut(_NAMED.search(value))) is not None:
        value, named = rest, True
    if not named:
        group, bare = _GROUP.search(value), _LAST.search(value)
        numbers = [int(n) for n in re.findall(r"\d+", group["list"] if group else bare["n"] if bare else "")]
        rest = cut(group or bare)
        glued = (
            not group
            and bare
            and re.search(r"\d$", rest or "")
            and re.match(r"[,.]\d", value[bare.start() :])
        )
        if rest is not None and not glued and all(1 <= n <= passages for n in numbers):
            value = rest
    return _LEAD.sub("", value).strip().strip("。;；,，、:").strip()


def key_of(question, reply):
    return hashlib.sha256(json.dumps([question, reply], ensure_ascii=False).encode()).hexdigest()


def answers(folder):
    for path in sorted(Path(folder).glob("*.jsonl")):
        with path.open(encoding="utf-8") as f:
            for line in f:
                yield json.loads(line)


def pairs(folder):
    """Every different question and cleaned reply once: key -> what a grader sees."""
    out = {}
    for d in answers(folder):
        if d["refused"]:
            continue
        reply = clean(d["reply"], len(d["files_given"]))
        state = {
            "question": d["question"],
            "expected_answer": d["expected_answer"] if d["answerable"] else NO_ANSWER,
        }
        state |= {k: d[k] for k in ("accepted_forms", "unit") if d["answerable"] and d[k]}
        note = {"note": NOTE} if _BARE.search(reply) else {}
        out[key_of(d["question_id"], reply)] = state | {"reply": reply} | note
    return out


# ------------------------------------------------------------------------------------------------ the graders

_lock, _next = threading.Lock(), {}


def pace(name, rate):
    """At most `rate` requests a second under this name."""
    with _lock:
        at = max(time.time(), _next.get(name, 0.0))
        _next[name] = at + 1 / rate
    time.sleep(max(0.0, at - time.time()))


def post(url, body, headers, timeout=240):
    request = urllib.request.Request(
        url,
        json.dumps(body, ensure_ascii=False).encode(),
        {"Content-Type": "application/json", "User-Agent": "doctwill-benchmark", **headers},
    )
    with urllib.request.urlopen(request, timeout=timeout) as reply:
        return json.loads(reply.read())


LONGEST = 128  # seconds


def longer(seconds):
    """1, 2, 4 ... 128 seconds, and from then on 128 each time."""
    return min(LONGEST, 2 * seconds) or 1


class Limit:
    """What the requests of a run share when a service says that its limit is reached (HTTP 429). Then all of them wait
    and one alone tries again, after 1, 2, 4 ... 128 seconds and then every 128 seconds, as often as it takes. When it
    is answered, the others go on, and the next wait is 1 second again."""

    def __init__(self, sleep=time.sleep):
        self.sleep, self.turn, self.seconds, self.trying = sleep, threading.Condition(), 0, False

    def enter(self):
        """Wait for the turn of a request. True: it is the one that tries whether the limit is still reached."""
        with self.turn:
            while self.seconds and self.trying:
                self.turn.wait()
            if not self.seconds:
                return False
            self.trying = True
        self.sleep(self.seconds)
        return True

    def leave(self, tried, reached):
        """`reached`: the service refused the request, or the one that tried has no answer."""
        with self.turn:
            if tried:
                self.seconds, self.trying = longer(self.seconds) if reached else 0, False
            elif reached and not self.seconds:
                self.seconds = longer(0)
            self.turn.notify_all()


def patient(call, hold, limit):
    """Wait and try again until it works, however often that is. A request that the server calls wrong (400, 404, 422)
    ends the run."""
    wait = 0
    while True:
        while hold.exists():
            time.sleep(5)
        tried, reached, answered = limit.enter(), False, False
        try:
            got = call()
            answered = True
            return got
        except urllib.error.HTTPError as error:
            if error.code in (400, 404, 422):
                raise SystemExit(
                    f"HTTP {error.code}: {error.read().decode(errors='replace')[:300]}"
                ) from error
            reached = error.code == 429
        except (OSError, ValueError, KeyError, IndexError, TypeError):
            pass
        finally:
            limit.leave(tried, reached or (tried and not answered))
        if not reached and not tried:
            # A fault of this request alone: the others go on.
            wait = longer(wait)
            limit.sleep(wait)


def join(p):
    """The verdict from Jev's five probabilities."""
    if p["refused"] >= 0.5:
        return "refused"
    if p["several"] >= 0.5:
        return "several"
    if p["same"] < 0.5:
        return "wrong"
    if p["every_part"] < 0.5:
        return "part"
    return "wrong" if p["unit_missing"] >= 0.5 else "right"


def jev(states, options):
    pace("jev", options.rate or 12.0)
    body = {"model": "jev-1.16.0", "state": states[0], "questions": FIVE}
    reply = post(
        "https://api.typesafe.ai/v1/systemone",
        body,
        {"Authorization": "Bearer " + os.environ["TYPESAFE_API_KEY"]},
    )
    p = {k: v["noul"] for k, v in reply["answers"].items()}
    return [{"verdict": join(p), "p": p}], sum(reply.get("usage", {}).values())


_token = [None, 0.0]


def token():
    with _lock:
        if time.time() - _token[1] > 2400:
            run = subprocess.run(
                ["gcloud", "auth", "print-access-token"],
                capture_output=True,
                text=True,
                timeout=60,
                check=True,
            )
            _token[:] = [run.stdout.strip(), time.time()]
        return _token[0]


def hydrogen(states, options):
    pace("hydrogen", options.rate or 0.2)
    items = [{"n": n, **state} for n, state in enumerate(states, 1)]
    item = {
        "type": "OBJECT",
        "properties": {"n": {"type": "INTEGER"}, "verdict": {"type": "STRING", "enum": list(VERDICTS)}},
        "required": ["n", "verdict"],
    }
    body = {
        "systemInstruction": {"parts": [{"text": ASK_MANY}]},
        "contents": [{"role": "user", "parts": [{"text": json.dumps(items, ensure_ascii=False, indent=1)}]}],
        "generationConfig": {
            "maxOutputTokens": 16384,
            "thinkingConfig": {"thinkingLevel": "LOW"},
            "responseMimeType": "application/json",
            "responseSchema": {"type": "ARRAY", "items": item},
        },
    }
    url = f"https://aiplatform.googleapis.com/v1/projects/{os.environ['GOOGLE_CLOUD_PROJECT']}/locations/global/publishers/google/models/gemini-4-hydrogen:generateContent"
    headers = {"Authorization": "Bearer " + token()} | (
        {"X-Vertex-AI-LLM-Request-Type": "dedicated"} if options.provisioned else {}
    )
    reply = post(url, body, headers)
    use = reply["usageMetadata"]
    if options.provisioned and use.get("trafficType") != "PROVISIONED_THROUGHPUT":
        raise SystemExit(f"a reply that was not provisioned: {use.get('trafficType')}")
    text = "".join(
        p.get("text", "") for p in reply["candidates"][0]["content"]["parts"] if not p.get("thought")
    )
    got = {x["n"]: x["verdict"] for x in json.loads(text)}
    if set(got) != set(range(1, len(states) + 1)):
        raise ValueError("an item is missing")
    tokens = use["promptTokenCount"] + 5 * (
        use.get("candidatesTokenCount", 0) + use.get("thoughtsTokenCount", 0)
    )
    return [{"verdict": got[n]} for n in range(1, len(states) + 1)], tokens


def qwen(states, options):
    pace("qwen", options.rate or 200.0)
    body = {
        "model": options.model,
        "temperature": 0,
        "max_tokens": 4000,
        "messages": [
            {"role": "system", "content": ASK_THINK},
            {"role": "user", "content": json.dumps(states[0], ensure_ascii=False, indent=1)},
        ],
        "chat_template_kwargs": {"enable_thinking": True},
    }
    reply = post(options.url.rstrip("/") + "/chat/completions", body, {})
    message, use = reply["choices"][0]["message"], reply.get("usage", {})
    text = (message.get("content") or "").split("</think>")[-1]
    found = [v for v in re.findall(r'"verdict"\s*:\s*"(\w+)"', text) if v in VERDICTS]
    return [{"verdict": found[-1] if found else "no verdict"}], use.get("prompt_tokens", 0) + use.get(
        "completion_tokens", 0
    )


GRADERS = {
    "jev": (jev, 1, 12),
    "hydrogen": (hydrogen, 20, 6),
    "qwen": (qwen, 1, 64),
}  # function, replies in a request, at once


def ask(states, path, options):
    """Ask for every state that `path` does not hold yet; append a line for each verdict."""
    call, size, at_once = GRADERS[options.grader]
    done = {json.loads(line)["pair"] for line in path.open(encoding="utf-8")} if path.exists() else set()
    open_ = [k for k in sorted(states) if k not in done][: options.limit]
    groups = [open_[i : i + size] for i in range(0, len(open_), size)]
    hold, limit, start, counts = path.parent / "PAUSE", Limit(), time.time(), Counter()
    print(
        f"{options.grader}: {len(states):,} pairs, {len(done):,} graded before, {len(open_):,} to ask",
        flush=True,
    )
    with (
        path.open("a", encoding="utf-8", buffering=1) as f,
        concurrent.futures.ThreadPoolExecutor(options.at_once or at_once) as pool,
    ):
        for group, (got, tokens) in pool.map(
            lambda g: (g, patient(lambda: call([states[k] for k in g], options), hold, limit)), groups
        ):
            for k, verdict in zip(group, got, strict=True):
                f.write(json.dumps({"pair": k, **verdict}, ensure_ascii=False) + "\n")
                counts[verdict["verdict"]] += 1
            before, counts["tokens"] = counts["tokens"], counts["tokens"] + tokens
            if counts["tokens"] // 500_000 > before // 500_000:
                n = sum(v for k, v in counts.items() if k != "tokens")
                print(
                    f"{time.strftime('%H:%M:%S')} {n:,} of {len(open_):,}, {counts['tokens'] / (time.time() - start):,.0f} tokens a second",
                    flush=True,
                )
    print(f"{time.strftime('%H:%M:%S')} {options.grader}: {dict(counts)}", flush=True)


# ------------------------------------------------------------------------------------------------ two of three


def two_of_three(votes, answerable=True):
    """`right` when at least two say so. For a question whose answer the file does not hold, a reply that declines is right,
    whether a grader calls it right or refused: then two of these make `refused`."""
    count = Counter(votes)
    if count["right"] >= 2:
        return "right"
    if count["refused"] >= 2 or (not answerable and count["right"] + count["refused"] >= 2):
        return "refused"
    first = [v for v, n in count.most_common() if n >= 2 and v in VERDICTS]
    return first[0] if first else "wrong"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("step", choices=("pairs", "ask", "vote"))
    p.add_argument("folders", type=Path, nargs="+", metavar="FOLDER")
    p.add_argument("--grader", choices=tuple(GRADERS))
    p.add_argument("--url")
    p.add_argument("--model")
    p.add_argument("--provisioned", action="store_true")
    p.add_argument("--rate", type=float, help="requests a second at most")
    p.add_argument("--at-once", type=int)
    p.add_argument("--limit", type=int)
    a = p.parse_args()
    out = a.folders[-1]
    if a.step == "ask":
        states = {}
        for line in (out / "pairs.jsonl").open(encoding="utf-8"):
            d = json.loads(line)
            states[d.pop("pair")] = d
        ask(states, out / f"{a.grader}.jsonl", a)
        return
    if len(a.folders) != 2:
        p.error(f"{a.step} needs ANSWERS and OUT")
    if a.step == "pairs":
        out.mkdir(parents=True, exist_ok=True)
        found = pairs(a.folders[0])
        with (out / "pairs.jsonl").open("w", encoding="utf-8") as f:
            f.writelines(
                json.dumps({"pair": k, **v}, ensure_ascii=False) + "\n" for k, v in sorted(found.items())
            )
        print(f"{len(found):,} different pairs of question and reply in {out / 'pairs.jsonl'}")
        return
    said = {}
    for grader in GRADERS:
        said[grader] = {
            d["pair"]: d["verdict"] for d in map(json.loads, (out / f"{grader}.jsonl").open(encoding="utf-8"))
        }
    with (out / "votes.csv").open("w", encoding="utf-8", newline="") as f:
        table = csv.writer(f, lineterminator="\n")
        table.writerow(["id", "verdict", *GRADERS])
        n, silent = 0, Counter()
        for d in answers(a.folders[0]):
            if d["refused"]:
                continue
            k = key_of(d["question_id"], clean(d["reply"], len(d["files_given"])))
            votes = [said[g][k] for g in GRADERS]
            silent.update(g for g, v in zip(GRADERS, votes, strict=True) if v not in VERDICTS)
            votes = [
                v if v in VERDICTS else "wrong" for v in votes
            ]  # a grader that gave no verdict has not said "right"
            table.writerow([d["id"], two_of_three(votes, d["answerable"]), *votes])
            n += 1
    print(f"{n:,} replies in {out / 'votes.csv'}; without a verdict, counted as wrong: {dict(silent)}")


if __name__ == "__main__":
    sys.exit(main())
