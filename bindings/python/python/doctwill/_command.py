"""The command `doctwill` of the Python package.

It takes every option of the Rust program of the same name (crates/cli) and writes the same bytes for it. Beside them
it has what the calls of this package can do: chunks and passages, folders and archives into files, pictures, and OCR
by a model. What a run does not need is not imported.
"""

import errno
import os
import re
import sys
import warnings
from _thread import allocate_lock
from contextlib import closing
from pathlib import Path

from ._native import DocumentError, LimitError, Loader, UnsupportedFormatError, _json

# ------------------------------------------------------------------ the options

OUTPUTS = {
    "markdown": "markdown",
    "md": "markdown",
    "text": "text",
    "txt": "text",
    "html": "html",
    "htm": "html",
    "xml": "xml",
    "json": "json",
    "chunks": "chunks",
    "chunk": "chunks",
    "passages": "passages",
    "explain": "explain",
    "png": "png",
}
FORMATS = ("markdown", "json", "agent", "rows", "records", "batch")
SERVICES = (
    "tesseract",
    "openai",
    "openai-compatible",
    "anthropic",
    "vertex-anthropic",
    "gemini",
    "vertex-gemini",
)
LAYERS = ("content", "scope", "detail", "relation")
# What the file of a document in an output folder is called behind its own name.
ENDINGS = {
    "markdown": ".md",
    "text": ".txt",
    "html": ".html",
    "xml": ".xml",
    "json": ".json",
    "agent": ".json",
    "rows": ".jsonl",
    "records": ".jsonl",
    "batch": ".jsonl",
    "chunks": ".jsonl",
    "passages": ".jsonl",
    "explain": ".txt",
}

HELP = """\
Documents as Markdown, JSON or passages that name their sources.

  doctwill report.pdf                               Markdown on the screen
  doctwill book.xlsm --explain                    formulas and macros in words
  doctwill reports/ -t passages -o passages.jsonl   a folder or ZIP, for search
  doctwill scan.pdf --ocr openai                    a model reads the pictures

Usage: doctwill [OPTIONS] PATH      a file, folder, ZIP or TAR, or - for stdin

  -t, --to FORMAT        markdown, text, html, xml, json, chunks, passages, png
      --explain          read one file as short passages with their sources
  -o, --output PATH      a file, or a folder that gets a file for each document
  -w, --workers N        files read at the same time
      --size N           the most tokens in a passage (4096)
      --images FOLDER    write the pictures of the documents there
      --math latex       formulas of a PDF as LaTeX
      --ocr [NAME]       read pictures with Tesseract, or send them to NAME:
                         openai, anthropic, gemini or openai-compatible
      --ocr-model MODEL  another model than the usual one of the service
      --ocr-key-env VAR  the variable with its key, if not OPENAI_API_KEY etc.
  -q, --quiet            no notes and no warnings
      --help-all         every option
      --version          the version
"""

