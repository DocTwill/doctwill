"""Build an offline, searchable comparison. All document content is displayed as inert text."""

import argparse
import csv
import html
import json
from collections import Counter
from urllib.parse import urlsplit

from run import ROOT, files
from score import content, lookup

esc = html.escape
STYLE = """
*{box-sizing:border-box} body{margin:0 auto;padding:36px 4%;max-width:1510px;background:#f8f8f6;color:#1f262b;font:15px/1.45 system-ui,sans-serif}
header{display:flex;justify-content:space-between;align-items:center;border-bottom:1px solid #ccc;padding-bottom:16px}
b.brand{font-size:19px;letter-spacing:-.5px}b.brand:before{content:'D';background:#e35017;color:white;font:bold 20px Georgia;padding:4px 10px;margin-right:10px;border-radius:7px}
h1{font-size:clamp(24px,3vw,42px);letter-spacing:-.04em;line-height:1.1;margin:35px 0 15px}
a{color:#164e66;text-underline-offset:3px}a:hover{color:#b63a0d}
small,.muted{color:#626a70}strong{font-variant-numeric:tabular-nums}
.stats,.columns,nav{display:flex;gap:16px;flex-wrap:wrap;margin:26px 0}
.stats div{border-left:3px solid #db4d19;padding:0 20px;flex:1;min-width:180px}
.stats strong{font-size:26px;display:block;letter-spacing:-.035em}
nav{align-items:center;gap:10px;margin:15px 0}input,select{border:1px solid #bec4c5;border-radius:6px;background:white;font:inherit;color:inherit;padding:8px;max-width:100%}
input{flex:1;min-width:220px}table{width:100%;border-collapse:collapse;background:white;font-size:14px}
td,th{border-bottom:1px solid #e3e4e2;padding:11px 12px;text-align:left;vertical-align:top;overflow-wrap:anywhere}
th{position:sticky;top:0;background:#263841;color:white;font-weight:500}
td.num{white-space:nowrap;font-variant-numeric:tabular-nums;text-align:right}
td:first-child{min-width:220px;width:42%}.warn{color:#a54315}.gain{color:#186949}
article{flex:1;min-width:min(100%,350px)}pre{white-space:pre-wrap;overflow-wrap:anywhere;line-height:1.52;font-size:13px;padding:20px;background:white;border:1px solid #ddd;max-height:68vh;overflow:auto}
h2{font-size:21px}details{margin:15px 0}summary{cursor:pointer}#count{white-space:nowrap}p{max-width:95ch}
"""
TOP = (
    """<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="no-referrer"><title>DocTwill · Conversion review</title><style>"""
    + STYLE
    + """</style><body><header><b class=brand>DocTwill</b><span class=muted>Local conversion review</span></header>"""
)
SCRIPT = """
const body=document.querySelector('tbody'), rows=Array.from(body.rows);
const field=id=>document.getElementById(id);
function filter(){
  const query=field('query').value.toLowerCase().trim(),tag=field('tag').value,ext=field('ext').value;
  const sort=field('sort').value;
  const visible=rows.filter(r=>(!ext||r.dataset.ext===ext)&&(!tag||r.dataset.tags.split(' ').includes(tag))&&(!query||r.textContent.toLowerCase().includes(query)||r.dataset.name.includes(query)));
  visible.sort((a,b)=>Number(a.dataset[sort])-Number(b.dataset[sort]));
  body.replaceChildren(...visible);field('count').textContent=visible.length.toLocaleString()+' files';
}
document.querySelector('nav').addEventListener('input',filter);filter();
"""


def client(run):
    if not run:
        return {}
    return {
        r["file"]: r
        for f in (ROOT / "evidence" / run).glob("client-*.jsonl")
        for r in map(json.loads, f.open())
    }


def pct(v):
    return f"{float(v) * 100:.2f}%" if v else "—"


