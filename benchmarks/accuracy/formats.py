"""Generate a separate field-association check, with ordinary writers and known source labels."""

import argparse
import csv
import itertools
import json
import re
import subprocess
from email.message import EmailMessage
from pathlib import Path

INDUSTRIES = {
    "Finance": ("Invoice", "Ledger", "Revenue", "Tax", "Balance"),
    "Manufacturing": ("Assembly", "Order", "Shaft", "Bearing", "Quantity"),
    "Legal": ("Article", "Clause", "Annex", "Notice", "Deadline"),
    "Science": ("Trial", "Cohort", "Sample", "Volume", "Reading"),
    "Patents": ("Claim", "Figure", "Layer", "Thickness", "Spacing"),
    "Utilities": ("Pipeline", "Station", "Valve", "Pressure", "Capacity"),
}
ORIGINAL_IMAGE_WRITERS = {
    "png": "PNG",
    "jpeg": "JPEG",
    "bmp": "BMP",
    "webp": "WEBP",
    "tiff": "TIFF",
    "gif": "GIF",
    "heic": "HEIF",
    "avif": "AVIF",
}
IMAGE_WRITERS = ORIGINAL_IMAGE_WRITERS | {
    "dib": "DIB",
    "ico": "ICO",
    "pnm": "PPM",
    "tga": "TGA",
    "pcx": "PCX",
    "jp2": "JPEG2000",
}
IMAGES = (*IMAGE_WRITERS, "psd", "pict", "eps", "jxl", "jxr", "emf", "wmf", "svg")


def supported_formats():
    """Read the canonical names from the loader itself so a missing output cannot pass."""
    core = Path(__file__).resolve().parents[2] / "crates/core/src/lib.rs"
    enum = core.read_text().split("pub enum Format {", 1)[1].split("}", 1)[0]
    return {s.lower() for s in re.findall(r"^\s*(\w+),", enum, re.MULTILINE)}


def verify_family(files, expected=None):
    actual = {f.suffix[1:] for f in files}
    if expected is None:
        expected = supported_formats()
    if actual != expected or len(files) != len(actual):
        raise ValueError(f"Missing {sorted(expected - actual)}, unexpected {sorted(actual - expected)}")


def generate(args):
    import docx
    import pillow_heif
    import pptx
    import xlsxwriter
    import xlwt
    from PIL import Image, ImageDraw, ImageFont
    from pptx.util import Inches
    from reportlab.pdfgen.canvas import Canvas

    pillow_heif.register_heif_opener()
    Image.init()
    root = args.root
    root.mkdir(exist_ok=True, parents=True)
    writers = {ext: writer for ext, writer in IMAGE_WRITERS.items() if writer in Image.SAVE}
    missing = (supported_formats() & set(IMAGES)) - writers.keys()
    if missing:
        print("No fixture writer available for: " + ", ".join(sorted(missing)), flush=True)
    for i, (name, tags) in enumerate(INDUSTRIES.items()):
        data = {k: str(23071 + i * 9001 + j * 887) for j, k in enumerate(tags)}
        lines = [k + " " + v for k, v in data.items()]

        def f(ext, name=name):
            return root / (name + "." + ext)

        f("txt").write_text("\n".join(lines))
        f("md").write_text("# " + name + "\n\n" + "\n".join("- " + line for line in lines))
        f("json").write_text(json.dumps(data))
        f("jsonl").write_text("\n".join(json.dumps({k: v}) for k, v in data.items()))
        f("rtf").write_text(r"{\rtf1\ansi " + r"\par ".join(lines) + "}")
        f("html").write_text(
            f"<html><h1>{name}</h1><table>"
            + "".join(f"<tr><td>{k}</td><td>{v}</td></tr>" for k, v in data.items())
            + "</table></html>"
        )
        f("xml").write_text("<record>" + "".join(f"<{k}>{v}</{k}>" for k, v in data.items()) + "</record>")
        msg = EmailMessage()
        msg["Subject"] = name
        msg.set_content("\n".join(lines))
        f("eml").write_bytes(msg.as_bytes())
        for ext, sep in [("csv", ","), ("tsv", "\t")]:
            with f(ext).open("w") as out:
                csv.writer(out, delimiter=sep).writerows([["Field", "Value"], *data.items()])
        word = docx.Document()
        word.add_heading(name, 1)
        for text in lines:
            word.add_paragraph(text)
        word.save(f("docx"))
        pp = pptx.Presentation()
        slide = pp.slides.add_slide(pp.slide_layouts[6])
        for j, text in enumerate(lines):
            slide.shapes.add_textbox(Inches(0.7), Inches(1 + j), Inches(8), Inches(0.5)).text = text
        pp.save(f("pptx"))
        book = xlwt.Workbook()
        ws = book.add_sheet(name)
        for j, (k, v) in enumerate(data.items()):
            ws.write(j, 0, k)
            ws.write(j, 1, v)
        book.save(str(f("xls")))
        for ext in ("xlsx", "xlsm"):
            with xlsxwriter.Workbook(f(ext)) as wb:
                if ext == "xlsm":
                    assert wb.add_vba_project(str(args.project)) == 0
                sh = wb.add_worksheet(name)
                sh.write_row(0, 0, ["Field", "Value"])
                for j, pair in enumerate(data.items(), 1):
                    sh.write_row(j, 0, pair)
        page = Canvas(str(f("pdf")), invariant=1)
        page.setFont("Helvetica", 18)
        for j, text in enumerate(lines):
            page.drawString(45, 736 - j * 42, text)
        page.save()
        im = Image.new("RGB", (1100, 600), "white")
        draw = ImageDraw.Draw(im)
        font = ImageFont.truetype(args.font, 54)
        for j, text in enumerate(lines):
            draw.text((44, 40 + j * 108), text, fill="black", font=font)
        for ext, writer in writers.items():
            if ext == "ico":
                im.resize((256, 256)).save(f(ext), format=writer, sizes=[(256, 256)])
            else:
                im.save(f(ext), format=writer)
    for src, target in (
        ("docx", "doc"),
        ("docx", "odt"),
        ("pptx", "ppt"),
        ("pptx", "pps:MS PowerPoint 97 AutoPlay"),
        ("pptx", "odp"),
        ("xlsx", "ods"),
    ):
        subprocess.run(
            [
                args.soffice,
                "-env:UserInstallation=" + (root / "lo").resolve().as_uri(),
                "--headless",
                "--convert-to",
                target,
                "--outdir",
                str(root),
                *map(str, sorted(root.glob("*." + src))),
            ],
            check=True,
            timeout=90,
        )
        for name in INDUSTRIES:
            output = root / f"{name}.{target.split(':')[0]}"
            if not output.is_file() or not output.stat().st_size:
                raise ValueError(f"LibreOffice failed to create {output.name}")