# Name, letter, kind, what the value is called, what it does. A kind is one of the readers below or a tuple of values.
OPTIONS = (
    (
        "Output",
        ("explain", "", "flag", "", "Read one file as cited passages with formulas and macros in words. Also --to explain"),
        ("to", "t", "output", "FORMAT", "markdown (md), text (txt), html, xml or json; chunks as convert() and passages as ingest() give them, one JSON line for each; or png, the pages of a PDF or picture. XML has formulas; JSON has formulas, table cells and workflows"),
        ("output", "o", "text", "PATH", "Write to this file. A folder (one that exists, or a name that ends in /) gets one file for each document; so does a name without an ending when PATH is a folder or an archive"),
        ("format", "f", FORMATS, "FORMAT", "markdown, json, agent, rows, records or batch: a document, or one JSON line for each row of a CSV or TSV file, record of a JSON Lines file, or file of a folder or archive (default markdown)"),
        ("size", "", "count", "N", "The most o200k tokens in a chunk or passage, at least 4 (default 4096)"),
        ("layers", "", "text", "NAMES", "For chunks: only these views to embed, joined with commas: content, scope, detail, relation"),
        ("math", "", ("text", "latex"), "FORM", "text or latex: the formulas of a PDF, as LaTeX where the reader is sure of them. Needs Markdown, chunks or passages (default text)"),
        ("table-style", "", ("minimal_html", "markdown_grid", "styled_html"), "STYLE", "Tables with merged cells: minimal_html, markdown_grid or styled_html (default minimal_html)"),
        ("location-markers", "", "flag", "", "Put the numbers of pages, slides and sheets into the text"),
        ("quiet", "q", "flag", "", "No notes and no warnings. Errors are still told"),
    ),
    (
        "What is read",
        ("name", "", "text", "NAME", "What standard input is called, for example notes.csv. The ending helps where the content has no mark of its own"),
        ("delimiter", "", "sign", "SIGN", "The delimiter of a CSV file. TSV always has tabs"),
        ("encoding", "", "text", "NAME", "The encoding of a text file. Rows and records are always UTF-8"),
        ("strict-jsonl", "", "flag", "", "Fail on a malformed record of a JSON Lines file"),
        ("table", "", "text", "NAME", "The visible Power BI table for --format rows"),
        ("include-formulas", "", "flag", "", "Visible formulas of a workbook in JSON. XML, --to json and agent have them anyway"),
        ("include-workflows", "", "flag", "", "What macros and controls of a workbook do, in JSON. Nothing is run"),
        ("include-macro-source", "", "flag", "", "The source code of macros, in JSON, chunks and passages. It can hold passwords and paths"),
        ("include-slide-notes", "", "flag", "", "Include PowerPoint speaker notes and slide comments. They can contain private information"),
        ("include-table-cells", "", "flag", "", "Table cells with their coordinates in JSON"),
    ),
    (
        "Pictures",
        ("extract-images", "", "flag", "", "The pictures as base64 PNG in JSON, and a sign where each stands in the text"),
        ("images", "", "text", "FOLDER", "The same signs, and each picture as FOLDER/img-....png"),
        ("readings", "", "text", "PATH", "What you have read in these pictures: a JSON file with a text for each id, or a folder with img-....txt or .md files"),
        ("image-references", "", "flag", "", "The places of the pictures of a PDF, without the pictures"),
        ("dpi", "", "count", "N", "The resolution of --to png for a PDF (default: what OCR would get)"),
    ),
    (
        "OCR",
        ("ocr", "", "service", "[NAME[:MODEL]]", "Read pictures and scanned pages. Alone or with tesseract on this machine; openai, anthropic, gemini, openai-compatible, vertex-gemini or vertex-anthropic get the pictures sent"),
        ("languages", "", "text", "CODES", "The languages, for Tesseract joined with +, such as eng+deu (default eng). A model is told what to expect"),
        ("ocr-scope", "", ("auto", "pages", "pictures", "all"), "SCOPE", "auto, pages, pictures or all: pages without text and pictures that can have some, one of the two, or everything (default auto)"),
        ("force-ocr", "", "flag", "", "Also pages with text, and small pictures"),
        ("ocr-model", "", "text", "MODEL", "The model of the service, as NAME:MODEL does"),
        ("ocr-url", "", "text", "URL", "The address of a server of your own, normally with /v1 at the end: Ollama, vLLM, LM Studio and others"),
        ("ocr-key-env", "", "text", "VARIABLE", "The environment variable that holds the key, or none for a server without one. Otherwise OPENAI_API_KEY, ANTHROPIC_API_KEY, ANTHROPIC_AUTH_TOKEN, GEMINI_API_KEY or GOOGLE_API_KEY"),
        ("ocr-requests", "", "count", "N", "Pictures that are with the service at the same time (default 16)"),
        ("ocr-timeout", "", "number", "SECONDS", "The most time for one picture (default 60 for Tesseract, 600 for a service)"),
        ("ocr-set", "", "pair", "NAME=VALUE", "Any other setting of the service, as often as needed: max_tokens=4000, reasoning_effort=low, temperature=0, max_retries=5, structured=false, project=..., location=..."),
        ("context-pages", "", "count", "N", "Send up to N pages before and after a page with it, at most 4 (default 0)"),
        ("estimate-ocr", "", "flag", "", "Count in the JSON how many pictures of a PDF OCR would read, and read none"),
    ),
    (
        "Video and audio",
        ("video", "", "text", "NAME[:MODEL]", "Send embedded recordings to openai, gemini or vertex-gemini for a description"),
        ("video-key-env", "", "text", "VARIABLE", "The environment variable that holds the key for it"),
        ("video-set", "", "pair", "NAME=VALUE", "Any other setting: language=German, fps=2, max_tokens=4096, timeout=90, execution=client, base_url=..."),
        ("max-video-seconds", "", "number", "SECONDS", "The most seconds of recordings of a document (default 600)"),
        ("max-video-calls", "", "count", "N", "The most requests for a document (default 32)"),
    ),
    (
        "Many files",
        ("workers", "w", "count", "N", "Files read at the same time, 1 to 64 (default 1 for --format batch, else 4)"),
        ("max-batch-bytes", "", "count", "BYTES", "Room for files that are read ahead (default 256 MiB)"),
        ("cache-dir", "", "text", "FOLDER", "Keep documents and OCR answers in this private folder and take them from there"),
        ("cache-ttl", "", "count", "SECONDS", "Take nothing from it that is older"),
    ),
    (
        "Limits",
        ("max-input-bytes", "", "count", "BYTES", "Each file (default 64 MiB)"),
        ("max-output-bytes", "", "count", "BYTES", "The text of a document and its output (default 128 MiB)"),
        ("max-archive-bytes", "", "count", "BYTES", "What an archive or an Office file unpacks to (default 512 MiB)"),
        ("max-entries", "", "count", "N", "Members of an archive, places of pictures and OCR readings (default 4096). Files of a folder do not count. An explicit value also limits the parts of an Office file"),
        ("max-blocks", "", "count", "N", "Blocks of a document; each row of a table is one (default 1000000)"),
        ("max-cells", "", "count", "N", "Cells of its tables (default 10000000)"),
        ("max-media-bytes", "", "count", "BYTES", "Each picture (default 64 MiB)"),
        ("max-pixels", "", "count", "N", "The pixels of each picture (default 32000000)"),
    ),
    (
        "This program",
        ("help", "h", "flag", "", "The options that are used most"),
        ("help-all", "", "flag", "", "This list"),
        ("version", "V", "flag", "", "The version"),
    ),
)  # fmt: skip
_KNOWN = {entry[0]: entry for _, *entries in OPTIONS for entry in entries}
_LETTERS = {entry[1]: name for name, entry in _KNOWN.items() if entry[1]}
_LIMITS = tuple(entry[0] for entry in OPTIONS[-2][1:])
# Options that only a service has a use for, and those that belong to OCR of any kind.
_HOSTED = ("ocr-model", "ocr-url", "ocr-key-env", "ocr-requests", "ocr-set")
_FOR_OCR = ("force-ocr", "ocr-scope", "ocr-timeout", "context-pages", *_HOSTED)
# Settings that carry a secret, or an object that no command line can write.
_SECRET = re.compile(r"key|secret|password|credential|auth|headers|client|(^|_)token$", re.IGNORECASE)


class Wrong(Exception):
    """A line that the command cannot take. Its first words are those of the Rust program."""


class Stop(Exception):
    """An error with a sentence of its own that ends the run."""


def _named(name):
    """An option as an error calls it."""
    plain = _KNOWN[name][2] in ("flag", "service")
    return f"--{name}" if plain else f"--{name} <{name.replace('-', '_').upper()}>"


def _hushed(error, settings):
    """What an error says about settings, without their values: one of them can be a key in the wrong place."""
    text = " ".join(str(error).split()).rstrip(".")
    for value in sorted((str(v) for v in settings.values()), key=len, reverse=True):
        text = text.replace(value, "...") if len(value) > 3 else text
    return f"{text}."


def _count(text):
    if not re.fullmatch(r"\+?[0-9]+", text):
        raise ValueError(
            "invalid digit found in string" if text else "cannot parse integer from empty string"
        )
    if int(text) > sys.maxsize * 2 + 1:
        raise ValueError("number too large to fit in target type")
    return min(int(text), sys.maxsize)


def _number(text):
    try:
        value = float(text)
    except ValueError:
        value = -1.0
    if not 0 <= value < float("inf"):
        raise ValueError("a number of seconds is wanted")
    return value


def _sign(text):
    if len(text) != 1:
        raise ValueError("too many characters in string" if text else "cannot parse char from empty string")
    return text


def _output(text):
    try:
        return OUTPUTS[text.strip().lower()]
    except KeyError:
        shown = text.replace("\\", "\\\\").replace('"', '\\"')
        raise ValueError(
            f'unknown output "{shown}": choose markdown, text, html, xml, json, chunks, passages, explain or png'
        ) from None


