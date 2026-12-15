"""Explicit cross-references keep emitted blocks, citations and section boundaries intact."""

import json

import doctwill
import pytest


def refs(g):
    return [r for r in g.relations if r["type"] == "xref"]


@pytest.mark.parametrize(
    "filename,source",
    [
        (
            "contract.md",
            "## Definitions\n\nAn identifier is valid for 20 days.\n\n## Renewals\n\nApply [these terms](#definitions).",
        ),
        (
            "contract.html",
            '<h2 id="defs">Definitions</h2><p>An identifier is valid for 20 days.</p><h2>Renewals</h2><p>Apply <a href="#defs">these terms</a>.</p>',
        ),
        (
            "contract.xml",
            '<root><sec id="defs"><title>Definitions</title><p>An identifier is valid for 20 days.</p></sec><sec><title>Renewals</title><p>Apply <xref rid="defs">these terms</xref>.</p></sec></root>',
        ),
        (
            "contract.txt",
            "Article 42 Definitions\nAn identifier is valid for 20 days.\nArticle 43 Renewals\nApply Article 42.",
        ),
    ],
)
def test_local_reference_context_and_citation(tmp_path, filename, source):
    path = tmp_path / filename
    path.write_text(source)
    document = doctwill.read_agent(path)
    graph = document.graph
    (edge,) = refs(graph)
    nodes = {b.id: b for b in graph.blocks}
    assert "Definitions" in nodes[edge["target"]].text
    assert "Apply" in nodes[edge["source"]].text
    plain = graph.chunks(128)
    aided = graph.chunks(128, graph_aided=True)
    c = next(c for c in aided if "Apply" in c.text)
    assert c.index_text == c.text == plain[c.index].text
    assert c.sources == plain[c.index].sources
    assert c.section_path == (c.parent,) and edge["target"] not in c.section_path
    (r,) = [r for r in c.context_nodes if r["signal"] == "xref"]
    assert r["id"] == edge["target"] and "Definitions" in r["title"]
    expanded = graph.context(aided, c.index, 256, follow_links=1)
    assert any("20 days" in v.text for v in expanded)
    assert graph.context(aided, c.index, len(c.text), follow_links=1) == [c]
    packet = next(p for p in document.chunks(max_size=1300, graph_aided=True) if "Apply" in p["text"])
    refs_in_packet = [r for r in packet["context_nodes"] if r["signal"] == "xref"]
    ids = {n["id"]: n for n in document.to_dict()["layout"]["nodes"]}
    assert len(refs_in_packet) == 1 and "Definitions" in ids[refs_in_packet[0]["id"]]["text"]
    assert len(json.dumps(packet, ensure_ascii=False, separators=(",", ":"))) <= 1300


@pytest.mark.parametrize(
    "filename,text",
    [
        ("manual.md", "## Costs\n## Costs\n[One](#costs)"),
        ("manual.md", "## Costs\n\n`[Test](#costs)` and ![Not a reference](#costs)"),
        ("manual.md", "## Costs\n\n[External](other.md#costs) and [Missing](#missing)"),
        ("manual.md", "## Costs\n\n```md\n[Test](#costs)\n```"),
        (
            "memo.xml",
            '<root><p id="q">Terms</p><p id="q">Other</p><p>See <xref rid="q">notice</xref>.</p></root>',
        ),
        (
            "memo.xml",
            '<root><p id="q">Terms</p><p>See <xref rid="q" href="doc.xml#q">notice</xref>.</p></root>',
        ),
        ("memo.xml", '<root><p id="q">Terms</p><p>See <xref rid="missing">notice</xref>.</p></root>'),
        ("memo.html", '<h2 id="t">Terms</h2><p>See <a href="other.html#t">notice</a>.</p>'),
        ("memo.html", '<h2 id="t">Terms</h2><p id="t">Other</p><p>See <a href="#t">notice</a>.</p>'),
        ("memo.html", '<div hidden><h2 id="t">Terms</h2></div><p>See <a href="#t">notice</a>.</p>'),
        (
            "memo.html",
            '<base href="https://example.org/"><h2 id="t">Terms</h2><p>See <a href="#t">notice</a>.</p>',
        ),
        ("terms.txt", "Article 42 Fees\nApply Article 42.1 and Article 42(a)."),
        ("terms.txt", "Article 42 Fees\nArticle 42 Provision\nApply Article 42."),
        ("terms.txt", "Article 42 Fees\nApply Article 42 of another Act."),
    ],
)
def test_unresolved_or_out_of_scope_mentions_do_not_link(tmp_path, filename, text):
    p = tmp_path / filename
    p.write_text(text)
    assert not refs(doctwill.read_layout(p))


