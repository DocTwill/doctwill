"""The command `doctwill` of the Python package, from outside: a wheel is built, installed into an empty environment
and called as a user calls it. The Rust program of the same name is the measure for every option that both have."""

import inspect
import io
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tarfile
import time
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from types import SimpleNamespace

import doctwill
import pytest
from model_server import KEY, Models, Reply
from test_convert import workbook
from test_media_files import movie_deck, recording, tone
from test_ocr_objects import scan
from test_ocr_reading import page, scanned
from test_ocr_together import docx
from test_office_text import deck, shape
from test_without_text import TEXT, pdf

ROOT = Path(__file__).resolve().parents[3]
WINDOWS = os.name == "nt"


# ------------------------------------------------------------------ what is called


@pytest.fixture(scope="session")
def wheel(tmp_path_factory):
    if given := os.environ.get("DOCTWILL_WHEEL"):
        return Path(given)
    maturin = shutil.which("maturin")
    assert maturin, "maturin builds the wheel that these tests install"
    out = tmp_path_factory.mktemp("wheel")
    options = ["--compatibility", "linux"] if sys.platform == "linux" else []
    build = [maturin, "build", "--release", "--locked", "-q", "--out", str(out), "-i", sys.executable]
    subprocess.run([*build, *options], cwd=ROOT, check=True)
    (made,) = out.glob("*.whl")
    return made


@pytest.fixture(scope="session")
def empty(wheel, tmp_path_factory):
    """The folder with the programs of an environment that holds this package and nothing else."""
    folder = tmp_path_factory.mktemp("empty") / "env"
    programs = folder / ("Scripts" if WINDOWS else "bin")
    python = programs / ("python.exe" if WINDOWS else "python")
    if uv := shutil.which("uv"):
        subprocess.run([uv, "venv", "-q", "--python", sys.executable, str(folder)], check=True)
        install = [uv, "pip", "install", "-q", "--python", str(python), "--no-index", str(wheel)]
    else:
        subprocess.run([sys.executable, "-m", "venv", str(folder)], check=True)
        install = [str(python), "-m", "pip", "install", "-q", "--no-index", str(wheel)]
    subprocess.run(install, check=True)
    return programs


class Program:
    """A program and the little that it may know of the machine."""

    def __init__(self, *command, path=""):
        self.command = [str(part) for part in command]
        self.path = path

    def environment(self, **more):
        kept = ("SYSTEMROOT", "TEMP", "TMP", "TMPDIR", "HOME", "LANG", "PATHEXT", "COMSPEC", "USERPROFILE")
        known = {name: os.environ[name] for name in kept if name in os.environ}
        known["PATH"] = os.pathsep.join(filter(None, [self.path, os.environ["PATH"]]))
        return {**known, **{name: value for name, value in more.items() if value is not None}}

    def __call__(self, *arguments, cwd=None, input=None, timeout=60, **more):
        done = subprocess.run(
            [*self.command, *map(str, arguments)],
            cwd=cwd,
            input=input,
            stdin=subprocess.DEVNULL if input is None else None,
            capture_output=True,
            timeout=timeout,
            env=self.environment(**more),
            check=False,
        )
        said = done.stderr.decode("utf-8")
        assert "Traceback" not in said, said
        return SimpleNamespace(code=done.returncode, out=done.stdout, err=said, text=done.stdout.decode())

    def start(self, *arguments, cwd=None, **more):
        return subprocess.Popen(
            [*self.command, *map(str, arguments)],
            cwd=cwd,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=self.environment(**more),
        )


@pytest.fixture(scope="session")
def command(empty):
    name = empty / ("doctwill.exe" if WINDOWS else "doctwill")
    if not name.exists():
        pytest.fail("the installed package brings no command `doctwill`")
    return Program(name, path=str(empty))


@pytest.fixture(scope="session")
def program():
    """The Rust program of the same sources."""
    if given := os.environ.get("DOCTWILL_PROGRAM"):
        return Program(given)
    if not shutil.which("cargo"):
        pytest.skip("no cargo to build the Rust program with")
    build = ["cargo", "build", "--release", "--locked", "-q", "-p", "doctwill-cli"]
    subprocess.run(build, cwd=ROOT, check=True)
    return Program(ROOT / "target/release" / ("doctwill.exe" if WINDOWS else "doctwill"))


def put(path, text):
    """Write a text as it is. Windows would give it other line ends and the encoding of its region."""
    path.write_bytes(text.encode())


def got(path):
    return path.read_bytes().decode()


NUMBERS = (
    '{"a":1e16,"b":1e-5,"c":1.5e-7,"d":1e300,"e":123456789012345680.0,"f":-0.0,"g":5e-324,"h":12345678901234567890,'
    '"i":0.0001,"j":1.0,"k":"1e-05 \\"2e-06\\" \\u0001\\u007f\\u2028 \\ud83d\\ude00 /","l":[1.25e-5,-3e-6,true,null]}\n\n[1]\n'
)


@pytest.fixture(scope="session")
def files(tmp_path_factory):
    """Made-up files of the kinds that the options are for."""
    folder = tmp_path_factory.mktemp("files")
    workbook(folder / "plant.xlsm")
    examples = [sys.executable, "-I", str(ROOT / "examples/make_examples.py")]
    subprocess.run(examples, cwd=folder, check=True, capture_output=True)
    put(folder / "parts.csv", "part,count\nA-7,300\nB-9,12\nC-4,8\n")
    (folder / "half.csv").write_bytes("part;count\nÄ-7;3,5\n".encode("cp1252"))
    put(folder / "events.jsonl", NUMBERS)
    put(folder / "bad.jsonl", '{"id":1}\n{bad\n{"id":3}\n')
    put(folder / "plan.pdf", "# Costs\n\n| Item | Cost |\n| --- | --- |\n| Pump | 1,200 |\n")
    put(
        folder / "page.html",
        "<h1>Größe</h1><table><tr><th rowspan=2>A<th>B<tr><td>1</table><p>5 &lt; 6 日本語",
    )
    (folder / "scan.png").write_bytes(scan("INVOICE 78421"))
    (folder / "photos.docx").write_bytes(docx([scan(f"FIGURE {i}") for i in range(3)], end="The end"))
    (folder / "pages.pdf").write_bytes(scanned([page(f"PAGE {n}") for n in range(1, 6)]))
    (folder / "broken.docx").write_bytes(b"PK\x03\x04 not a package")
    (folder / "nothing.txt").write_bytes(b"")
    many = folder / "many"
    (many / "below").mkdir(parents=True)
    for name in ("parts.csv", "plant.xlsm", "page.html", "broken.docx"):
        shutil.copyfile(folder / name, many / name)
    shutil.copyfile(folder / "plan.pdf", many / "below/plan.pdf")
    put(many / "notes", "A file whose name says nothing.")
    with zipfile.ZipFile(folder / "many.zip", "w") as packed:
        for path in sorted(p for p in many.rglob("*") if p.is_file()):
            packed.write(path, path.relative_to(many).as_posix())
    with tarfile.open(folder / "many.tar.gz", "w:gz") as packed:
        packed.add(many / "parts.csv", "parts.csv")
        packed.add(many / "below/plan.pdf", "below/plan.pdf")
    return folder