def _service(text):
    """The name of a service as it is written in the documentation, and the model behind the colon."""
    name, _, model = text.partition(":")
    name = name.strip().lower().replace("_", "-")
    name = {"openai-official": "openai", "vertex-ai": "vertex-gemini"}.get(name, name)
    if name not in SERVICES:
        raise ValueError(f"choose one of {', '.join(SERVICES)}")
    return name, model.strip()


def _pair(text):
    name, mark, value = text.partition("=")
    name = name.strip().replace("-", "_")
    if not mark or not name:
        raise ValueError("write NAME=VALUE")
    if _SECRET.search(name):
        # The value is never repeated.
        raise ValueError("a key is not given here, where other users of the machine can see it")
    import json

    try:
        return name, json.loads(value)
    except ValueError:
        return name, value


_READERS = {
    "text": lambda text: text,
    "count": _count,
    "number": _number,
    "sign": _sign,
    "output": _output,
    "service": _service,
    "pair": _pair,
}


def _value(name, text):
    kind = _KNOWN[name][2]
    # The Rust program takes an empty text for these three.
    if not text and (
        isinstance(kind, tuple) or (kind == "text" and name not in ("encoding", "languages", "table"))
    ):
        raise Wrong(f"a value is required for '{_named(name)}' but none was supplied")
    if isinstance(kind, tuple):
        if text not in kind:
            raise Wrong(f"invalid value '{text}' for '{_named(name)}' [possible values: {', '.join(kind)}]")
        return text
    try:
        return _READERS[kind](text)
    except ValueError as error:
        if kind == "pair":
            hint = f"; name the variable that holds it with --{name.partition('-')[0]}-key-env"
            secret = "a key is not" in str(error)
            raise Wrong(f"invalid value for '{_named(name)}': {error}{hint if secret else ''}") from None
        if kind == "service":
            raise Wrong(f"unknown service for '--ocr': {error}") from None
        raise Wrong(f"invalid value '{text}' for '{_named(name)}': {error}") from None


def _unknown(word):
    import difflib

    close = difflib.get_close_matches(word.lstrip("-"), _KNOWN, n=1, cutoff=0.6)
    hint = f"; a similar one is --{close[0]}" if close else ""
    return Wrong(f"unexpected argument '{word}' found{hint}. doctwill --help-all lists all options")


def parse(words):
    """The options and the path of a command line, by their names."""
    chosen, paths, left, doubt = {}, [], list(reversed(words)), None

    def again(name):
        if name in chosen and _KNOWN[name][2] != "pair":
            raise Wrong(f"the argument '{_named(name)}' cannot be used multiple times")

    def take(name, given):
        """Keep an option with the value that stands at it, or with the next word."""
        nonlocal doubt
        kind = _KNOWN[name][2]
        if kind == "flag":
            if given is not None:
                raise Wrong(f"unexpected value '{given}' for '--{name}' found; no more were expected")
            again(name)
            value = True
        elif kind == "service":
            again(name)
            value = ("tesseract", "")
            if given is not None:
                value = _value(name, given)
            elif left:
                # Only the name of a service belongs to --ocr. Any other word is the file.
                try:
                    value = _service(left[-1])
                    left.pop()
                except ValueError:
                    doubt = left[-1]
        else:
            if given is None:
                if not left or (left[-1].startswith("-") and left[-1] != "-"):
                    if left and re.fullmatch(r"-[0-9.]+", left[-1]):
                        raise Wrong(f"unexpected argument '{left[-1]}' found")
                    raise Wrong(f"a value is required for '{_named(name)}' but none was supplied")
                given = left.pop()
            again(name)
            value = _value(name, given)
        if kind == "pair":
            chosen.setdefault(name, {})[value[0]] = value[1]
        else:
            chosen[name] = value

    while left:
        word = left.pop()
        if word == "--":
            paths += reversed(left)
            break
        if word.startswith("--"):
            name, mark, value = word[2:].partition("=")
            if name not in _KNOWN:
                raise _unknown(word.partition("=")[0])
            take(name, value if mark else None)
        elif word.startswith("-") and word != "-":
            letters = word[1:]
            while letters:
                letter, letters = letters[0], letters[1:]
                if letter not in _LETTERS:
                    raise _unknown(f"-{letter}")
                name = _LETTERS[letter]
                if _KNOWN[name][2] == "flag":
                    take(name, None)
                    continue
                take(name, letters.removeprefix("=") if letters else None)
                break
        else:
            paths.append(word)
        if chosen.keys() & {"help", "help-all", "version"}:
            return chosen
    if len(paths) > 1:
        if doubt in paths and not os.path.exists(doubt):
            raise Wrong(f"unknown service for '--ocr': choose one of {', '.join(SERVICES)}")
        raise Wrong(f"unexpected argument '{paths[1]}' found: one file, folder or archive is read at a time")
    for one, other in (("to", "format"), ("explain", "to"), ("explain", "format")):
        if one in chosen and other in chosen:
            first, second = sorted((one, other), key=list(chosen).index)
            raise Wrong(f"the argument '{_named(first)}' cannot be used with '{_named(second)}'")
    if "ocr" not in chosen and any(name in chosen for name in _FOR_OCR if name != "context-pages"):
        raise Wrong("the following required arguments were not provided: --ocr")
    if not paths:
        raise Wrong(
            "the following required arguments were not provided: <PATH>. Give a file, a folder or an archive, "
            "for example: doctwill report.pdf"
        )
    if not paths[0]:
        raise Wrong("a value is required for '<PATH>' but none was supplied")
    if "explain" in chosen:
        chosen["to"] = "explain"
    chosen["path"] = paths[0]
    return chosen


def _help_all():
    import textwrap

    lines = [HELP.split("\n\n  -t", 1)[0]]
    for title, *entries in OPTIONS:
        lines.append(f"\n{title}:")
        for name, letter, _, value, told in entries:
            head = f"  {f'-{letter}, ' if letter else '    '}--{name} {value}".rstrip()
            text = textwrap.wrap(told if told.endswith(".") else told + ".", 68, break_on_hyphens=False)
            if len(head) > 28:
                lines.append(head)
            else:
                lines.append(f"{head:<30}{text.pop(0)}")
            lines += [" " * 30 + row for row in text]
    lines.append(
        "\nIt ends with 0 on success, with 1 if a file of many could not be read or a service read none of\n"
        "its pictures, and with 2 for a wrong line, one file that cannot be read or a service that takes\n"
        "no request.\n"
        "Guide: https://github.com/DocTwill/doctwill/blob/main/docs/convert.md#command-line"
    )
    return "\n".join(lines) + "\n"