def test_inline_xml_references_and_position_after_tables(tmp_path):
    p = tmp_path / "invoice.xml"
    p.write_text(
        '<root><table><tr><td>Q</td></tr><tr><td>R</td></tr></table><sec xml:id="c"><title>備註</title><p>CP</p></sec><sec id="b"><title>金額</title><p>905</p></sec><p>詳見<xref rid="b c">附錄</xref>。</p></root>'
    )
    g = doctwill.read_layout(p)
    nodes = {b.id: b for b in g.blocks}
    assert [r["reference"] for r in refs(g)] == ["b", "c"]
    assert all(nodes[e["source"]].text.endswith("詳見附錄。") for e in refs(g))
    assert [nodes[e["target"]].text for e in refs(g)] == ["sec 金額", "sec 備註"]


def test_forward_and_unicode_links_with_split_source(tmp_path):
    p = tmp_path / "rules.markdown"
    p.write_text("## Terms\n" + "ordinary text " * 25 + "[見下文](#%E8%B2%BB%E7%94%A8)\n## 費用\nTWD 45")
    g = doctwill.read_layout(p)
    assert len(refs(g)) == 1
    cs = g.chunks(64, graph_aided=True)
    hits = [c for c in cs if any(n["signal"] == "xref" for n in c.context_nodes)]
    assert len(hits) == 1 and "見下文" in hits[0].text
    assert g.context(cs, 0, 256, follow_links=1) == [cs[0]]


def test_chinese_clauses_and_markdown_footnotes(tmp_path):
    text = tmp_path / "law.txt"
    text.write_text("第三條 繳納期限\n自通知翌日起算。\n第四條 補繳\n期限依第三條計算。")
    assert [r["reference"] for r in refs(doctwill.read_layout(text))] == ["第三條"]
    memo = tmp_path / "intro.md"
    memo.write_text("An exception[^fee].\n\n[^fee]: 15 business days")
    assert [r["reference"] for r in refs(doctwill.read_layout(memo))] == ["fee"]


def test_wrapped_prose_is_not_a_declaration(tmp_path):
    f = tmp_path / "memo.txt"
    f.write_text("The information appears in\n   Section 5.2 of another specification.\nSee Section 5.2.")
    assert not refs(doctwill.read_layout(f))


def test_xml_omitted_duplicate_and_base_rejected(tmp_path):
    f = tmp_path / "notes.xml"
    for source in [
        '<root><p id="a">Value</p><unused id="a"/><p>See <xref rid="a">note</xref></p></root>',
        '<root xml:base="https://example.com"><p id="a">Value</p><p>See <xref href="#a">note</xref></p></root>',
    ]:
        f.write_text(source)
        assert not refs(doctwill.read_layout(f))


def test_wrapped_html_and_visible_heading_label(tmp_path):
    f = tmp_path / "guide.html"
    f.write_text(
        '<section id="requirements"><h3><a href="#requirements">Safety terms</a></h3><p>Content.</p></section><p>See <a href="#requirements">details</a>.</p>'
    )
    graph = doctwill.read_layout(f)
    assert len(refs(graph)) == 1 and refs(graph)[0]["reference"] == "requirements"
