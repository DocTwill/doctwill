"""Matched retrieval tasks in every canonical format, plus independent receipt transcripts."""

import argparse
import csv
import json
import random
import subprocess
import sys
from email.message import EmailMessage
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "accuracy"))
from formats import IMAGES as PICTURE_FORMATS
from formats import INDUSTRIES, ORIGINAL_IMAGE_WRITERS, supported_formats, verify_family

# This comparison uses the image encodings in its original data set.
IMAGES = tuple(ORIGINAL_IMAGE_WRITERS)

SCOPES = ("Alder", "Birch", "Cedar")


def cases():
    rng = random.Random(9827)
    numbers = iter(rng.sample(range(10001, 99999), len(INDUSTRIES) * 15))
    for industry, tags in INDUSTRIES.items():
        yield industry, [(scope, [(field, str(next(numbers))) for field in tags]) for scope in SCOPES]


def generated(args):
    import docx
    import pillow_heif
    import pptx
    import xlsxwriter
    import xlwt
    from PIL import Image, ImageDraw, ImageFont
    from pptx.util import Inches
    from reportlab.pdfgen.canvas import Canvas

    pillow_heif.register_heif_opener()
    root = args.root / "matched"
    root.mkdir(exist_ok=True, parents=True)
    font = ImageFont.truetype(args.font, 42)
    for industry, groups in cases():

        def path(ext, industry=industry):
            return root / f"{industry}.{ext}"

        headers = ["Section", "Field", "Value"]
        flat = [(scope, k, v) for scope, values in groups for k, v in values]
        for ext, sep in [("csv", ","), ("tsv", "\t")]:
            with path(ext).open("w") as f:
                csv.writer(f, delimiter=sep).writerows([headers, *flat])
        records = [dict(zip(headers, r, strict=True)) for r in flat]
        path("json").write_text(json.dumps(records, indent=2))
        path("jsonl").write_text("\n".join(map(json.dumps, records)))
        word = docx.Document()
        slides = pptx.Presentation()
        pdf = Canvas(str(path("pdf")), invariant=1)
        legacy = xlwt.Workbook()
        image = Image.new("RGB", (1160, 1480), "white")
        ink = ImageDraw.Draw(image)
        txt = []
        md = []
        web = []
        xml = []
        for i, (scope, rows) in enumerate(groups):
            title = f"Chapter {i + 1} {scope} {industry}"
            lines = [f"{k} {v}" for k, v in rows]
            txt.extend([title, *lines, ""])
            md.extend(["# " + title, "", *("- " + s for s in lines), ""])
            web.append(f"<h1>{title}</h1>" + "".join("<p>" + s + "</p>" for s in lines))
            xml.append(
                f"<section><title>{title}</title>"
                + "".join(f"<{k}>{v}</{k}>" for k, v in rows)
                + "</section>"
            )
            word.add_heading(title, 1)
            slide = slides.slides.add_slide(slides.slide_layouts[5])
            slide.shapes.title.text = title
            ws = legacy.add_sheet(scope)
            ws.write(0, 0, "Field")
            ws.write(0, 1, "Value")
            pdf.setFont("Helvetica-Bold", 19)
            pdf.drawString(46, 760, title)
            ink.text((50, 20 + i * 490), title, "black", font=font)
            for j, (k, v) in enumerate(rows):
                word.add_paragraph(lines[j])
                slide.shapes.add_textbox(
                    Inches(1), Inches(1.7 + j * 0.8), Inches(6), Inches(0.7)
                ).text = lines[j]
                pdf.setFont("Helvetica", 15)
                pdf.drawString(46, 700 - j * 39, lines[j])
                ink.text((80, 104 + i * 490 + j * 69), lines[j], "black", font=font)
                ws.write(j + 1, 0, k)
                ws.write(j + 1, 1, int(v))
            pdf.showPage()
        pdf.save()
        legacy.save(str(path("xls")))
        for ext in ("xlsx", "xlsm"):
            with xlsxwriter.Workbook(path(ext)) as wb:
                if ext == "xlsm" and wb.add_vba_project(str(args.project)) != 0:
                    raise ValueError("Missing VBA project")
                for i, (scope, rows) in enumerate(groups):
                    sheet = wb.add_worksheet(scope)
                    sheet.write_row(0, 0, ["Field", "Value"])
                    for j, (key, val) in enumerate(rows, 1):
                        sheet.write(j, 0, key)
                        if ext == "xlsm" and i:
                            previous = int(groups[i - 1][1][j - 1][1])
                            sheet.write_formula(
                                j, 1, f"={groups[i - 1][0]}!B{j + 1}+({int(val) - previous})", None, int(val)
                            )
                        else:
                            sheet.write(j, 1, int(val))
        path("txt").write_text("\n".join(txt))
        path("md").write_text("\n".join(md))
        path("rtf").write_text(r"{\rtf1\ansi " + r"\par ".join(txt) + "}")
        path("html").write_text("<html><body>" + "".join(web) + "</body></html>")
        path("xml").write_text("<report>" + "".join(xml) + "</report>")
        msg = EmailMessage()
        msg["Subject"] = industry
        msg.set_content("\n".join(txt))
        path("eml").write_bytes(msg.as_bytes())
        word.save(path("docx"))
        slides.save(path("pptx"))
        for ext in IMAGES:
            image.save(path(ext), format="HEIF" if ext == "heic" else ext.upper())
    for src, fmt in [
        ("docx", "doc"),
        ("docx", "odt"),
        ("pptx", "ppt"),
        ("pptx", "pps:MS PowerPoint 97 AutoPlay"),
        ("pptx", "odp"),
        ("xlsx", "ods"),
    ]:
        subprocess.run(
            [
                args.soffice,
                "-env:UserInstallation=" + (args.root / "profile").resolve().as_uri(),
                "--headless",
                "--convert-to",
                fmt,
                "--outdir",
                str(root),
                *map(str, sorted(root.glob("*." + src))),
            ],
            timeout=90,
            check=True,
        )