# ------------------------------------------------------------------ words for people


def _shown(path):
    """A path as text, also one whose bytes are no UTF-8 or that came through a system without it."""
    return os.fspath(path).encode("utf-8", "surrogateescape").decode("utf-8", "replace")


_one_at_a_time = allocate_lock()
# Signs that move the cursor of a terminal, hide a line or turn the order of its letters: names in an archive come from
# strangers.
_MOVING = re.compile("[\x00-\x1f\x7f-\x9f\u2028-\u202e\u2066-\u2069]")


def say(text, counted=False):
    """One line on standard error. The count of a long run stays below all others and goes with the next."""
    with _one_at_a_time:
        text = _MOVING.sub(lambda sign: sign[0].encode("unicode_escape").decode(), text)
        width, Count.shown = Count.shown, len(text) if counted else 0
        clean = f"\r{' ' * width}\r" if width else ""
        try:
            sys.stderr.write(clean + text + ("" if counted or not text else "\n"))
            sys.stderr.flush()
        except (OSError, ValueError, AttributeError):
            pass  # nobody listens


class Count:
    """How far a run with many files is: one line, on a terminal alone, that is gone at the end."""

    shown = 0

    def __init__(self, wanted):
        self.files = self.pictures = 0
        self.wanted = bool(wanted and sys.stderr and sys.stderr.isatty())

    def add(self, files=0, pictures=0):
        self.files += files
        self.pictures += pictures
        if self.wanted:
            pictures = f", {self.pictures} picture{'s' * (self.pictures != 1)} sent" if self.pictures else ""
            say(f"{self.files} file{'s' * (self.files != 1)}{pictures}", counted=True)


def sentence(error):
    """The sentence of an error, as the Rust program writes it."""
    text = str(error)
    if isinstance(error, LimitError):
        limit = re.fullmatch(r"exceeded (max_\w+) \(\d+\)", text)
        option = limit and limit[1].replace("_", "-")
        return f"{text}. Use --{option} to allow more." if option in _LIMITS else text
    if isinstance(error, OSError) and error.strerror:
        if error.filename is not None:
            return f"{error.strerror}: {_shown(error.filename)}"
        return f"{error.strerror} (os error {error.errno})"
    if isinstance(error, (DocumentError, OSError, ValueError, Stop)):
        return text
    return " ".join(f"{type(error).__name__}: {text}".split()).removesuffix(":")


def _hinted(warning, ocr):
    """A note of the reader, with the option that reads more in the place of the Python argument."""
    warning = warning.removesuffix(' To read text in pictures, pass ocr="tesseract".')
    if not ocr and "OCR" in warning:
        return f"{warning} Run again with --ocr to read text in pictures."
    return warning


# ------------------------------------------------------------------ JSON as the Rust program writes it


def _compact(value):
    """A value as one line of JSON, every script as it is."""
    text = _json(value)
    if text is not None:
        return text
    import json

    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


_SMALL = re.compile(r'"[^"\\]*(?:\\.[^"\\]*)*"|-?\d(?:\.\d+)?e-0\d', re.DOTALL)


def _rust(value):
    """The same with the numbers of the Rust program: it writes 0.00001 and 1e-7 where Python writes 1e-05 and 1e-07."""
    try:
        text = _compact(value)
        if "NaN" in text or "Infinity" in text:
            text = _compact(_finite(value))
    except ValueError:
        text = _compact(_finite(value))

    def small(found):
        number = found[0]
        if number[0] == '"':
            return number
        digits, _, power = number.partition("e-0")
        if power != "5":
            return f"{digits}e-{power}"
        return f"{'-' if digits[0] == '-' else ''}0.0000{digits.lstrip('-').replace('.', '')}"

    return _SMALL.sub(small, text) if "e-0" in text else text


def _finite(value):
    """JSON has no number for these: the Rust program writes null."""
    if isinstance(value, dict):
        return {k: _finite(v) for k, v in value.items()}
    if isinstance(value, list):
        return [_finite(v) for v in value]
    return None if isinstance(value, float) and value - value != 0 else value


# ------------------------------------------------------------------ where the output goes


class _Gone(Exception):
    """Whoever read standard output has gone."""


class Target:
    """Standard output, one file, or a folder that gets a file for each document."""

    def __init__(self, given, many, ending):
        self.ending, self.folder, self.file, self._open = ending, None, None, None
        if given is None or given == "-":
            return
        separators = tuple(filter(None, (os.sep, os.altsep)))
        if given.endswith(separators) or os.path.isdir(given) or (many and not Path(given).suffix):
            self.folder = Path(given)
        else:
            self.file = Path(given)
        self._written = {}

    @property
    def terminal(self):
        """Whether the output itself is what a terminal shows."""
        return self.file is None and self.folder is None and sys.stdout.isatty()

    def spare(self, source):
        """Refuse to write over the file that is read."""
        for place in (self.file, self.folder and self.folder / (Path(source).name + self.ending)):
            if place and place.exists() and os.path.exists(source) and os.path.samefile(place, source):
                raise Stop(f"{_shown(place)} is the input itself: give another name with --output")

    def write(self, data):
        """Add to standard output or to the one file, which is made when the first bytes are there."""
        if self.file is None:
            return _write(data)
        if self._open is None:
            self._open = open(self.file, "wb")  # noqa: SIM115 - closed by close()
        self._open.write(data)
        return None

    def put(self, name, data, ending=None):
        """The file of one document in the folder."""
        place = self.folder.joinpath(*name.split("/"))
        place = place.with_name(place.name + (self.ending if ending is None else ending))
        # Two names of an archive can be one name for this system.
        before = self._written.setdefault(str(place).casefold(), name)
        if before != name:
            raise Stop(f"its output would take the place of that of {before}")
        place.parent.mkdir(parents=True, exist_ok=True)
        place.write_bytes(data)

    def flush(self):
        if self._open is not None:
            self._open.flush()
        elif self.file is None and self.folder is None:
            _write(b"", flush=True)

    def close(self):
        if self._open is not None:
            self._open.close()


