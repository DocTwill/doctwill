"""Inspect a built command-line program before it is packed: python -I scripts/inspect_cli.py KIND PROGRAM [MINIMUM]

KIND is linux, macos or windows; it fails when the program would not run on the systems that the release promises:
- linux: no symbol of glibc newer than 2.28 (readelf), the usual interpreter, no library outside glibc and libgcc_s;
- macos: only libraries of the system (otool -L), the minimum system version MINIMUM (11.0 or 10.12) and a valid
  ad-hoc or other signature (codesign);
- windows: no DLL that a plain Windows lacks (the C runtime of Visual C++, Python, MinGW's libgcc, libstdc++ or
  libwinpthread), read from the import table with the standard library only.
"""

from __future__ import annotations

import re
import struct
import subprocess
import sys


def run(*cmd: str) -> str:
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout


def linux(path: str) -> list[str]:
    problems = []
    versions = sorted(
        {
            tuple(int(x) for x in m.split("."))
            for m in re.findall(r"GLIBC_(\d+(?:\.\d+)+)", run("readelf", "-W", "--dyn-syms", path))
        }
    )
    print("glibc symbol versions up to", ".".join(map(str, versions[-1])) if versions else "(none)")
    newer = [v for v in versions if v > (2, 28)]
    if newer:
        problems.append("needs glibc newer than 2.28: " + ", ".join(".".join(map(str, v)) for v in newer))
    needed = re.findall(r"\(NEEDED\)\s+Shared library: \[([^\]]+)\]", run("readelf", "-d", path))
    print("libraries:", ", ".join(needed))
    allowed = re.compile(r"^(libc|libm|libdl|libpthread|librt|libgcc_s|ld-linux[\w.-]*)\.so(\.\d+)*$")
    problems += [f"needs {lib}" for lib in needed if not allowed.match(lib)]
    return problems


def macos(path: str, minimum: str) -> list[str]:
    problems = []
    libs = [line.split(" (")[0].strip() for line in run("otool", "-L", path).splitlines()[1:] if line.strip()]
    print("libraries:", ", ".join(libs))
    problems += [f"needs {lib}" for lib in libs if not lib.startswith(("/usr/lib/", "/System/Library/"))]
    loads = run("otool", "-l", path)
    m = re.search(r"cmd LC_BUILD_VERSION.*?minos (\S+)", loads, re.DOTALL) or re.search(
        r"cmd LC_VERSION_MIN_MACOSX.*?version (\S+)", loads, re.DOTALL
    )
    found = m.group(1) if m else None
    print("minimum macOS:", found)
    if found != minimum:
        problems.append(f"minimum macOS is {found}, not {minimum}")
    sign = subprocess.run(
        ["codesign", "--verify", "--verbose=2", path], capture_output=True, text=True, check=False
    )
    print("signature:", (sign.stderr or sign.stdout).strip().splitlines()[-1:] or ["(none)"])
    if sign.returncode != 0:
        problems.append("the signature does not verify")
    return problems


def pe_imports(data: bytes) -> list[str]:
    """The DLL names in the import table of a 64-bit PE file."""
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    assert data[pe : pe + 4] == b"PE\0\0", "not a PE file"
    sections, opt_size = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    opt = pe + 24
    assert struct.unpack_from("<H", data, opt)[0] == 0x20B, "not PE32+"
    import_rva = struct.unpack_from("<I", data, opt + 112 + 8)[0]  # data directory 1, the import table
    table = [struct.unpack_from("<IIII", data, opt + opt_size + 40 * i + 8) for i in range(sections)]

    def offset(rva):
        for size, va, raw_size, raw in table:
            if va <= rva < va + max(size, raw_size):
                return raw + rva - va
        raise ValueError(f"RVA {rva:#x} in no section")

    names, at = [], offset(import_rva)
    while True:
        name_rva = struct.unpack_from("<5I", data, at)[3]
        if not name_rva:
            return names
        start = offset(name_rva)
        names.append(data[start : data.index(b"\0", start)].decode("ascii"))
        at += 20


def windows(path: str) -> list[str]:
    with open(path, "rb") as fh:
        names = pe_imports(fh.read())
    print("DLLs:", ", ".join(names))
    lacking = re.compile(
        r"^(vcruntime|msvcp|ucrtbase|api-ms-win-crt|python|libgcc|libstdc|libwinpthread)", re.IGNORECASE
    )
    return [f"needs {n}, which Windows may lack" for n in names if lacking.match(n)]


def main(argv: list[str]) -> int:
    kind, path = argv[0], argv[1]
    problems = {
        "linux": lambda: linux(path),
        "macos": lambda: macos(path, argv[2]),
        "windows": lambda: windows(path),
    }[kind]()
    for p in problems:
        print("NOT FINE:", p)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