# ------------------------------------------------------------------ one installation, one word


def test_one_installation_brings_the_command_and_no_other_package(command, empty):
    version = doctwill.__version__
    shown = command("--version")
    assert (shown.code, shown.err) == (0, "")
    assert shown.text.startswith(f"doctwill {version} ") and "Python package" in shown.text
    python = Program(empty / ("python.exe" if WINDOWS else "python"))
    assert python("-m", "doctwill", "--version").text == shown.text
    held = python(
        "-c",
        "import importlib.metadata as m; print(*{d.name for d in m.distributions()} - {'pip', 'setuptools'})",
    )
    assert held.text.split() == ["doctwill"]


def test_a_plain_file_loads_nothing_that_it_does_not_need(empty, files):
    python = Program(empty / ("python.exe" if WINDOWS else "python"))
    done = python("-X", "importtime", "-m", "doctwill", files / "parts.csv", "-t", "json")
    assert (done.code, done.text) == (0, doctwill.convert(files / "parts.csv", to="json"))
    loaded = {line.rsplit("|", 1)[1].strip() for line in done.err.splitlines() if "|" in line}
    assert "doctwill._native" in loaded
    unused = {"argparse", "ssl", "socket", "http.client", "urllib.request", "asyncio", "logging", "zipfile"}
    unused |= {"doctwill.ocr", "doctwill.video", "doctwill.ingestion", "importlib.metadata", "difflib"}
    assert not loaded & unused


# ------------------------------------------------------------------ the options of the Rust program


def program_options():
    """The options of the Rust program, from its source: long name, letter, default, allowed values, needed option."""
    source = got(ROOT / "crates/cli/src/main.rs")
    parts = [(source, "struct Args {"), (got(ROOT / "crates/cli/src/ocr.rs"), "pub struct Options {")]
    body = "".join(text.split(begin, 1)[1].split("\n}\n", 1)[0] for text, begin in parts)
    values = re.search(r"enum Output \{(.*?)\}", source, re.DOTALL)[1]
    found = {}
    for told, name, kind in re.findall(r"#\[arg\((.*?)\)\]\s+(?:pub )?(\w+): ([^,\n]+)", body, re.DOTALL):
        allowed = re.search(r"value_parser\s*=\s*\[(.*?)\]", told, re.DOTALL)
        allowed = re.findall(r'"([^"]+)"', allowed[1]) if allowed else []
        if kind == "Output":
            allowed = [v.lower() for v in re.findall(r"\w+", values)]
        default = re.search(r'default_value(?:_t)?\s*=\s*"?([\w]+)"?', told)
        needs = re.search(r'requires\s*=\s*"(\w+)"', told)
        found[name.replace("_", "-")] = SimpleNamespace(
            letter=name[0] if "short" in told else None,
            default=default and default[1],
            allowed=allowed,
            needs=needs and needs[1],
            flag=kind == "bool",
        )
    assert len(found) >= 36, sorted(found)
    return found


def test_every_option_of_the_rust_program_is_there(command):
    shown = command("--help-all").text
    for name, option in program_options().items():
        entry = re.search(rf"^ +(-\w, )?--{name}(?![\w-])(.*(?:\n {{6,}}.*)*)", shown, re.MULTILINE)
        assert entry, name
        assert (entry[1] or "").strip(" ,-") == (option.letter or ""), name
        text = " ".join(entry[0].split())
        for value in option.allowed:
            assert value in text, (name, value)
        if option.default:
            assert option.default in text, (name, option.default)


SAME = [
    *([], ["-t", "md"], ["--to", "text"], ["--to=html"], ["-txml"], ["-t=json"], ["-t", " MARKDOWN"]),
    *(["-f", "markdown"], ["-f", "json"], ["-f", "agent"], ["--format=json", "--include-formulas"]),
    *(["-f", "json", "--include-workflows"], ["-f", "json", "--include-macro-source"]),
    *(["-f", "json", "--include-table-cells"], ["-f", "json", "--extract-images"], ["--extract-images"]),
    *(["-t", "json", "--include-macro-source"], ["-f", "agent", "--extract-images"]),
    *(["--table-style", "markdown_grid"], ["--table-style", "styled_html"], ["--math", "latex"]),
    *(
        ["--max-input-bytes", "20"],
        ["-t", "text", "--max-output-bytes", "30"],
        ["--max-archive-bytes", "100"],
    ),
    *(
        ["--max-entries", "2"],
        ["--max-blocks", "3"],
        ["--max-cells", "6"],
        ["-f", "json", "--max-cells", "2"],
    ),
    *(["-f", "rows"], ["-f", "records"], ["-f", "batch"], ["-t", "xml", "--math", "latex"]),
    *(["--strict-jsonl"], ["--delimiter", ";"], ["--encoding", "cp1252"], ["--encoding", "nope"], ["--ocr"]),
]


def alike(command, program, arguments, **more):
    one, other = command(*arguments, **more), program(*arguments, **more)
    same = (one.code, one.out, one.err) == (other.code, other.out, other.err)
    return (
        None
        if same
        else (arguments[1:], one.code, other.code, one.err, other.err, one.out[:300], other.out[:300])
    )


def test_both_programs_write_the_same_bytes(command, program, files):
    paths = sorted(p for p in files.iterdir() if p.is_file())
    assert len(paths) >= 14
    todo = [[path.name, *options] for path in paths for options in SAME]
    # No Tesseract in either case: what --ocr says without it counts too.
    with ThreadPoolExecutor(8) as pool:
        found = list(pool.map(lambda a: alike(command, program, a, cwd=files, PATH=str(files)), todo))
    assert not [f for f in found if f]