def _write(data, flush=False):
    out = sys.stdout.buffer
    try:
        out.write(data)
        if flush:
            out.flush()
    except OSError as error:
        # Windows calls a closed pipe an invalid argument.
        if isinstance(error, BrokenPipeError) or (os.name == "nt" and error.errno == errno.EINVAL):
            raise _Gone from None
        raise


# ------------------------------------------------------------------ what leaves this machine


def _tesseract(scope):
    """Tesseract as the Rust program has it: it is looked for when a picture needs it, not before."""
    from .ocr.setting import OCR

    setting = OCR("tesseract", scope=scope)
    setting.provider, setting.agent = "ready", lambda: "tesseract"
    return setting


def _key(option, chosen):
    """The key in the variable that an option names. Neither the name nor the key is repeated: it can be the key."""
    name = chosen.get(option)
    if name is None:
        return None
    if name == "none":
        return ""
    if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name):
        raise Wrong(f"invalid value for '{_named(option)}': write the name of a variable, not the key itself")
    if not os.environ.get(name, "").strip():
        raise Stop(f"The variable that --{option} names is empty or not set.")
    return os.environ[name]


class Service:
    """The model that reads the pictures, and what a run has to tell about it."""

    def __init__(self, chosen, quiet):
        from ._native import _ocr_is_near
        from .ocr import OCRConfig
        from .ocr.setting import DEFAULT_MODELS, KEYS, OCR

        self.label, model = chosen["ocr"]
        self.count = Count(False)
        provider = self.label.replace("-", "_")
        self.quiet, self.last = quiet, None
        self.sent = self.read = 0
        model = chosen.get("ocr-model") or model or DEFAULT_MODELS.get(provider, ("",))[0]
        url, key = chosen.get("ocr-url"), _key("ocr-key-env", chosen)
        if not model:
            raise Stop(f"OCR with {self.label} needs --ocr-model, a model that the server has.")
        if self.label == "openai-compatible" and not url:
            raise Stop("OCR with openai-compatible needs --ocr-url, normally with /v1 at the end.")
        names = KEYS.get(provider, ())
        # A server on this machine or in a network of one's own mostly has no key. Then none is sent.
        if url and key is None and (names or not _ocr_is_near(url)):
            raise Stop(
                f"OCR at the address of --ocr-url needs --ocr-key-env, the variable with the key of that server"
                f"{f': the one in {names[0]} is not sent there' if names else ''}."
            )
        if names and key is None and not any(os.getenv(name, "").strip() for name in names):
            raise Stop(
                f"OCR with {self.label} needs a key: set {' or '.join(names)}, or name another variable with "
                "--ocr-key-env."
            )
        settings = dict(chosen.get("ocr-set", ()))
        own = {"model": "ocr-model", "base_url": "ocr-url", "language": "languages", "scope": "ocr-scope"}
        for name, option in {**own, "context_pages": "context-pages", "provider": "ocr"}.items():
            if name in settings:
                raise Stop(f"--ocr-set does not take {name}: use --{option}.")
        config = {"structured": settings.pop("structured")} if "structured" in settings else {}
        most = chosen.get("ocr-requests", settings.pop("max_concurrency", None))
        if type(most) is int:
            config["max_concurrency"] = most
        elif most is not None:
            # The agent says what is wrong with it. OCRConfig would only compare it.
            settings["max_workers"] = most
        if "ocr-timeout" in chosen:
            settings["timeout"] = chosen["ocr-timeout"]
        if "cache-dir" in chosen:
            # The folder belongs to who runs this. Without a name of their own the answers would not be kept.
            settings.setdefault("cache_namespace", "command line")
        settings.update({name: v for name, v in (("api_key", key), ("base_url", url)) if v is not None})
        try:
            self.setting = OCR(
                self.label,
                model=model,
                language=chosen.get("languages"),
                scope=chosen.get("ocr-scope", "auto"),
                config=OCRConfig(**config),
                before_send=self.tell,
                _names="command",
                **settings,
            )
            # Made at once, so that a wrong setting is told before a file is read.
            agent = self.setting.agent()
            agent._native()
            self.setting.agent = lambda: agent
        except TypeError as error:
            raise Stop(f"A setting of --ocr-set does not fit: {_hushed(error, settings)}") from None
        except ValueError as error:
            raise Stop(_hushed(error, chosen.get("ocr-set", {}))) from None

    def tell(self, told):
        """Say what is about to leave, before it does. The agent calls this with what it knows."""
        count = told["pictures"]
        self.count.add(pictures=count)
        if self.quiet:
            return
        pictures = (
            f"{count} {'more ' if told['again'] else ''}picture{'' if count == 1 else 's'} of {told['file']}"
        )
        pages = " with the pages beside" if told["beside"] else ""
        verb = "goes" if count == 1 else "go"
        say(f"note: {pictures}{pages} {verb} to {self.label} ({told['host']}), model {told['model']}.")

    def look(self, readings):
        """Count what came back for the pictures of a document."""
        for reading in readings:
            if reading.get("sent"):
                self.sent += 1
                self.read += reading["status"] in ("read", "empty")
                if reading["status"] == "failed":
                    self.last = reading.get("reason")

    def nothing(self):
        """Whether pictures were sent and none came back read."""
        if not self.sent or self.read:
            return False
        if self.last:
            many = "the picture" if self.sent == 1 else f"any of the {self.sent} pictures"
            say(f"doctwill: {self.label} did not read {many}: {self.last.rstrip('.')}. Try again later.")
        return True


class Recordings:
    """The model that describes embedded recordings."""

    def __init__(self, chosen, quiet, place):
        from .video import Video

        name, _, model = chosen["video"].partition(":")
        settings = dict(chosen.get("video-set", ()))
        if key := _key("video-key-env", chosen):
            settings["api_key"] = key
        try:
            self.reader = Video(name, model=model or None, **settings)
        except TypeError as error:
            raise Stop(f"A setting of --video-set does not fit: {_hushed(error, settings)}") from None
        except ValueError as error:
            text = re.sub(
                r"requires api_key or (.*)\.$", r"needs a key: set \1, or --video-key-env.", str(error)
            )
            raise Stop(_hushed(text, chosen.get("video-set", {}))) from None
        if not quiet:
            self._ask, self.reader.recognize = self.reader.recognize, self._told
        self.place = place

    def _told(self, data, clip):
        """Say what is about to leave, before it does."""
        seconds, label = round(clip.get("duration_seconds") or 0, 1), self.reader.provider.replace("_", "-")
        say(f"note: a recording of {seconds} s in {self.place} goes to {label}, model {self.reader.model}.")
        return self._ask(data, clip)