def page(path, src, r, a, b, trial):
    k = src["file"]
    url = src["source"]
    link = (
        f'<a href="{esc(url)}" rel="noreferrer">Publisher</a> · '
        if urlsplit(url).scheme in ("http", "https")
        else ""
    )
    parts = [
        TOP,
        '<p><a href="../index.html">← All documents</a></p>',
        f"<h1>{esc(src['title'])}</h1>",
        f"<p>{esc(src['publisher'])} · {src['split']} · {src['ext'].upper()} · {src['bytes']:,} bytes</p>",
        f'<p>{link}<a href="../files/{k}" download>Original file</a></p><small>{k}</small><div class=columns>',
    ]
    for engine, tag, row, name in (("doc2mark", "base", a, "reference010"), ("DocTwill", "trial", b, trial)):
        data = content(row, name)
        preview = data[:14000]
        more = "\n\n… Preview ends here. Open the full text above." if len(data) > len(preview) else ""
        link = ""
        if data:
            dest = path / f"{k}.{tag}.txt"
            dest.write_text(data, encoding="utf8")
            link = f' · <a href="{dest.name}">Full Markdown as text</a>'
        parts.append(
            f"<article><h2>{engine}</h2>{row['status']} · {len(data):,} characters{link}<p>Coverage {pct(r[tag + '_coverage'])} · Order {pct(r[tag + '_order'])} · Numbers {pct(r[tag + '_numeric'])}</p><pre>{esc(preview + more or row.get('error', 'Empty output'))}</pre></article>"
        )
    parts.append("</div></body></html>")
    (path / f"{k}.html").write_text("".join(parts), encoding="utf8")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("candidate")
    p.add_argument("--application")
    p.add_argument("--ocr")
    args = p.parse_args()
    run = args.candidate
    data = json.loads((ROOT / (run + "-verification.json")).read_text())
    manifest = {r["file"]: r for r in files("all")}
    app, ocr = client(args.application), client(args.ocr)
    if (args.application and set(app) != set(manifest)) or (args.ocr and len(ocr) != 760):
        raise ValueError("Missing application results")
    with (ROOT / (run + "-all.csv")).open(encoding="utf-8-sig", newline="") as f:
        scores = list(csv.DictReader(f))
    compare = ROOT / "compare"
    compare.mkdir(exist_ok=True)
    base, trial = lookup("reference010"), lookup(run)
    options = "".join(
        f'<option value="{e}">{e.upper()} ({n})</option>'
        for e, n in sorted(Counter(r["ext"] for r in scores).items())
    )
    results = []
    for n, r in enumerate(scores):
        k = r["file"]
        src = manifest[k]
        page(compare, src, r, base[k], trial[k], run)
        tags = [r["split"]]
        if r["trial_status"] != "ok":
            tags.append("failed")
        if r["trial_status"] == "ok" and r["base_status"] != "ok":
            tags.append("new")
        if r["low"] == "True" or r["material"] == "True":
            tags.append("review")
        if ocr.get(k, {}).get("incomplete"):
            tags.append("partial")
        if app.get(k, {}).get("status") == "policy":
            tags.append("policy")
        if r["delta"] and float(r["delta"]) < 0:
            tags.append("drop")
        if r["trial_order"] and float(r["trial_order"]) + 0.03 < float(r["base_order"]):
            tags.append("order")
        notes = [
            label
            for key, label in [
                ("partial", "partial OCR"),
                ("policy", "upload policy"),
                ("review", "review"),
                ("new", "new text"),
            ]
            if key in tags
        ]
        label = " · ".join(notes) or app.get(k, {}).get("status", r["trial_status"])
        css = "warn" if label != "ok" else ""
        if notes == ["new text"]:
            css = "gain"
        delta = float(r["delta"] or 0)
        chunks = app.get(k, {}).get("chunks")
        results.append(f"""<tr data-tags="{" ".join(tags)}" data-ext="{r["ext"]}" data-name="{k}" data-index="{n}" data-delta="{delta}" data-recall="{float(r["trial_coverage"] or 0)}" data-chunks="{-int(chunks or 0)}">
        <td><a href="compare/{k}.html">{esc(src["title"])}</a><br><small>{esc(src["publisher"])} · {k[:8]}</small></td><td>{r["ext"].upper()}</td><td class="{css}">{esc(label)}</td>
        <td class=num>{pct(r["base_coverage"])}</td><td class=num>{pct(r["trial_coverage"])}</td><td class=num>{pct(r["trial_order"])}</td><td class=num>{f"{chunks:,}" if chunks is not None else "—"}</td></tr>""")
    top = (
        TOP
        + f"""<h1>Compare {len(scores):,} documents</h1>
    <p>Open a title for the original file and side-by-side Markdown. All conversions here used OCR off. A partial OCR label refers to a separate pass with a local recording provider.</p>
    <section class=stats><div>Nonempty · doc2mark<strong>{data["base"]["ok"]:,}</strong></div><div>Nonempty · DocTwill<strong>{data["candidate"]["ok"]:,}</strong></div><div>Paired coverage<strong>{pct(data["base_coverage"])} → {pct(data["trial_coverage"])}</strong></div><div>Identical Markdown<strong>{data["exact"]} / {data["paired"]}</strong></div></section>
    <details><summary>How to read these numbers</summary><p>Coverage counts matching source tokens, including repeats, after Unicode and markup normalization. Order checks sampled triples of adjacent tokens. The paired mean covers {data["eligible"]} documents with two nonempty outputs and at least 20 source tokens. Neither metric checks factual accuracy. A dash indicates insufficient information. Upload chunks are counted only for files routed to layout processing.</p><a href="{run}-all.csv">All scores</a> · <a href="manifest.jsonl">Source manifest</a></details>
    <nav><input id=query type=search placeholder="Search by title, publisher or hash" aria-label="Search"><select id=ext aria-label="Format"><option value="">All formats</option>{options}</select>
    <select id=tag aria-label="Filter"><option value="">All outcomes</option><option value="new">Additional text</option><option value="failed">No text</option><option value="review">Low coverage</option><option value="drop">Coverage decreased</option><option value="order">Order dropped over 3 points</option><option value="partial">Incomplete OCR</option><option value="policy">Upload policy</option><option value="holdout">Original holdout</option></select>
    <select id=sort aria-label="Sort"><option value=index>Manifest order</option><option value=delta>Largest losses</option><option value=recall>Lowest coverage</option><option value=chunks>Most chunks</option></select><span id=count></span></nav>
    <div style="overflow:auto;max-height:72vh"><table><thead><tr><th>Document</th><th>Type</th><th>Outcome</th><th>doc2mark</th><th>DocTwill</th><th>Order</th><th>Chunks</th></tr></thead><tbody>"""
    )
    (ROOT / "index.html").write_text(
        top + "".join(results) + "</tbody></table></div><script>" + SCRIPT + "</script></body></html>",
        encoding="utf8",
    )


if __name__ == "__main__":
    main()