def test_both_programs_treat_folders_archives_and_wrong_paths_alike(command, program, files):
    batch = ["-f", "batch"]
    todo = [
        *(
            [name, *batch]
            for name in ("many", "many/", "many.zip", "many.tar.gz", "parts.csv", "broken.docx")
        ),
        *(["many", *batch, "-w", "4"], ["many.zip", *batch, "--workers=3", "--max-batch-bytes", "2000"]),
        *(
            ["many", *batch, "-w", "0"],
            ["many", *batch, "-w", "65"],
            ["many", *batch, "--max-batch-bytes", "0"],
        ),
        *(["many", *batch, "--max-blocks", "2"], ["many.zip", *batch, "--max-entries", "2"]),
        *(
            ["many", *batch, "--extract-images", "--include-formulas"],
            ["many.zip", *batch, "--max-archive-bytes=9"],
        ),
        *(["many", "-f", f] for f in ("markdown", "json", "agent", "rows", "records")),
        *(["many", "-t", "text"], ["many", "-t", "json"], ["many.zip"], ["many.zip", "-t", "xml"], ["."]),
        *(["nope/x.pdf", "-f", f] for f in ("markdown", "json", "agent", "rows", "records", "batch")),
        *([str(files / "nope.pdf")], ["nope.pdf", "-t", "xml"], ["parts.csv/x"], ["-"][:0] or ["nope"]),
        *(
            ["parts.csv", "-f", "rows", "--table", "X"],
            ["parts.csv", "--delimiter", "é"],
            ["--", "parts.csv"],
        ),
        *(["parts.csv", "-t", "xml", "--math", "latex"], ["parts.csv", "--languages", "deu"]),
    ]
    with ThreadPoolExecutor(8) as pool:
        found = list(pool.map(lambda a: alike(command, program, a, cwd=files), todo))
    assert not [f for f in found if f]


def tesseract(folder):
    """A program in the place of Tesseract that says how it was called."""
    folder.mkdir()
    fake = folder / "tesseract"
    put(
        fake,
        "#!/bin/sh\nout=$2\nshift 2\n"
        'case "$*" in *--list-langs*|"") echo "List of available languages (2):"; echo deu; echo eng; exit 0;; esac\n'
        'words=$(echo "$*" | tr -c "a-z0-9+\\n" " ")\nprintf "INVENTORY %s\\n" "$words" > "$out.txt"\n'
        "printf '5\\t1\\t1\\t1\\t1\\t1\\t0\\t0\\t80\\t20\\t95\\tINVENTORY\\n' > \"$out.tsv\"\n",
    )
    fake.chmod(0o755)
    return str(folder) + os.pathsep + os.environ["PATH"]


@pytest.mark.skipif(WINDOWS, reason="the program in the place of Tesseract is a POSIX script")
def test_both_programs_ask_tesseract_alike(command, program, files, tmp_path):
    known = {"cwd": files, "PATH": tesseract(tmp_path / "programs")}
    todo = [
        [name, *shape, "--ocr", *options]
        for name in ("scan.png", "pages.pdf", "photos.docx", "plan.pdf")
        for shape in ([], ["-t", "json"], ["-f", "agent"])
        for options in (
            [],
            ["--languages", "deu+eng"],
            ["--ocr-scope", "pages"],
            ["--ocr-scope", "pictures"],
            ["--ocr-scope", "all", "--force-ocr"],
        )
    ]
    with ThreadPoolExecutor(8) as pool:
        found = list(pool.map(lambda a: alike(command, program, a, **known), todo))
    assert not [f for f in found if f]
    read = command("scan.png", "--languages", "deu", "--ocr", **known)
    assert read.code == 0 and "INVENTORY" in read.text and "deu" in read.text
    assert (
        command("--ocr", "scan.png", **known).text == command("scan.png", "--ocr", "tesseract", **known).text
    )


WRONG = [
    *(
        [],
        ["--nope", "x.csv"],
        ["x.csv", "--to"],
        ["x.csv", "--to", "md", "-f", "json"],
        ["x.csv", "-w", "x"],
    ),
    *(["x.csv", "--to", "md", "--to", "json"], ["x.csv", "--delimiter", "ab"], ["x.csv", "--force-ocr"]),
    *(
        ["x.csv", "--table-style", "big"],
        ["x.csv", "--ocr-scope", "all"],
        ["x.csv", "-f", "nope"],
        ["-x", "x.csv"],
    ),
    *(
        ["x.csv", "--max-blocks", "-3"],
        ["--t", "md", "x.csv"],
        ["x.csv", "-f", "JSON"],
        ["x.csv", "--math", "tex"],
    ),
    *(["x.csv", "--to", "yaml"], [""], ["x.csv", "--max-cells", "1.5"], ["x.csv", "--extract-images=yes"]),
]


@pytest.mark.parametrize("arguments", WRONG, ids=" ".join)
def test_a_wrong_line_is_told_in_one_sentence_that_begins_as_in_the_rust_program(command, program, arguments):
    one, other = command(*arguments), program(*arguments)
    assert (one.code, one.out) == (other.code, other.out) == (2, b"")
    assert one.err.startswith("error: ") and one.err.count("\n") == 1 and one.err.endswith("\n")
    begins = other.err.splitlines()[0].removesuffix(":")
    # Only the list of outputs is longer here.
    assert one.err.startswith(begins.split(": choose")[0]), other.err


# ------------------------------------------------------------------ everything that the Python calls can do