# ------------------------------------------------------------------ the run


class Run:
    def __init__(self, chosen):
        self.chosen, self.path = chosen, chosen["path"]
        self.quiet = "quiet" in chosen
        self.to, self.format = chosen.get("to"), chosen.get("format", "markdown")
        self.shape = self.to or self.format
        self.files = self.failed = 0
        self._check()
        self.input = None
        self.many = os.path.isdir(self.path) or self.path.lower().endswith(
            (".zip", ".tar", ".tar.gz", ".tgz")
        )
        self.name = Path(self.path).name or Path(self.path).resolve().name
        if self.path == "-":
            self.name = chosen.get("name", "document")
        self.target = Target(chosen.get("output"), self.many, ENDINGS.get(self.shape, ""))
        if self.path != "-" and not self.many:
            self.target.spare(self.path)
        self.ocr = chosen.get("ocr")
        self.service = Service(chosen, self.quiet) if self.ocr and self.ocr[0] != "tesseract" else None
        self.loader = Loader(**self._options())

    def _check(self):
        """What does not go together, before anything is read."""
        chosen, passages = self.chosen, self.shape in ("chunks", "passages")
        if "include-slide-notes" in chosen and (
            passages or self.shape in ("explain", "png", "rows", "records")
        ):
            raise Wrong("--include-slide-notes needs a document output")
        if self.shape == "explain" and "include-macro-source" in chosen:
            raise Wrong("--explain cannot include macro source")
        if "size" in chosen:
            if not passages:
                raise Wrong("the argument '--size <SIZE>' needs '--to chunks' or '--to passages'")
            if chosen["size"] < 4:
                raise Wrong(f"invalid value '{chosen['size']}' for '--size <SIZE>': 4 tokens are the least")
        self.layers = None
        if "layers" in chosen:
            if self.shape != "chunks":
                raise Wrong("the argument '--layers <LAYERS>' needs '--to chunks'")
            self.layers = tuple(
                dict.fromkeys(n.strip().lower() for n in chosen["layers"].split(",") if n.strip())
            )
            unknown = [name for name in self.layers if name not in LAYERS]
            if unknown or not self.layers:
                raise Wrong(
                    f"invalid value '{(unknown or [''])[0]}' for '--layers <LAYERS>' [possible values: {', '.join(LAYERS)}]"
                )
        if "ocr" in chosen and chosen["ocr"][0] == "tesseract":
            hosted = next((name for name in _HOSTED if name in chosen), None)
            if hosted or chosen["ocr"][1]:
                option = f"'{_named(hosted)}'" if hosted else "a model"
                raise Wrong(f"the argument {option} needs a service, for example '--ocr openai'")
        if chosen.get("math") == "latex" and self.shape not in ("markdown", "chunks", "passages"):
            raise Stop("--math latex needs Markdown output")
        if not chosen.get("delimiter", ",").isascii():
            raise Stop("--delimiter takes one ASCII character")
        if chosen.get("context-pages", 0) > 4:
            raise Wrong("invalid value for '--context-pages <CONTEXT_PAGES>': at most 4 pages")
        for name in ("ocr-requests", "ocr-timeout", "dpi"):
            if chosen.get(name) == 0:
                raise Wrong(f"invalid value '0' for '{_named(name)}': give a number above it")
        if "dpi" in chosen and self.shape != "png":
            raise Wrong("the argument '--dpi <DPI>' needs '--to png'")
        if "name" in chosen and self.path != "-":
            raise Wrong("the argument '--name <NAME>' is for standard input, the path '-'")

    def _options(self):
        """The options of a Loader for this run, apart from those of one file."""
        chosen, shape = self.chosen, self.shape
        same = ("delimiter", "encoding", "math", "table-style", "cache-dir", "cache-ttl", "languages")
        same += ("context-pages", "max-video-seconds", "max-video-calls", *_LIMITS)
        options = {name.replace("-", "_"): chosen[name] for name in same if name in chosen}
        flags = ("strict-jsonl", "location-markers", "image-references", "estimate-ocr", "force-ocr")
        flags += ("extract-images", "include-formulas", "include-workflows", "include-macro-source")
        for name in (*flags, "include-table-cells", "include-slide-notes"):
            if name in chosen:
                options[name.replace("-", "_")] = True
        # What each output can show is read, as in the Rust program.
        document = self.to == "json"
        if document or self.to == "xml" or shape == "agent":
            options["include_formulas"] = True
        if document or shape == "agent":
            options["include_table_cells"] = True
        if document:
            options["include_workflows"] = True
        if "images" in chosen:
            options["extract_images"] = True
        if "readings" in chosen:
            options["readings"] = _readings(Path(chosen["readings"]))
        if self.service:
            options["ocr"] = self.service.setting
        elif self.ocr:
            options["ocr"] = _tesseract(chosen.get("ocr-scope", "auto"))
            if "ocr-timeout" in chosen:
                options["timeout"] = max(1, round(chosen["ocr-timeout"]))
        if "video" in chosen:
            place = f"a file of {_shown(self.path)}" if self.many else self.name
            options["video"] = Recordings(chosen, self.quiet, place).reader
        self.shows = options.get("extract_images", False)
        return options

    def warn(self, warnings, name=None):
        if not self.quiet:
            place = f"{name}: " if name else ""
            for warning in warnings:
                say(f"warning: {place}{_hinted(warning, self.ocr)}")

    def pictures(self, images):
        """Write the pictures of a document, each under its id."""
        if "images" not in self.chosen or not images:
            return
        import base64

        folder = Path(self.chosen["images"])
        folder.mkdir(parents=True, exist_ok=True)
        for image in images:
            if image.get("data"):
                (folder / f"{image['id']}.png").write_bytes(base64.b64decode(image["data"]))

    # -------------------------------------------------------------- one document

    def data(self):
        """Standard input, read once."""
        if self.input is None:
            self.input = sys.stdin.buffer.read()
        return self.input

    def document(self):
        if self.path == "-":
            return self.loader.load_bytes(self.name, self.data())
        return self.loader.load(self.path)

    def rendered(self, doc, to):
        """A document in one of the text outputs."""
        if to == "markdown":
            return doc.content.encode()
        most = (
            {"max_output_bytes": self.chosen["max-output-bytes"]} if "max-output-bytes" in self.chosen else {}
        )
        return doc.render(to, **most).encode()

    def one(self):
        """One document in one of the outputs of the Rust program."""
        if self.shape == "explain":
            if self.path == "-":
                text, doc = self.loader._explain(self.name, self.data())
            else:
                text, doc = self.loader._explain(self.path)
        else:
            doc = self.document()
            if message := doc._program_notice(self.shape):
                self.warn([message], self.name)
        if self.service:
            self.service.look(doc.readings)
        if self.shape == "explain":
            self.warn(doc.warnings)
            data = text.encode()
        elif self.format == "agent":
            data = _rust(doc.to_agent()).encode()
        elif self.format == "json":
            data = doc.render("json", max_output_bytes=sys.maxsize).encode()
        else:
            self.warn(doc.warnings)
            data = self.rendered(doc, self.to or "markdown")
        self.pictures(doc.images if "images" in self.chosen else ())
        if self.target.folder:
            self.target.put(self.name, data)
        else:
            self.target.write(data)

    def lines(self):
        """The rows of a table or the records of a JSON Lines file."""
        if self.path == "-":
            raise Stop(f"--format {self.format} reads a file, not standard input.")
        write = self.target.write
        if self.target.folder:
            self.target.folder.mkdir(parents=True, exist_ok=True)
            self.target.file, self.target.folder = self.target.folder / (self.name + self.target.ending), None
        if self.format == "records":
            for number, value in self.loader.records(self.path):
                write((_rust({"line": number, "value": value}) + "\n").encode())
            return
        rows = self.loader.rows(self.path, table=self.chosen.get("table"))
        if not self.quiet:
            for warning in rows.warnings:
                say(warning)
        for row in rows:
            write((_compact(row) + "\n").encode())

    def png(self):
        """The pages of a PDF, or a picture, as PNG files."""
        limits = {name.replace("-", "_"): self.chosen[name] for name in _LIMITS if name in self.chosen}
        source = self.data() if self.path == "-" else self.path
        if source == self.path and (os.path.isdir(source) or self.many):
            raise Stop(f"--to png takes one file: {_shown(source)} holds many.")
        pages = Loader(**limits).to_png(source, dpi=self.chosen.get("dpi"))
        if self.target.folder:
            for number, page in enumerate(pages, 1):
                self.target.put(self.name, page, f"-{number}.png")
        elif len(pages) == 1 and (self.target.file or not sys.stdout.isatty()):
            self.target.write(pages[0])
        else:
            what = f"{len(pages)} pages" if len(pages) > 1 else "a picture"
            raise Stop(f"{self.name} gives {what}: name a folder with --output, for example -o pages/")

    # -------------------------------------------------------------- many documents

    def batch(self):
        """The documents of a folder or an archive, one JSON line for each."""
        if self.path == "-":
            raise Stop("--format batch reads a folder or an archive, not standard input.")
        own, count, most = self._own(), self._count(), self.chosen.get("max-batch-bytes")
        with closing(
            self.loader.batch(self.path, workers=self.chosen.get("workers", 1), max_batch_bytes=most)
        ) as items:
            for item in items:
                if own(item.path):
                    continue
                count.add(files=1)
                line = f'{{"path":{_compact(item.path)},'
                if item.document is None:
                    self.failed += 1
                    line += f'"error":{_compact(item.error)}}}\n'
                else:
                    line += f'"document":{item.document.render("json", max_output_bytes=sys.maxsize)}}}\n'
                    if message := item.document._program_notice("json"):
                        self.warn([message], Path(item.path).name)
                    self.pictures(item.document.images if "images" in self.chosen else ())
                    if self.service:
                        self.service.look(item.document.readings)
                self.write_line(line.encode())

    def _count(self):
        count = Count(self.many and not self.quiet and not self.target.terminal)
        if self.service:
            self.service.count = count
        return count

    def write_line(self, data):
        if self.target.folder:
            self.target.folder.mkdir(parents=True, exist_ok=True)
            self.target.file, self.target.folder = self.target.folder / (self.name + self.target.ending), None
        self.target.write(data)
        self.target.flush()

    def _own(self):
        """Whether a name below the folder that is read is a file of this command: its output, its pictures or the texts
        for them. Such a file is no input, also of the next run."""
        if not os.path.isdir(self.path):
            return lambda name: False
        root, inside = Path(self.path).resolve(), []
        for place in (
            self.target.folder or self.target.file,
            self.chosen.get("images"),
            self.chosen.get("readings"),
        ):
            if place is None or root not in (found := Path(place).resolve(), *found.parents):
                continue
            if found == root:
                raise Stop(f"{_shown(place)} is the folder that is read: give another one.")
            inside.append(found.relative_to(root).as_posix())
        file = self.target.file
        # A slip of the hand must not cost a document.
        if (
            file
            and root in file.resolve().parents
            and file.is_file()
            and file.stat().st_size
            and not _ours(file)
        ):
            raise Stop(
                f"{_shown(file)} lies in the folder that is read, and this command did not write it: give another "
                "name with --output."
            )
        return lambda name: any(name == own or name.startswith(own + "/") for own in inside)

    def _made(self, name, parsed):
        """What one parsed file gives: its bytes, its notes and its pictures."""
        reader, notice, doc, package, book, notes = parsed
        size, label = self.chosen.get("size", 4096), Path(name).name or name
        if self.service:
            self.service.look(doc.readings)
        # Only whether there is OCR is asked for here.
        ocr = self.ocr and True
        if self.shape == "passages":
            from .ingestion import _ingested, _Name

            result = _ingested(
                name, _Name(reader), doc, package, book, size, ocr, [notice] if notice else [], notes
            )
            lines = [_compact({"path": name, **p, "units": p.units}) + "\n" for p in result.chunks]
            return "".join(lines).encode(), result.warnings, result.images
        if self.shape == "chunks":
            from ._convert import _read

            options = {"extract_images": True} if self.shows else {}
            _, chunks, said, _ = _read(
                label, None, None, "chunks", size, self.layers, None, ocr, parsed, None, **options
            )
            lines = [_compact({"path": name, **chunk}) + "\n" for chunk in chunks]
            return "".join(lines).encode(), [text for text, _ in said], chunks.images if self.shows else ()
        notes = doc.warnings
        if message := doc._program_notice(self.shape):
            notes.append(message)
        return self.rendered(doc, self.shape), notes, doc.images if "images" in self.chosen else ()

    def all(self):
        """Every document of the input, into one place or into a file for each."""
        passages, joined = self.shape in ("chunks", "passages"), self.target.file is not None
        if not passages and joined and self.shape in ("html", "xml"):
            raise Stop(f"{self.shape.upper()} of many files needs a folder: end the name of --output with /")
        own = self._own()
        size = self.chosen.get("size", 4096) if passages else None
        count = self._count()
        source = (self.name, self.data()) if self.path == "-" else self.path
        workers, most = self.chosen.get("workers", 4), self.chosen.get("max-batch-bytes")
        with closing(self.loader._parsed(source, workers, most, size, self.shape != "passages")) as files:
            for name, parsed, error in files:
                if not own(name):
                    count.add(files=1)
                    self._file(name, parsed, error)
        if self.failed:
            say(f"doctwill: {self.failed} of {self.files} files could not be read.")

    def _file(self, name, parsed, error):
        """Write one document of the input, or tell why there is none."""
        self.files += 1
        # An archive is known by its content, whatever its name.
        self.many = self.many or name != self.name
        if error is None:
            try:
                data, warnings, images = self._made(name, parsed)
            except Exception as problem:  # noqa: BLE001 - one file never ends the run
                error = problem
        elif self.service and type(error) is ValueError:
            raise error  # a wrong key or an address without a server: the next file would meet it too
        if error is None:
            self.warn(warnings, name if self.many else None)
            self.pictures(images)
            if not self.target.folder:
                # What cannot be written ends the run: the next file would fare no better.
                self.write_line(data if self.to in ("chunks", "passages") else self._joined(name, data))
                return
            try:
                self.target.put(name, data)
                return
            except (Stop, OSError) as problem:
                if getattr(problem, "errno", None) in (errno.ENOSPC, errno.EROFS, errno.EDQUOT):
                    raise
                error = problem
        if not self.many:
            raise error
        self._unread(name, error)

    def _unread(self, name, error):
        # The file managers of three systems leave these behind.
        left_behind = name.rpartition("/")[2] in (".DS_Store", "Thumbs.db", "desktop.ini")
        if left_behind and isinstance(error, UnsupportedFormatError):
            self.files -= 1
            return
        self.failed += 1
        say(f"doctwill: {name}: {sentence(error)}")

    def _joined(self, name, data):
        """One document of many in one file, with its name above it."""
        if self.shape == "json":
            return b'{"path":' + _compact(name).encode() + b',"document":' + data + b"}\n"
        if self.shape == "text":
            return f"===== {name} =====\n\n".encode() + data.rstrip(b"\n") + b"\n\n"
        return f"<!-- {name.replace('--', '- -')} -->\n\n".encode() + data.rstrip(b"\n") + b"\n\n"

    def code(self):
        """Read and write, and return the exit code."""
        if self.shape == "explain":
            if self.path != "-" and self.many:
                raise Stop("--explain reads one file, not a folder or an archive")
            self.one()
        elif self.shape == "png":
            self.png()
        elif self.format == "batch":
            self.batch()
        elif self.to in ("chunks", "passages") or (
            self.many and self.target_given() and (self.to or self.format == "markdown")
        ):
            self.all()
        elif os.path.isdir(self.path):
            raise Stop(
                f"{_shown(self.path)} is a folder, not a file. Use --format batch (-f batch) to read every file in it."
            )
        elif self.format in ("rows", "records"):
            self.lines()
        else:
            self.one()
        self.target.flush()
        nothing = self.service is not None and self.service.nothing()
        return 1 if self.failed or nothing else 0

    def target_given(self):
        return self.target.file is not None or self.target.folder is not None


