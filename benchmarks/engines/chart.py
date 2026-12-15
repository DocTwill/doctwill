"""Render the README chart directly from the committed comparison results."""

import csv
from pathlib import Path

HERE = Path(__file__).resolve().parent
NAMES = {
    "doctwill": "DocTwill",
    "xberg": "Xberg",
    "markitdown": "MarkItDown",
    "doc2mark": "doc2mark",
    "docling": "Docling",
}


def render():
    with (HERE / "results/by-format.csv").open() as stream:
        rows = [row for row in csv.DictReader(stream) if row["format"] == "all"]

    def rate(row):
        return int(row["nonempty"]) / float(row["seconds"])

    rows.sort(key=rate, reverse=True)
    assert len(rows) == len(NAMES) and {r["files"] for r in rows} == {"100"}
    max_rate = max(map(rate, rows))
    out = [
        """<svg xmlns="http://www.w3.org/2000/svg" width="1060" height="408" viewBox="0 0 1060 408" role="img" aria-labelledby="title desc">
<title id="title">100 public documents converted to Markdown</title>
<desc id="desc">Successful files per second, time over 100 attempts, source token recall and peak resident memory. Three CPU passes with OCR disabled.</desc>
<style>
text{font-family:Inter,-apple-system,BlinkMacSystemFont,'Segoe UI',Arial,sans-serif;fill:#182730;font-size:18px}
.num{font-variant-numeric:tabular-nums;text-anchor:end}
.label{font-size:13px;letter-spacing:1.2px;fill:#465c66;font-weight:600}
.hot text{font-weight:700;fill:#922e0c}
</style>
<rect width="1060" height="408" rx="16" fill="#fcfcfa"/>
<rect x="1" y="1" width="1058" height="406" fill="none" rx="15" stroke="#d5dedc"/>
<text x="32" y="43" style="font-size:25px;font-weight:700;letter-spacing:-.5px">100 public files to Markdown</text>
<text class="label num" x="1028" y="42">M4 MAX  ·  CPU  ·  OCR OFF</text>
<text class="label" x="32" y="85">ENGINE</text>
<text class="label" x="220" y="85">FILES PER SECOND</text>
<text class="label num" x="700" y="85">TIME</text>
<text class="label num" x="863" y="85">TOKEN RECALL</text>
<text class="label num" x="1028" y="85">PEAK RSS</text>
<path d="M32 99H1028" stroke="#d5dedc"/>"""
    ]
    for i, row in enumerate(rows):
        key = row["engine"]
        y = 128 + 49 * i
        accent = key == "doctwill"
        bar = "#e3561e" if accent else "#64818a"
        label = NAMES[key] + ("*" if int(row["nonempty"]) != 100 else "")
        width = 288 * rate(row) / max_rate
        if accent:
            out.append(f'<rect x="17" y="{y - 24}" width="1026" height="47" rx="8" fill="#fff0e6"/>')
        out.append(f'''<g class="{"hot" if accent else "other"}">
<text x="32" y="{y + 6}">{label}</text>
<rect x="220" y="{y - 7}" width="288" height="14" rx="2" fill="#e7edec"/>
<rect x="220" y="{y - 7}" width="{width:.3f}" height="14" rx="2" fill="{bar}"/>
<text class="num" x="579" y="{y + 6}">{rate(row):.1f}</text>
<text class="num" x="700" y="{y + 6}">{float(row["seconds"]):.3f} s</text>
<text class="num" x="863" y="{y + 6}">{float(row["recall_pct"]):.2f}%</text>
<text class="num" x="1028" y="{y + 6}">{float(row["peak_rss_mib"]):,.0f} MiB</text></g>''')
    out.append("""<path d="M32 354H1028" stroke="#d5dedc"/>
<text x="32" y="385" style="font-size:15px;fill:#465c66">Median of three warm runs.   * MarkItDown declined two DOCX files under its archive limits.</text>
</svg>""")
    return "\n".join(out) + "\n"


if __name__ == "__main__":
    (HERE / "results/comparison.svg").write_text(render())
