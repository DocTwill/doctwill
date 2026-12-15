"""Render a local, offline, searchable index with one question page per original input."""

import argparse
import html
import json
import re
import sqlite3
from pathlib import Path

HEAD = """<!doctype html><html lang="zh-Hant"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>DocTwill · 原檔題庫</title>
<style>
body{background:#f7f7f3;color:#18313a;font:16px/1.65 system-ui,"PingFang TC",sans-serif;margin:0}
main{max-width:1100px;margin:42px auto;padding:0 5%}
h1{font-size:clamp(24px,4vw,40px);line-height:1.2;margin:16px 0}
header{color:#006c60;font-size:14px;font-weight:700;letter-spacing:.1em}
a{color:#00615b;text-underline-offset:3px}
code,small{overflow-wrap:anywhere;color:#54646b}
small{font-size:13px}
input,select,button{border:1px solid #adbcb9;padding:10px;color:#173d47;background:white;border-radius:5px;font-size:15px}
button{cursor:pointer}button:disabled{opacity:.5}
nav{display:flex;align-items:center;gap:10px;flex-wrap:wrap;margin:24px 0}
table{border-collapse:collapse;width:100%;background:#fff}
th,td{padding:11px 14px;text-align:left;border-bottom:1px solid #dce5e2;vertical-align:top;overflow-wrap:anywhere}
th{background:#e2efeb;color:#194742}td span{white-space:nowrap;color:#944324}
section{overflow:auto}caption{text-align:left;padding-bottom:9px}
strong{color:#005d57}td:nth-child(2){min-width:110px}
</style><main><header>DOCTWILL　/　SOURCE QA　·　0.2.0.dev7</header>"""

BODY = """
<p>直接檢閱指 AI 代理對照原始資料撰寫的題目。其餘由規則產生，包含缺字填空、結構與負例。題數代表覆蓋程度，無法直接換算問答準確率。</p>
<nav><input id="q" placeholder="格式、雜湊或來源群組" aria-label="搜尋">
<select id="mode" aria-label="檢閱條件"><option value="all">全部</option><option value="agent">有代理直接出題</option><option value="reviewed">至少 30 題代理直接出題</option><option value="short">少於 30 題</option></select>
<button id="previous">上一頁</button><button id="next">下一頁</button><small id="count"></small></nav>
<section><table><thead><tr><th>檔案</th><th>來源群組</th><th>題數</th><th>直接檢閱</th><th>規則</th></tr></thead><tbody id="files"></tbody></table></section>
<script>
const data=/*INDEX*/, q=id=>document.getElementById(id)
let from=0
function render(){
 const s=q('q').value.trim().toLowerCase(), mode=q('mode').value
 const filtered=data.filter(([name,group,n,a])=>(name+' '+group).toLowerCase().includes(s)&&(mode==='all'||(mode==='agent'&&a)||(mode==='reviewed'&&a>=30)||(mode==='short'&&n<30)))
 q('files').replaceChildren()
 for(const [name,group,n,a]of filtered.slice(from,from+60)){
 const tr=document.createElement('tr'),td=document.createElement('td'),link=document.createElement('a')
 link.href='pages/'+name+'.html'
 link.textContent=name.split('.')[1].toUpperCase()+' · '+name.slice(0,16)
 td.append(link);tr.append(td)
 for(const v of [group,n,a,n-a]){const el=document.createElement('td');el.textContent=v;tr.append(el)}
 q('files').append(tr)}
 q('count').textContent=(filtered.length?from+1:0)+'–'+Math.min(from+60,filtered.length)+' / '+filtered.length
 q('next').disabled=from+60>=filtered.length
 q('previous').disabled=from===0
}
q('next').onclick=()=>{from+=60;render()}
q('previous').onclick=()=>{from=Math.max(0,from-60);render()}
q('q').oninput=q('mode').onchange=()=>{from=0;render()}
render()
</script></main></html>
"""


def build(dbfile, dest):
    pages = dest / "pages"
    pages.mkdir(exist_ok=True, parents=True)
    with sqlite3.connect(dbfile.resolve().as_uri() + "?mode=ro", uri=True) as db:
        docs = list(
            db.execute(
                "SELECT file,cohort,questions,agent FROM documents ORDER BY agent DESC, questions DESC,file"
            )
        )
        for name, cohort, total, reviewed in docs:
            if not re.fullmatch(r"[0-9a-f]{64}\.[a-z0-9]+", name):
                raise ValueError(name)
            title = name.split(".")[1].upper() + "　/　" + html.escape(cohort)
            text = [
                HEAD,
                '<p><a href="../index.html">← 題庫</a></p>',
                f"<h1>{title}</h1><code>{name}</code>",
                f'<p>共 {total} 題，代理直接出題 {reviewed} 題，規則產生 {total - reviewed} 題。<a href="../../corpus/files/{name}" download>下載原始輸入</a></p>',
                "<section><table><thead><tr><th>#</th><th>題型</th><th>問題</th><th>參考答案</th><th>原始位置</th></tr></thead><tbody>",
            ]
            for n, (origin, kind, q, a, loc) in enumerate(
                db.execute(
                    "SELECT origin,kind,question,answer,locator FROM qa WHERE file=? ORDER BY origin,rowid",
                    (name,),
                ),
                1,
            ):
                origin_label = "<strong>代理檢閱</strong>" if origin == "agent" else "規則"
                text.append(
                    f"<tr><td>{n}</td><td>{origin_label}<br><small>{html.escape(kind)}</small></td><td>{html.escape(q)}</td><td>{html.escape(a)}</td><td><small>{html.escape(loc)}</small></td></tr>"
                )
            text.append("</tbody></table></section></main></html>")
            (pages / (name + ".html")).write_text("".join(text))
        counts = f"<h1>原始檔案與參考答案</h1><strong>{len(docs):,}</strong> 份輸入　<strong>{sum(r[2] for r in docs):,}</strong> 題"
        (dest / "index.html").write_text(
            HEAD + counts + BODY.replace("/*INDEX*/", json.dumps(docs).replace("</", "<\\/"))
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("db", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    build(args.db, args.dest)