def _ours(file):
    """Whether a file begins like one that this command writes for many documents."""
    with open(file, "rb") as begin:
        return begin.read(8).startswith((b'{"path":', b"<!-- ", b"====="))


def _readings(path):
    """The texts for pictures by their ids, from a JSON file or from a folder with a text file for each."""
    import json

    if path.is_dir():
        texts = sorted(p for p in path.glob("img-*") if p.suffix.lower() in (".txt", ".md"))
        found = {p.stem: p.read_text(encoding="utf-8") for p in texts}
        found.update(
            {p.stem: json.loads(p.read_text(encoding="utf-8")) for p in sorted(path.glob("img-*.json"))}
        )
        if not found:
            raise Stop(f"{_shown(path)} has no file such as img-3f9c2a81b04d.txt with the text of a picture.")
        return found
    try:
        found = json.loads(path.read_text(encoding="utf-8"))
    except ValueError:
        raise Stop(f"{_shown(path)} is no JSON file in UTF-8 with a text for each id of a picture.") from None
    if not isinstance(found, dict):
        raise Stop(f'{_shown(path)} has to hold one object, such as {{"img-3f9c2a81b04d": "the text"}}.')
    return found


def _drop():
    """Give what is left for standard output no place to go, so that Python does not complain about it at its end."""
    os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())


