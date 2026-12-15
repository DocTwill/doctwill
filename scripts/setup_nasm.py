"""Install NASM 2.x in the CI job. libaom 3.11 checks the old -hf output for -Ox."""

import hashlib
import io
import os
import platform
import subprocess
import zipfile
from pathlib import Path
from urllib.request import urlopen

DOWNLOADS = {
    "Windows": ("win64", "nasm.exe", "3ee4782247bcb874378d02f7eab4e294a84d3d15f3f6ee2de2f47a46aa7226e6"),
    "Darwin": ("macosx", "nasm", "0d29bcd8a5fc617333f4549c7c1f93d1866a4a0915c40359e0a8585bb1a5aa75"),
}


def main():
    target, binary, digest = DOWNLOADS[platform.system()]
    url = f"https://www.nasm.us/pub/nasm/releasebuilds/2.16.03/{target}/nasm-2.16.03-{target}.zip"
    with urlopen(url, timeout=60) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("Unexpected NASM archive")
    folder = Path(os.environ["RUNNER_TEMP"]) / "nasm-2.16.03"
    folder.mkdir(exist_ok=True)
    exe = folder / binary
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        exe.write_bytes(archive.read(f"nasm-2.16.03/{binary}"))
    exe.chmod(0o755)
    subprocess.run([str(exe), "-v"], check=True)
    if b"-Ox" not in subprocess.check_output([str(exe), "-hf"]):
        raise RuntimeError("Incompatible assembler")
    with Path(os.environ["GITHUB_PATH"]).open("a", encoding="utf-8") as out:
        print(folder, file=out)


if __name__ == "__main__":
    main()
