"""Generate six reproducible, non-private test pages. No network or external files."""

import re
import unicodedata

# Values are deliberately unique within a page. Preserve signs, leading zeros and units.
CASES = {
    "invoice": [
        ("Invoice number", "009381724"),
        ("Issue date", "2026-03-21"),
        ("Balance", "$1,452.60"),
        ("Return rate", "-1.1%"),
        ("Completion", "47.85%"),
    ],
    "ledger": [
        ("Asset code", "220056711"),
        ("Closing date", "2025/11/04"),
        ("North", "+12.60%"),
        ("South", "-0.75%"),
        ("West", "3.84%"),
    ],
    "traditional": [
        ("收據編號", "008315726"),
        ("交易日期", "113年10月30日"),
        ("本期金額", "$28,169"),
        ("成長率", "22.51%"),
        ("折扣", "7.25%"),
    ],
    "columns": [
        ("Lot number", "880017612"),
        ("Cycle", "2025-09-08"),
        ("Tax", "$63.10"),
        ("Stock code", "007712889"),
        ("Change", "-12.8%"),
    ],
    "narrow": [
        ("Reference", "000713397"),
        ("Period", "2026/01/11"),
        ("Subtotal", "$11,305.00"),
        ("Net margin", "0.08%"),
        ("Credit", "-$91.40"),
    ],
    "faint": [
        ("File ID", "103005581"),
        ("Checked", "2025-07-01"),
        ("Refund", "$3,560.47"),
        ("Growth", "+0.65%"),
        ("Yield", "99.03%"),
    ],
}


def page(name):
    import pymupdf

    with pymupdf.open() as document:
        sheet = document.new_page(width=520, height=320)
        grid = name in ("ledger", "traditional")
        if grid:
            for i in range(6):
                sheet.draw_line((35, 40 + 46 * i), (485, 40 + 46 * i), width=0.6)
            for x in [35, 266, 485]:
                sheet.draw_line((x, 40), (x, 270), width=0.6)
        size = 10 if name == "narrow" else 16
        ink = (0.61,) * 3 if name == "faint" else (0,) * 3
        for i, (label, value) in enumerate(CASES[name]):
            x, y = 52, 69 + 46 * i
            if name == "columns":
                x, y = 32 + 258 * (i // 3), 62 + 78 * (i % 3)
            for offset, txt in enumerate((label, value)):
                point = (x + 225 * offset, y) if name != "columns" else (x, y + 24 * offset)
                sheet.insert_text(
                    point, txt, fontname="china-t" if not txt.isascii() else "helv", fontsize=size, color=ink
                )
        return sheet.get_pixmap(dpi=150 if name != "narrow" else 94, alpha=False).tobytes("png")


def scan(png):
    import pymupdf

    with pymupdf.open() as doc:
        doc.new_page(width=520, height=320).insert_image((0, 0, 520, 320), stream=png)
        return doc.tobytes()


def score(name, output):
    """Require a whole field with the right sign, punctuation and magnitude."""
    output = unicodedata.normalize("NFKC", output).replace("−", "-")
    found = []
    for _, value in CASES[name]:
        pattern = r"(?<![0-9+\-.,$])" + r"[ \t]*".join(map(re.escape, value)) + r"(?![0-9]|[.,][0-9])"
        # Guard against detached minus signs on an otherwise positive value.
        if any(
            not output[: m.start()].rstrip(" \t").endswith(("-", "+")) for m in re.finditer(pattern, output)
        ):
            found.append(value)
    return {
        "matched": len(found),
        "contiguous": sum(value in output for value in found),
        "expected": len(CASES[name]),
        "misses": [v for _, v in CASES[name] if v not in found],
    }