def _version():
    from importlib.metadata import version
    from platform import python_implementation, python_version

    return f"doctwill {version('doctwill')} (Python package, {python_implementation()} {python_version()})\n"


def main(words=None):
    """Run the command and return its exit code."""
    if words is None:
        words = sys.argv[1:]
        import signal

        # Ctrl-C ends the program at once and without a word, whatever its threads wait for.
        signal.signal(signal.SIGINT, signal.SIG_DFL)
        for stream in (sys.stdout, sys.stderr):
            if hasattr(stream, "reconfigure"):
                stream.reconfigure(encoding="utf-8", errors="backslashreplace", newline="\n")
    run = None
    try:
        chosen = parse(words)
        for name, text in (("help", lambda: HELP), ("help-all", _help_all), ("version", _version)):
            if name in chosen:
                _write(text().encode(), flush=True)
                return 0
        with warnings.catch_warnings():
            # What the agent has to say about its settings is a line as all others are, and no line with --quiet.
            warnings.simplefilter("ignore" if "quiet" in chosen else "always", UserWarning)
            warnings.showwarning = lambda message, *_, **__: say(f"warning: {message}")
            run = Run(chosen)
            return run.code()
    except _Gone:
        # Nobody reads on, which is no error.
        _drop()
        return 0
    except Wrong as error:
        say(f"error: {error}")
        return 2
    except Exception as error:  # noqa: BLE001 - a sentence, never a traceback
        try:
            sys.stdout.flush()
        except OSError:
            _drop()
        say(f"doctwill: {sentence(error)}")
        return 2
    finally:
        if Count.shown:
            say("")
        if run is not None:
            run.target.close()