def cad(args):
    import ezdxf

    folder = args.root / "matched"
    for industry, groups in cases():
        drawing = ezdxf.new("R2018", setup=True)
        for i, (scope, rows) in enumerate(groups):
            drawing.layers.add(scope)
            for j, (key, value) in enumerate(rows):
                drawing.modelspace().add_text(
                    f"{key} {value}", height=3, dxfattribs={"layer": scope}
                ).set_placement((30 * i, 100 - j * 7))
        drawing.saveas(folder / (industry + ".dxf"))
        drawing.saveas(folder / (industry + ".dxfb"), fmt="bin")


def receipts(args):
    import pillow_heif
    from PIL import Image

    pillow_heif.register_heif_opener()
    folder = args.root / "scans"
    folder.mkdir(exist_ok=True)
    for f in sorted((args.root / "public/receipt").glob("*.jpg")):
        with Image.open(f) as src:
            image = src.convert("RGB")
            for ext in IMAGES:
                dest = folder / (f.stem + "." + ext)
                if ext == "jpeg":
                    dest.write_bytes(f.read_bytes())
                else:
                    image.save(dest, format="HEIF" if ext == "heic" else ext.upper())


def check(root, *, images=True):
    nonimages = supported_formats() - set(PICTURE_FORMATS)
    for name in INDUSTRIES:
        files = sorted((root / "matched").glob(name + ".*"))
        if images:
            verify_family([p for p in files if p.suffix != ".dxfb"], expected=nonimages | set(IMAGES))
        elif not nonimages.issubset({p.suffix[1:] for p in files}):
            raise ValueError("Missing non-image format")

        if not (root / "matched" / (name + ".dxfb")).read_bytes().startswith(b"AutoCAD Binary DXF"):
            raise ValueError("Missing binary DXF")
    if not images:
        return
    for ext in IMAGES:
        if len(list((root / "scans").glob("*." + ext))) != 24:
            raise ValueError(ext)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("mode", choices=["generated", "cad", "receipts", "check"])
    p.add_argument("--font", default="DejaVuSans.ttf")
    p.add_argument("--soffice", default="soffice")
    p.add_argument("--project", type=Path)
    a = p.parse_args()
    if a.mode == "check":
        check(a.root)
    else:
        {"cad": cad, "receipts": receipts, "generated": generated}[a.mode](a)