def line(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")) + "\n"


@pytest.mark.parametrize("name", ["plant.xlsm", "photos.docx", "page.html", "pump-room.dxf", "events.jsonl"])
def test_one_file_gives_what_the_calls_give(command, files, name):
    path = files / name
    for to in ("markdown", "text", "html", "xml", "json"):
        assert command(path, "-t", to, "-q").text == doctwill.convert(path, to=to), to
    retained = doctwill.load(path, retain_input=True)
    for size in (4096, 200):
        chunks = "".join(line({"path": name, **c}) for c in doctwill.convert(path, to="chunks", size=size))
        assert command(path, "-t", "chunks", "--size", size, "-q").text == chunks and chunks
        assert chunks == "".join(line({"path": name, **c}) for c in retained.search_chunks(size=size))
        (doc,) = doctwill.ingest(path, chunk_size=size)
        packets = "".join(line({"path": name, **p, "units": p.units}) for p in doc.chunks)
        assert command(path, "-t", "passages", "--size", size, "-q").text == packets and packets
    layered = doctwill.convert(path, to="chunks", layers=["content", "scope"])
    told = command(path, "-t", "chunks", "--layers", "content,scope", "-q").text
    assert told == "".join(line({"path": name, **c}) for c in layered)


def test_the_options_that_only_python_has_do_what_loader_does(command, files, tmp_path):
    talk, figure = tmp_path / "talk.pptx", tmp_path / "figure.pdf"
    talk.write_bytes(deck(shape("One"), shape("Two")))
    pdf(figure, [f"{TEXT} q 90 0 0 90 50 5 cm /I Do Q"], picture=(60, "0f" * 1800))
    pictures = {"extract_images": True}
    for path, options, plain, keywords in (
        (talk, ["--location-markers"], {}, {"location_markers": True}),
        (files / "pages.pdf", ["--estimate-ocr"], {}, {"estimate_ocr": True}),
        (figure, ["--image-references"], {}, {"image_references": True}),
        (files / "photos.docx", ["--extract-images", "--max-pixels", "9000"], pictures, {"max_pixels": 9000}),
        (
            files / "photos.docx",
            ["--extract-images", "--max-media-bytes", "900"],
            pictures,
            {"max_media_bytes": 900},
        ),
    ):
        expected = doctwill.Loader(**plain, **keywords).load(path).render("json")
        assert expected != doctwill.Loader(**plain).load(path).render("json"), options
        assert command(path, "-f", "json", *options).text == expected, options
    kept = ["--cache-dir", tmp_path / "cache"]
    first, second = (command(files / "plant.xlsm", "-f", "json", *kept) for _ in range(2))
    assert (
        first.code == second.code == 0
        and '"cache_hit":true' in second.text
        and '"cache_hit":true' not in first.text
    )
    time.sleep(1.1)
    late = command(files / "plant.xlsm", "-f", "json", *kept, "--cache-ttl", "1")
    assert '"cache_hit":true' not in late.text


def test_a_folder_becomes_one_file_or_a_folder_of_files(command, files, tmp_path):
    for source in ("many", "many.zip", "many.tar.gz"):
        items = {i.path: i for i in doctwill.convert_all(files / source)}
        out = tmp_path / source.replace(".", "-")
        done = command(source, "-o", out, "-q", cwd=files)
        read = {name: i.output for name, i in items.items() if i.output is not None}
        assert done.code == (1 if len(read) < len(items) else 0)
        written = {p.relative_to(out).as_posix(): p.read_bytes() for p in out.rglob("*") if p.is_file()}
        assert written == {f"{name}.md": text.encode() for name, text in read.items()}
        for to, of in (("chunks", "convert_all"), ("passages", "ingest")):
            lines = tmp_path / f"{source}.{to}.jsonl"
            done = command(source, "--to", to, "-o", lines, "-w", "3", cwd=files)
            expected = [
                {"path": item.path, **c, **({} if to == "chunks" else {"units": c.units})}
                for item in getattr(doctwill, of)(files / source, **({"to": to} if to == "chunks" else {}))
                for c in ((item.output if to == "chunks" else item.chunks) or [])
            ]
            assert got(lines) == "".join(map(line, expected)) and expected
            assert command(source, "-t", to, "-q", cwd=files).out == lines.read_bytes()
    said = command("many", "-t", "passages", "-o", tmp_path / "p.jsonl", cwd=files)
    assert said.code == 1 and "broken.docx" in said.err and said.out == b""
    joined = command("many.tar.gz", "-t", "md", "-o", tmp_path / "all.md", cwd=files)
    text = got(tmp_path / "all.md")
    assert (
        joined.code == 0
        and text.index("below/plan.pdf") > text.index("parts.csv")
        and "| Pump | 1,200 |" in text
    )
    as_json = command("many.tar.gz", "-t", "json", "-o", tmp_path / "all.jsonl", cwd=files)
    rows = [json.loads(row) for row in got(tmp_path / "all.jsonl").splitlines()]
    assert as_json.code == 0 and [r["path"] for r in rows] == ["parts.csv", "below/plan.pdf"]
    refused = command("many", "-t", "html", "-o", tmp_path / "all.html", cwd=files)
    assert refused.code == 2 and "folder" in refused.err and not (tmp_path / "all.html").exists()


def test_the_output_never_takes_the_place_of_the_input(command, files, tmp_path):
    text = tmp_path / "a.md"
    put(text, "# Kept\n")
    done = command(text, "-o", text)
    assert done.code == 2 and "input" in done.err and got(text) == "# Kept\n"
    # A failed read leaves what was there.
    old = tmp_path / "old.md"
    put(old, "old")
    assert command(files / "broken.docx", "-o", old).code == 2 and got(old) == "old"
    assert command(files / "parts.csv", "-o", str(tmp_path / "new") + os.sep).code == 0
    assert got(tmp_path / "new/parts.csv.md") == doctwill.convert(files / "parts.csv")
    # What a run writes into the folder that it reads is no input of the next one.
    inside = tmp_path / "work"
    inside.mkdir()
    put(inside / "a.csv", "a,b\n1,2\n")
    first = command(".", "-t", "passages", "-o", "p.jsonl", cwd=inside)
    kept = (inside / "p.jsonl").read_bytes()
    assert first.code == 0 and kept.count(b"\n") == 1
    for _ in range(2):
        assert command(".", "-t", "passages", "-o", "p.jsonl", cwd=inside).code == 0
        assert (inside / "p.jsonl").read_bytes() == kept
        (inside / "p.jsonl").unlink()
        assert command(".", "-o", "out", cwd=inside).code == 0
        assert [p.name for p in (inside / "out").iterdir()] == ["a.csv.md"]
        shutil.rmtree(inside / "out")


def test_a_slip_of_the_hand_costs_no_document(command, tmp_path):
    put(tmp_path / "README.md", "# Mine\n")
    put(tmp_path / "a.csv", "a,b\n1,2\n")
    for arguments in ([".", "-o", "README.md"], [".", "-t", "chunks", "-o", "a.csv"], [".", "-o", "./"]):
        done = command(*arguments, cwd=tmp_path)
        assert done.code == 2 and "another" in done.err and done.err.count("\n") == 1, done.err
    assert got(tmp_path / "README.md") == "# Mine\n"
    # Pictures and texts for them that lie in the folder are no documents of it.
    (tmp_path / "scan.png").write_bytes(scan("INVOICE 78421"))
    for _ in range(2):
        done = command(".", "-t", "passages", "--images", "pictures", "-o", "p.jsonl", cwd=tmp_path)
        assert done.code == 0, done.err
        paths = [json.loads(x)["path"] for x in got(tmp_path / "p.jsonl").splitlines()]
        assert paths == ["README.md", "a.csv"]
    (picture,) = (tmp_path / "pictures").iterdir()
    put(picture.with_suffix(".txt"), "INVOICE 78421")
    done = command(".", "-t", "passages", "--readings", "pictures", "-o", "p.jsonl", cwd=tmp_path)
    found = {(x["path"], x["text"]) for x in map(json.loads, got(tmp_path / "p.jsonl").splitlines())}
    assert ("scan.png", "INVOICE 78421") in found and len(found) == 3, done.err


@pytest.mark.skipif(not Path("/dev/full").exists(), reason="this system has no /dev/full")
def test_a_full_disk_ends_the_run_with_one_sentence(command, program, files):
    for arguments in (
        ["parts.csv"],
        ["many", "-f", "batch"],
        ["parts.csv", "-f", "rows"],
        ["many", "-t", "chunks", "-q"],
    ):
        for one in (command, program)[: 1 if "chunks" in arguments else 2]:
            with open("/dev/full", "wb") as full:
                line = [*one.command, *arguments]
                done = subprocess.run(line, cwd=files, stdout=full, stderr=subprocess.PIPE, check=False)
            assert done.returncode == 2, arguments
            assert done.stderr == b"doctwill: No space left on device (os error 28)\n", arguments


def test_pictures_go_out_and_their_words_come_back(command, files, tmp_path):
    pictures = tmp_path / "pictures"
    first = command(files / "photos.docx", "--images", pictures, "-o", tmp_path / "photos.md")
    doc = doctwill.load(files / "photos.docx", extract_images=True)
    assert first.code == 0 and got(tmp_path / "photos.md") == doc.content
    ids = [image["id"] for image in doc.images]
    assert len(ids) == 3 and sorted(p.name for p in pictures.iterdir()) == sorted(f"{i}.png" for i in ids)
    assert all((pictures / f"{i}.png").read_bytes().startswith(b"\x89PNG\r\n\x1a\n") for i in ids)
    texts = {i: f"Figure read by hand {n}" for n, i in enumerate(ids)}
    put(tmp_path / "words.json", json.dumps(texts))
    expected = doctwill.convert(files / "photos.docx", readings=texts)
    assert command(files / "photos.docx", "--readings", tmp_path / "words.json").text == expected
    for name, text in texts.items():
        put(pictures / f"{name}.txt", text)
    assert command(files / "photos.docx", "--readings", pictures).text == expected
    (doc,) = doctwill.ingest(files / "photos.docx", readings=texts)
    packets = "".join(line({"path": "photos.docx", **p, "units": p.units}) for p in doc.chunks)
    assert command(files / "photos.docx", "-t", "passages", "--readings", pictures).text == packets
    pages = doctwill.to_png(files / "pages.pdf", dpi=100)
    done = command(files / "pages.pdf", "-t", "png", "--dpi", "100", "-o", str(tmp_path / "png") + os.sep)
    assert done.code == 0, done.err
    assert [(tmp_path / f"png/pages.pdf-{n}.png").read_bytes() for n in range(1, 6)] == pages


def test_standard_input_is_a_file_like_any_other(command, files):
    data = (files / "plant.xlsm").read_bytes()
    assert command("-", "-t", "text", input=data).text == doctwill.convert(data, to="text")
    csv = (files / "parts.csv").read_bytes()
    named = command("-", "--name", "parts.csv", "-t", "json", input=csv).text
    assert named == doctwill.convert(files / "parts.csv", to="json")


# The parameters whose option has another name. The others are called like their option.
NAMED = {
    ("load", "path"): ["PATH"],
    ("load", "retain_input"): ["--to"],  # --to chunks returns the result in one call.
    ("convert", "source"): ["PATH"],
    ("convert_all", "source"): ["PATH"],
    ("ingest", "source"): ["PATH"],
    ("ingest", "chunk_size"): ["--size"],
    ("Loader", "timeout"): ["--ocr-timeout"],
    ("OCR", "provider"): ["--ocr"],
    ("OCR", "model"): ["--ocr-model"],
    ("OCR", "language"): ["--languages"],
    ("OCR", "scope"): ["--ocr-scope"],
    ("OCR", "config"): ["--ocr-requests", "--ocr-set"],
    ("OCR", "before_send"): ["--quiet"],
    ("OCR", "settings"): ["--ocr-url", "--ocr-key-env", "--ocr-timeout", "--ocr-set"],
}
LIMITS = [
    f"--max-{n}" for n in ("input-bytes", "output-bytes", "archive-bytes", "entries", "blocks", "cells")
]
LIMITS += ["--max-media-bytes", "--max-pixels"]
# What a command line cannot have, and why. docs/convert.md prints this list.
WITHOUT = {
    "a recognizer or a chat model of your own for `ocr`": "it is a Python object",
    "a function for `video` or `api_key`": "it is a Python function",
    "`api_key`": "other users of a machine see the arguments of a program",
    "`credentials` of Google": "they are a Python object",
}


def test_slide_notes_flag_only_shows_visible_comments(command, tmp_path):
    from test_slide_comments import pptx

    path = tmp_path / "brief.pptx"
    path.write_bytes(pptx())
    assert "Remark" not in command(path).text
    with_notes = command(path, "--include-slide-notes")
    assert with_notes.code == 0 and "Remark one" in with_notes.text
    assert "Remark four" not in with_notes.text
    assert command(path, "--include-slide-notes", "-t", "chunks").code != 0


def test_every_parameter_of_the_calls_has_an_option(command):
    shown = command("--help-all").text
    options = set(re.findall(r"^ +(?:-\w, )?(--[\w-]+)", shown, re.MULTILINE)) | {"PATH"}
    guide = got(ROOT / "docs/convert.md")
    assert "`load(path, retain_input=True).search_chunks()`" in guide and "`--to chunks`" in guide
    seen = 0
    for call in ("load", "Loader", "convert", "convert_all", "ingest", "OCR"):
        for name, parameter in inspect.signature(getattr(doctwill, call)).parameters.items():
            if name.startswith("_") or name == "options" and parameter.kind is parameter.VAR_KEYWORD:
                continue  # private, and those of Loader
            wanted = LIMITS if name == "limits" else NAMED.get((call, name), [f"--{name.replace('_', '-')}"])
            assert set(wanted) <= options, (call, name)
            assert all(f"`{option}" in guide for option in wanted), (call, name)
            seen += 1
    assert seen >= 80
    for what, why in WITHOUT.items():
        assert what in guide and why in guide, what


# ------------------------------------------------------------------ what leaves the machine


def test_nothing_leaves_without_the_name_of_a_service(command, files, tmp_path):
    path = os.environ["PATH"] if WINDOWS else tesseract(tmp_path / "programs")
    with Models() as models:
        known = {**models.environment(), "PATH": path}
        for arguments in (
            [],
            ["-t", "passages"],
            ["-t", "json"],
            ["-f", "agent"],
            ["--images", tmp_path / "i"],
        ):
            assert command(files / "pages.pdf", *arguments, **known).code == 0
        assert command(files / "many", "-t", "chunks", **known).code == 1
        if not WINDOWS:
            for arguments in (
                ["--ocr", "scan.png"],
                ["scan.png", "--ocr"],
                ["scan.png", "--ocr", "tesseract"],
            ):
                read = command(*arguments, cwd=files, **known)
                assert read.code == 0 and read.text.startswith("INVENTORY"), read.err
        assert models.calls == []


def test_a_recording_goes_to_a_model_only_when_it_is_named(command, tmp_path):
    (tmp_path / "talk.pptx").write_bytes(movie_deck(tone(), recording(2, "audioFile", "s")))
    speech = {"kind": "speech", "start_seconds": 0.1, "end_seconds": 0.5, "text": "Good morning"}
    with Models(lambda call, turn: Reply({"status": "ok", "statements": [speech]})) as models:
        known = {"cwd": tmp_path, "GEMINI_API_KEY": "not-this-one", "MINE": KEY}
        assert "Good morning" not in command("talk.pptx", **known).text and models.calls == []
        here = ["--video", "gemini", "--video-key-env", "MINE", "--video-set", f"base_url={models.url}"]
        done = command("talk.pptx", *here, "--video-set", "language=English", **known)
        assert done.code == 0 and "Good morning" in done.text, done.err
        assert "note: a recording of 1.0 s in talk.pptx goes to gemini" in done.err and KEY not in done.err
        assert "English" in models.calls[0].body["contents"][0]["parts"][-1]["text"]
        lines = command(".", "-t", "passages", *here, "--quiet", **known)
        assert (lines.code, lines.err) == (0, "") and "Good morning" in lines.text
        assert len(models.calls) == 2
        for more, word in (
            (["--video-set", "api_key=sk-1234"], "--video-key-env"),
            (["--video-set", "speed=9"], "speed"),
        ):
            wrong = command("talk.pptx", "--video", "gemini", *more, **known)
            assert wrong.code == 2 and word in wrong.err and "1234" not in wrong.err, wrong.err
    none = command("talk.pptx", "--video", "gemini", cwd=tmp_path)
    assert none.code == 2 and "GEMINI_API_KEY" in none.err and "--video-key-env" in none.err, none.err


# ------------------------------------------------------------------ how it feels


def test_the_help_fits_on_a_screen_and_begins_with_four_examples(command):
    shown = command("--help")
    lines = shown.text.splitlines()
    assert shown.code == 0 and shown.err == "" and command("-h").out == shown.out
    assert len(lines) <= 24 and max(map(len, lines)) <= 80
    assert sum(row.lstrip().startswith("doctwill ") for row in lines[:7]) >= 4
    whole = command("--help-all").text
    assert max(map(len, whole.splitlines())) <= 100
    listed = re.findall(r"--[\w-]+", shown.text)
    assert len(listed) > 8 and all(name in whole for name in listed)


def test_output_is_utf_8_whatever_the_machine_says(command, files):
    expected = doctwill.convert(files / "page.html").encode("utf-8")
    for setting in (
        {"PYTHONIOENCODING": "cp1252"},
        {"LC_ALL": "C", "PYTHONUTF8": "0", "PYTHONCOERCECLOCALE": "0"},
    ):
        done = command(files / "page.html", **setting)
        assert done.out == expected and "日本語".encode() in done.out
        missing = command("日本.pdf", cwd=files, **setting)
        assert missing.code == 2 and missing.err.rstrip().endswith("日本.pdf")


def long_table(folder):
    put(folder / "long.csv", "".join(f"{n},abc def,{n * 3}\n" for n in range(60_000)))


def test_a_closed_pipe_ends_the_command_quietly(command, tmp_path):
    long_table(tmp_path)
    for arguments in (["-f", "rows"], ["-f", "json"], ["-t", "md"], ["-t", "chunks"], ["-f", "batch"]):
        running = command.start("long.csv", *arguments, cwd=tmp_path)
        assert running.stdout.read(20)
        running.stdout.close()
        said = running.stderr.read()
        assert (running.wait(30), said) == (0, b""), arguments


@pytest.mark.skipif(WINDOWS, reason="Ctrl-C of a terminal is made here as POSIX has it")
def test_ctrl_c_ends_the_command_quietly(command, tmp_path):
    long_table(tmp_path)
    # Nobody reads on, so it waits in the middle of its output.
    running = command.start("long.csv", "-f", "rows", cwd=tmp_path)
    assert running.stdout.read(20)
    running.send_signal(signal.SIGINT)
    assert running.wait(10) == -signal.SIGINT and running.stderr.read() == b""


@pytest.mark.skipif(WINDOWS, reason="the terminal is a pseudo-terminal of POSIX")
def test_a_terminal_sees_how_far_a_folder_is_and_nothing_of_it_stays(command, files, tmp_path):
    import pty

    folder = tmp_path / "notes"
    folder.mkdir()
    for n in range(40):
        put(folder / f"{n:02}.txt", f"note {n}")
    (folder / "20.docx").write_bytes(b"PK\x03\x04 not a package")

    def seen(*arguments):
        ours, theirs = pty.openpty()
        line = [*command.command, str(folder), "-t", "chunks", "-o", str(tmp_path / "n.jsonl"), *arguments]
        running = subprocess.Popen(
            line, stdin=subprocess.DEVNULL, stderr=theirs, env=command.environment(), close_fds=True
        )
        os.close(theirs)
        data = b""
        # Read while it runs: macOS drops what is left when the program closes its end.
        while True:
            try:
                part = os.read(ours, 65536)
            except OSError:
                break
            if not part:
                break
            data += part
        os.close(ours)
        assert running.wait(30) == 1
        return data.decode()

    told = seen()
    assert "41 files" in told
    # What a terminal shows in the end: each line after its last return.
    left = [row.rsplit("\r", 1)[-1].strip() for row in told.replace("\r\n", "\n").split("\n")]
    assert [row for row in left if row] == [
        (
            "doctwill: 20.docx: invalid document: The end of the file is missing or damaged. "
            "(invalid Zip archive: Could not find EOCD)"
        ),
        "doctwill: 1 of 41 files could not be read.",
    ]
    assert " files" not in seen("--quiet").replace("of 41 files", "")
    assert "\r" not in command(folder, "-t", "chunks", "-o", tmp_path / "n.jsonl").err


def test_errors_of_files_are_one_sentence(command, files, tmp_path):
    for arguments in (
        [files / "broken.docx"],
        [files / "broken.docx", "-t", "passages"],
        [files / "parts.csv", "-o", tmp_path / "no/such/folder.md"],
        [files / "parts.csv", "--readings", tmp_path / "none.json"],
        [files / "parts.csv", "--size", "3", "-t", "chunks"],
        [files / "parts.csv", "--size", "100"],
        [files / "parts.csv", "-t", "chunks", "--layers", "contents"],
        [files / "parts.csv", "-t", "png"],
        [files / "pages.pdf", "-t", "png"],
        [files / "many", "-t", "png"],
    ):
        done = command(*arguments)
        assert done.code in (1, 2) and done.out == b"", arguments
        assert done.err.count("\n") == 1 and len(done.err) < 400, done.err
        assert "limits=" not in done.err and "convert_all" not in done.err and 'ocr="' not in done.err


def test_a_name_from_a_stranger_does_not_move_the_cursor(command, tmp_path):
    names = ["a\x1b[2K\rgood.docx", "b\x07\x9b31m.docx", "c\u202etxt.docx", "d\x85\x7f.docx"]
    with zipfile.ZipFile(tmp_path / "a.zip", "w") as packed:
        for name in names:
            packed.writestr(name, b"PK\x03\x04 not a package")
        packed.writestr("e\x1b[1m.pdf", "# Markdown in a file called PDF")
    done = command("a.zip", "-t", "passages", cwd=tmp_path)
    assert done.code == 1 and done.err.count("\n") == 6
    assert not re.search("[\x00-\x09\x0b-\x1f\x7f-\x9f\u202e]", done.err), ascii(done.err)
    for shown in (
        r"a\x1b[2K\rgood.docx",
        r"b\x07\x9b31m.docx",
        r"c\u202etxt.docx",
        r"d\x85\x7f.docx",
        r"e\x1b[1m.pdf",
    ):
        assert shown in done.err
    if not WINDOWS:
        (tmp_path / names[0]).write_bytes(b"PK\x03\x04 not a package")
        assert "\x1b" not in command(names[0], cwd=tmp_path).err + command("no" + names[0], cwd=tmp_path).err


def test_a_key_in_the_wrong_place_is_not_repeated(command, files):
    key = "sk-proj-SECRET99"
    for arguments in (
        ["--ocr", key],
        [f"--ocr={key}"],
        ["--ocr", "openai", "--ocr-key-env", key],
        ["--ocr", "openai", "--ocr-key-env", "SECRET99"],
        ["--ocr", "openai", "--ocr-set", f"api_key={key}"],
        ["--ocr", "openai", "--ocr-set", f"config={key}"],
        ["--ocr", "openai", "--ocr-set", f"timeout={key}"],
        ["--ocr", "openai", "--ocr-set", key],
        ["--ocr", "openai", "--ocr-url", f"https://{key}@example.org/v1", "--ocr-key-env", "MINE"],
        ["--ocr", "openai", "--ocr-key-env", "MINE"],
        ["--video", "gemini", "--video-set", f"speed={key}"],
        ["--video", "gemini", "--video-set", f"api_key={key}"],
        ["--video", "gemini", "--video-key-env", "MINE", "--video-set", f"location={key}"],
    ):
        done = command(files / "parts.csv", *arguments, OPENAI_API_KEY=key, GEMINI_API_KEY=key, MINE=key)
        assert "SECRET99" not in done.err + done.text, arguments


def test_an_archive_names_no_place_outside_of_the_output(command, tmp_path):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as packed:
        packed.writestr("../evil.txt", "out")
        packed.writestr("good.txt", "in")
    (tmp_path / "a.zip").write_bytes(data.getvalue())
    done = command("a.zip", "-o", "out", cwd=tmp_path)
    assert done.code == 1 and "evil" in done.err
    assert sorted(p.relative_to(tmp_path).as_posix() for p in tmp_path.rglob("*.md")) == ["out/good.txt.md"]


def test_explain_and_missing_content_from_the_two_installed_commands(command, program, tmp_path):
    from test_cad_native import _drawing
    from test_explain import workshop

    file = tmp_path / "book.xlsm"
    file.write_bytes(workshop())
    plain = doctwill.Loader().load(file).content.encode()
    drawing = _drawing(tmp_path / "rooms.dxf", 9)
    report = pdf(tmp_path / "paper.pdf", [TEXT, TEXT.replace("Pump list", "Valve list")])
    for reader in (command, program):
        got = reader(file)
        assert got.code == 0 and got.out == plain
        assert (
            len(got.err.splitlines()) == 1
            and "2 macros" in got.err
            and "4 cells" in got.err
            and "--explain" in got.err
        )
        silent = reader(file, "--quiet")
        assert silent.out == plain and not silent.err
        assert reader(file, "--format", "json").out == reader(file, "--format", "json", "--quiet").out
        assert "2 macros" in reader(file, "--format", "json", "--include-formulas").err
        assert not reader(file, "-t", "json").err
        for path in (file, report, drawing):
            out = reader(path, "--explain")
            assert out.code == 0, out.err
            assert out.out == doctwill.convert(path, to="explain").encode()
            assert not out.err and "index_text" not in out.text
            if path == drawing:
                assert "LWPOLYLINE" in out.text and "handle 80" in out.text
                assert '"type":' not in out.text and "vertex_count=9" in out.text
            chunks = doctwill.convert(path, to="chunks")
            assert len(out.out) <= 1.3 * sum(len(c["text"].encode()) for c in chunks)
        assert reader(file, "--explain", "--format", "json").code == 2
        assert reader(file, "--explain", "--to", "text").code == 2
    assert (
        command("-", "--name", file.name, "--explain", input=file.read_bytes()).out
        == command(file, "--explain").out
    )


def test_power_bi_only_the_rows_lack_measures_and_queries(command, program, tmp_path):
    from test_powerbi import stored_report

    p = stored_report(
        tmp_path,
        change="""
        CREATE TABLE Measure (ID INTEGER PRIMARY KEY, TableID INTEGER, Name TEXT, Expression TEXT, FormatString TEXT, IsHidden INTEGER);
        INSERT INTO Measure VALUES(1,1,'Total','SUM(Orders[Amount])','',0),(2,1,'Private','7','',1);
    """,
    )
    for reader in (command, program):
        shown = reader(p, "--format", "rows")
        assert (
            shown.code == 0
            and "1 measure" in shown.err
            and "1 query" in shown.err
            and "--explain" in shown.err
        )
        silent = reader(p, "--format", "rows", "-q")
        assert shown.out == silent.out and not silent.err
        full = reader(p, "--explain")
        assert full.code == 0 and "SUM(Orders[Amount])" in full.text and "Private" not in full.text
        assert "--explain" not in reader(p).err


def test_a_page_shorter_than_its_citation_keeps_the_text_and_tells_the_place(command, program, tmp_path):
    path = pdf(tmp_path / "short.pdf", [TEXT.replace("Pump list", "Valve")])
    with pytest.warns(doctwill.DocumentWarning, match="page 1") as records:
        assert doctwill.convert(path, to="explain") == "Valve"
    assert not issubclass(records[0].category, doctwill.IncompleteWarning)
    for reader in (command, program):
        done = reader(path, "--explain")
        assert done.out == b"Valve" and "page 1" in done.err
        quiet = reader(path, "--explain", "--quiet")
        assert quiet.out == done.out and not quiet.err


def test_omitted_macro_writes_on_the_installed_commands(command, program, tmp_path):
    from test_macro_passages import control, macro_book, project, vml

    targets = ["B2", "C4", "D9", "A7", "B5", "F10"]
    lines = "".join(f'Worksheets("Plan").Range("{name}").Value = ""\r\n' for name in targets)
    data = project(f"Sub Save()\r\nResetForm\r\nEnd Sub\r\nSub ResetForm()\r\n{lines}End Sub")
    buttons = control("Button", "Send", macro="[0]!Save") + control("Button", "Clear", macro="[0]!ResetForm")
    file = tmp_path / "form.xlsm"
    file.write_bytes(macro_book(data, controls=vml(buttons)))
    for reader in (program, command):
        short = reader(file, "--explain")
        assert short.code == 0 and "5 more cells" in short.text and "6 cells" in short.text
        assert "Sub ResetForm()" not in short.text
    packets = [json.loads(s) for s in command(file, "-t", "passages").text.splitlines()]
    assert any("5 more cells" in p["text"] for p in packets if p["kind"] == "workbook")
    assert any(
        "5 more cells" in p["text"] and "Macro Actions.Save" in p["text"]
        for p in packets
        if p["kind"] == "procedure"
    )


def test_the_formula_inventory_and_passages_of_an_old_workbook(command, program, tmp_path):
    from test_old_workbooks import calculations

    file = tmp_path / "counts.xls"
    file.write_bytes(calculations())
    expected = {"C1": "=A1+B1", "C2": "=SUM(A1:A2)", "C3": "=Rates!A1"}
    for reader in (command, program):
        plain = reader(file)
        assert plain.code == 0 and "3 cells" in plain.err and "--explain" in plain.err
        quiet = reader(file, "-q")
        assert not quiet.err and quiet.out == plain.out
        shown = reader(file, "--explain")
        assert shown.code == 0 and not shown.err
        assert all(f"{cell}: {expr}" in shown.text for cell, expr in expected.items())
        assert shown.text == doctwill.convert(file, to="explain")
        result = reader(file, "--format", "json", "--include-formulas")
        assert not result.err
        assert result.code == 0, result.err
        assert {f["cell"]: f["formula"] for f in json.loads(result.text)["metadata"]["formulas"]} == expected
    for target in ("chunks", "passages"):
        result = command(file, "-t", target)
        assert result.code == 0, result.err
        text = "\n".join(json.loads(line)["text"] for line in result.text.splitlines())
        assert all(f"{cell}: {expr}" in text for cell, expr in expected.items())


def test_excel_2_formula_notice_and_explanation_in_both_commands(command, program, tmp_path):
    from test_excel2_formulas import expression, sheet

    path = tmp_path / "original.xls"
    path.write_bytes(sheet(expression()))
    for reader in (command, program):
        plain = reader(path)
        assert plain.code == 0 and "formula in 1 cell" in plain.err
        assert "--explain" in plain.err and "=B1*C1" not in plain.text
        quiet = reader(path, "-q")
        assert quiet.out == plain.out and not quiet.err
        shown = reader(path, "--explain")
        assert shown.code == 0 and "D1: =B1*C1" in shown.text and "50" in shown.text
        assert not shown.err


@pytest.mark.parametrize("tool", ["command", "program"])
@pytest.mark.parametrize("case", ["repeated", "ranges", "large"])
def test_explain_marks_workbook_rows_and_finishes_citations_on_both_commands(request, tmp_path, tool, case):
    from test_explain import calculation_sheet, charge_sheet

    reader = request.getfixturevalue(tool)
    path = tmp_path / "dispatch.xlsx"
    if case == "repeated":
        charge_sheet(path)
        expected = "rows 10-24: Delivery fee: 0"
    else:
        calculation_sheet(path, total=16 if case == "large" else 5)
        expected = "Tariffs, B2:AF7" if case == "large" else "Tariffs, B2:B7,D2:D7,F2:F7,H2:H7,J2:J7"
    result = reader(path, "--explain")
    assert result.code == 0 and not result.err
    assert result.text == doctwill.convert(path, to="explain")
    assert result.text.count(expected + "\n") == 1