def cad(args):
    import ezdxf

    for i, (name, tags) in enumerate(INDUSTRIES.items()):
        d = ezdxf.new("R2018", setup=True)
        m = d.modelspace()
        for j, tag in enumerate(tags):
            m.add_text(f"{tag} {23071 + i * 9001 + j * 887}", height=2.5).set_placement((3, 55 - j * 8))
        d.saveas(args.root / (name + ".dxf"))


def evaluate(args):
    import doctwill

    records = []
    for i, (name, tags) in enumerate(INDUSTRIES.items()):
        files = sorted(args.root.glob(name + ".*"))
        verify_family(files)
        for f in files:
            try:
                d = doctwill.load(f, ocr="tesseract" if f.suffix[1:] in IMAGES else None)
                body = d.content
                status = "ok" if body.strip() else "empty"
            except Exception as error:  # noqa: BLE001 - report every failed file
                status = type(error).__name__
                body = ""
            try:
                doc = doctwill.read_agent(f, ocr="tesseract" if f.suffix[1:] in IMAGES else None)
                chunks = list(doc.chunks())
            except Exception as error:  # noqa: BLE001 - report every failed file
                status = type(error).__name__
                chunks = []
            matched = 0
            linked = 0
            structured = 0
            for j, tag in enumerate(tags):
                expected = str(23071 + i * 9001 + j * 887)
                # Preserve order and adjacency. Only separators and formatting may intervene.
                raw = re.sub(r"</?[A-Za-z][^<>]*>", " ", body)
                matched += bool(
                    re.search(r"\b" + tag + r"\b[\W_]{1,24}" + expected + r"\b", raw, re.IGNORECASE)
                )
                adjacent = any(
                    re.search(
                        r"\b" + tag + r"\b[\W_]{1,24}" + expected + r"\b",
                        re.sub(r"</?[A-Za-z][^<>]*>", " ", c["text"]),
                        re.IGNORECASE,
                    )
                    for c in chunks
                    if c["evidence"]
                )
                linked += adjacent

                # The text check deliberately rejects intervening words, including real column labels.
                # Check adjacent cells independently, only within a cited, single-row packet.
                def row_match(c, name=tag, number=expected):
                    if c["kind"] != "row" or len(c["evidence"]) != 1:
                        return False
                    cells = c.get("data", {}).get("cells", [])
                    return any(
                        a["value"] == name and b["value"] == number for a, b in itertools.pairwise(cells)
                    )

                structured += adjacent or any(row_match(c) for c in chunks)
            records.append((name, f.suffix[1:], status, len(tags), matched, linked, structured))
    with (args.root / "fields.csv").open("w") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(
            ["domain", "format", "status", "expected", "matched", "chunk_text", "chunk_text_or_cells"]
        )
        writer.writerows(records)
    print(len(records), "files", [sum(r[i] for r in records) for i in (3, 4, 5, 6)])
    assert len(records) == len(supported_formats()) * len(INDUSTRIES)
    assert all(
        len({r[1] for r in records if r[0] == name}) == len(supported_formats()) for name in INDUSTRIES
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("task", choices=["generate", "cad", "evaluate"])
    p.add_argument("--font", default="DejaVuSans.ttf")
    p.add_argument("--project", type=Path)
    p.add_argument("--soffice", default="soffice")
    a = p.parse_args()
    {"generate": generate, "cad": cad, "evaluate": evaluate}[a.task](a)
