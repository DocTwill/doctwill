"""Create independent synthetic files for the offline fidelity and OCR tests."""

import sys
import zipfile
from datetime import datetime
from pathlib import Path

import xlsxwriter
from docx import Document
from docx.shared import Inches
from PIL import Image, ImageDraw, ImageFont
from pptx import Presentation
from pptx.util import Inches as In
from reportlab.pdfgen.canvas import Canvas


def make(root):
    root = Path(root)
    root.mkdir(exist_ok=True, parents=True)
    scan = root / "scan.png"
    im = Image.new("RGB", (1500, 400), "white")
    draw = ImageDraw.Draw(im)
    font = ImageFont.load_default(size=90)
    draw.text((80, 65), "INVOICE 78421", font=font, fill="black")
    draw.text((80, 205), "TOTAL 1530 USD", font=font, fill="black")
    im.save(scan)
    for ext in ("jpeg", "bmp", "tiff", "gif", "webp"):
        im.save(root / f"scan.{ext}")
    pdf = Canvas(str(root / "scan.pdf"), pagesize=(750, 200), invariant=True)
    pdf.drawImage(str(scan), 0, 0, width=750, height=200)
    pdf.showPage()
    pdf.save()
    pdf = Canvas(str(root / "columns.pdf"), pagesize=(612, 792), invariant=True)
    for page in range(1, 4):
        pdf.setFont("Helvetica", 9)
        pdf.drawString(36, 767, "Operations Manual | Internal")
        pdf.drawString(284, 25, f"Page {page} of 3")
        pdf.setFont("Helvetica-Bold", 18)
        pdf.drawString(40, 713, f"Warehouse {page}")
        pdf.setFont("Helvetica", 11)
        for line in range(1, 6):
            y = 660 - line * 22
            pdf.drawString(40, y, f"West {page}.{line} check item {line} and record count.")
            pdf.drawString(333, y, f"East {page}.{line} verify site {line} before dispatch.")
        pdf.showPage()
    pdf.save()
    pdf = Canvas(str(root / "table.pdf"), pagesize=(612, 792), invariant=True)
    pdf.drawString(45, 740, "Summary sheet")
    for y in [700, 670, 640, 610]:
        pdf.line(40, y, 490, y)
    for x in [40, 190, 340, 490]:
        pdf.line(x, 610, x, 670 if x == 190 else 700)
    for col, row, text in [
        (0, 0, "Quarter One"),
        (2, 0, "Count"),
        (0, 1, "West"),
        (1, 1, "Lemon"),
        (2, 1, "908"),
        (0, 2, "East"),
        (1, 2, "Lime"),
        (2, 2, "812"),
    ]:
        pdf.drawString(50 + col * 150, 680 - row * 30, text)
    pdf.drawString(45, 556, "End summary")
    pdf.showPage()
    pdf.save()
    doc = Document()
    doc.add_heading("Quarterly results", level=1)
    doc.add_paragraph("Check the figures below.")
    table = doc.add_table(rows=3, cols=3)
    table.cell(0, 0).merge(table.cell(0, 1)).text = "Area & product"
    table.cell(0, 2).text = "Units"
    table.cell(1, 0).merge(table.cell(2, 0)).text = "West"
    for i, product in enumerate(["Lemon", "Lime"], 1):
        table.cell(i, 1).text = product
        table.cell(i, 2).text = str(900 + i)
    doc.add_picture(str(scan), width=Inches(5))
    doc.save(root / "merged.docx")
    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.shapes.add_textbox(In(0.5), In(0.2), In(8), In(0.8)).text = "Quarterly results"
    grid = slide.shapes.add_table(3, 3, In(0.5), In(1), In(8), In(3)).table
    grid.cell(0, 0).merge(grid.cell(0, 1))
    grid.cell(0, 0).text = "Area & product"
    grid.cell(0, 2).text = "Units"
    grid.cell(1, 0).merge(grid.cell(2, 0))
    grid.cell(1, 0).text = "West"
    for i, product in enumerate(["Lemon", "Lime"], 1):
        grid.cell(i, 1).text = product
        grid.cell(i, 2).text = str(900 + i)
    slide.notes_slide.notes_text_frame.text = "DRAFT-REMOVED"
    slide.shapes.add_picture(str(scan), In(0.5), In(4.2), width=In(6))
    deck.save(root / "merged.pptx")
    with xlsxwriter.Workbook(root / "ledger.xlsx") as book:
        money = book.add_format({"num_format": '"$"#,##0.00'})
        percent = book.add_format({"num_format": "0.0%"})
        date = book.add_format({"num_format": "yyyy-mm-dd"})
        pad = book.add_format({"num_format": "00000"})
        sheet = book.add_worksheet("Ledger")
        sheet.merge_range("A1:E1", "Warehouse balances")
        sheet.write_row("A2", ["Site", "Date", "ID", "Price", "Tax"])
        sheet.merge_range("A3:A4", "West")
        for r in (2, 3):
            sheet.write_datetime(r, 1, datetime(2026, 10, r), date)
            sheet.write(r, 2, r + 1, pad)
            sheet.write(r, 3, 1234.5 + r, money)
            sheet.write(r, 4, 0.075, percent)
        sheet.write("A5", "Total")
        sheet.write_formula("D5", "=SUM(D3:D4)", money, 2474.0)
        sheet.write_row("A8", ["Item", "Stock"])
        sheet.write_row("A9", ["Lemon", 415])
        sheet.write_row("A10", ["NEVER-INDEX", 999])
        sheet.set_row(9, None, None, {"hidden": True})
        sheet.write_row("D8", ["Code", "Zone"])
        sheet.write_row("D9", ["M-12", "East"])
        sheet.insert_image("G1", str(scan), {"x_scale": 0.15, "y_scale": 0.15})
    with zipfile.ZipFile(root / "batch.zip", "w", zipfile.ZIP_DEFLATED) as archive:
        for file in sorted(root.iterdir()):
            if file.suffix in (".pdf", ".xlsx", ".pptx", ".docx", ".png"):
                archive.write(file, "inputs/" + file.name)


if __name__ == "__main__":
    make(sys.argv[1])
