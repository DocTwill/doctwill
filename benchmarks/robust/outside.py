"""Take the published test files of other projects, before any reader sees them.

Each project is fetched with git at a fixed commit: first the list of its files, then only the files that the pattern
names. Git checks each one against its digest. Nothing of them belongs into this repository.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import subprocess
import sys
import urllib.parse
from collections import Counter, defaultdict
from pathlib import Path
from zoneinfo import ZoneInfo

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases

# Project, commit, where its test files lie, licence, licence file, SHA-256 of that file.
# Projects under the GPL or AGPL are not used. The files of three of the compared readers come last and are marked
# in the report: their own project has seen them, as Tika has seen those of POI and PDFBox.
SOURCES = [
    (
        "apache/poi",
        "8e751e86c9cb41a2c9e74039a413a14b0e500143",
        r"^test-data/(spreadsheet|document|slideshow)/",
        "Apache-2.0",
        "legal/LICENSE",
        "6e7c918e5a49f677c1b85a9eb2d035cd85c217fc42af6b4a336964a434001a9c",
    ),
    (
        "apache/tika",
        "76c7d9be1a9de4572ffd4217d8ce699a8b43064e",
        r"/src/test/resources/test-documents/",
        "Apache-2.0",
        "LICENSE.txt",
        "53672d3e4a85de2182e789a8691dca9e77e1aac8df69981796a0ec642be5c150",
    ),
    (
        "apache/pdfbox",
        "335b9427968ab3340955a699adc56b61d930484d",
        r"^pdfbox/src/test/resources/",
        "Apache-2.0",
        "LICENSE.txt",
        "1301d8415a4868d82aeeec594849cf7679f1ead4636a9603dc46875f5713157e",
    ),
    (
        "mozilla/pdf.js",
        "79cabe3657648676ceaeb76d3677fd1abff73e77",
        r"^test/pdfs/",
        "Apache-2.0",
        "LICENSE",
        "0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594",
    ),
    (
        "python-openxml/python-docx",
        "e45454602b53e8e572b179ccf1c91093ec9f4ed7",
        r"^(features/steps|tests)/test_files/",
        "MIT",
        "LICENSE",
        "7652f271e46d0d533e9dc463f3b5fcbdcacf4d6a9c8d6b554d15efd0f37f6132",
    ),
    (
        "scanny/python-pptx",
        "278b47b1dedd5b46ee84c286e77cdfb0bf4594be",
        r"^(features/steps|tests)/test_files/",
        "MIT",
        "LICENSE",
        "7652f271e46d0d533e9dc463f3b5fcbdcacf4d6a9c8d6b554d15efd0f37f6132",
    ),
    (
        "mozman/ezdxf",
        "aa64a27b38efce32af0a696d817efce61eb3e516",
        r"^(integration_tests/data|examples_dxf)/",
        "MIT",
        "LICENSE",
        "db97ca426fc0d2b8124145de0f36181db73e6e713ce642d42fed2efc442edf19",
    ),
    (
        "veraPDF/veraPDF-corpus",
        "bb75f4f0073d9350dfd058c0162a367e6fadf25e",
        r"^(PDF_(A|UA)|TWG|Isartor)",
        "CC-BY-4.0",
        "README.md",
        "acefbacff2886458084e4514b2bc1abd52217e69549161a6118a0a87497d3646",
    ),
    (
        "py-pdf/sample-files",
        "ef81aaf7595f8662f063375a9cd5cb6671ffb295",
        r"^\d{3}-",
        "CC-BY-SA-4.0",
        "LICENSE",
        "23ee78c8bae49cf08ea2f0c84945c66b987ebe4520881fb51b3dad4fb43d07c2",
    ),
    (
        "LibreOffice/core",
        "a15d10e84f789df259e5ce5cae10dfa00ba09839",
        r"(^|/)qa/.*data/",
        "MPL-2.0",
        "COPYING.MPL",
        "1f256ecad192880510e84ad60474eab7589218784b9a50bc7ceee34c2b91f1d5",
    ),
    (
        "openpreserve/format-corpus",
        "be8d9e968cf857859ef2da032baaaa37252bd977",
        r".",
        "CC0-1.0",
        "README.md",
        "f964954263e78e3757394130d428ba6aa1fcfc9aee59d0580c39381d5cf4b9fb",
    ),
    (
        "PHPOffice/PhpSpreadsheet",
        "4245584f06ee5c180aa3a75bc6c83bda6327d001",
        r"^(tests/data|samples/templates)/",
        "MIT",
        "LICENSE",
        "1416c9cb9b9925bbbecbd2aaeb62864fa5544f5572e5e0e130304f532c38ac8e",
    ),
    (
        "ClosedXML/ClosedXML",
        "057f5976c788d97e8eac86d1a528bd5411d9386e",
        r"^ClosedXML\.Tests/Resource/",
        "MIT",
        "LICENSE",
        "3071658fba9a054edce74e756314ba926fe3ffe5c6622f209d21a0c8f1d2a99e",
    ),
    (
        "qpdf/qpdf",
        "004d625cca66c7686d732b153e8f116c84753b02",
        r"(^|/)qtest/",
        "Apache-2.0",
        "LICENSE.txt",
        "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
    ),
    (
        "pikepdf/pikepdf",
        "b4fcd53263da768754711758a868e8a29c4d4501",
        r"^(tests/resources|fuzzing/corpus)/",
        "MPL-2.0",
        "LICENSE.txt",
        "1f256ecad192880510e84ad60474eab7589218784b9a50bc7ceee34c2b91f1d5",
    ),
    (
        "pdfminer/pdfminer.six",
        "0bd92531dde2a51931503ddfacf26d8c529c0b63",
        r"^samples/",
        "MIT",
        "LICENSE",
        "f01e5d699a33766b5caf4a5099f2856aba4f3f75ea1df05dc0572b34b4bea8f2",
    ),
    (
        "jsvine/pdfplumber",
        "af4c1b149d736e876197c345a6b0378d17b3d189",
        r"^tests/pdfs/",
        "MIT",
        "LICENSE.txt",
        "0d48994da4d1321e395b5e64a724ed4dec63fb96b88ac5b88fc014771e690821",
    ),
    (
        "py-pdf/pypdf",
        "2a69aa1e31b1d921b0c318eed3d5631ccd339d0b",
        r"^resources/",
        "BSD-3-Clause",
        "LICENSE",
        "a97ac230e5f33ef10a5367a850eb01f91f1a0b064e34742c7794d2294557f524",
    ),
    (
        "chromium/pdfium",
        "a84323421e94f484faca52dd9d027934eba42ab8",
        r"^testing/resources/",
        "BSD-3-Clause AND Apache-2.0",
        "LICENSE",
        "1fe9dea718fbd75cf149adaf4d8a22a4335604d964ddb76d1b45383dec8668c9",
    ),
    (
        "pandas-dev/pandas",
        "4803e008312a1761567bef26f40a5d771aee2af2",
        r"^pandas/tests/io/(data|parser/data)/",
        "BSD-3-Clause",
        "LICENSE",
        "9850f6b5bdef7346503065807b878deb8058b976c5c329f4c4d23bf4796ce9ae",
    ),
    (
        "OSGeo/gdal",
        "abba0d25343dbd36a59d1d4749d37449486de122",
        r"^autotest/(ogr|gdrivers)/data/",
        "MIT",
        "LICENSE.TXT",
        "1dae3468e81d00da56e2936f74d33b8b3ad09d726437f19ce209a5dabea41f77",
    ),
    (
        "plutext/docx4j",
        "e2807baac9ab731407bbdeabf2bb33d552153392",
        r"^[^/]+/src/test/resources/",
        "Apache-2.0",
        "legals/LICENSE",
        "8376f47fa872ae6142a7c08f66f13a7ab32ad2c4554e118a3e462c8c8ee68468",
    ),
    (
        "dotnet/Open-XML-SDK",
        "431ab05cf160248cc3885a4a766026d4f8243792",
        r"^test/DocumentFormat\.OpenXml\.Tests\.Assets/assets/",
        "MIT",
        "LICENSE",
        "ed03ba352313a4ba7019d5bed4bd3218ac17f3e44442a3bb1aaff54dcca9a2bc",
    ),
    (
        "tafia/calamine",
        "89850f232f0128fb886dc82201f9bb2c7c53dfbf",
        r"^tests/",
        "MIT",
        "LICENSE-MIT.md",
        "f0cf9b1c62bbe3bd3a69f5f79c7158f513f612b4940a0a812d1db39d605318bc",
    ),
    (
        "qax-os/excelize",
        "68edfcce5dc24e116400a4ab824af9689b51b06a",
        r"^test/",
        "BSD-3-Clause",
        "LICENSE",
        "0b8e4f8789b88fa44dee713d934e4d36f52854b33670ab4a0ce3de69e8e224cd",
    ),
    (
        "tdf/odftoolkit",
        "7cf7a0ba6432268628cf3c8c066234c9ede7e624",
        r"^(odfdom/src/test/resources/test-input|validator/src/test/resources)/",
        "Apache-2.0",
        "LICENSE",
        "8602ea6d698b612adba74accae59ec2a4b88820e933c38d6cbbce6f46a74e680",
    ),
    (
        "mwilliamson/python-mammoth",
        "99a5a90e1a27a4159e542e22104ebbf179439ef2",
        r"^tests/test-data/",
        "BSD-2-Clause",
        "LICENSE",
        "6663bbd049205d38a496ccacb412a151980b444627d38de218b3b809aef330f1",
    ),
    (
        "mozilla/readability",
        "ab4027a8b37669745016869a37a504727992b2ba",
        r"^test/test-pages/.*/source\.html$",
        "Apache-2.0",
        "LICENSE.md",
        "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
    ),
    (
        "mikel/mail",
        "d645d7b5b7d03218b0bc8971ef041c991a63f5f7",
        r"^spec/fixtures/emails/",
        "MIT",
        "MIT-LICENSE",
        "a7cb27d2993e571251464e288c14abf79ebcb0bbb54ee3720a4157216f9c0524",
    ),
    (
        "apache/commons-csv",
        "6dc672e8829e07ffcac0534f7aa23d3ec3e3c4c2",
        r"^src/test/resources/",
        "Apache-2.0",
        "LICENSE.txt",
        "b1d2870f1a00e4d7f56576e5f0870cba109e041f8af66866cf5b499478e654e7",
    ),
    (
        "uniVocity/univocity-parsers",
        "7e7d1b3c0a3dceaed4a8413875eb1500f2a028ec",
        r"^src/test/resources/",
        "Apache-2.0",
        "LICENSE-2.0.html",
        "904caa501dd16f6326b70b7bf47f567fb2c69891879e986300014000a1d36508",
    ),
    (
        "max-mapper/csv-spectrum",
        "d30e80f8b99d2eecb3778f1d7b9ed1cb425502ec",
        r"^csvs/",
        "BSD-2-Clause",
        "package.json",
        "d3f24d28af40679704bcb13e0c99078ecf0860619325f1cb27c858d72c64a5c2",
    ),
    (
        "bjnortier/dxf",
        "cb571d1d7631dd0daaf923a256d75ef0917ff806",
        r"^test/resources/",
        "MIT",
        "LICENSE",
        "edbc580030586a54bc2ee7736be27fc20a66df80d0751e7450e8b47a35937f22",
    ),
    (
        "gdsestimating/dxf-parser",
        "0df7a37a4207a1f925b8d0bfffc270ff121446b4",
        r"^(test|samples)/data/",
        "MIT",
        "LICENSE",
        "b9fdd72619cea18548304541f16373c51377af655e9f89bfdc6cc3eab419fe2c",
    ),
    (
        "DomCR/ACadSharp",
        "5d92e87fa896f8ba60e45bd8118122d2d707eb84",
        r"^samples/",
        "MIT",
        "LICENSE",
        "3ca5f3195b1f3056543596f7bb413bb143484c53ca9def699af8f7964f509190",
    ),
    (
        "Unstructured-IO/unstructured",
        "3e9fb767e0c74255549f8cdd930777a10fa9dc00",
        r"^example-docs/",
        "Apache-2.0",
        "LICENSE.md",
        "4b190a3ffeb6b8800a6fd99bd5e1fb147e0a9f66984f4f5f8232a926de4fc939",
    ),
    (
        "docling-project/docling",
        "75bbd034f05c967a1b38e63995f78b447acf34e2",
        r"^tests/data/[^/]+/sources/",
        "MIT",
        "LICENSE",
        "edb765d1e3e60d0c7a7d5fba5f2bb2c3c29f7465cecb5c22cf1185c884954e4c",
    ),
    (
        "microsoft/markitdown",
        "3ad018d01cdd2227f8e0942c18b199df547503b5",
        r"/tests/(test_files|ocr_test_data)/",
        "MIT",
        "LICENSE",
        "c2cfccb812fe482101a8f04597dfc5a9991a6b2748266c47ac91b6a5aae15383",
    ),
    (
        "kreuzberg-dev/kreuzberg",
        "b34c5085b96bd47bf54fa29df088d32658279812",
        r"/tests/fixtures/",
        "MIT",
        "LICENSE",
        "081ff9e2978a771dc90f475aa5130871d85debdf120683cbb860b41662641272",
    ),
]
FORMATS = {
    "doc",
    "docx",
    "docm",
    "dotx",
    "dotm",
    "ppt",
    "pps",
    "pptx",
    "pptm",
    "ppsx",
    "potx",
    "xls",
    "xlsx",
    "xlsm",
    "xltx",
    "xltm",
    "odt",
    "ods",
    "odp",
    "pdf",
    "csv",
    "tsv",
    "dxf",
    "dwg",
    "rtf",
    "html",
    "htm",
    "xhtml",
    "xml",
    "eml",
    "json",
    "txt",
}
# Not theirs to give away (a folder that says so, a collection of real mail), or kept as attacks on a program.
LEFT_OUT = re.compile(
    r"(^|/)(nonfree|trec)[^/]*(/|$)|(^|/)(CVE|EDB|BID)[-_]?\d|exploit|malware|virus", re.IGNORECASE
)
PDF_SHARE = 3
TAIPEI = ZoneInfo("Asia/Taipei")
FREEZE = dt.datetime(2026, 12, 17, 14, tzinfo=TAIPEI)


class Upstream:
    """One project at one commit in a bare repository that only holds what was asked for."""

    def __init__(self, folder, repo, commit):
        self.folder = folder / f"{repo}.git"
        if not self.folder.exists():
            self.folder.mkdir(parents=True)
            self.git("init", "-q", "--bare")
            self.git("remote", "add", "origin", f"https://github.com/{repo}")
        if self.git("cat-file", "-t", commit, check=False).strip() != b"commit":
            self.git("fetch", "-q", "--depth", "1", "--filter=blob:none", "origin", commit)

    def git(self, *args, data=None, check=True):
        env = {**os.environ, "GIT_TERMINAL_PROMPT": "0", "GIT_CONFIG_GLOBAL": "/dev/null"}
        return subprocess.run(
            ["git", "-C", self.folder, *args],
            input=data,
            stdout=subprocess.PIPE,
            check=check,
            stderr=None if check else subprocess.DEVNULL,
            env=env,
            timeout=1800,
        ).stdout

    def files(self, commit):
        for line in self.git("ls-tree", "-r", "-z", commit).split(b"\0")[:-1]:
            info, name = line.split(b"\t", 1)
            mode, kind, blob = info.decode().split()
            if kind == "blob" and mode in ("100644", "100755"):
                yield blob, name.decode("utf-8", errors="replace")

    def read(self, blobs):
        """The contents of these files. Those that are not here yet are fetched together, 500 at a time."""
        have = set(
            self.git("cat-file", "--batch-all-objects", "--batch-check=%(objectname)").decode().split()
        )
        lacking = [blob for blob in blobs if blob not in have]
        for at in range(0, len(lacking), 500):
            self.git(
                "-c",
                "fetch.negotiationAlgorithm=noop",
                "fetch",
                "-q",
                "origin",
                "--no-tags",
                "--no-write-fetch-head",
                "--filter=blob:none",
                "--stdin",
                data="\n".join(lacking[at : at + 500]).encode() + b"\n",
            )
        for at in range(0, len(blobs), 200):
            raw = self.git("cat-file", "--batch", data="\n".join(blobs[at : at + 200]).encode() + b"\n")
            while raw:
                head, _, raw = raw.partition(b"\n")
                blob, kind, size = head.decode().split()
                if kind != "blob":
                    raise ValueError(f"unexpected object {head!r}")
                yield blob, raw[: int(size)]
                raw = raw[int(size) + 1 :]


def upstream(root, count):
    """Every test file within the limits, the first ones of each project and format marked as the sample."""
    for repo, commit, pattern, license_id, license_file, license_sha in SOURCES:
        source = Upstream(root / "cache" / "git", repo, commit)
        base = f"https://raw.githubusercontent.com/{repo}/{commit}/"
        chosen = {}
        for blob, name in source.files(commit):
            if name == license_file:
                if cases.sha(dict(source.read([blob]))[blob]) != license_sha:
                    raise ValueError(f"licence mismatch for {repo}")
                license_sha = None
            fmt = Path(name).suffix.lower()[1:]
            # Tika's third-party DXF has its own terms.
            if (
                fmt in FORMATS
                and re.search(pattern, name)
                and not LEFT_OUT.search(name)
                and not (repo == "apache/tika" and fmt == "dxf")
            ):
                chosen.setdefault(blob, (fmt, name))
        if license_sha:
            raise ValueError(f"no licence file in {repo}")
        grouped = defaultdict(list)
        for blob, data in source.read(sorted(chosen)):
            if 0 < len(data) < cases.MAX_INPUT and not data.startswith(
                b"version https://git-lfs.github.com/"
            ):
                grouped[chosen[blob][0]].append((blob, chosen[blob][1], data))
        for fmt, entries in sorted(grouped.items()):
            # The order of the blob digests says nothing about what is in a file or how a reader does with it.
            for i, (blob, name, data) in enumerate(sorted(entries, key=lambda e: e[:2])):
                yield (
                    {
                        "project": repo,
                        "commit": commit,
                        "url": base + urllib.parse.quote(name),
                        "path": name,
                        "format": fmt,
                        "blob": blob,
                        "size": len(data),
                        "license": license_id,
                        "license_url": base + license_file,
                        "sample": i < count * (PDF_SHARE if fmt == "pdf" else 1),
                    },
                    data,
                )


def ours(folders, repo):
    """Digests and names that our corpus and our tests already use. Names of corpus files are digests; none is opened."""
    corpus = {
        p.stem.lower()
        for folder in folders
        for p in folder.iterdir()
        if re.fullmatch("[0-9a-fA-F]{64}", p.stem)
    }
    if not corpus:
        raise ValueError("no file of the corpus found")
    seen, names = set(), set()
    for folder in ("tests", "bindings/python/tests", "benchmarks", *repo.glob("crates/*/tests")):
        for path in (repo / folder).rglob("*"):
            parts = path.relative_to(repo).parts
            if path.is_symlink() or "verify" in parts or "qa" in parts or "robust" in parts:
                continue
            if path.suffix.lower()[1:] in FORMATS and ("tests" in parts or "fixtures" in parts):
                seen.add(cases.sha(path.read_bytes()))
                names.add(path.name.lower())
            if path.suffix not in (".rs", ".py") or (folder == "benchmarks" and "test" not in path.name):
                continue
            # Use only the names and digests mentioned by the tests.
            raw = path.read_bytes().lower()
            seen.update(s.decode() for s in re.findall(rb"\b[0-9a-f]{64}\b", raw))
            names.update(n.decode(errors="ignore") for n in re.findall(rb"[\w.-]+\.[a-z0-9]{2,5}\b", raw))
    return corpus, seen, names


def known(root, corpus):
    """Write known.json: the files that we have already worked with. The report leaves them out.

    This runs where the corpus is. The readers run elsewhere, and nothing of the corpus goes there, not even its digests.
    """
    corpus, seen, names = ours(corpus, Path(__file__).resolve().parents[2])
    found = {}
    # The whole inventory, so that the closed half is covered too without being opened.
    for path in [root / "cache" / "provenance.jsonl", *sorted(root.glob("*/sources.jsonl"))]:
        if not path.exists():
            continue
        for row in cases.load(path):
            key = row["sha256"]
            if key in corpus:
                found[key] = "corpus"
            elif key in seen or Path(row["path"]).name.lower() in names:
                found[key] = "tests"
    (root / "known.json").write_text(json.dumps(found, indent=0, sort_keys=True) + "\n")
    print(json.dumps(Counter(found.values())))


def collect(root, count):
    seen, stats = set(), Counter()
    folder = root / "cache"
    folder.mkdir(parents=True, exist_ok=True)
    index = folder / "provenance.jsonl"
    if index.exists():
        raise FileExistsError("use the sealed inventory rather than selecting again")
    with (folder / "building.jsonl").open("w") as out:
        for entry, raw in upstream(root, count):
            key = cases.sha(raw)
            if key in seen:
                stats["same bytes in two places"] += 1
                continue
            seen.add(key)
            split = "open" if key[0] in "01234567" else "closed"
            stats[split] += 1
            stats[split + " sample"] += entry["sample"]
            print(json.dumps(dict(entry, sha256=cases.store(root, raw), split=split)), file=out)
    (folder / "building.jsonl").rename(index)
    limits = {
        "projects": len(SOURCES),
        "sample_per_project_and_format": count,
        "sample_per_project_pdf": count * PDF_SHARE,
        "largest_file": cases.MAX_INPUT - 1,
        "order": "Git blob digest",
        "open": "SHA-256 begins with 0 to 7",
        "counts": dict(stats),
        "inventory_sha256": cases.sha(index.read_bytes()),
    }
    (root / "limits.json").write_text(json.dumps(limits, indent=1) + "\n")
    print(json.dumps(limits))


def materialize(root, split):
    if split == "closed" and dt.datetime.now(TAIPEI) < FREEZE:
        raise ValueError("closed readings must wait for the freeze")
    target = root / split
    target.mkdir(exist_ok=False)
    index = root / "cache" / "provenance.jsonl"

    def originals():
        with (target / "sources.jsonl").open("x") as out:
            for entry in cases.load(index):
                if entry["split"] != split:
                    continue
                raw = cases.fetch(root, entry["sha256"])
                print(json.dumps(entry, sort_keys=True), file=out)
                yield cases.case(
                    target,
                    "outside-" + split,
                    entry["project"],
                    entry["format"],
                    raw,
                    "good",
                    raw,
                    sample=entry["sample"],
                )

    cases.write(target, originals())
    (target / "limits.json").write_bytes((root / "limits.json").read_bytes())


if __name__ == "__main__":
    cases.require_isolated()
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--collect", action="store_true", help="download first")
    p.add_argument("--count", type=int, default=24, help="files per project and format in the sample")
    p.add_argument("--split", choices=("open", "closed"), default="open")
    p.add_argument(
        "--known",
        type=Path,
        nargs="+",
        metavar="CORPUS",
        help="only write known.json, for the report: "
        "the folders of the corpus, whose files are named by their digest",
    )
    args = p.parse_args()
    if args.known:
        known(args.root, args.known)
    else:
        if args.collect:
            collect(args.root, args.count)
        materialize(args.root, args.split)
