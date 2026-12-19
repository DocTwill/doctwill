"""Pack one command-line release archive the same way every time: python -I scripts/pack_cli.py OUT FOLDER EPOCH FILE...

OUT ends in .tar.gz or .zip. Every FILE goes into FOLDER/ under its own base name, sorted, owned by 0, dated EPOCH (the
commit time). The program (doctwill or doctwill.exe) gets mode 755, the folder 755, the other files 644; gzip stores no
name and no time. Layout: the folder, the program, LICENSE-MIT, LICENSE-APACHE, THIRD-PARTY-NOTICES.txt,
DOC2MARK-LICENSE.txt and PACKAGE.md."""

import gzip
import io
import os
import sys
import tarfile
import time
import zipfile

out, folder, epoch, files = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4:]
files = sorted(files, key=os.path.basename)
assert len({os.path.basename(f) for f in files}) == len(files), files


def mode(path):
    return 0o755 if os.path.basename(path) in ("doctwill", "doctwill.exe") else 0o644


if out.endswith(".tar.gz"):
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.USTAR_FORMAT) as tar:
        entries = [(folder, None)] + [(f"{folder}/{os.path.basename(f)}", f) for f in files]
        for name, path in entries:
            info = tarfile.TarInfo(name)
            info.mtime, info.uid, info.gid, info.uname, info.gname = epoch, 0, 0, "", ""
            if path is None:
                info.type, info.mode = tarfile.DIRTYPE, 0o755
                tar.addfile(info)
            else:
                info.mode, info.size = mode(path), os.path.getsize(path)
                with open(path, "rb") as fh:
                    tar.addfile(info, fh)
    with (
        open(out, "wb") as fh,
        gzip.GzipFile(filename="", mode="wb", fileobj=fh, mtime=0, compresslevel=9) as gz,
    ):
        gz.write(raw.getvalue())
elif out.endswith(".zip"):
    stamp = time.gmtime(max(epoch, 315532800))[:6]
    with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        info = zipfile.ZipInfo(folder + "/", date_time=stamp)
        info.external_attr = (0o40755 << 16) | 0x10
        z.writestr(info, b"")
        for path in files:
            info = zipfile.ZipInfo(f"{folder}/{os.path.basename(path)}", date_time=stamp)
            info.external_attr = (0o100000 | mode(path)) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            with open(path, "rb") as fh:
                z.writestr(info, fh.read())
else:
    raise SystemExit(f"unknown archive kind: {out}")
print(out, os.path.getsize(out))
