"""Numbers, notes and markup of Word text and the order of slide shapes, on packages built here."""

import io
import zipfile

import doctwill
import pytest

OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE = "http://schemas.openxmlformats.org/package/2006"
WORD = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
SLIDES = "http://schemas.openxmlformats.org/presentationml/2006/main"
DRAWING = "http://schemas.openxmlformats.org/drawingml/2006/main"


def package(main, kind, parts, links):
    """Zip `parts`; `links` maps a part to its (id, relationship, target) rows."""
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr(
            "[Content_Types].xml",
            f'<Types xmlns="{PACKAGE}/content-types">'
            f'<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            f'<Override PartName="/{main}" ContentType="application/vnd.openxmlformats-officedocument.{kind}.main+xml"/>'
            "</Types>",
        )
        for part, rows in {"": [("main", "officeDocument", main)], **links}.items():
            folder, _, name = part.rpartition("/")
            rows = "".join(
                f'<Relationship Id="{i}" Type="{OFFICE}/{relation}" Target="{target}"'
                + (' TargetMode="External"/>' if relation == "hyperlink" else "/>")
                for i, relation, target in rows
            )
            z.writestr(
                f"{folder}/_rels/{name}.rels".lstrip("/"),
                f'<Relationships xmlns="{PACKAGE}/relationships">{rows}</Relationships>',
            )
        for part, text in parts.items():
            z.writestr(part, text)
    return out.getvalue()


def word(body, links=(), **parts):
    """A DOCX file. `parts` holds the content of numbering, styles, footnotes, endnotes or comments."""
    space = f'xmlns:w="{WORD}" xmlns:r="{OFFICE}"'
    files = {f"word/{name}.xml": f"<w:{name} {space}>{text}</w:{name}>" for name, text in parts.items()}
    files["word/document.xml"] = f"<w:document {space}><w:body>{body}</w:body></w:document>"
    rows = [(name, name, name + ".xml") for name in parts]
    rows += [(i, "hyperlink", target) for i, target in links]
    return package("word/document.xml", "wordprocessingml.document", files, {"word/document.xml": rows})


def run(text, look=""):
    return f'<w:r><w:rPr>{look}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>'


def paragraph(content, properties=""):
    if not content.startswith("<"):
        content = run(content)
    return f"<w:p><w:pPr>{properties}</w:pPr>{content}</w:p>"


def listed(text, level=0, number=1, more=""):
    place = f'<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{number}"/></w:numPr>'
    return paragraph(text, place + more)


def level(depth, text, kind="decimal", start=1, more=""):
    return (
        f'<w:lvl w:ilvl="{depth}"><w:start w:val="{start}"/><w:numFmt w:val="{kind}"/>{more}'
        f'<w:lvlText w:val="{text}"/></w:lvl>'
    )


def numbering(*levels, lists=("",)):
    """One template and the lists that use it, each with its overrides."""
    return f'<w:abstractNum w:abstractNumId="7">{"".join(levels)}</w:abstractNum>' + "".join(
        f'<w:num w:numId="{i}"><w:abstractNumId w:val="7"/>{overrides}</w:num>'
        for i, overrides in enumerate(lists, 1)
    )


def table(*rows):
    cells = ("".join(f"<w:tc>{cell}</w:tc>" for cell in row) for row in rows)
    return "<w:tbl>" + "".join(f"<w:tr>{row}</w:tr>" for row in cells) + "</w:tbl>"


def read(data, name="a.docx", **options):
    return doctwill.load_bytes(name, data, **options)


def block_text(doc, block):
    return doc.content.encode()[block["start"] : block["end"]].decode()


def ruby(base, reading):
    return f"<w:ruby><w:rubyPr/><w:rt>{reading}</w:rt><w:rubyBase>{base}</w:rubyBase></w:ruby>"


def test_ruby_keeps_the_word_and_reading_in_its_run():
    guide = ruby(run("海") + run("岸"), run("ㄏㄞˇ") + run("ㄢˋ"))
    hidden = run("draft", "<w:vanish/>")
    change = ruby(f"<w:del>{run('old')}</w:del><w:ins>{run('New &amp; Co')}</w:ins>", hidden)
    body = paragraph(f"<w:r><w:t>沿</w:t>{guide}<w:t>行</w:t></w:r>")
    body += paragraph(f"<w:r>{change}</w:r><w:r><w:rPr><w:vanish/></w:rPr>{guide}</w:r>")
    body += paragraph(f'<w:hyperlink r:id="word"><w:r>{guide}</w:r></w:hyperlink>')
    doc = read(word(body, [("word", "https://example.org/word")]))
    assert doc.content.splitlines()[::2] == [
        "沿海岸(ㄏㄞˇㄢˋ)行",
        "New & Co",
        "[海岸(ㄏㄞˇㄢˋ)](https://example.org/word)",
    ]
    assert not doc.warnings


def test_ruby_in_a_note_and_a_table_uses_the_same_rule():
    marked = paragraph(f"<w:r>{ruby(run('京'), run('きょう'))}</w:r>")
    note = f'<w:footnote w:id="2">{marked}</w:footnote>'
    data = word(paragraph(reference("footnote", 2)) + table([marked, paragraph("Kyoto")]), footnotes=note)
    doc = read(data, include_table_cells=True)
    assert doc.content.count("京(きょう)") == 2
    assert doc.tables[0]["cells"][0]["text"] == "京(きょう)"


@pytest.mark.parametrize(
    "wrapper", ["{}", "<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt>", "<w:customXml>{}</w:customXml>"]
)
def test_tables_inside_a_paragraph_keep_their_position_and_parent_cell(wrapper):
    names, copper = (
        [paragraph(text) for text in row] for row in (("Metal", "2023", "2024"), ("Copper", "17", "19"))
    )
    part = paragraph(run("Before") + wrapper.format(table(names, copper)) + run("After"))
    doc = read(word(part), include_table_cells=True)
    assert doc.content.index("Before") < doc.content.index("Copper") < doc.content.index("After")
    assert doc.tables[0]["cells"][4]["text"] == "17"
    doc = read(word(table([paragraph("Other"), part])), include_table_cells=True)
    assert doc.content.count("Copper") == 1
    assert doc.tables[1]["parent_cell"] == {"table_index": 0, "row": 1, "column": 2}
    box = f"<w:r><w:pict><w:txbxContent>{part}</w:txbxContent></w:pict></w:r>"
    doc = read(word(paragraph(box)))
    assert doc.content.count("Copper") == 1
    assert doc.content.index("Before") < doc.content.index("Copper") < doc.content.index("After")


def test_tables_in_deleted_text_stay_out_and_reopening_a_paragraph_is_bounded():
    inner = table([paragraph("Old")])
    doc = read(word(paragraph(f"<w:del>{inner}</w:del>" + run("Retained"))))
    assert doc.content == "Retained" and not doc.tables
    data = word(paragraph(inner * 8))
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        size = sum(item.file_size for item in z.infolist())
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        read(data, max_archive_bytes=size + 8)


def test_word_uses_just_one_textual_compatibility_branch():
    def either(requires, preferred, fallback):
        return (
            '<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:f="urn:future">'
            f'<mc:Choice Requires="{requires}">{preferred}</mc:Choice>'
            f"<mc:Fallback>{fallback}</mc:Fallback></mc:AlternateContent>"
        )

    body = paragraph(either("w", run("Here"), run("duplicate")))
    body += either("w f", paragraph("unknown"), paragraph("There"))
    body += table([paragraph("<w:r>" + either("f", "<w:t>skip</w:t>", "<w:t>Cell</w:t>") + "</w:r>")])
    doc = read(word(body))
    assert doc.content.startswith("Here\n\nThere") and "Cell" in doc.content
    assert all(w not in doc.content for w in ("duplicate", "unknown", "skip"))


OUTLINE = (level(0, "%1."), level(1, "%1.%2"), level(2, "(%3)", "lowerLetter"))
RESTART = '<w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride>'


def test_numbers_follow_the_template_of_the_list():
    items = [
        ("Scope", 0),
        ("Purpose", 1),
        ("Limits", 1),
        ("first", 2),
        ("second", 2),
        ("Terms", 0),
        ("Words", 1),
    ]
    body = "".join(listed(*item) for item in items)
    body += paragraph("Between") + listed("Goes on", 0, 2) + listed("Begins again", 0, 3)
    doc = read(word(body, numbering=numbering(*OUTLINE, lists=("", "", RESTART))))
    lines = [line.strip().removeprefix("- ") for line in doc.content.splitlines() if line]
    assert lines == [
        "1. Scope",
        "1.1 Purpose",
        "1.2 Limits",
        "(a) first",
        "(b) second",
        "2. Terms",
        "2.1 Words",
        "Between",
        "3. Goes on",
        # Without the backslash a viewer would show it as 4.
        r"1\. Begins again",
    ]


def test_styles_number_their_headings():
    link = '<w:pStyle w:val="{}"/>'
    levels = [
        level(0, "第%1條", "taiwaneseCountingThousand", more=link.format("Article")),
        level(1, "%1.%2", more="<w:isLgl/>" + link.format("Clause")),
        level(2, "%3", "upperRoman", 4, '<w:lvlRestart w:val="0"/><w:suff w:val="nothing"/>'),
    ]
    outline = '<w:outlineLvl w:val="{}"/>'
    styles = (
        f'<w:style w:type="paragraph" w:styleId="Article"><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr>'
        f'{outline.format(0)}</w:pPr></w:style><w:style w:type="paragraph" w:styleId="Clause">'
        f'<w:basedOn w:val="Article"/><w:pPr>{outline.format(1)}</w:pPr></w:style>'
    )
    parts = [
        ("Article", "Delivery"),
        ("Clause", "Place"),
        ("Clause", "Time"),
        ("Article", "Payment"),
        ("Clause", "Due"),
    ]
    body = "".join(paragraph(text, link.format(style)) for style, text in parts)
    body += listed("、never restarts", 2) + paragraph(
        "Plain", link.format("Article") + '<w:numPr><w:numId w:val="0"/></w:numPr>'
    )
    body += listed("Last", 0) + listed("、goes on", 2)
    doc = read(word(body, numbering=numbering(*levels), styles=styles))
    for text in (
        "第一條 Delivery",
        "1.1 Place",
        "1.2 Time",
        "第二條 Payment",
        "2.1 Due",
        "IV、never restarts",
        "第三條 Last",
        "V、goes on",
    ):
        assert text in doc.content, text
    assert "\n\n# Plain" in doc.content
    headings = [block_text(doc, b) for b in doc.blocks if b["kind"] == "heading"]
    assert headings[:2] == ["# 第一條 Delivery", "## 1.1 Place"]


def text_box(*paragraphs):
    inside = "".join(paragraph(text) for text in paragraphs)
    return f"<w:r><w:pict><w:txbxContent>{inside}</w:txbxContent></w:pict></w:r>"


def test_a_text_box_in_a_list_item_follows_the_item():
    levels = [level(0, "%1."), level(1, "%2)", "lowerLetter")]
    box = text_box("Lieferung bis Freitag", "Abholung am Lager")
    style = (
        '<w:style w:type="paragraph" w:styleId="Punkte"><w:pPr><w:numPr><w:ilvl w:val="1"/>'
        '<w:numId w:val="1"/></w:numPr></w:pPr></w:style>'
    )
    body = (
        listed("Erste Aufgabe")
        + listed(run("Zweite Aufgabe") + box)
        + paragraph(run("Unterpunkt") + text_box("Kasten im Unterpunkt"), '<w:pStyle w:val="Punkte"/>')
        + listed("Dritte Aufgabe")
        + f"<w:tbl><w:tr><w:tc>{listed(run('In der Zelle') + text_box('Zellkasten'))}</w:tc></w:tr></w:tbl>"
    )
    text = read(word(body, numbering=numbering(*levels), styles=style)).content
    order = [
        "1. Erste Aufgabe",
        "2. Zweite Aufgabe",
        "Lieferung bis Freitag",
        "Abholung am Lager",
        "a) Unterpunkt",
        "Kasten im Unterpunkt",
        "3. Dritte Aufgabe",
        "In der Zelle",
        "Zellkasten",
    ]
    for part in order:
        assert text.count(part) == 1, part
    assert [text.index(part) for part in order] == sorted(text.index(part) for part in order)


def test_text_boxes_outside_lists_stay_where_they_were():
    levels = [level(0, "%1.")]
    plain = paragraph(run("Gewöhnlicher Absatz") + text_box("Randnotiz"))
    # A paragraph whose own list 0 ends the list of its style is in no list.
    ended = paragraph(
        run("Ohne Liste") + text_box("Freier Kasten"), '<w:numPr><w:numId w:val="0"/></w:numPr>'
    )
    # A hidden run keeps its text box hidden.
    hidden = text_box("Versteckter Kasten").replace("<w:r>", "<w:r><w:rPr><w:vanish/></w:rPr>", 1)
    quiet = listed(run("Sichtbarer Punkt") + hidden)
    text = read(word(plain + ended + quiet, numbering=numbering(*levels))).content
    assert text.index("Gewöhnlicher Absatz") < text.index("Randnotiz")
    assert text.count("Randnotiz") == 1 and text.count("Freier Kasten") == 1
    assert "1. Sichtbarer Punkt" in text and "Versteckter Kasten" not in text
    # Damaged markup is read as before.
    broken = word(listed(run("Kaputt") + text_box("Kasten")) + "<w:p><w:r>")
    try:
        read(broken)
    except doctwill.DocumentError:
        pass


@pytest.mark.parametrize(
    "inside", ["", '<w:type w:val="nextPage"/><w:sectPrChange w:id="1"><w:sectPr/></w:sectPrChange>']
)
def test_a_text_box_in_the_last_list_item_of_a_section_stays_in_the_section(inside):
    end = f"<w:sectPr>{inside}</w:sectPr>" if inside else '<w:sectPr w:rsidR="00FC693F"/>'
    numbers = '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>'
    body = listed("Erster Punkt")
    body += paragraph(run("Letzter Punkt") + text_box("Kasten", "Noch ein Absatz"), numbers + end)
    # Where the item holds nothing but the box, too.
    body += paragraph(text_box("Allein"), numbers + end) + paragraph("Nächster Abschnitt")
    doc = read(word(body, numbering=numbering(level(0, "%1."))))
    order = [
        "1. Erster Punkt",
        "2. Letzter Punkt",
        "Kasten",
        "Noch ein Absatz",
        "Allein",
        "Nächster Abschnitt",
    ]
    assert [doc.content.count(part) for part in order] == [1] * len(order), doc.content
    assert [doc.content.index(part) for part in order] == sorted(doc.content.index(part) for part in order)


def test_a_label_without_suffix_keeps_the_space_of_its_own_text():
    nothing = '<w:suff w:val="nothing"/>'
    levels = [
        level(0, "Teil %1:", more=nothing),
        level(1, " %1.%2 ", more=nothing),
        level(2, "(%3)", more=nothing),
    ]
    body = listed("Allgemeines", 0) + listed("Gleichzeitig laufende Arbeiten", 1) + listed("erstens", 2)
    doc = read(word(body, numbering=numbering(*levels)))
    assert "1.1 Gleichzeitig laufende Arbeiten" in doc.content
    # Without a space of its own the label stays joined, as Word shows it.
    assert "Teil 1:Allgemeines" in doc.content
    assert "(1)erstens" in doc.content


def test_text_that_does_not_show_has_no_number():
    gone = '<w:rPr><w:del w:id="1" w:author="a"/></w:rPr>'
    unseen = "<w:rPr><w:vanish/></w:rPr>"
    body = listed("One") + listed(run("deleted").replace("w:t", "w:delText"), more=gone)
    body += listed(run("hidden", "<w:vanish/>"), more=unseen) + listed(run("Two"), more=unseen)
    row = f'<w:tr><w:trPr><w:del w:id="2" w:author="a"/></w:trPr><w:tc>{listed("row")}</w:tc></w:tr>'
    body += f"<w:tbl>{row}</w:tbl>" + paragraph("Between") + listed("Three")
    doc = read(word(body, numbering=numbering(level(0, "%1)"))))
    for text in ("1) One", "2) Two", "3) Three"):
        assert text in doc.content
    assert "hidden" not in doc.content and "deleted" not in doc.content


def test_items_that_word_does_not_show_take_no_line_and_no_number():
    gone = '<w:rPr><w:del w:id="1" w:author="a"/></w:rPr>'
    unseen = "<w:rPr><w:vanish/></w:rPr>"
    deleted = run("deleted clause").replace("w:t", "w:delText")
    hidden = run("hidden item", "<w:vanish/>")

    def lines(body):
        content = read(word(body, numbering=numbering(level(0, "%1.")))).content
        return [line.strip() for line in content.splitlines() if line.strip()]

    # A redline deletes an item, its text and its mark, or hides one.
    assert lines(listed("one") + listed(deleted, more=gone) + listed("two") + listed("three")) == [
        "1. one",
        "2. two",
        "3. three",
    ]
    assert lines(listed("one") + listed(hidden, more=unseen) + listed("two")) == ["1. one", "2. two"]
    # Without its mark a paragraph runs into the next one, as Word shows it.
    assert lines(listed("one", more=gone) + listed("two") + listed("three")) == ["1. onetwo", "2. three"]
    assert lines(paragraph("first ", gone) + paragraph("second")) == ["first second"]
    # Marks that only stand between paragraphs go along, and a hidden mark
    # before text that shows keeps its paragraph.
    mark = '<w:bookmarkStart w:id="0" w:name="a"/><w:bookmarkEnd w:id="0"/>'
    assert lines(listed("one", more=gone) + mark + listed("two") + listed("run in", more=unseen)) == [
        "1. onetwo",
        "2. run in",
    ]
    # Nothing follows to take the rest in: an item without text leaves nothing.
    content = lines(listed("one") + listed(deleted, more=gone) + table([paragraph("cell")]) + listed("two"))
    assert content[0] == "1. one" and content[-1] == "2. two" and "2." not in content


def test_cells_show_numbers_but_keep_typed_values():
    levels = [level(0, "%1."), level(1, "•", "bullet")]
    body = table(
        [listed(""), paragraph("Pump") + listed("-42")],
        [listed(""), listed("loose", 1) + listed("17", 0)],
    )
    doc = read(word(body, numbering=numbering(*levels)), include_table_cells=True)
    values = {(c["row"], c["column"]): c["text"] for c in doc.tables[0]["cells"]}
    assert values == {(1, 1): "1.", (1, 2): "Pump\n-42", (2, 1): "3.", (2, 2): "loose\n17"}
    assert "| 1. | Pump<br>2. -42 |" in doc.content
    assert "| 3. | - loose<br>4. 17 |" in doc.content


def test_damaged_numbering_leaves_the_text():
    body = listed("Alpha") + listed("Beta")
    for text in ("<w:abstractNum>", "", '<w:num w:numId="1"><w:abstractNumId w:val="9"/></w:num>'):
        doc = read(word(body, numbering=text))
        assert "Alpha" in doc.content and "Beta" in doc.content


def test_numbers_count_against_the_archive_limit():
    data = word(listed("a") * 500, numbering=numbering(level(0, "%1 " + "x" * 200)))
    size = sum(info.file_size for info in zipfile.ZipFile(io.BytesIO(data)).infolist())
    assert "500 xxx" in read(data).content
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        read(data, max_archive_bytes=size + 50_000)


def test_paragraph_properties_without_end_take_linear_time():
    unseen = listed("", more="<w:rPr><w:vanish/></w:rPr>")
    many = unseen[unseen.index("<w:pPr>") : unseen.index("<w:r>")] * 40_000
    doc = read(word(f"<w:p>{many}{run('end')}</w:p>" + listed("a"), numbering=numbering(level(0, "%1."))))
    assert "end" in doc.content


def test_notes_take_the_number_the_reader_sees():
    note = '<w:r><w:{}Reference w:id="{}"/></w:r>'.format
    body = paragraph(run("Intake") + note("footnote", 5) + run(" and output") + note("endnote", 2))
    body += table([paragraph(run("Limit") + note("footnote", 3)), paragraph("80")])
    body += paragraph(run("Again") + note("footnote", 5) + '<w:r><w:commentReference w:id="2"/></w:r>')
    text = '<w:{0} w:id="{1}"{2}>{3}</w:{0}>'.format
    doc = read(
        word(
            body,
            footnotes=text("footnote", 3, "", paragraph("per day"))
            + text("footnote", 5, "", paragraph("net")),
            endnotes=text("endnote", 2, "", paragraph("source")),
            comments=text("comment", 2, ' w:author="Reviewer"', paragraph("check this")),
        ),
        include_table_cells=True,
    )
    assert "Intake[^1] and output[^i]" in doc.content and "Again[^1]" in doc.content
    assert "| Limit[^2] | 80 |" in doc.content
    for line in ("[^1]: net", "[^2]: per day", "[^i]: source"):
        assert line in doc.content.splitlines()
    assert doc.content.count("[^i]:") == 1 and "Reviewer" in doc.content and "check this" in doc.content
    assert doc.tables[0]["cells"][0]["text"] == "Limit"


NOTE = '<w:{0} w:id="{1}"{2}>{3}</w:{0}>'.format


def test_footnotes_and_comments_follow_the_text_that_refers_to_them(tmp_path):
    """Word shows a footnote on the page of its mark and a comment beside its words. At the end of the
    document they would stand under the last heading, in a passage without the text that they are about."""
    title = '<w:style w:type="paragraph" w:styleId="H"><w:name w:val="heading 1"/></w:style>'
    head = '<w:pStyle w:val="H"/>'
    data = word(
        paragraph("Prices", head)
        + paragraph(run("Forty euros") + reference("footnote", 1) + run(" each.") + reference("comment", 1))
        + paragraph("Dates", head)
        + paragraph(run("Due on Monday.") + reference("endnote", 1) + reference("comment", 2))
        + paragraph(run("Paid later.") + reference("footnote", 1) + reference("footnote", 2))
        + paragraph("Last chapter", head)
        + paragraph("Final words."),
        styles=title,
        footnotes=NOTE("footnote", 1, "", paragraph("Without tax."))
        + NOTE("footnote", 2, "", paragraph("In cash.") + paragraph("Or by card.")),
        endnotes=NOTE("endnote", 1, "", paragraph("A bank holiday.")),
        comments=NOTE("comment", 1, ' w:author="Ada"', paragraph("Check forty."))
        + NOTE("comment", 2, ' w:author="Bob"', paragraph("Check Monday.")),
    )
    doc = read(data)
    assert [block_text(doc, block) for block in doc.blocks] == [
        "# Prices",
        "Forty euros[^1] each.",
        "[^1]: Without tax.",
        "**Comment (Ada):** Check forty.",
        "# Dates",
        "Due on Monday.[^i]",
        "**Comment (Bob):** Check Monday.",
        "Paid later.[^1][^2]",
        "[^2]: In cash.  \n    Or by card.",
        "# Last chapter",
        "Final words.",
        "[^i]: A bank holiday.",
    ]
    assert [b["source"]["element"] for b in doc.blocks[:11]] == list(range(1, 12))
    file = tmp_path / "notes.docx"
    file.write_bytes(data)
    (result,) = doctwill.ingest(file, chunk_size=60)
    prices = next(c["text"] for c in result.chunks if "Forty euros" in c["text"])
    assert "Without tax." in prices and "Check forty." in prices and "Check Monday." not in prices
    texts = "\n".join(c["text"] for c in result.chunks)
    assert texts.index("Check Monday.") < texts.index("Last chapter") < texts.index("Final words.")


def test_a_table_and_a_list_stay_inside_their_note():
    """Markdown ends a note at a line that is not indented, so a table of which only the first row was
    indented was no table any more."""
    look = numbering(level(0, "%1."), level(1, "%2."))
    broken = "<w:p><w:r><w:t>Over</w:t><w:br/><w:t>under.</w:t></w:r></w:p>"
    notes = (
        paragraph("By size:") + table(map(paragraph, "AB"), map(paragraph, "CD")) + paragraph("Without tax."),
        listed("One") + listed("Deeper", 1) + listed("Two") + broken,
    )
    notes = "".join(NOTE("footnote", i, "", note) for i, note in enumerate(notes, 1))
    body = paragraph(run("Prices.") + reference("footnote", 1) + reference("footnote", 2))
    doc = read(word(body, numbering=look, footnotes=notes))
    assert doc.content.split("\n\n", 1)[1] == (
        "[^1]: By size:\n\n    | A | B |\n    | --- | --- |\n    | C | D |\n\n    Without tax.\n\n"
        "[^2]: 1. One\n       1. Deeper\n    2. Two\n\n    Over  \n    under."
    )


def test_notes_of_lists_and_tables_keep_to_their_item_and_table():
    look = numbering(level(0, "%1."), level(1, "%2)", "lowerLetter"))
    notes = "".join(NOTE("footnote", i, "", paragraph(f"Note {i}.")) for i in range(1, 8))
    comments = "".join(NOTE("comment", i, "", paragraph(f"Remark {i}.")) for i in range(1, 3))
    nut = paragraph(run("Nut") + reference("footnote", 5))
    body = (
        listed(run("Cut") + reference("footnote", 1))
        + listed(run("Sew") + reference("comment", 1), 1)
        + listed(run("Iron") + reference("footnote", 2), 1)
        + listed("Pack")
        # A single entry with a label is a paragraph of its own.
        + paragraph("Between")
        + listed(run("Ship") + reference("footnote", 3))
        + paragraph(run("Table 1: Sizes") + reference("footnote", 4))
        + paragraph("")
        + table([nut, paragraph(run("4") + reference("comment", 2))])
        + paragraph("After it.")
        + table([paragraph(run("Bolt") + reference("footnote", 6)), paragraph("7")])
        + paragraph("Table 2: Masses")
        + paragraph(run("End") + reference("footnote", 7))
    )
    doc = read(word(body, numbering=look, footnotes=notes, comments=comments))
    assert [block_text(doc, block) for block in doc.blocks] == [
        (
            "1. Cut[^1]\n   [^1]: Note 1.\n   - a) Sew\n     **Comment:** Remark 1.\n"
            "   - b) Iron[^2]\n     [^2]: Note 2.\n2. Pack"
        ),
        "Between",
        "3. Ship[^3]",
        "[^3]: Note 3.",
        "Table 1: Sizes[^4]",
        "| Nut[^5] | 4 |\n| --- | --- |",
        "[^4]: Note 4.",
        "[^5]: Note 5.",
        "**Comment:** Remark 2.",
        "After it.",
        "| Bolt[^6] | 7 |\n| --- | --- |",
        "Table 2: Masses",
        "[^6]: Note 6.",
        "End[^7]",
        "[^7]: Note 7.",
    ]


def test_notes_and_comments_that_word_does_not_show_are_withheld_and_counted(tmp_path):
    """Files keep notes and comments after the text that referred to them is gone, or with text that is
    deleted or hidden. Word shows none of them. Every word that must not come out contains LEAK."""
    hide = "<w:vanish/>"
    quiet = f'<w:style w:type="paragraph" w:styleId="Quiet"><w:rPr>{hide}</w:rPr></w:style>'

    def mark(kind, number, look=""):
        return f'<w:r><w:rPr>{look}</w:rPr><w:{kind}Reference w:id="{number}"/></w:r>'

    def about(number, words, look=""):
        begin, end = (f'<w:commentRange{side} w:id="{number}"/>' for side in ("Start", "End"))
        return begin + words + end + mark("comment", number, look)

    def deleted(content):
        return f'<w:del w:id="90" w:author="a" w:date="2024-01-01T00:00:00Z">{content}</w:del>'

    # Word 97 hides the mark of every comment, and shows the comment.
    mark97 = '<w:rStyle w:val="Mark"/>' + hide
    row = '<w:tr><w:trPr>{}</w:trPr><w:tc><w:tcPr><w:tcW w:w="900" w:type="dxa"/></w:tcPr>{}</w:tc></w:tr>'.format
    body = (
        paragraph(run("Shown") + mark("footnote", 1) + mark("footnote", 2, hide) + mark("endnote", 1))
        + paragraph(run("Again") + mark("footnote", 5, hide) + mark("footnote", 5))
        + paragraph(run("Cut") + deleted(mark("footnote", 4) + mark("comment", 4)))
        + paragraph(about(1, run("old"), mark97) + about(2, run("LEAKwords", hide)) + run(" end"))
        + paragraph(about(7, run("LEAKstyle")), '<w:pStyle w:val="Quiet"/>')
        + "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/></w:tblGrid>"
        + row("", paragraph("Row"))
        + row('<w:del w:id="91" w:author="a"/>', paragraph(about(8, run("LEAKrow"))))
        + "</w:tbl>"
        + paragraph("Last.")
    )
    inside = {1: "SEENnote", 2: "LEAKhidden", 3: "LEAKalone", 4: "LEAKgone", 5: "SEENtwice"}
    remarks = {
        1: "SEENold",
        2: "LEAKon",
        3: "LEAKalone",
        4: "LEAKgone",
        5: "SEENin",
        6: "LEAKin",
        7: "LEAKon",
        8: "LEAKgone",
        9: "LEAKgone",
    }
    more = {1: about(5, run(" with")) + deleted(mark("comment", 9)), 3: about(6, run(" with"))}
    data = word(
        body,
        styles=quiet,
        footnotes="".join(
            NOTE("footnote", i, "", paragraph(run(text) + more.get(i, ""))) for i, text in inside.items()
        ),
        # An empty one that nothing refers to hides nothing.
        endnotes="".join(
            NOTE("endnote", i, "", paragraph(text)) for i, text in ((1, "SEENend"), (2, "LEAKend"), (3, " "))
        ),
        comments="".join(NOTE("comment", i, "", paragraph(text)) for i, text in remarks.items()),
    )
    doc = read(data)
    assert "Cut\n\nold end\n\n**Comment:** SEENold\n\n" in doc.content
    assert "[^1]: SEENnote with\n\n**Comment:** SEENin\n\n" in doc.content
    # Text that the document deletes is not hidden, nor are its notes.
    assert doc.metadata["hidden_content"] == {"text": 2, "notes": 3, "comments": 5}
    file = tmp_path / "notes.docx"
    file.write_bytes(data)
    (result,) = doctwill.ingest(file)
    passages = "\n".join(chunk["text"] for chunk in result.chunks)
    units = "\n".join(text for text, _ in result.records())
    for view in (doc.content, passages, units):
        assert "LEAK" not in view
        assert all(word in view for word in ("SEENnote", "SEENtwice", "SEENend", "SEENold", "SEENin"))


def test_the_mark_of_a_comment_outlives_an_equation_and_a_paragraph_that_is_gone():
    def symbol(text, look="", more=""):
        return f"<m:r>{f'<w:rPr>{look}</w:rPr>' if look else ''}{f'<m:t>{text}</m:t>' if text else ''}{more}</m:r>"

    def equation(*runs):
        math = 'xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"'
        return f"<m:oMath {math}>{''.join(runs)}</m:oMath>"

    def mark(number):
        return f'<w:commentReference w:id="{number}"/>'

    hide = "<w:vanish/>"
    gone = '<w:pPr><w:rPr><w:del w:id="90" w:author="a"/></w:rPr></w:pPr>'
    cut = '<w:del w:id="91" w:author="a"><w:r><w:delText>LEAK</w:delText></w:r></w:del>'
    body = (
        # Word writes the mark of a comment on an equation into the equation.
        paragraph(run("Let ") + equation(symbol("a=b"), symbol("", "", mark(1))) + run(" hold."))
        + paragraph(run("Then ") + equation(symbol("c"), symbol("LEAK", hide), symbol("", hide, mark(2))))
        # What is left of a deleted paragraph stands in the next one, or alone at the end.
        + f"<w:p>{gone}{reference('comment', 3)}{cut}</w:p>"
        + paragraph("After it.")
        + f"<w:p>{gone}{reference('comment', 4)}{cut}</w:p><w:p/>"
    )
    words = {1: "Always?", 2: "LEAK", 3: "Why?", 4: "And this?"}
    doc = read(word(body, comments="".join(NOTE("comment", i, "", paragraph(t)) for i, t in words.items())))
    assert doc.content.split("\n\n") == [
        "Let a=b hold.",
        "**Comment:** Always?",
        "Then c",
        "After it.",
        "**Comment:** Why?",
        "**Comment:** And this?",
    ]
    assert doc.metadata["hidden_content"]["comments"] == 1


def test_a_note_stays_where_the_ids_of_a_file_do_not_fit_together():
    # The text refers to a note that is not there, so the one that nothing refers to can be the one it means.
    note = NOTE("footnote", 40, "", paragraph("Without tax."))
    doc = read(word(paragraph(run("Forty euros") + reference("footnote", 4)), footnotes=note))
    assert doc.content.endswith("]: Without tax.") and "hidden_content" not in doc.metadata


def notes_of(body, settings="", footnotes=(), endnotes=()):
    """The lines of a document with the given notes, as (id, text) pairs."""
    note = '<w:{0} w:id="{1}"><w:p><w:r><w:{0}Ref/></w:r>{2}</w:p></w:{0}>'.format
    parts = {
        "footnotes": "".join(note("footnote", i, run(" " + text)) for i, text in footnotes),
        "endnotes": "".join(note("endnote", i, run(" " + text)) for i, text in endnotes),
    }
    content = read(word(body, settings=settings, **parts)).content
    return [line.strip() for line in content.splitlines() if line.strip()]


def reference(kind, number, custom=""):
    follows = ' w:customMarkFollows="1"' if custom else ""
    mark = f"<w:t>{custom}</w:t>" if custom else ""
    return f'<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:{kind}Reference{follows} w:id="{number}"/>{mark}</w:r>'


def test_notes_show_the_marks_that_the_document_sets():
    settings = (
        '<w:footnotePr><w:numFmt w:val="lowerRoman"/></w:footnotePr>'
        '<w:endnotePr><w:numFmt w:val="decimal"/><w:numStart w:val="5"/></w:endnotePr>'
    )
    body = paragraph(
        run("Claim A")
        + reference("endnote", 1)
        + run(" and claim B")
        + reference("endnote", 2)
        + run(". See")
        + reference("footnote", 1)
        + run(".")
    )
    lines = notes_of(body, settings, footnotes=[(1, "A footnote.")], endnotes=[(1, "One."), (2, "Two.")])
    assert lines[0] == "Claim A[^5] and claim B[^6]. See[^i]."
    assert {"[^i]: A footnote.", "[^5]: One.", "[^6]: Two."} <= set(lines)

    # A custom mark takes the place of the number and takes no number.
    body = paragraph(run("Text") + reference("footnote", 1, "*") + run(" next") + reference("footnote", 2))
    lines = notes_of(body, footnotes=[(1, "custom star note"), (2, "numbered note")])
    assert lines[0] == "Text[^*] next[^1]"
    assert "[^1]: numbered note" in lines and any(line.startswith("[^*]:") for line in lines)

    # The mark can be a sign of a symbol font. The text after it stays text, also when the sign
    # is blank or missing.
    sign = '<w:sym w:font="Symbol" w:char="F0A7"/>'
    for mark in (sign, sign.replace("/>", "></w:sym>"), sign.replace("A7", "20"), ""):
        own = f'<w:r><w:footnoteReference w:customMarkFollows="1" w:id="1"/>{mark}</w:r>'
        body = paragraph(run("Text") + own + run(" goes on after it") + reference("footnote", 2))
        lines = notes_of(body, footnotes=[(1, "own mark"), (2, "numbered note")])
        if "A7" in mark:
            assert lines == ["Text[^♣] goes on after it[^1]", "[^♣]: own mark", "[^1]: numbered note"]
        assert lines[0].startswith("Text[^") and " goes on after it[^" in lines[0]


def test_signs_of_an_unknown_symbol_font_are_no_letters():
    """A font that nobody has listed draws an ornament for the code of a letter, so the letter is wrong."""
    sign = '<w:r><w:sym w:font="{}" w:char="{}"/></w:r>'
    fonts = (
        '<w:font w:name="Ornaments"><w:charset w:val="02"/></w:font>'
        '<w:font w:name="Letters"><w:charset w:val="00"/></w:font>'
    )
    body = paragraph(run("Berg") + sign.format("Ornaments", "F072") + run(" und Tal"))
    body += paragraph(
        run("Not in the table") + sign.format("Elsewhere &amp; Co", "f041").replace("/>", "></w:sym>")
    )
    body += paragraph(run("Known: ") + sign.format("Symbol", "F061") + sign.format("Wingdings", "F0FC"))
    body += paragraph(run("A font of letters: ") + sign.format("Letters", "F041"))
    body += paragraph(run("A code of its own: ") + sign.format("Ornaments", "2192"))
    # The code of a bullet in Symbol is one of its own signs here, but a blank is a blank in every font.
    body += paragraph(
        run("Two") + sign.format("Ornaments", "F020") + sign.format("Ornaments", "F0B7") + run("words")
    )
    body += table([paragraph(run("Cell") + sign.format("Ornaments", "F042")), paragraph("Crane")])
    note = f'<w:footnote w:id="1">{paragraph(run("Note") + sign.format("Ornaments", "F043"))}</w:footnote>'
    doc = read(word(body + paragraph(run("End") + reference("footnote", 1)), fontTable=fonts, footnotes=note))
    text = doc.content
    assert "Berg und Tal" in text and "Not in the table\n" in text
    assert "Known: α✓" in text and "A font of letters: A" in text and "A code of its own: →" in text
    assert "Two words" in text and "| Cell | Crane |" in text and "[^1]: Note\n" in text + "\n"
    [notice] = [said for said in doc.warnings if "symbol fonts" in said]
    assert "Elsewhere & Co, Ornaments" in notice and "Letters" not in notice


def test_a_sign_that_is_underlined_by_itself_is_less_or_equal():
    """Who has no `≤` to type underlines a `<`: `0° < θ ≤ 5°`."""
    line, link = '<w:u w:val="single"/>', '<w:hyperlink w:anchor="top">{}</w:hyperlink>'.format
    before = '<w:rPrChange w:id="1"><w:rPr><w:u w:val="single"/></w:rPr></w:rPrChange>'
    less, more, blank = run("&lt;", line), run("&gt;", line), run(" ", line)
    texts = {
        run("0° &lt; θ ") + less + run(" 5°"): "0° < θ ≤ 5°",
        more + run("60%"): "≥60%",
        run("at") + blank + run(" &gt; ", line) + blank + run("4 µg"): "at  ≥  4 µg",
        run("Both ") + less + run("2 and ") + more + run("1"): "Both ≤2 and ≥1",
        run("Below ") + less + run("-5 °C"): "Below ≤-5 °C",
        # An arrow, and a word between two signs.
        run("Go on -") + more + run(" page 7"): "Go on -> page 7",
        run("Back ") + less + run("- page 6"): "Back <- page 6",
        run("Type ") + less + run("b") + more + run(" for bold"): "Type \\<b> for bold",
        run("Type ") + less + run("i&gt; for italics"): "Type \\<i> for italics",
        # The words beside it are underlined too, or there is no line.
        run("p &lt; 5", line): "p < 5",
        run("p", line) + blank + less + run(" 5"): "p < 5",
        run("q ") + less + blank + run("5", line): "q < 5",
        run("&lt;", '<w:u w:val="none"/>') + run("6"): "<6",
        run("&lt;", before) + run("7"): "<7",
        run("&lt;&lt;", line) + run("8"): "<<8",
        # The line belongs to a link.
        link(less) + run(" 1 2 ") + link(more): "< 1 2 >",
    }
    body = "".join(map(paragraph, texts)) + table([paragraph(more + run("155.0")), paragraph("mm")])
    assert read(word(body)).content.split("\n\n") == [*texts.values(), "| ≥155.0 | mm |\n| --- | --- |"]


def test_letters_in_a_symbol_font_are_the_signs_that_word_draws():
    """`F` in the font for mathematics of WordPerfect is the µ of `5 µg`, and `m` in Symbol is a μ too."""

    def drawn(font, text, more="", names='w:ascii="{0}" w:hAnsi="{0}"'):
        fonts = f"<w:rFonts {names.format(font)}/>"
        return f"<w:r><w:rPr>{fonts}{more}</w:rPr><w:t>{text}</w:t></w:r>"

    quotes = "WP TypographicSymbols"
    greek = '<w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol"/></w:rPr>'
    lines = {
        run("5 ") + drawn("Symbol", "m") + run("g"): "5 μg",
        run("6 ") + drawn("WP MathA", "F") + run("g"): "6 µg",
        drawn(quotes, "A") + run("NHTSA") + drawn(quotes, "=") + run("s") + drawn(quotes, "@"): "“NHTSA’s”",
        drawn("Wingdings", "n o") + run(" Hall"): "◼ 🞏 Hall",
        run("Below ") + drawn("WP MathA", "# 7 &lt; 8").replace(" 7 &lt; 8", ""): "Below ≤",
        '<w:r><w:sym w:font="Monotype Sorts" w:char="F072"/></w:r>' + run(" No"): "❒ No",
        drawn(quotes, "\uf041") + run("Code") + drawn(quotes, "\uf040"): "“Code”",
        # The text goes on after a tab, and the change of another property says nothing of the font.
        run("Bold ")
        + drawn("Symbol", "a</w:t><w:tab/><w:t>b", "<w:rPrChange><w:rPr><w:b/></w:rPr></w:rPrChange>"): (
            "Bold α\tβ"
        ),
        run("Google ") + drawn("Symbol", "a", '<w:rtl w:val="0"/>'): "Google α",
        run("Sign ") + drawn("Symbol", "&lt; &amp;"): "Sign < &",
        run("Other name ") + '<w:r><w:sym w:font="SymbolMT" w:char="F061"/></w:r>': "Other name α",
        # These are letters: of a font of letters, of the theme, of Arabic, and from before a change.
        run("A ") + drawn("Symbola", "m"): "A m",
        run("B ") + drawn("Symbol", "m", names='w:asciiTheme="minorHAnsi" w:ascii="{0}"'): "B m",
        run("C ") + drawn("Symbol", "m", "<w:rtl/>"): "C m",
        run("D ") + drawn("Arial", "m", f"<w:rPrChange>{greek}</w:rPrChange>"): "D m",
        f"<w:pPr>{greek}</w:pPr>" + run("E m"): "E m",
        run("F ") + drawn("Symbol", "é", names='w:ascii="{0}"'): "F é",
    }
    cells = [paragraph(run("Dose") + drawn("Symbol", "m")), paragraph("Day")]
    body = "".join(map(paragraph, lines)) + table(cells)
    doc = read(word(body))
    assert doc.content.split("\n\n") == [*lines.values(), "| Doseμ | Day |\n| --- | --- |"]
    assert not [said for said in doc.warnings if "symbol fonts" in said]


def test_letters_in_a_font_that_only_sounds_like_a_symbol_font():
    """No font is called Wingdings2. Word takes another one, which has letters."""

    def drawn(font, text):
        return run(text, f'<w:rFonts w:ascii="{font}" w:hAnsi="{font}"/>')

    font = '<w:font w:name="{}"><w:altName w:val="Calibri"/><w:charset w:val="{}"/></w:font>'.format
    table = {"Wingdings2": "00", "SymbolMT": "00", "Wingdings3": "02", "WINGDINGS 2": "00", "Symbol": "00"}
    lines = {
        drawn("Wingdings2", "_ Wheelchair"): "_ Wheelchair",
        drawn("SymbolMT", "300 mg/m²"): "300 mg/m²",
        # A code is no letter, whatever the font.
        drawn("Wingdings2", "\uf052") + run(" Bed"): "☑ Bed",
        '<w:r><w:sym w:font="Wingdings2" w:char="F052"/></w:r>' + run(" Rail"): "☑ Rail",
        run("5 ") + drawn("SymbolPS", "m") + run(" long"): "5 m long",
        # These are symbol fonts, by their character set or by their name.
        run("Up ") + drawn("Wingdings3", "h"): "Up 🡑",
        drawn("WINGDINGS 2", "R") + run(" Mat"): "☑ Mat",
        run("6 ") + drawn("Symbol", "m") + run("g"): "6 μg",
    }
    fonts = "".join(font(*entry) for entry in table.items())
    doc = read(word("".join(map(paragraph, lines)), fontTable=fonts))
    assert doc.content.replace("\\", "").split("\n\n") == list(lines.values())


def test_notes_that_restart_keep_marks_of_their_own():
    first = run("First") + reference("footnote", 1)
    second = run("Second") + reference("footnote", 2) + run(" third") + reference("footnote", 3)
    notes = [(1, "one"), (2, "two"), (3, "three")]
    # Numbers restart in each section: the second section begins after the
    # paragraph that ends the first.
    restart = '<w:footnotePr><w:numRestart w:val="eachSect"/></w:footnotePr>'
    body = paragraph(first, "<w:sectPr/>") + paragraph(second) + "<w:sectPr/>"
    lines = notes_of(body, restart, footnotes=notes)
    assert lines == ["First[^1]", "[^1]: one", "Second[^1-2] third[^2]", "[^1-2]: two", "[^2]: three"]
    # Numbers restart on each page that the file marks.
    restart = '<w:footnotePr><w:numRestart w:val="eachPage"/></w:footnotePr>'
    page = "<w:r><w:lastRenderedPageBreak/></w:r>"
    lines = notes_of(paragraph(first) + paragraph(page + second), restart, footnotes=notes)
    assert lines == ["First[^1]", "[^1]: one", "Second[^1-2] third[^2]", "[^1-2]: two", "[^2]: three"]


@pytest.mark.parametrize(
    "content,expected",
    [
        (run("[June 2013] a_b * c ~ 5 #1 + 2"), "[June 2013] a_b * c ~ 5 #1 + 2"),
        (run("2 * 3 * 4 and **kwargs"), "2 * 3 * 4 and **kwargs"),
        (run("*not slanted* [x](y)"), r"\*not slanted\* \[x\](y)"),
        (run("&gt; 5 &lt;b&gt; 7 &lt; 8"), r"\> 5 \<b> 7 < 8"),
        (run("* * *"), r"\* * *"),
        (run("7") + run("th", '<w:vertAlign w:val="superscript"/>') + run(" day"), "7th day"),
        (run("m") + run("2", '<w:vertAlign w:val="superscript"/>'), "m<sup>2</sup>"),
        (run("7") + run("1", '<w:vertAlign w:val="superscript"/>'), "7<sup>1</sup>"),
        (run("Free", "<w:b/>") + run("zer, cold"), "Freezer, cold"),
        (run("Free ", "<w:b/>") + run("zer"), "**Free** zer"),
        (run("1.", "<w:b/>") + run("25 kg"), "1.25 kg"),
        (run("品名", "<w:b/>") + run("價格"), "**品名**價格"),
        (run("Total", "<w:b/>") + run(":", "") + run(" 5", "<w:b/>"), "**Total: 5**"),
    ],
)
def test_markup_is_written_where_it_changes_the_text(content, expected):
    assert read(word(paragraph(content))).content == expected


def test_links_name_addresses_outside_the_document():
    links = [
        ("mail", "mailto:desk@example.org"),
        ("web", "https://example.org/a(1)"),
        ("run", "javascript:alert(1)"),
    ]
    link = '<w:hyperlink r:id="{}">{}</w:hyperlink>'.format
    body = paragraph(link("mail", run("desk@example.org")) + run(", ") + link("web", run("the [old] page")))
    body += paragraph(
        link("run", run("press"))
        + run(" ")
        + '<w:hyperlink w:anchor="_Toc1">'
        + run("Part 2")
        + "</w:hyperlink>"
    )
    body += paragraph(link("web", run("https://example.org/a(1)")) + run("."))
    lines = read(word(body, links)).content.split("\n\n")
    assert lines == [
        r"desk@example.org, [the \[old\] page](https://example.org/a%281%29)",
        "press Part 2",
        "https://example.org/a(1).",
    ]


def test_a_link_inside_a_link_keeps_its_text():
    links = [("old", "https://example.org/old"), ("new", "https://example.org/new")]
    link = '<w:hyperlink r:id="{}">{}</w:hyperlink>'.format
    nested = link("old", link("new", run("Chapter 25")) + run(", table 3"))
    body = listed(run("See ") + nested) + paragraph(link("old", run("Archive")))
    lines = read(word(body, links, numbering=numbering(level(0, "%1.")))).content.split("\n\n")
    assert lines == [
        "1. See [Chapter 25](https://example.org/new), table 3",
        "[Archive](https://example.org/old)",
    ]
    # A number stands in front of a link that opens the paragraph.
    body = listed(nested)
    doc = read(word(body, links, numbering=numbering(level(0, "%1."))))
    assert doc.content == "1. [Chapter 25](https://example.org/new), table 3"


def test_a_link_inside_a_link_of_a_note_or_comment_keeps_its_text():
    link = '<w:hyperlink w:anchor="{}">{}</w:hyperlink>'.format
    nested = paragraph(link("study", link("case", run("2019 Case Study")) + run(", Beyond Clinical Care")))
    text = '<w:{0} w:id="{1}"{2}>{3}</w:{0}>'.format
    reference = '<w:r><w:{}Reference w:id="{}"/></w:r>'.format
    body = paragraph(
        run("Intake") + reference("endnote", 2) + reference("footnote", 3) + reference("comment", 4)
    )
    doc = read(
        word(
            body,
            endnotes=text("endnote", 2, "", nested),
            footnotes=text("footnote", 3, "", nested),
            comments=text("comment", 4, ' w:author="Reviewer"', nested),
        )
    )
    assert doc.content.count("2019 Case Study") == 3
    assert doc.content.count("Beyond Clinical Care") == 3


def test_comments_omit_empty_authors_and_keep_real_ones():
    comment = '<w:comment w:id="{0}"{1}>{2}</w:comment>'.format
    body = paragraph(
        run("Draft")
        + '<w:r><w:commentReference w:id="1"/></w:r>'
        + '<w:r><w:commentReference w:id="2"/></w:r>'
        + '<w:r><w:commentReference w:id="3"/></w:r>'
    )
    comments = (
        comment(1, ' w:author=""', paragraph("Unattributed note"))
        + comment(2, ' w:author="  "', paragraph("Blank author note"))
        + comment(3, ' w:author="Alice  Smith"', paragraph("Signed note"))
    )
    lines = read(word(body, comments=comments)).content.splitlines()
    assert "**Comment:** Unattributed note" in lines
    assert "**Comment:** Blank author note" in lines
    assert "**Comment (Alice Smith):** Signed note" in lines
    assert "Comment ()" not in "\n".join(lines)


def test_omml_math_preserves_operators_delimiters_and_structure():
    M = "http://schemas.openxmlformats.org/officeDocument/2006/math"

    def mr(t):
        return f"<m:r><m:t>{t}</m:t></m:r>"

    def omath(inner):
        return f'<m:oMath xmlns:m="{M}">{inner}</m:oMath>'

    nobar = (
        '<m:f><m:fPr><m:type m:val="noBar"/></m:fPr>'
        + f"<m:num>{mr('n')}</m:num><m:den>{mr('k')}</m:den></m:f>"
    )
    brackets = (
        '<m:d><m:dPr><m:begChr m:val="["/><m:sepChr m:val=";"/><m:endChr m:val="]"/></m:dPr>'
        f"<m:e>{mr('1')}</m:e><m:e>{mr('2')}</m:e></m:d>"
    )
    half = f'<m:d><m:dPr><m:begChr m:val=""/><m:endChr m:val="|"/></m:dPr><m:e>{mr("y")}</m:e></m:d>'
    sigma = (
        '<m:nary><m:naryPr><m:chr m:val="∑"/></m:naryPr>'
        f"<m:sub>{mr('i=1')}</m:sub><m:sup>{mr('n')}</m:sup><m:e>{mr('a')}</m:e></m:nary>"
    )
    lim = (
        f"<m:func><m:fName><m:limLow><m:e>{mr('lim')}</m:e><m:lim>{mr('n→∞')}</m:lim></m:limLow>"
        f"</m:fName><m:e>{mr('a')}</m:e></m:func>"
    )
    phant = f'<m:phant><m:phantPr><m:show m:val="0"/></m:phantPr><m:e>{mr("PhantomHidden")}</m:e></m:phant>'
    body = (
        paragraph(
            run("Energy ")
            + omath(mr("E=") + mr("m") + f"<m:sSup><m:e>{mr('c')}</m:e><m:sup>{mr('2')}</m:sup></m:sSup>")
        )
        + paragraph(
            omath(
                f"<m:f><m:num>{mr('x+y')}</m:num><m:den>{mr('2')}</m:den></m:f>"
                + mr(" + ")
                + f"<m:f><m:num>{mr('Alpha')}</m:num><m:den>{mr('Beta')}</m:den></m:f>"
                + mr(" + ")
                + nobar
            )
        )
        + paragraph(
            omath(
                f"<m:sSubSup><m:e>{mr('x')}</m:e><m:sub>{mr('0')}</m:sub><m:sup>{mr('n')}</m:sup></m:sSubSup>"
                + mr(" ")
                + f'<m:rad><m:radPr><m:degHide m:val="1"/></m:radPr><m:e>{mr("u")}</m:e></m:rad>'
                + mr(" ")
                + f"<m:rad><m:deg>{mr('3')}</m:deg><m:e>{mr('v')}</m:e></m:rad>"
            )
        )
        + paragraph(omath(mr("f") + f"<m:d><m:e>{mr('x')}</m:e></m:d>" + mr(" ") + brackets + mr(" ") + half))
        + paragraph(
            omath(
                sigma
                + mr(" ")
                + f"<m:nary><m:naryPr/><m:e>{mr('t')}</m:e></m:nary>"
                + mr(" ")
                + f"<m:func><m:fName>{mr('sin')}</m:fName><m:e>{mr('x')}</m:e></m:func>"
                + mr(" ")
                + lim
            )
        )
        + paragraph(
            omath(
                f"<m:m><m:mr><m:e>{mr('a')}</m:e><m:e>{mr('b')}</m:e></m:mr>"
                f"<m:mr><m:e>{mr('c')}</m:e><m:e>{mr('d')}</m:e></m:mr></m:m>"
                + phant
                + "<m:r><w:rPr><w:vanish/></w:rPr><m:t>VanishMath</m:t></m:r>"
            )
        )
    )
    lines = [ln for ln in read(word(body)).content.splitlines() if ln]
    assert lines == [
        "Energy E=mc^{2}",
        "(x+y)/2 + Alpha/Beta + (n, k)",
        "x_{0}^{n} √(u) √[3] (v)",
        "f(x) [1;2] y|",
        # A reader of Markdown would take the two lines for the marks of text in italics.
        r"∑\_{i=1}^{n} a ∫ t sin x lim\_{n→∞} a",
        "[a b] [c d]",
    ]
    assert "PhantomHidden" not in "\n".join(lines)
    assert "VanishMath" not in "\n".join(lines)


def test_mid_word_multi_style_emphasis_and_bold_scripts_stay_clean():
    body = (
        paragraph(run("j") + run("um", "<w:i/>") + run("ped", "<w:b/><w:i/>"))
        + paragraph(
            run("H", "<w:b/>")
            + run("2", '<w:b/><w:vertAlign w:val="subscript"/>')
            + run("O", "<w:b/>")
            + run(" and ")
            + run("établiss", "<w:b/>")
            + run("nts", '<w:b/><w:vertAlign w:val="superscript"/>')
            + run(" de", "<w:b/>")
        )
        + paragraph(
            '<w:hyperlink r:id="w">'
            + run("H")
            + run("2", '<w:vertAlign w:val="subscript"/>')
            + run("O")
            + "</w:hyperlink>"
        )
    )
    lines = [ln for ln in read(word(body, [("w", "https://example.org/water")])).content.splitlines() if ln]
    assert lines == [
        "jumped",
        "**H<sub>2</sub>O** and **établiss<sup>nts</sup> de**",
        "[H<sub>2</sub>O](https://example.org/water)",
    ]


def test_table_cells_keep_external_hyperlink_urls_and_plain_cell_values():
    links = [
        ("spec", "https://example.org/spec?id=7"),
        ("same", "https://example.org/direct"),
    ]
    cell1 = paragraph(
        run("See ")
        + '<w:hyperlink r:id="spec">'
        + run("Part ")
        + run("A")
        + "</w:hyperlink>"
        + run(" and ")
        + '<w:hyperlink w:anchor="Local">'
        + run("Section 2")
        + "</w:hyperlink>"
    )
    cell2 = paragraph('<w:hyperlink r:id="same">' + run("https://example.org/direct") + "</w:hyperlink>")
    doc = read(word(table([cell1, cell2]), links), include_table_cells=True)
    expected = "| See [Part A](https://example.org/spec?id=7) and Section 2 | https://example.org/direct |"
    assert expected in doc.content
    assert [c["text"] for c in doc.tables[0]["cells"]] == [
        "See Part A and Section 2",
        "https://example.org/direct",
    ]


def test_long_runs_of_markup_take_linear_time():
    plain = "&gt; " * 100_000 + "*" * 200_000
    letters = "".join(run("a", "<w:b/>" if i % 2 else "<w:i/>") for i in range(40_000))
    doc = read(word(paragraph(plain) + paragraph(letters)))
    assert doc.content.count(">") == 100_000


def test_headings_carry_no_weight_of_their_own():
    style = '<w:style w:type="paragraph" w:styleId="Big"><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>'
    big = '<w:pStyle w:val="Big"/>'
    body = paragraph(run("Key", "<w:b/>") + "<w:r><w:br/></w:r>" + run("dates", "<w:b/>"), big)
    body += paragraph(run("Only ") + run("this", "<w:b/>"), big)
    assert read(word(body, styles=style)).content == "## Key dates\n\n## Only **this**"


def test_the_end_of_a_line_inside_the_text_of_a_run_is_one_line_end():
    typed = "first&#13;second&#13;&#10;third"
    cells = [paragraph(typed), paragraph("fourth")]
    body = paragraph(typed) + paragraph(typed, '<w:outlineLvl w:val="0"/>') + table(cells)
    doc = read(word(body), include_table_cells=True)
    assert "\r" not in doc.content and doc.content.startswith("first\nsecond\nthird\n\n# first")
    assert next(line for line in doc.content.split("\n") if line.startswith("|")).count("third") == 1


def test_a_line_above_a_table_may_repeat_its_alternative_title():
    grid = table([paragraph("Town"), paragraph("Rain")], [paragraph("Mill"), paragraph("7 mm")])
    title = '<w:tblCaption w:val="Rain in May"/>'
    for told in (title, title.replace("/>", "></w:tblCaption>"), title.replace("May", "June")):
        named = grid.replace("<w:tbl>", f"<w:tbl><w:tblPr>{told}</w:tblPr>")
        lines = read(word(paragraph("It rained.") + paragraph("Rain in May") + named)).content.split("\n\n")
        # Word shows the line and never the title.
        assert lines == ["It rained.", "Rain in May", "| Town | Rain |\n| --- | --- |\n| Mill | 7 mm |"]


def test_the_caption_style_names_a_caption_in_any_language(tmp_path):
    styles = "".join(
        f'<w:style w:type="paragraph" w:styleId="{i}"><w:name w:val="{name}"/></w:style>'
        for i, name in (("Beschriftung", "caption"), ("Abbildungsverzeichnis", "table of figures"))
    )
    caption, entry = (f'<w:pStyle w:val="{i}"/>' for i in ("Beschriftung", "Abbildungsverzeichnis"))
    rows = [[paragraph("Stadt"), paragraph("Regen in Millimetern")]]
    rows += [[paragraph(f"Ort {i}"), paragraph(f"{i} {'mm am Tag ' * 9}")] for i in range(80)]
    marked = paragraph(run("Tabelle 7: Niederschlag im Mai") + reference("footnote", 2), caption)
    note = f'<w:footnote w:id="2">{paragraph("Gemessen um sieben Uhr.")}</w:footnote>'
    body = paragraph("Figure 1 The harbour", entry) + paragraph("Es regnete viel.")
    body += marked + table(*rows) + paragraph("Im Juni blieb es trocken.")
    path = tmp_path / "regen.docx"
    path.write_bytes(word(body, styles=styles, footnotes=note))
    doc = doctwill.load(path)
    kinds = [(b["kind"], block_text(doc, b)[:30]) for b in doc.blocks if not b["kind"].startswith("table")]
    assert kinds == [
        ("text", "Figure 1 The harbour"),
        ("text", "Es regnete viel."),
        ("caption", "Tabelle 7: Niederschlag im Mai"),
        ("text", "[^1]: Gemessen um sieben Uhr."),
        ("text", "Im Juni blieb es trocken."),
    ]
    # Every part of the long table names it.
    [result] = doctwill.ingest(path, chunk_size=2048)
    parts = [chunk["text"] for chunk in result.chunks if "| Ort " in chunk["text"]]
    assert len(parts) > 1 and all("Tabelle 7: Niederschlag im Mai" in part for part in parts)


def test_a_drop_cap_stands_in_its_word():
    def cap(letters, kind, wrapper="{}"):
        frame = (
            f'<w:framePr w:dropCap="{kind}" w:lines="3" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/>'
        )
        return wrapper.format(paragraph(run(letters, '<w:position w:val="-6"/><w:sz w:val="116"/>'), frame))

    sheet = numbering(level(0, "%1."))
    number = '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>'
    deleted = f'<w:del w:id="9">{run("X").replace("w:t", "w:delText")}</w:del>'
    body = [
        cap("O", "drop") + paragraph("nce upon a time there was a mill."),
        cap("I", "margin") + paragraph("t stood by the river."),
        cap("“T", "drop") + paragraph("he wheel turns,” she said.", number),
        # Other frames stand beside the text.
        cap("Note", "none") + paragraph("The mill was sold."),
        # Nothing follows the letters, or they are gone.
        cap("Z", "drop") + table([paragraph("cell"), paragraph("beside")]),
        f'<w:p><w:pPr><w:framePr w:dropCap="drop"/></w:pPr>{deleted}</w:p>' + paragraph("Last."),
    ]
    assert read(word("".join(body), numbering=sheet)).content.split("\n\n") == [
        "Once upon a time there was a mill.",
        "It stood by the river.",
        "1. “The wheel turns,” she said.",
        "Note",
        "The mill was sold.",
        "Z",
        "| cell | beside |\n| --- | --- |",
        "Last.",
    ]


def test_the_title_of_a_word_file_is_a_heading(tmp_path):
    names = {"Titel": "Title", "Untertitel": "Subtitle", "berschrift1": "heading 1"}
    styles = "".join(
        f'<w:style w:type="paragraph" w:styleId="{i}"><w:name w:val="{name}"/><w:rPr><w:b/></w:rPr></w:style>'
        for i, name in names.items()
    )
    title, subtitle, heading = (f'<w:pStyle w:val="{i}"/>' for i in names)
    text = "The quay was measured in spring, and every bollard on it was given a number. " * 4
    body = paragraph(run("Repair of") + "<w:r><w:br/></w:r>" + run("the northern quay"), title)
    body += paragraph("For the harbour board", subtitle) + paragraph("", title)
    for part in ("Survey of the quay", "Cost of the work"):
        body += paragraph(part, heading) + paragraph(text)
    body += table([paragraph("Annex", title), paragraph("Plan")])
    path = tmp_path / "quay.docx"
    path.write_bytes(word(body, styles=styles))
    doc = doctwill.load(path)
    assert [block_text(doc, b) for b in doc.blocks if b["kind"] == "heading"] == [
        "# Repair of the northern quay",
        "# Survey of the quay",
        "# Cost of the work",
    ]
    assert "\n**For the harbour board**\n" in doc.content and "| Annex | Plan |" in doc.content
    # A passage names the document by its title and not by its first chapter.
    [result] = doctwill.ingest(path)
    titles = {packet["document"].get("title") for _, packet in result.records()}
    assert titles == {"Repair of the northern quay"}
    # A row of such paragraphs is a form in large type.
    form = [paragraph(f"{name}:", title) for name in ("Name", "School", "Address", "Phone", "Seats")]
    doc = read(word(paragraph("Seat booking", title) + paragraph(text) + "".join(form), styles=styles))
    assert [block_text(doc, b) for b in doc.blocks if b["kind"] == "heading"] == ["# Seat booking"]
    assert "\n\n**Address:**\n\n" in doc.content


def shape(text, place=None, kind="", hidden=False, paragraphs=None):
    """A text box. `place` is its left, top, width and height."""
    frame = ""
    if place:
        x, y, width, height = (v * 1000 for v in place)
        frame = f'<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{width}" cy="{height}"/></a:xfrm>'
    kind = f'<p:ph type="{kind}"/>' if kind else ""
    lines = paragraphs or "".join(f"<a:p><a:r><a:t>{t}</a:t></a:r></a:p>" for t in text.split("\n"))
    return (
        f'<p:sp><p:nvSpPr><p:cNvPr id="2" name="box" hidden="{int(hidden)}"/><p:cNvSpPr/>'
        f"<p:nvPr>{kind}</p:nvPr></p:nvSpPr><p:spPr>{frame}</p:spPr>"
        f"<p:txBody><a:bodyPr/>{lines}</p:txBody></p:sp>"
    )


def group(*shapes, hidden=False):
    return (
        f'<p:grpSp><p:nvGrpSpPr><p:cNvPr id="3" name="group" hidden="{int(hidden)}"/><p:cNvGrpSpPr/>'
        f"<p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{''.join(shapes)}</p:grpSp>"
    )


def picture(description):
    return (
        f'<p:pic><p:nvPicPr><p:cNvPr id="4" name="Picture 3" descr="{description}"/><p:cNvPicPr/><p:nvPr/>'
        '</p:nvPicPr><p:blipFill><a:blip r:embed="i"/></p:blipFill><p:spPr/></p:pic>'
    )


def deck(*slides, master=""):
    space = f'xmlns:p="{SLIDES}" xmlns:a="{DRAWING}" xmlns:r="{OFFICE}"'
    tree = (
        f"<p:{{0}} {space}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id='1' name=''/><p:cNvGrpSpPr/><p:nvPr/>"
        "</p:nvGrpSpPr><p:grpSpPr/>{1}</p:spTree></p:cSld></p:{0}>"
    ).format
    rows = [(f"s{i}", "slide", f"slides/slide{i}.xml") for i in range(1, len(slides) + 1)]
    ids = "".join(f'<p:sldId id="{255 + i}" r:id="s{i}"/>' for i in range(1, len(slides) + 1))
    parts = {
        "ppt/presentation.xml": f"<p:presentation {space}><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>"
    }
    links = {"ppt/presentation.xml": rows}
    for i, shapes in enumerate(slides, 1):
        parts[f"ppt/slides/slide{i}.xml"] = tree("sld", shapes)
        links[f"ppt/slides/slide{i}.xml"] = [
            ("l", "slideLayout", "../slideLayouts/slideLayout1.xml"),
            ("i", "image", "../media/image1.png"),
        ]
    parts["ppt/media/image1.png"] = b"\x89PNG\r\n\x1a\n"
    parts["ppt/slideLayouts/slideLayout1.xml"] = tree("sldLayout", "")
    links["ppt/slideLayouts/slideLayout1.xml"] = [("m", "slideMaster", "../slideMasters/slideMaster1.xml")]
    parts["ppt/slideMasters/slideMaster1.xml"] = tree("sldMaster", master)
    return package("ppt/presentation.xml", "presentationml.presentation", parts, links)


def slide_lines(*shapes, **options):
    return [line for line in read(deck("".join(shapes)), "a.pptx", **options).content.splitlines() if line]


def test_the_columns_of_a_slide_are_read_one_after_the_other():
    # Sorting by position would give Left, Right, 10, 20.
    left = [shape("Left", (0, 10, 40, 10)), shape("10", (0, 30, 40, 10))]
    right = [shape("Right", (60, 12, 40, 10)), shape("20", (60, 32, 40, 10))]
    assert slide_lines(*left, *right) == ["Left", "10", "Right", "20"]
    assert slide_lines(group(*right), group(*left)) == ["Left", "10", "Right", "20"]
    # A placeholder without a position of its own stays where it is.
    assert slide_lines(shape("Body", kind="body"), shape("Note", (0, 0, 40, 10))) == ["Body", "Note"]


def test_a_column_is_read_from_the_top_however_it_is_listed():
    words = ["Total", "12 %", "Pumps", "30 %", "Valves"]
    column = [shape(text, (0, 20 * i, 40, 15)) for i, text in enumerate(words)]
    assert slide_lines(*reversed(column)) == words
    assert slide_lines(*column[3:], *column[:3]) == words


def test_every_title_and_no_hidden_shape_is_text():
    lines = slide_lines(
        shape("", kind="title"),
        shape("Plan", kind="title"),
        shape("Draft", hidden=True),
        group(shape("Old"), hidden=True),
        shape("Second", kind="ctrTitle"),
    )
    assert lines == ["## Plan", "Second"]


def test_blank_entries_of_a_slide_are_not_counted():
    entry = '<a:p><a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr>{}</a:p>'.format
    text = "<a:r><a:t>{}</a:t></a:r>".format
    lines = entry(text("Open")) + entry("") + entry(text("Close"))
    assert slide_lines(shape("", paragraphs=lines)) == ["1. Open", "2. Close"]


def test_text_of_the_master_is_not_a_slide():
    fixed = shape("Internal use", (0, 0, 10, 10))
    doc = read(deck(shape("One"), shape("Two"), master=fixed), "a.pptx", location_markers=True)
    assert doc.metadata["slide_count"] == 2 and not doc.warnings
    (block,) = [b for b in doc.blocks if block_text(doc, b) == "Internal use"]
    assert block["source"] == {"type": "document"}
    assert doc.content.count("slide") == 2


def test_pictures_say_what_an_author_wrote():
    described = [
        "Pump hall, 2019",
        "Pump hall, 2019",
        "A pump&#10;&#10;Description automatically generated",
        "一張含有 文字 的圖片&#10;&#10;自動產生的描述",
        "C:\\Users\\me\\pump.png",
        "C: the third pump",
    ]
    lines = slide_lines(shape("Pumps"), *map(picture, described))
    assert lines == ["Pumps", "<!-- picture: Pump hall, 2019 -->", "<!-- picture: C: the third pump -->"]


def test_merged_cells_keep_their_lines_apart(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "a.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet()
        sheet.merge_range("A1:B1", "Unit\nprice")
        sheet.write_row("A2", ["Pump", 5])
    doc = doctwill.load(path)
    assert "Unit<br> price" in doc.content
    # Text saved by earlier versions has no space after the break.
    for saved in (doc.content, doc.content.replace("<br> ", "<br>")):
        chunks = doctwill.split_table_text(saved, max_size=400, measure=len, split_text=lambda s: [s])
        assert chunks[-1].startswith("R1C1:R1C2=Unit price\n")
    assert any(p["text"].startswith("| Unit<br>price |\n") for p in doc.passages(400))


def test_tables_nested_too_deeply_keep_their_numbers():
    body = paragraph("core") + listed("Bolt") + listed("Nut")
    for _ in range(40):
        body = table([body + paragraph("")])
    doc = read(word(listed("Parts") + body + listed("After"), numbering=numbering(level(0, "%1."))))
    places = [doc.content.index(text) for text in ("1. Parts", "core", "2. Bolt", "3. Nut", "4. After")]
    assert places == sorted(places)
    (warning,) = doc.warnings
    assert "nested more than 32 levels deep" in warning


def replaced(data, part, change):
    """The package `data` with `change` applied to the text of one part."""
    out = io.BytesIO()
    with (
        zipfile.ZipFile(io.BytesIO(data)) as source,
        zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as target,
    ):
        for item in source.infolist():
            content = source.read(item)
            target.writestr(item, change(content.decode()).encode() if item.filename == part else content)
    return out.getvalue()


def test_what_a_document_hides_is_counted_without_values():
    hidden = "<w:vanish/>"
    deleted = (
        '<w:del w:id="1" w:author="a" w:date="2024-01-01T00:00:00Z">'
        f"<w:r><w:rPr>{hidden}</w:rPr><w:delText>gone</w:delText></w:r></w:del>"
    )
    body = (
        # One stretch of hidden text in two runs
        paragraph(run("seen ") + run("secret", hidden) + run(" secret", hidden) + run(" also"))
        # A paragraph that does not show runs into the next one, which has a stretch of its own.
        + paragraph(run("secret", hidden), f"<w:rPr>{hidden}</w:rPr>")
        + paragraph(run("after") + run("secret", hidden))
        # Deleted text is not hidden.
        + paragraph(deleted + run("kept"))
    )
    doc = read(word(body))
    assert doc.metadata["hidden_content"] == {"text": 3}
    assert "secret" not in doc.content and not doc.warnings
    assert "hidden_content" not in read(word(paragraph("plain") + paragraph(deleted + run("kept")))).metadata


def test_hidden_defaults_count_runs_without_exposing_their_words():
    on = "<w:vanish/>"
    off = '<w:vanish w:val="0"/>'
    styles = f"<w:docDefaults><w:rPrDefault><w:rPr>{on}</w:rPr></w:rPrDefault></w:docDefaults>"
    styles += f'<w:style w:type="character" w:styleId="Visible"><w:rPr>{off}</w:rPr></w:style>'
    styles += f'<w:style w:type="paragraph" w:styleId="Open"><w:rPr>{off}</w:rPr></w:style>'
    body = paragraph(run("Shown ", off) + run("secret") + run(" hidden") + run("end", off))
    body += paragraph(run("also", '<w:rStyle w:val="Visible"/>') + run("secret") + run(" next", on))
    body += paragraph("open", '<w:pStyle w:val="Open"/>')
    body += table([paragraph(run("hidden") + run("cell", off))])
    doc = read(word(body, styles=styles))
    assert doc.metadata["hidden_content"] == {"text": 3}
    assert all(word in doc.content for word in ("Shown", "end", "also", "open", "cell"))
    assert "secret" not in doc.content and "hidden" not in doc.content
    plain = read(word(paragraph(run("shown", off)), styles=styles))
    assert "hidden_content" not in plain.metadata


def test_hidden_text_of_notes_and_comments_is_counted_as_in_the_body():
    hidden, off = "<w:vanish/>", '<w:vanish w:val="0"/>'
    marks = [reference(kind, 1) for kind in ("footnote", "endnote", "comment")]
    body = paragraph(run("Claim") + "".join(marks))

    def note(kind, content, more=""):
        return f'<w:{kind} w:id="1"{more}><w:p>{content}</w:p></w:{kind}>'

    def parts(look):
        return {
            "footnotes": note("footnote", run("Seen note ") + run("secret one", look) + run(" secret", look)),
            "endnotes": note("endnote", run("secret two", look) + run(" seen end")),
            "comments": note("comment", run("Seen remark") + run(" secret three", look), ' w:author="R"'),
        }

    doc = read(word(body, **parts(hidden)))
    assert all(words in doc.content for words in ("Seen note", "seen end", "Seen remark"))
    assert "secret" not in doc.content and not doc.warnings
    # One stretch in each part, as in the body.
    assert doc.metadata["hidden_content"] == {"text": 3}
    # Near miss: text whose hiding is switched off shows and is not counted.
    doc = read(word(body, **parts(off)))
    assert doc.content.count("secret") == 4 and "hidden_content" not in doc.metadata


def test_what_a_deck_hides_is_counted_without_values():
    shown = (
        shape("Shown")
        + shape("Draft", hidden=True)
        + group(shape("Old"), shape("Older", hidden=True), hidden=True)
    )
    data = deck(shown, shape("On a hidden slide") + shape("Draft", hidden=True), shape("Last"))
    data = replaced(data, "ppt/slides/slide2.xml", lambda x: x.replace("<p:sld ", '<p:sld show="0" ', 1))
    doc = read(data, "a.pptx")
    # The group counts once, and what a hidden slide holds is not counted.
    assert doc.metadata["hidden_content"] == {"slides": 1, "shapes": 2}
    assert "Draft" not in doc.content and "Old" not in doc.content and "hidden slide" not in doc.content
    assert "hidden_content" not in read(deck(shape("Shown")), "a.pptx").metadata


UNREADABLE = {
    "too large": lambda xml: xml.replace("</p:sld>", f"<!--{'A' * (5 << 20)}--></p:sld>").encode(),
    "cut off": lambda xml: xml[: xml.index("</p:spTree>")].encode(),
    "two trees": lambda xml: xml.replace("<p:spTree>", "<p:spTree></p:spTree><p:spTree>").encode(),
    "utf-16": lambda xml: ('<?xml version="1.0" encoding="UTF-16"?>' + xml).encode("utf-16"),
    "latin-1": lambda xml: ('<?xml version="1.0" encoding="ISO-8859-1"?>' + xml).encode("latin-1"),
}


@pytest.mark.parametrize("damage", sorted(UNREADABLE))
@pytest.mark.parametrize(
    "flag", ['hidden="1"', "hidden = 'true'", 'hidden="perhaps"', 'hidden="0"', 'hidden="false"']
)
def test_a_slide_that_cannot_be_followed_tells_nothing_if_it_hides_something(damage, flag):
    data = deck(shape("First"), shape("Café") + shape("Doubt", hidden=True), shape("Last"))
    out = io.BytesIO()
    with (
        zipfile.ZipFile(io.BytesIO(data)) as source,
        zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as target,
    ):
        for item in source.infolist():
            content = source.read(item)
            if item.filename == "ppt/slides/slide2.xml":
                content = UNREADABLE[damage](content.decode().replace('hidden="1"', flag))
            target.writestr(item, content)
    doc = read(out.getvalue(), "a.pptx")
    assert "First" in doc.content and "Last" in doc.content
    warned = any("slide2.xml: it hides something" in warning for warning in doc.warnings)
    if "0" in flag or "false" in flag:
        # Nothing on it is hidden: what can be read of it is told, as ever.
        assert "Café" in doc.content and "Doubt" in doc.content and not warned
        assert "hidden_content" not in doc.metadata
    elif damage in ("utf-16", "latin-1"):
        # Declared encodings get the same shape-level visibility checks as UTF-8.
        assert "Café" in doc.content and "Doubt" not in doc.content and not warned
        assert doc.metadata["hidden_content"] == {"shapes": 1}
    else:
        assert "Café" not in doc.content and "Doubt" not in doc.content and warned
        assert doc.metadata["hidden_content"] == {"slides": 1} and doc.metadata["incomplete"]


@pytest.mark.parametrize(
    "value, shows",
    [("1", True), ("true", True), ("on", True), (" TRUE ", True), ("0", False), ("false", False)]
    + [("off", False), ("FALSE", False), ("-1", None), ("no", None), ("", None)],
)
def test_a_slide_that_does_not_say_whether_it_shows_is_hidden(tmp_path, value, shows):
    data = deck(shape("First"), shape("Second", hidden=True) + shape("Doubt"), shape("Last"))
    flag = f'<p:sld show="{value}" '
    data = replaced(data, "ppt/slides/slide2.xml", lambda x: x.replace("<p:sld ", flag, 1))
    file = tmp_path / "a.pptx"
    file.write_bytes(data)
    doc = doctwill.load(file)
    # What a hidden slide holds is not counted.
    assert doc.metadata["hidden_content"] == ({"shapes": 1} if shows else {"slides": 1})
    (read,) = doctwill.ingest(file)
    graph = doctwill.read_layout(file)
    for text in (doc.content, repr([dict(chunk) for chunk in read.chunks]), repr(graph.to_dict())):
        assert "First" in text and "Last" in text and "Second" not in text
        assert ("Doubt" in text) is bool(shows)
    # Only what nobody can tell is worth a word.
    for warnings in (doc.warnings, graph.warnings):
        assert any("whether it shows" in warning for warning in warnings) is (shows is None)
    assert read.status == ("partial" if shows is None else "ok")


def test_pptx_omml_math_formats_structure_and_omits_hidden_runs():
    math_ns = "http://schemas.openxmlformats.org/officeDocument/2006/math"
    mc_ns = "http://schemas.openxmlformats.org/markup-compatibility/2006"
    a14_ns = "http://schemas.microsoft.com/office/drawing/2010/main"
    word_ns = WORD
    eq = (
        f'<mc:AlternateContent xmlns:mc="{mc_ns}" xmlns:a14="{a14_ns}">'
        '<mc:Choice Requires="a14">'
        '<p:sp><p:nvSpPr><p:cNvPr id="5" name="Eq"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>'
        "<p:txBody><a:bodyPr/><a:p><a14:m>"
        f'<m:oMathPara xmlns:m="{math_ns}" xmlns:w="{word_ns}"><m:oMath>'
        "<m:f><m:num><m:r><m:t>E</m:t></m:r></m:num>"
        "<m:den><m:sSup><m:e><m:r><m:t>c</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:den></m:f>"
        "<m:r><m:t>=</m:t></m:r>"
        "<m:rad><m:deg/><m:e><m:r><m:t>x</m:t></m:r></m:e></m:rad>"
        "<m:r><w:rPr><w:vanish/></w:rPr><m:t>SECRET</m:t></m:r>"
        "</m:oMath></m:oMathPara></a14:m></a:p></p:txBody></p:sp>"
        "</mc:Choice></mc:AlternateContent>"
    )
    doc = read(deck(eq), "math.pptx")
    assert "E/c^{2}=√(x)" in doc.content
    assert "SECRET" not in doc.content


@pytest.mark.parametrize("ext", ["doc", "xml"])
def test_wordprocessingml_2003_xml_reads_prose_tables_and_hides_vanished_text(ext):
    wml = (
        b'<?xml version="1.0" encoding="UTF-8"?>\n'
        b'<?mso-application progid="Word.Document"?>\n'
        b'<w:wordDocument xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml" '
        b'xmlns:wx="http://schemas.microsoft.com/office/word/2003/auxHint" '
        b'xmlns:o="urn:schemas-microsoft-com:office:office" '
        b'xmlns:aml="http://schemas.microsoft.com/aml/2001/core">'
        b"<o:DocumentProperties><o:Title>MetaTitleOnly</o:Title><o:Author>MetaAuthor</o:Author></o:DocumentProperties>"
        b"<w:styles>"
        b'<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>'
        b'<w:style w:type="character" w:styleId="HiddenChar"><w:rPr><w:vanish w:val="on"/></w:rPr></w:style>'
        b"</w:styles>"
        b"<w:body><wx:sect>"
        b'<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Annual Report</w:t></w:r></w:p>'
        b"<w:p>"
        b"<w:r><w:rPr><w:b/></w:rPr><w:t>Summary</w:t></w:r>"
        b"<w:r><w:t>: see </w:t></w:r>"
        b'<w:hlink w:dest="https://example.org/spec"><w:r><w:t>Spec</w:t></w:r></w:hlink>'
        b"<w:r><w:rPr><w:vanish/></w:rPr><w:t>SECRET_DIRECT</w:t></w:r>"
        b"<w:r><w:t> and </w:t></w:r>"
        b'<w:r><w:rPr><w:rStyle w:val="HiddenChar"/></w:rPr><w:t>SECRET_STYLE</w:t></w:r>'
        b'<aml:annotation aml:id="1" w:type="Word.Deletion"><w:r><w:delText>OLD_DELETED</w:delText></w:r></aml:annotation>'
        b'<aml:annotation aml:id="2" aml:author="Alice" w:type="Word.Comment">'
        b"<aml:content><w:p><w:r><w:t>Check figures</w:t></w:r></w:p></aml:content></aml:annotation>"
        b"</w:p>"
        b"<w:p><w:r><w:t>Intro before inline table</w:t></w:r>"
        b"<w:tbl><w:tr>"
        b'<w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>Quarter</w:t></w:r></w:p></w:tc>'
        b"</w:tr><w:tr>"
        b"<w:tc><w:p><w:r><w:t>Q1</w:t></w:r></w:p></w:tc>"
        b"<w:tc><w:p><w:r><w:t>120</w:t></w:r></w:p></w:tc>"
        b"</w:tr></w:tbl></w:p>"
        b'<w:sectPr><w:hdr w:type="odd"><w:p><w:r><w:t>Running Header</w:t></w:r></w:p></w:hdr>'
        b'<w:hdr w:type="even"><w:p><w:r><w:t>UnusedEvenHeader</w:t></w:r></w:p></w:hdr></w:sectPr>'
        b"</wx:sect></w:body></w:wordDocument>"
    )
    doc = doctwill.load_bytes(f"report.{ext}", wml)
    assert "# Annual Report" in doc.content
    assert "**Summary**" in doc.content
    assert "[Spec](https://example.org/spec)" in doc.content
    assert "Running Header" in doc.content
    # The comment stands below its paragraph, before the next one.
    remark = doc.content.index("**Comment (Alice):** Check figures")
    assert doc.content.index("**Summary**") < remark < doc.content.index("Intro before inline table")
    assert len(doc.tables) == 1
    assert 'colspan="2"' in doc.content and "Quarter" in doc.content
    assert "Q1" in doc.content and "120" in doc.content
    for banned in (
        "SECRET_DIRECT",
        "SECRET_STYLE",
        "OLD_DELETED",
        "UnusedEvenHeader",
        "/wordDocument/styles",
    ):
        assert banned not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 2}


def test_pptx_shape_hyperlinks_and_inline_tabs_are_preserved():
    linked_shape = (
        '<p:sp><p:nvSpPr><p:cNvPr id="5" name="Btn"><a:hlinkClick r:id="ext1"/></p:cNvPr>'
        "<p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>"
        "<p:txBody><a:bodyPr/>"
        "<a:p><a:r><a:t>Download Report</a:t></a:r></a:p>"
        '<a:p><a:r><a:rPr><a:hlinkClick r:id="ext2"/></a:rPr><a:t>Override</a:t></a:r></a:p>'
        "</p:txBody></p:sp>"
    )
    action_shape = (
        '<p:sp><p:nvSpPr><p:cNvPr id="6" name="Next">'
        '<a:hlinkClick r:id="" action="ppaction://hlinkshowjump?jump=nextslide"/></p:cNvPr>'
        "<p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>"
        "<p:txBody><a:bodyPr/><a:p><a:r><a:t>Next Slide</a:t></a:r></a:p></p:txBody></p:sp>"
    )
    tab_shape = (
        '<p:sp><p:nvSpPr><p:cNvPr id="7" name="Tabs"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>'
        "<p:txBody><a:bodyPr/>"
        "<a:p><a:r><a:t>ColLeft</a:t></a:r><a:tab/><a:r><a:t>ColRight</a:t></a:r></a:p>"
        "</p:txBody></p:sp>"
    )
    raw = deck(linked_shape + action_shape + tab_shape)
    extra_rels = (
        f'<Relationship Id="ext1" Type="{OFFICE}/hyperlink" '
        'Target="https://example.org/report" TargetMode="External"/>'
        f'<Relationship Id="ext2" Type="{OFFICE}/hyperlink" '
        'Target="https://example.org/override" TargetMode="External"/>'
    )
    raw = replaced(
        raw,
        "ppt/slides/_rels/slide1.xml.rels",
        lambda x: x.replace("</Relationships>", extra_rels + "</Relationships>"),
    )
    doc = read(raw, "links.pptx")
    assert "[Download Report](https://example.org/report)" in doc.content
    assert "[Override](https://example.org/override)" in doc.content
    assert "Next Slide" in doc.content and "ppaction" not in doc.content
    assert "ColLeftColRight" not in doc.content and "ColLeft" in doc.content and "ColRight" in doc.content


def test_docx_locked_canvas_and_drawing_canvas_text_is_extracted():
    wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
    lc = "http://schemas.openxmlformats.org/drawingml/2006/lockedCanvas"
    mc = "http://schemas.openxmlformats.org/markup-compatibility/2006"
    wps = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
    wpc = "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas"
    vml = "urn:schemas-microsoft-com:vml"
    locked = (
        f'<lc:lockedCanvas xmlns:lc="{lc}" xmlns:a="{DRAWING}">'
        '<a:nvGrpSpPr><a:cNvPr id="0" name=""/><a:cNvGrpSpPr/></a:nvGrpSpPr><a:grpSpPr/>'
        '<a:sp><a:nvSpPr><a:cNvPr id="2" name="Title"/><a:cNvSpPr/></a:nvSpPr><a:spPr/>'
        "<a:txSp><a:txBody><a:bodyPr/><a:p>"
        '<a:r><a:rPr b="1"/><a:t>ATHENA</a:t></a:r>'
        '<a:r><a:rPr><a:hlinkClick r:id="link1"/></a:rPr><a:t>Portal</a:t></a:r>'
        "</a:p></a:txBody></a:txSp></a:sp>"
        '<a:sp><a:nvSpPr><a:cNvPr id="3" name="Secret" hidden="1"/><a:cNvSpPr/></a:nvSpPr><a:spPr/>'
        "<a:txSp><a:txBody><a:bodyPr/><a:p><a:r><a:t>HIDDEN_SHAPE</a:t></a:r></a:p></a:txBody></a:txSp></a:sp>"
        '<a:grpSp><a:nvGrpSpPr><a:cNvPr id="4" name="Grp" hidden="1"/><a:cNvGrpSpPr/></a:nvGrpSpPr><a:grpSpPr/>'
        '<a:sp><a:nvSpPr><a:cNvPr id="5" name="InHiddenGrp"/><a:cNvSpPr/></a:nvSpPr><a:spPr/>'
        "<a:txSp><a:txBody><a:bodyPr/><a:p><a:r><a:t>HIDDEN_GROUP</a:t></a:r></a:p></a:txBody></a:txSp></a:sp>"
        "</a:grpSp>"
        '<a:sp><a:nvSpPr><a:cNvPr id="6" name="Sub"/><a:cNvSpPr/></a:nvSpPr><a:spPr/>'
        "<a:txSp><a:txBody><a:bodyPr/><a:p><a:r><a:t>Proyecto</a:t></a:r><a:br/><a:r><a:t>Alpha</a:t></a:r></a:p>"
        "</a:txBody></a:txSp></a:sp>"
        "</lc:lockedCanvas>"
    )
    drawing_locked = (
        f'<w:drawing><wp:inline xmlns:wp="{wp}"><wp:docPr id="10" name="Canvas"/>'
        f'<a:graphic xmlns:a="{DRAWING}"><a:graphicData uri="{lc}">{locked}</a:graphicData></a:graphic>'
        "</wp:inline></w:drawing>"
    )
    hidden_drawing = (
        f'<w:drawing><wp:inline xmlns:wp="{wp}"><wp:docPr id="11" name="HiddenCanvas" hidden="1"/>'
        f'<a:graphic xmlns:a="{DRAWING}"><a:graphicData uri="{lc}">'
        f'<lc:lockedCanvas xmlns:lc="{lc}" xmlns:a="{DRAWING}">'
        '<a:nvGrpSpPr><a:cNvPr id="0" name=""/><a:cNvGrpSpPr/></a:nvGrpSpPr><a:grpSpPr/>'
        '<a:sp><a:nvSpPr><a:cNvPr id="9" name="X"/><a:cNvSpPr/></a:nvSpPr><a:spPr/>'
        "<a:txSp><a:txBody><a:bodyPr/><a:p><a:r><a:t>HIDDEN_DRAWING</a:t></a:r></a:p></a:txBody></a:txSp></a:sp>"
        "</lc:lockedCanvas></a:graphicData></a:graphic></wp:inline></w:drawing>"
    )
    # Choice + Fallback both holding the same lockedCanvas must emit its text once.
    alt_block = (
        f'<w:p><w:r><mc:AlternateContent xmlns:mc="{mc}" xmlns:wps="{wps}" xmlns:v="{vml}">'
        f'<mc:Choice Requires="wps"><w:drawing><wp:anchor xmlns:wp="{wp}"><wp:docPr id="1" name="Box"/>'
        f'<a:graphic xmlns:a="{DRAWING}"><a:graphicData uri="{wps}">'
        f"<wps:wsp><wps:txbx><w:txbxContent><w:p><w:r>{drawing_locked}</w:r></w:p></w:txbxContent></wps:txbx></wps:wsp>"
        "</a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"
        f'<mc:Fallback><w:pict><v:shape id="Box"><v:textbox><w:txbxContent>'
        f"<w:p><w:r>{drawing_locked}</w:r></w:p>"
        "</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback>"
        "</mc:AlternateContent></w:r></w:p>"
    )
    wpc_block = (
        f'<w:p><w:r><w:drawing><wp:inline xmlns:wp="{wp}"><wp:docPr id="20" name="Wpc"/>'
        f'<a:graphic xmlns:a="{DRAWING}"><a:graphicData uri="{wpc}">'
        f'<wpc:wpc xmlns:wpc="{wpc}" xmlns:wps="{wps}">'
        "<wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>WordCanvasBox</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp>"
        "</wpc:wpc></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )
    raw = word(
        alt_block + f"<w:p><w:r>{hidden_drawing}</w:r></w:p>" + wpc_block,
        links=[("link1", "https://example.org/athena")],
    )
    doc = read(raw, "canvas.docx")
    assert doc.content.count("ATHENA") == 1
    assert "[Portal](https://example.org/athena)" in doc.content
    assert "Proyecto" in doc.content and "Alpha" in doc.content
    assert "WordCanvasBox" in doc.content
    for banned in ("HIDDEN_SHAPE", "HIDDEN_GROUP", "HIDDEN_DRAWING"):
        assert banned not in doc.content


def test_docx_resultless_eq_and_macrobutton_fields_are_extracted():
    body = (
        "<w:p><w:fldSimple w:instr='EQ \\* jc2 \\o\\ad(\\s\\up 10(とうきょう),東京)'/></w:p>"
        '<w:p><w:fldSimple w:instr="MACROBUTTON NoMacro [Document Title]"/></w:p>'
        "<w:p>"
        '<w:r><w:fldChar w:fldCharType="begin"/></w:r>'
        '<w:r><w:instrText xml:space="preserve"> EQ \\f(a + b, 2) </w:instrText></w:r>'
        '<w:r><w:fldChar w:fldCharType="end"/></w:r>'
        "</w:p>"
        "<w:p>"
        '<w:r><w:fldChar w:fldCharType="begin"/></w:r>'
        '<w:r><w:instrText xml:space="preserve"> MACROBUTTON GetDate [Alt+R for Date] </w:instrText></w:r>'
        '<w:r><w:fldChar w:fldCharType="end"/></w:r>'
        "</w:p>"
        "<w:p>"
        '<w:r><w:rPr><w:vanish/></w:rPr><w:fldChar w:fldCharType="begin"/></w:r>'
        "<w:r><w:rPr><w:vanish/></w:rPr><w:instrText>MACROBUTTON NoMacro SECRET_HIDDEN</w:instrText></w:r>"
        '<w:r><w:rPr><w:vanish/></w:rPr><w:fldChar w:fldCharType="end"/></w:r>'
        "</w:p>"
    )
    doc = read(word(body), "fields.docx")
    assert "東京(とうきょう)" in doc.content
    assert "[Document Title]" in doc.content
    assert "(a + b)/2" in doc.content
    assert "[Alt+R for Date]" in doc.content
    assert "SECRET_HIDDEN" not in doc.content


def test_docx_altchunk_mht_html_rtf_and_text_preserve_structure():
    mht = (
        "Subject: Ignored Mail Subject\r\n"
        "MIME-Version: 1.0\r\n"
        'Content-Type: multipart/related; type="text/html"; boundary="B1"\r\n'
        "\r\n"
        "--B1\r\n"
        'Content-Type: text/html; charset="utf-8"\r\n'
        "Content-Transfer-Encoding: quoted-printable\r\n"
        "\r\n"
        "<!DOCTYPE html><html><head><title>HiddenTitle</title></head><body>"
        "<p>MHT paragraph with <strong>bold</strong> text."
        '<span style=3D"display:none">MHT_HIDDEN</span></p>'
        "<table><tr><th>Item</th><th>Qty</th></tr><tr><td>Apples</td><td>42</td></tr></table>"
        "</body></html>\r\n"
        "--B1--\r\n"
    )
    html = (
        "<!DOCTYPE html><html><head><title>HtmlHeadTitle</title></head><body>"
        "<p>HTML prose <em>italic</em>.</p>"
        "<table><tr><th>ColA</th><th>ColB</th></tr><tr><td>V1</td><td>V2</td></tr></table>"
        "</body></html>"
    )
    rtf = r"{\rtf1\ansi RTF chunk prose {\v RTF_HIDDEN} end.}"
    txt = "Plain text chunk line."
    body = (
        "<w:p><w:r><w:t>BeforeAll</w:t></w:r></w:p>"
        '<w:altChunk r:id="cMht"/>'
        '<w:altChunk r:id="cHtml"/>'
        '<w:altChunk r:id="cRtf"/>'
        '<w:altChunk r:id="cTxt"/>'
        "<w:p><w:r><w:t>AfterAll</w:t></w:r></w:p>"
    )
    parts = {
        "word/document.xml": f'<w:document xmlns:w="{WORD}" xmlns:r="{OFFICE}"><w:body>{body}</w:body></w:document>',
        "word/chunk.mht": mht,
        "word/chunk.html": html,
        "word/chunk.rtf": rtf,
        "word/chunk.txt": txt,
    }
    raw = package(
        "word/document.xml",
        "wordprocessingml.document",
        parts,
        {
            "word/document.xml": [
                ("cMht", "aFChunk", "/word/chunk.mht"),
                ("cHtml", "aFChunk", "chunk.html"),
                ("cRtf", "aFChunk", "chunk.rtf"),
                ("cTxt", "aFChunk", "chunk.txt"),
            ]
        },
    )
    raw = replaced(
        raw,
        "[Content_Types].xml",
        lambda x: x.replace(
            "</Types>",
            '<Override PartName="/word/chunk.mht" ContentType="message/rfc822"/>'
            '<Override PartName="/word/chunk.html" ContentType="text/html"/>'
            '<Override PartName="/word/chunk.rtf" ContentType="application/rtf"/>'
            '<Override PartName="/word/chunk.txt" ContentType="text/plain"/>'
            "</Types>",
        ),
    )
    doc = read(raw, "altchunks.docx")
    assert "BeforeAll" in doc.content and "AfterAll" in doc.content
    assert "MHT paragraph with **bold** text." in doc.content
    assert "HTML prose *italic*." in doc.content
    assert "RTF chunk prose" in doc.content and "end." in doc.content
    assert "Plain text chunk line." in doc.content
    assert len(doc.tables) == 2
    assert "| Item | Qty |" in doc.content and "| Apples | 42 |" in doc.content
    assert "| ColA | ColB |" in doc.content and "| V1 | V2 |" in doc.content
    for banned in ("MHT_HIDDEN", "RTF_HIDDEN", "Ignored Mail Subject", "HiddenTitle", "HtmlHeadTitle"):
        assert banned not in doc.content
    assert doc.content.index("BeforeAll") < doc.content.index("MHT paragraph") < doc.content.index("AfterAll")


def test_docx_legacy_hmerge_table_cells_produce_colspan():
    tbl = (
        "<w:tbl>"
        "<w:tr>"
        '<w:tc><w:tcPr><w:hMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>SpanThree</w:t></w:r></w:p></w:tc>'
        "<w:tc><w:tcPr><w:hMerge/></w:tcPr><w:p/></w:tc>"
        '<w:tc><w:tcPr><w:hMerge w:val="continue"/></w:tcPr><w:p/></w:tc>'
        "</w:tr>"
        "<w:tr>"
        '<w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>LeftTall</w:t></w:r></w:p></w:tc>'
        '<w:tc><w:tcPr><w:hMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>RightTwo</w:t></w:r></w:p></w:tc>'
        "<w:tc><w:tcPr><w:hMerge/></w:tcPr><w:p/></w:tc>"
        "</w:tr>"
        "<w:tr>"
        "<w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc>"
        "<w:tc><w:p><w:r><w:t>Mid</w:t></w:r></w:p></w:tc>"
        "<w:tc><w:p><w:r><w:t>End</w:t></w:r></w:p></w:tc>"
        "</w:tr>"
        "</w:tbl>"
    )
    doc = read(word(tbl), "hmerge.docx")
    assert len(doc.tables) == 1
    assert 'colspan="3"' in doc.content
    assert 'colspan="2"' in doc.content
    assert 'rowspan="2"' in doc.content
    assert (
        "SpanThree" in doc.content
        and "RightTwo" in doc.content
        and "Mid" in doc.content
        and "End" in doc.content
    )


def test_pptx_field_hyperlinks_are_preserved():
    own_link_fld = (
        '<p:sp><p:nvSpPr><p:cNvPr id="8" name="DateBox"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>'
        "<p:txBody><a:bodyPr/><a:p>"
        '<a:fld id="{1}" type="datetime"><a:rPr b="1"><a:hlinkClick r:id="fld1"/></a:rPr>'
        "<a:t>2026-12-21</a:t></a:fld>"
        "</a:p></p:txBody></p:sp>"
    )
    inherited_fld = (
        '<p:sp><p:nvSpPr><p:cNvPr id="9" name="FooterBtn"><a:hlinkClick r:id="fld2"/></p:cNvPr>'
        "<p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>"
        "<p:txBody><a:bodyPr/><a:p>"
        '<a:fld id="{2}" type="datetime"><a:t>Q4 Release</a:t></a:fld>'
        '<a:fld id="{3}" type="slidenum"><a:t>1</a:t></a:fld>'
        "</a:p></p:txBody></p:sp>"
    )
    raw = deck(own_link_fld + inherited_fld)
    extra_rels = (
        f'<Relationship Id="fld1" Type="{OFFICE}/hyperlink" '
        'Target="https://example.org/date" TargetMode="External"/>'
        f'<Relationship Id="fld2" Type="{OFFICE}/hyperlink" '
        'Target="https://example.org/release" TargetMode="External"/>'
    )
    raw = replaced(
        raw,
        "ppt/slides/_rels/slide1.xml.rels",
        lambda x: x.replace("</Relationships>", extra_rels + "</Relationships>"),
    )
    doc = read(raw, "field_links.pptx")
    assert "[**2026-12-21**](https://example.org/date)" in doc.content
    assert "[Q4 Release](https://example.org/release)" in doc.content
    assert "[1](https://example.org/release)" not in doc.content


def test_docx_decimal_and_scientific_formatting_measurements_load_cleanly():
    body = (
        "<w:p>"
        '<w:pPr><w:spacing w:before=" 240.5 " w:after="1e3" w:line="259.2"/>'
        '<w:ind w:left="-120.5" w:firstLine="1.5e2" w:hanging="141.99999999999994"/></w:pPr>'
        '<w:r><w:rPr><w:sz w:val="22.5"/></w:rPr><w:t>Decimal formatting prose.</w:t></w:r>'
        "<w:r><w:rPr><w:vanish/></w:rPr><w:t>SECRET_VANISHED</w:t></w:r>"
        "</w:p>"
        '<w:p><w:pPr><w:spacing w:before="240,5" w:after="0x10"/></w:pPr>'
        "<w:r><w:t>Locale comma and hex.</w:t></w:r></w:p>"
        '<w:tbl><w:tblGrid><w:gridCol w:w="4500.5"/><w:gridCol w:w="4500.5"/></w:tblGrid>'
        '<w:tr><w:trPr><w:trHeight w:val="400.7"/></w:trPr>'
        '<w:tc><w:tcPr><w:tcW w:w="4500.5" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>Col1</w:t></w:r></w:p></w:tc>'
        '<w:tc><w:tcPr><w:tcW w:w="4500.5" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>Col2</w:t></w:r></w:p></w:tc>'
        "</w:tr></w:tbl>"
    )
    styles = (
        '<w:style w:type="paragraph" w:styleId="Body"><w:pPr>'
        '<w:spacing w:before=".5"/><w:ind w:left="720.5"/></w:pPr></w:style>'
    )
    doc = read(word(body, styles=styles), "decimals.docx")
    assert "Decimal formatting prose." in doc.content
    assert "Locale comma and hex." in doc.content
    assert "| Col1 | Col2 |" in doc.content
    assert "SECRET_VANISHED" not in doc.content


@pytest.mark.parametrize("colour", ["日本", "a日bc", "&#26085;&#26412;"])
def test_a_colour_of_other_signs_does_not_refuse_the_file(colour):
    """The shared reader cuts a colour into pairs of bytes. Six bytes that are no plain letters ended
    the whole file with an internal error."""
    text = f'<w:color w:val="{colour}"/>'
    body = paragraph(run("Shown", text) + run(" LEAK", text + "<w:vanish/>"))
    assert read(word(body)).content.strip() == "Shown"
    space = f'xmlns:w="{WORD}" xmlns:r="{OFFICE}"'
    theme = (
        f'<a:theme xmlns:a="{DRAWING}" name="Office"><a:themeElements><a:clrScheme name="Office">'
        f'<a:dk1><a:sysClr val="windowText" lastClr="{colour}"/></a:dk1>'
        f"<a:lt1><a:srgbClr val='{colour}'/></a:lt1></a:clrScheme>"
        '<a:fontScheme name="Office"><a:majorFont><a:latin typeface="Arial"/></a:majorFont>'
        '<a:minorFont><a:latin typeface="Arial"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>'
    )
    parts = {
        "word/document.xml": f"<w:document {space}><w:body>{paragraph('Shown')}</w:body></w:document>",
        "word/theme/theme1.xml": theme,
    }
    links = {"word/document.xml": [("t", "theme", "theme/theme1.xml")]}
    doc = read(package("word/document.xml", "wordprocessingml.document", parts, links))
    assert (doc.content.strip(), doc.warnings) == ("Shown", [])
    fill = f'<a:rPr><a:solidFill><a:srgbClr val="{colour}"/></a:solidFill></a:rPr>'
    lines = f"<a:p><a:r>{fill}<a:t>Shown</a:t></a:r></a:p>"
    assert slide_lines(shape("", paragraphs=lines), shape("LEAK", hidden=True)) == ["Shown"]


@pytest.mark.parametrize("colour", [b"\xff\xfe", "日本".encode()])
def test_a_colour_of_broken_bytes_does_not_refuse_the_file(colour):
    """The shared reader puts a sign of three bytes in the place of a byte that is no UTF-8. Two of
    them have the length of a colour."""
    text = '<w:color w:val="COLOUR"/>'
    body = paragraph(run("Shown", text) + run(" LEAK", text + "<w:vanish/>")) + paragraph("CafE")
    space = f'xmlns:w="{WORD}" xmlns:r="{OFFICE}"'
    page = f'<?xml version="1.0" encoding="UTF-8"?><w:document {space}><w:body>{body}</w:body></w:document>'
    page = page.encode().replace(b"COLOUR", colour).replace(b"CafE", b"Caf\xe9")
    doc = read(package("word/document.xml", "wordprocessingml.document", {"word/document.xml": page}, {}))
    assert doc.content.split() == ["Shown", "Caf\ufffd"]


def test_tables_and_counts_of_a_chunk_refer_to_the_whole_document(tmp_path):
    """The tables of an embedded page kept the block numbers of that page, so its header row was
    missing from the later passages of a long table."""
    rows = "".join(f"<tr><td>Item {i}</td><td>{i} euros</td></tr>" for i in range(200))
    page = (
        "<p>Inside.</p><table><tr><th>Name</th><th>Price</th></tr>{}</table><p style='display:none'>LEAK</p>"
    )
    space = f'xmlns:w="{WORD}" xmlns:r="{OFFICE}"'
    body = paragraph("First.") + paragraph("Second.") + '<w:altChunk r:id="c1"/>'
    body += paragraph("Between.") + '<w:altChunk r:id="c2"/>' + paragraph("Last.")
    files = {
        "word/document.xml": f"<w:document {space}><w:body>{body}</w:body></w:document>",
        "word/a.html": page.format("<tr><td>Bolt</td><td>4</td></tr>"),
        "word/b.html": page.format(rows),
    }
    links = {"word/document.xml": [("c1", "aFChunk", "a.html"), ("c2", "aFChunk", "b.html")]}
    data = package("word/document.xml", "wordprocessingml.document", files, links)
    doc = read(data)
    assert "LEAK" not in doc.content and doc.metadata["hidden_content"] == {"text": 2}
    small, large = doc.tables
    for table, count in ((small, 2), (large, 201)):
        blocks = doc.blocks[table["start_block"] : table["end_block"]]
        assert [b["kind"] for b in blocks] == ["table_header"] + ["table_row"] * (count - 1)
    assert block_text(doc, doc.blocks[small["end_block"]]) == "Between."
    file = tmp_path / "a.docx"
    file.write_bytes(data)
    (result,) = doctwill.ingest(file, chunk_size=1024)
    parts = [c["text"] for c in result.chunks if "euros |" in c["text"]]
    assert len(parts) > 1 and all("| Name | Price |" in text for text in parts)


def test_docx_altchunk_isolation_plain_spacing_flat_opc_and_nested_docx():
    html_chunk = (
        "<html><head><title>LeakedChunkTitle</title></head><body><p>HTML_CHUNK_BODY</p></body></html>"
    )
    txt_chunk = "PLAIN_LINE_1\r\nPLAIN_LINE_2\r\n"
    flat_opc = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<pkg:package xmlns:pkg="http://schemas.microsoft.com/office/2006/xmlPackage">'
        '<pkg:part pkg:name="/_rels/.rels" pkg:contentType="application/vnd.openxmlformats-package.relationships+xml">'
        "<pkg:xmlData>"
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
        "</Relationships></pkg:xmlData></pkg:part>"
        '<pkg:part pkg:name="/word/document.xml" pkg:contentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml">'
        "<pkg:xmlData>"
        f'<w:document xmlns:w="{WORD}"><w:body>'
        "<w:p><w:r><w:t>FLAT_OPC_BODY</w:t></w:r></w:p>"
        "</w:body></w:document>"
        "</pkg:xmlData></pkg:part></pkg:package>"
    )
    inner_docx = package(
        "word/document.xml",
        "wordprocessingml.document",
        {
            "word/document.xml": (
                f'<w:document xmlns:w="{WORD}" xmlns:r="{OFFICE}"><w:body>'
                "<w:p><w:r><w:t>NESTED_DOCX_PROSE</w:t></w:r></w:p>"
                '<w:altChunk r:id="nHtml"/>'
                "</w:body></w:document>"
            ),
            "word/nested.html": "<html><body><p>NESTED_HTML_PROSE</p></body></html>",
        },
        {"word/document.xml": [("nHtml", "aFChunk", "nested.html")]},
    )
    body = (
        '<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Plain Heading</w:t></w:r></w:p>'
        '<w:altChunk r:id="cTxt"/>'
        '<w:altChunk r:id="cHtml"/>'
        '<w:altChunk r:id="cFlat"/>'
        '<w:altChunk r:id="cDocx"/>'
        "<w:p><w:r><w:t>TAIL_MARKER</w:t></w:r></w:p>"
    )
    styles = '<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/></w:style>'
    raw = package(
        "word/document.xml",
        "wordprocessingml.document",
        {
            "word/document.xml": f'<w:document xmlns:w="{WORD}" xmlns:r="{OFFICE}"><w:body>{body}</w:body></w:document>',
            "word/styles.xml": f'<w:styles xmlns:w="{WORD}">{styles}</w:styles>',
            "word/chunk.txt": txt_chunk,
            "word/chunk.html": html_chunk,
            "word/chunk.xml": flat_opc,
            "word/chunk.docx": inner_docx,
        },
        {
            "word/document.xml": [
                ("rStyles", "styles", "styles.xml"),
                ("cTxt", "aFChunk", "chunk.txt"),
                ("cHtml", "aFChunk", "chunk.html"),
                ("cFlat", "aFChunk", "chunk.xml"),
                ("cDocx", "aFChunk", "chunk.docx"),
            ]
        },
    )
    raw = replaced(
        raw,
        "[Content_Types].xml",
        lambda x: x.replace(
            "</Types>",
            '<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>'
            '<Override PartName="/word/chunk.txt" ContentType="text/plain"/>'
            '<Override PartName="/word/chunk.html" ContentType="text/html"/>'
            '<Override PartName="/word/chunk.xml" ContentType="application/xml"/>'
            '<Override PartName="/word/chunk.docx" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
            "</Types>",
        ),
    )
    doc = read(raw, "altchunk_nested.docx")
    assert "## Plain Heading\n\nPLAIN_LINE_1\nPLAIN_LINE_2" in doc.content
    assert "Plain HeadingPLAIN_LINE_1" not in doc.content
    assert "title" not in doc.metadata
    assert "line_count" not in doc.metadata
    assert "word_count" not in doc.metadata
    for marker in (
        "HTML_CHUNK_BODY",
        "FLAT_OPC_BODY",
        "NESTED_DOCX_PROSE",
        "NESTED_HTML_PROSE",
        "TAIL_MARKER",
    ):
        assert marker in doc.content
    assert (
        doc.content.index("PLAIN_LINE_1")
        < doc.content.index("HTML_CHUNK_BODY")
        < doc.content.index("FLAT_OPC_BODY")
        < doc.content.index("NESTED_DOCX_PROSE")
        < doc.content.index("NESTED_HTML_PROSE")
        < doc.content.index("TAIL_MARKER")
    )


def test_docx_mce_alternate_content_requires_word_extensions_and_multi_prefix():
    mc = "http://schemas.openxmlformats.org/markup-compatibility/2006"
    w14 = "http://schemas.microsoft.com/office/word/2010/wordml"
    wps = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
    wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
    a = "http://schemas.openxmlformats.org/drawingml/2006/main"
    vml = "urn:schemas-microsoft-com:vml"

    def wps_box(inner_p, pfx="wps"):
        return (
            f'<w:drawing><wp:inline xmlns:wp="{wp}" xmlns:a="{a}">'
            '<wp:extent cx="914400" cy="457200"/><wp:docPr id="1" name="Box"/>'
            '<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">'
            f'<{pfx}:wsp><{pfx}:cNvSpPr txBox="1"/><{pfx}:spPr/>'
            f"<{pfx}:txbx><w:txbxContent>{inner_p}</w:txbxContent></{pfx}:txbx>"
            f"<{pfx}:bodyPr/></{pfx}:wsp></a:graphicData></a:graphic></wp:inline></w:drawing>"
        )

    def vml_box(text):
        return (
            f'<w:pict xmlns:v="{vml}"><v:shape><v:textbox><w:txbxContent>'
            f"<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"
            "</w:txbxContent></v:textbox></v:shape></w:pict>"
        )

    # A: two understood choices (w14, then wps) -> pick first (w14)
    case_a = (
        f'<w:p><mc:AlternateContent xmlns:mc="{mc}" xmlns:w14="{w14}" xmlns:wps="{wps}">'
        '<mc:Choice Requires="w14"><w:r><w:t>CASE_A_W14</w:t></w:r></mc:Choice>'
        '<mc:Choice Requires="wps"><w:r><w:t>CASE_A_WPS</w:t></w:r></mc:Choice>'
        "<mc:Fallback><w:r><w:t>CASE_A_FALLBACK</w:t></w:r></mc:Fallback>"
        "</mc:AlternateContent></w:p>"
    )
    # B: drawing Choice requiring BOTH wps and unknown zz9 -> must use VML Fallback
    case_b = (
        f'<w:p><w:r><mc:AlternateContent xmlns:mc="{mc}" xmlns:wps="{wps}" xmlns:zz9="urn:example:unknown">'
        f'<mc:Choice Requires="wps zz9">{wps_box("<w:p><w:r><w:t>CASE_B_UNKNOWN_CHOICE</w:t></w:r></w:p>")}</mc:Choice>'
        f"<mc:Fallback>{vml_box('CASE_B_FALLBACK')}</mc:Fallback>"
        "</mc:AlternateContent></w:r></w:p>"
    )
    # C: nested AlternateContent inside a wps drawing box requiring w14
    inner_mc = (
        f'<mc:AlternateContent xmlns:mc="{mc}" xmlns:w14="{w14}">'
        '<mc:Choice Requires="w14"><w:r><w:t>CASE_C_INNER_W14</w:t></w:r></mc:Choice>'
        "<mc:Fallback><w:r><w:t>CASE_C_INNER_FALLBACK</w:t></w:r></mc:Fallback>"
        "</mc:AlternateContent>"
    )
    case_c = (
        f'<w:p><w:r><mc:AlternateContent xmlns:mc="{mc}" xmlns:wps="{wps}">'
        f'<mc:Choice Requires="wps">{wps_box(f"<w:p><w:r><w:t>CASE_C_OUTER </w:t></w:r>{inner_mc}</w:p>")}</mc:Choice>'
        f"<mc:Fallback>{vml_box('CASE_C_OUTER_FALLBACK')}</mc:Fallback>"
        "</mc:AlternateContent></w:r></w:p>"
    )
    # D: rebound prefix declared locally on mc:Choice
    case_d = (
        f'<w:p><w:r><mc:AlternateContent xmlns:mc="{mc}">'
        f'<mc:Choice xmlns:s2010="{wps}" Requires="s2010">'
        f"{wps_box('<w:p><w:r><w:t>CASE_D_REBOUND</w:t></w:r></w:p>', pfx='s2010')}</mc:Choice>"
        f"<mc:Fallback>{vml_box('CASE_D_FALLBACK')}</mc:Fallback>"
        "</mc:AlternateContent></w:r></w:p>"
    )
    # E: unsupported Choice with no Fallback -> empty
    case_e = (
        f'<w:p><w:r><mc:AlternateContent xmlns:mc="{mc}" xmlns:wps="{wps}" xmlns:zz9="urn:example:unknown">'
        f'<mc:Choice Requires="zz9">{wps_box("<w:p><w:r><w:t>CASE_E_SHOULD_DROP</w:t></w:r></w:p>")}</mc:Choice>'
        "</mc:AlternateContent></w:r></w:p>"
    )
    doc = read(word(case_a + case_b + case_c + case_d + case_e), "mce_requires.docx")
    assert "CASE_A_W14" in doc.content
    assert "CASE_A_WPS" not in doc.content and "CASE_A_FALLBACK" not in doc.content
    assert "CASE_B_FALLBACK" in doc.content
    assert "CASE_B_UNKNOWN_CHOICE" not in doc.content
    assert "CASE_C_OUTER" in doc.content and "CASE_C_INNER_W14" in doc.content
    assert "CASE_C_INNER_FALLBACK" not in doc.content and "CASE_C_OUTER_FALLBACK" not in doc.content
    assert "CASE_D_REBOUND" in doc.content and "CASE_D_FALLBACK" not in doc.content
    assert "CASE_E_SHOULD_DROP" not in doc.content


def test_docx_tracked_deleted_table_rows_are_omitted():
    # Table 1: plain row, tracked-deleted row, inserted row
    tbl1 = (
        "<w:tbl>"
        "<w:tr><w:tc><w:p><w:r><w:t>PLAIN_ROW</w:t></w:r></w:p></w:tc>"
        "<w:tc><w:p><w:r><w:t>PLAIN_VAL</w:t></w:r></w:p></w:tc></w:tr>"
        '<w:tr><w:trPr><w:del w:id="1" w:author="A" w:date="2026-01-01T00:00:00Z"/></w:trPr>'
        '<w:tc><w:p><w:del w:id="2" w:author="A"><w:r><w:delText>DELETED_ROW</w:delText></w:r></w:del></w:p></w:tc>'
        '<w:tc><w:p><w:del w:id="3" w:author="A"><w:r><w:delText>DELETED_VAL</w:delText></w:r></w:del></w:p></w:tc></w:tr>'
        '<w:tr><w:trPr><w:ins w:id="4" w:author="A"/></w:trPr>'
        "<w:tc><w:p><w:r><w:t>INSERTED_ROW</w:t></w:r></w:p></w:tc>"
        "<w:tc><w:p><w:r><w:t>INSERTED_VAL</w:t></w:r></w:p></w:tc></w:tr>"
        "</w:tbl>"
    )
    # Table 2: all rows tracked-deleted (inserted then deleted) -> table disappears cleanly
    tbl2 = (
        "<w:tbl>"
        '<w:tr><w:trPr><w:ins w:id="5" w:author="A"/><w:del w:id="6" w:author="B"/></w:trPr>'
        '<w:tc><w:p><w:del w:id="7" w:author="B"><w:r><w:delText>GONE_ALL</w:delText></w:r></w:del></w:p></w:tc></w:tr>'
        "</w:tbl>"
    )
    # Table 3: deleted row held vMerge restart; following kept row's continuation must not merge into row 0
    tbl3 = (
        "<w:tbl>"
        "<w:tr><w:tc><w:p><w:r><w:t>TOP_CELL</w:t></w:r></w:p></w:tc>"
        "<w:tc><w:p><w:r><w:t>TOP_RIGHT</w:t></w:r></w:p></w:tc></w:tr>"
        '<w:tr><w:trPr><w:del w:id="8" w:author="A"/></w:trPr>'
        '<w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr>'
        '<w:p><w:del w:id="9" w:author="A"><w:r><w:delText>DEL_SPAN_START</w:delText></w:r></w:del></w:p></w:tc>'
        '<w:tc><w:p><w:del w:id="10" w:author="A"><w:r><w:delText>DEL_RIGHT</w:delText></w:r></w:del></w:p></w:tc></w:tr>'
        "<w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p><w:r><w:t>KEPT_CONTINUATION</w:t></w:r></w:p></w:tc>"
        "<w:tc><w:p><w:r><w:t>KEPT_RIGHT</w:t></w:r></w:p></w:tc></w:tr>"
        "</w:tbl>"
    )
    doc = read(word(tbl1 + tbl2 + tbl3), "deleted_rows.docx", include_table_cells=True)
    assert len(doc.tables) == 2
    assert doc.tables[0]["rows"] == 2
    assert [(c["row"], c["column"], c["text"]) for c in doc.tables[0]["cells"]] == [
        (1, 1, "PLAIN_ROW"),
        (1, 2, "PLAIN_VAL"),
        (2, 1, "INSERTED_ROW"),
        (2, 2, "INSERTED_VAL"),
    ]
    assert "|  |" not in doc.content
    assert "DELETED_ROW" not in doc.content and "GONE_ALL" not in doc.content
    assert doc.tables[1]["rows"] == 2
    assert [(c["row"], c["column"], c["rowspan"], c["text"]) for c in doc.tables[1]["cells"]] == [
        (1, 1, 1, "TOP_CELL"),
        (1, 2, 1, "TOP_RIGHT"),
        (2, 1, 1, "KEPT_CONTINUATION"),
        (2, 2, 1, "KEPT_RIGHT"),
    ]


def test_smartart_reorders_points_by_cxnlst_hierarchy_in_docx_and_pptx():
    dgm_ns = "http://schemas.openxmlformats.org/drawingml/2006/diagram"
    a_ns = "http://schemas.openxmlformats.org/drawingml/2006/main"
    wp_ns = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
    p_ns = "http://schemas.openxmlformats.org/presentationml/2006/main"

    def pt(mid, text, ptype=None):
        t_attr = f' type="{ptype}"' if ptype else ""
        return (
            f'<dgm:pt modelId="{mid}"{t_attr}><dgm:prSet/><dgm:spPr/>'
            f"<dgm:t><a:bodyPr/><a:lstStyle/><a:p>{text}</a:p></dgm:t></dgm:pt>"
        )

    docx_dgm = (
        f'<dgm:dataModel xmlns:dgm="{dgm_ns}" xmlns:a="{a_ns}"><dgm:ptLst>'
        + pt("{0}", "", "doc")
        + pt("{3}", "<a:r><a:t>SMA_CHILD_TWO</a:t></a:r>")
        + pt("{1}", "<a:r><a:t>SMA_ROOT </a:t></a:r><a:r><a:t>TITLE</a:t></a:r>")
        + pt(
            "{2}",
            "<a:r><a:t>SMA_LINE_A</a:t></a:r><a:br/><a:r><a:t>SMA_LINE_B</a:t></a:r></a:p><a:p><a:r><a:t>SMA_PARA_2</a:t></a:r>",
        )
        + "</dgm:ptLst><dgm:cxnLst>"
        + '<dgm:cxn modelId="{10}" srcId="{0}" destId="{1}" srcOrd="0" destOrd="0"/>'
        + '<dgm:cxn modelId="{12}" srcId="{1}" destId="{3}" srcOrd="1" destOrd="0"/>'
        + '<dgm:cxn modelId="{11}" srcId="{1}" destId="{2}" srcOrd="0" destOrd="0"/>'
        + "</dgm:cxnLst></dgm:dataModel>"
    )
    body = (
        "<w:p><w:r><w:drawing>"
        f'<wp:inline xmlns:wp="{wp_ns}" xmlns:a="{a_ns}">'
        '<wp:extent cx="914400" cy="914400"/><wp:docPr id="1" name="Diagram 1"/>'
        f'<a:graphic><a:graphicData uri="{dgm_ns}">'
        f'<dgm:relIds xmlns:dgm="{dgm_ns}" r:dm="rDgm"/>'
        "</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )
    docx_raw = package(
        "word/document.xml",
        "wordprocessingml.document",
        {
            "word/document.xml": f'<w:document xmlns:w="{WORD}" xmlns:r="{OFFICE}"><w:body>{body}</w:body></w:document>',
            "word/diagrams/data1.xml": docx_dgm,
        },
        {"word/document.xml": [("rDgm", "diagramData", "diagrams/data1.xml")]},
    )
    docx_raw = replaced(
        docx_raw,
        "[Content_Types].xml",
        lambda x: x.replace(
            "</Types>",
            '<Override PartName="/word/diagrams/data1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml"/>'
            "</Types>",
        ),
    )
    doc = read(docx_raw, "smartart_order.docx")
    assert "SMA_ROOT TITLE" in doc.content
    assert "SMA_LINE_A SMA_LINE_B" in doc.content
    assert "SMA_PARA_2" in doc.content
    assert "SMA_LINE_BSMA_PARA_2" not in doc.content
    assert (
        doc.content.index("SMA_ROOT TITLE")
        < doc.content.index("SMA_LINE_A SMA_LINE_B")
        < doc.content.index("SMA_PARA_2")
        < doc.content.index("SMA_CHILD_TWO")
    )

    pptx_dgm = (
        f'<dgm:dataModel xmlns:dgm="{dgm_ns}" xmlns:a="{a_ns}"><dgm:ptLst>'
        + pt("{0}", "", "doc")
        + pt("{1}", "<a:r><a:t>SUBJ_ONE</a:t></a:r>")
        + pt("{2}", "<a:r><a:t>SUBJ_TWO</a:t></a:r>")
        + pt("{3}", "<a:r><a:t>PT_1B</a:t></a:r>")
        + pt("{4}", "<a:r><a:t>PT_2A</a:t></a:r>")
        + pt("{5}", "<a:r><a:t>PT_1A</a:t></a:r>")
        + "</dgm:ptLst><dgm:cxnLst>"
        + '<dgm:cxn modelId="{10}" srcId="{0}" destId="{1}" srcOrd="0" destOrd="0"/>'
        + '<dgm:cxn modelId="{11}" srcId="{0}" destId="{2}" srcOrd="1" destOrd="0"/>'
        + '<dgm:cxn modelId="{12}" srcId="{1}" destId="{3}" srcOrd="1" destOrd="0"/>'
        + '<dgm:cxn modelId="{13}" srcId="{1}" destId="{5}" srcOrd="0" destOrd="0"/>'
        + '<dgm:cxn modelId="{14}" srcId="{2}" destId="{4}" srcOrd="0" destOrd="0"/>'
        + "</dgm:cxnLst></dgm:dataModel>"
    )
    slide = (
        f'<p:sld xmlns:p="{p_ns}" xmlns:a="{a_ns}" xmlns:r="{OFFICE}"><p:cSld><p:spTree>'
        '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="SmartArt"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
        '<p:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></p:xfrm>'
        f'<a:graphic><a:graphicData uri="{dgm_ns}">'
        f'<dgm:relIds xmlns:dgm="{dgm_ns}" r:dm="rDgm"/>'
        "</a:graphicData></a:graphic></p:graphicFrame>"
        "</p:spTree></p:cSld></p:sld>"
    )
    pres = (
        f'<p:presentation xmlns:p="{p_ns}" xmlns:r="{OFFICE}">'
        '<p:sldIdLst><p:sldId id="256" r:id="rSlide1"/></p:sldIdLst></p:presentation>'
    )
    pptx_raw = package(
        "ppt/presentation.xml",
        "presentationml.presentation",
        {
            "ppt/presentation.xml": pres,
            "ppt/slides/slide1.xml": slide,
            "ppt/diagrams/data1.xml": pptx_dgm,
        },
        {
            "ppt/presentation.xml": [("rSlide1", "slide", "slides/slide1.xml")],
            "ppt/slides/slide1.xml": [("rDgm", "diagramData", "../diagrams/data1.xml")],
        },
    )
    pptx_raw = replaced(
        pptx_raw,
        "[Content_Types].xml",
        lambda x: x.replace(
            "</Types>",
            '<Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>'
            '<Override PartName="/ppt/diagrams/data1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml"/>'
            "</Types>",
        ),
    )
    deck = read(pptx_raw, "smartart_order.pptx")
    assert (
        deck.content.index("SUBJ_ONE")
        < deck.content.index("PT_1A")
        < deck.content.index("PT_1B")
        < deck.content.index("SUBJ_TWO")
        < deck.content.index("PT_2A")
    )


def test_docx_footnote_and_endnote_with_deleted_reference_are_omitted():
    footnotes_xml = (
        f'<w:footnotes xmlns:w="{WORD}">'
        '<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>'
        '<w:footnote w:id="1"><w:p><w:r><w:t>LIVE_FOOTNOTE</w:t></w:r></w:p></w:footnote>'
        '<w:footnote w:id="2"><w:p><w:r><w:t>DELETED_FOOTNOTE</w:t></w:r></w:p></w:footnote>'
        '<w:footnote w:id="3"><w:p><w:r><w:t>MOVED_FOOTNOTE</w:t></w:r></w:p></w:footnote>'
        '<w:footnote w:id="4"><w:p><w:r><w:t>ROW_DELETED_FOOTNOTE</w:t></w:r></w:p></w:footnote>'
        "</w:footnotes>"
    )
    endnotes_xml = (
        f'<w:endnotes xmlns:w="{WORD}">'
        '<w:endnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:endnote>'
        '<w:endnote w:id="1"><w:p><w:r><w:t>DELETED_ENDNOTE</w:t></w:r></w:p></w:endnote>'
        '<w:endnote w:id="2"><w:p><w:r><w:t>LIVE_ENDNOTE</w:t></w:r></w:p></w:endnote>'
        "</w:endnotes>"
    )
    body = (
        '<w:p><w:r><w:t>Keep </w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>'
        "<w:p><w:r><w:t>Gone </w:t></w:r>"
        '<w:del w:id="10" w:author="A"><w:r><w:footnoteReference w:id="2"/></w:r></w:del>'
        '<w:del w:id="11" w:author="A"><w:r><w:endnoteReference w:id="1"/></w:r></w:del></w:p>'
        '<w:p><w:moveFrom w:id="12" w:author="A"><w:r><w:footnoteReference w:id="3"/></w:r></w:moveFrom>'
        '<w:moveTo w:id="13" w:author="A"><w:r><w:t>Moved </w:t></w:r><w:r><w:footnoteReference w:id="3"/></w:r></w:moveTo></w:p>'
        '<w:p><w:r><w:t>End </w:t></w:r><w:r><w:endnoteReference w:id="2"/></w:r></w:p>'
        "<w:tbl>"
        "<w:tr><w:tc><w:p><w:r><w:t>KEPT_CELL</w:t></w:r></w:p></w:tc></w:tr>"
        '<w:tr><w:trPr><w:del w:id="14" w:author="A"/></w:trPr>'
        '<w:tc><w:p><w:del w:id="15" w:author="A"><w:r><w:footnoteReference w:id="4"/></w:r></w:del></w:p></w:tc></w:tr>'
        "</w:tbl>"
    )
    raw = package(
        "word/document.xml",
        "wordprocessingml.document",
        {
            "word/document.xml": f'<w:document xmlns:w="{WORD}" xmlns:r="{OFFICE}"><w:body>{body}</w:body></w:document>',
            "word/footnotes.xml": footnotes_xml,
            "word/endnotes.xml": endnotes_xml,
        },
        {
            "word/document.xml": [
                ("rFn", "footnotes", "footnotes.xml"),
                ("rEn", "endnotes", "endnotes.xml"),
            ]
        },
    )
    raw = replaced(
        raw,
        "[Content_Types].xml",
        lambda x: x.replace(
            "</Types>",
            '<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>'
            '<Override PartName="/word/endnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"/>'
            "</Types>",
        ),
    )
    doc = read(raw, "deleted_notes.docx")
    assert "[^1]: LIVE_FOOTNOTE" in doc.content
    assert "[^2]: MOVED_FOOTNOTE" in doc.content
    assert "[^i]: LIVE_ENDNOTE" in doc.content
    assert "DELETED_FOOTNOTE" not in doc.content
    assert "ROW_DELETED_FOOTNOTE" not in doc.content
    assert "DELETED_ENDNOTE" not in doc.content
    assert "[^1-2]" not in doc.content


def test_docx_sdt_custom_xml_data_binding_resolves_stale_surface():
    ds_ns = "http://schemas.openxmlformats.org/officeDocument/2006/customXml"
    sid = "{6A0C3C7E-3B1F-4E21-9C5A-7E2D1F0B2A23}"
    item_xml = (
        '<?xml version="1.0" encoding="UTF-8"?>'
        '<probe xmlns="urn:example:bind">'
        "<inline>LIVE_INLINE_VAL</inline>"
        "<multi>LINE_ONE\nLINE_TWO</multi>"
        "<choice>v2</choice>"
        "<combo>FREE_COMBO_VAL</combo>"
        "<empty/>"
        "<secret>SECRET_BOUND_VAL</secret>"
        "</probe>"
    )
    props_xml = (
        f'<?xml version="1.0" encoding="UTF-8"?><ds:datastoreItem xmlns:ds="{ds_ns}" ds:itemID="{sid}"/>'
    )
    item_rels = (
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXmlProps" Target="itemProps1.xml"/>'
        "</Relationships>"
    )
    pm = "xmlns:p='urn:example:bind'"
    body = (
        # 1. Inline bound text control with stale surface
        "<w:p><w:r><w:t>Inline: </w:t></w:r><w:sdt><w:sdtPr>"
        f'<w:dataBinding w:prefixMappings="{pm}" w:xpath="/p:probe[1]/p:inline[1]" w:storeItemID="{sid}"/><w:text/>'
        "</w:sdtPr><w:sdtContent><w:r><w:t>STALE_INLINE</w:t></w:r></w:sdtContent></w:sdt></w:p>"
        # 2. Block-level multi-line bound text control preserving paragraph style
        "<w:sdt><w:sdtPr>"
        f'<w:dataBinding w:prefixMappings="{pm}" w:xpath="/p:probe[1]/p:multi[1]" w:storeItemID="{sid}"/><w:text w:multiLine="1"/>'
        '</w:sdtPr><w:sdtContent><w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr>'
        "<w:r><w:t>STALE_MULTI</w:t></w:r></w:p></w:sdtContent></w:sdt>"
        # 3. DropDownList mapping internal value to displayText
        "<w:p><w:sdt><w:sdtPr>"
        f'<w:dataBinding w:prefixMappings="{pm}" w:xpath="/p:probe[1]/p:choice[1]" w:storeItemID="{sid}"/>'
        '<w:dropDownList><w:listItem w:displayText="First Option" w:value="v1"/>'
        '<w:listItem w:displayText="Second Option" w:value="v2"/></w:dropDownList>'
        "</w:sdtPr><w:sdtContent><w:r><w:t>First Option</w:t></w:r></w:sdtContent></w:sdt></w:p>"
        # 4. ComboBox with free text not in list
        "<w:p><w:sdt><w:sdtPr>"
        f'<w:dataBinding w:prefixMappings="{pm}" w:xpath="/p:probe[1]/p:combo[1]" w:storeItemID="{sid}"/>'
        '<w:comboBox><w:listItem w:displayText="Preset" w:value="p1"/></w:comboBox>'
        "</w:sdtPr><w:sdtContent><w:r><w:t>STALE_COMBO</w:t></w:r></w:sdtContent></w:sdt></w:p>"
        # 5. Missing storeItemID keeps surface text
        "<w:p><w:sdt><w:sdtPr>"
        f'<w:dataBinding w:prefixMappings="{pm}" w:xpath="/p:probe[1]/p:inline[1]" w:storeItemID="{{00000000-0000-0000-0000-000000000000}}"/><w:text/>'
        "</w:sdtPr><w:sdtContent><w:r><w:t>MISSING_STORE_SURFACE</w:t></w:r></w:sdtContent></w:sdt></w:p>"
        # 6. Empty XML node keeps placeholder
        "<w:p><w:sdt><w:sdtPr><w:showingPlcHdr/>"
        f'<w:dataBinding w:prefixMappings="{pm}" w:xpath="/p:probe[1]/p:empty[1]" w:storeItemID="{sid}"/><w:text/>'
        "</w:sdtPr><w:sdtContent><w:r><w:t>KEEP_PLACEHOLDER</w:t></w:r></w:sdtContent></w:sdt></w:p>"
        # 7. Vanished bound SDT stays hidden
        "<w:p><w:sdt><w:sdtPr>"
        f'<w:dataBinding w:prefixMappings="{pm}" w:xpath="/p:probe[1]/p:secret[1]" w:storeItemID="{sid}"/><w:text/>'
        "</w:sdtPr><w:sdtContent><w:r><w:rPr><w:vanish/></w:rPr><w:t>STALE_SECRET</w:t></w:r></w:sdtContent></w:sdt></w:p>"
    )
    styles = '<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/></w:style>'
    raw = package(
        "word/document.xml",
        "wordprocessingml.document",
        {
            "word/document.xml": f'<w:document xmlns:w="{WORD}" xmlns:r="{OFFICE}"><w:body>{body}</w:body></w:document>',
            "word/styles.xml": f'<w:styles xmlns:w="{WORD}">{styles}</w:styles>',
            "customXml/item1.xml": item_xml,
            "customXml/itemProps1.xml": props_xml,
            "customXml/_rels/item1.xml.rels": item_rels,
        },
        {"word/document.xml": [("rStyles", "styles", "styles.xml")]},
    )
    raw = replaced(
        raw,
        "[Content_Types].xml",
        lambda x: x.replace(
            "</Types>",
            '<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>'
            '<Override PartName="/customXml/itemProps1.xml" ContentType="application/vnd.openxmlformats-officedocument.customXmlProperties+xml"/>'
            "</Types>",
        ),
    )
    doc = read(raw, "sdt_binding.docx")
    assert "Inline: LIVE_INLINE_VAL\n" in doc.content
    assert "STALE_INLINE" not in doc.content
    assert "## LINE_ONE" in doc.content and "LINE_TWO" in doc.content
    assert "LINE_TWOLINE_ONE" not in doc.content
    assert "STALE_MULTI" not in doc.content
    assert "Second Option" in doc.content and "First Option" not in doc.content
    assert "\nFREE_COMBO_VAL\n" in doc.content and "STALE_COMBO" not in doc.content
    assert "MISSING_STORE_SURFACE" in doc.content
    assert "KEEP_PLACEHOLDER" in doc.content
    assert "SECRET_BOUND_VAL" not in doc.content and "STALE_SECRET" not in doc.content


def test_pptx_alternate_content_inline_math_smartart_and_fallback_picture():
    mc_ns = "http://schemas.openxmlformats.org/markup-compatibility/2006"
    a14_ns = "http://schemas.microsoft.com/office/drawing/2010/main"
    m_ns = "http://schemas.openxmlformats.org/officeDocument/2006/math"
    dgm_ns = "http://schemas.openxmlformats.org/drawingml/2006/diagram"
    am3d_ns = "http://schemas.microsoft.com/office/drawing/2017/model3d"
    # Slide 1: inline <mc:AlternateContent> math inside <a:p>, SmartArt with MCE pt, and unknown vendor fallback
    inline_math_sp = (
        '<p:sp><p:nvSpPr><p:cNvPr id="2" name="EqBox"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr/>'
        f'<p:txBody><a:bodyPr/><a:p xmlns:mc="{mc_ns}" xmlns:a14="{a14_ns}" xmlns:m="{m_ns}">'
        "<a:r><a:t>Value </a:t></a:r>"
        "<mc:AlternateContent>"
        '<mc:Choice Requires="a14"><a14:m><m:oMath>'
        "<m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup>"
        "</m:oMath></a14:m></mc:Choice>"
        "<mc:Fallback><a:r><a:t>FALLBACK_INLINE_EQ</a:t></a:r></mc:Fallback>"
        "</mc:AlternateContent>"
        "<a:r><a:t> done.</a:t></a:r>"
        "</a:p></p:txBody></p:sp>"
    )
    smartart_frame = (
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="3" name="Diagram"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
        '<p:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="1000"/></p:xfrm>'
        f'<a:graphic><a:graphicData uri="{dgm_ns}">'
        f'<dgm:relIds xmlns:dgm="{dgm_ns}" r:dm="rDgm1"/>'
        "</a:graphicData></a:graphic></p:graphicFrame>"
    )
    unsupported_fallback = (
        f'<mc:AlternateContent xmlns:mc="{mc_ns}">'
        '<mc:Choice xmlns:am3d="' + am3d_ns + '" Requires="am3d">'
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="4" name="Model3D"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
        '<p:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="1000"/></p:xfrm>'
        f'<a:graphic><a:graphicData uri="{am3d_ns}"><am3d:model3d/></a:graphicData></a:graphic></p:graphicFrame>'
        "</mc:Choice>"
        "<mc:Fallback>"
        '<p:sp><p:nvSpPr><p:cNvPr id="4" name="FallbackBox"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>'
        "<p:txBody><a:bodyPr/><a:p><a:r><a:t>FALLBACK_3D_TEXT</a:t></a:r></a:p></p:txBody></p:sp>"
        "</mc:Fallback></mc:AlternateContent>"
    )
    # Unsupported 3D models whose fallbacks are pictures: slide 2 has alt text, slide 3 has no alt text
    slide2_3d_pic = (
        f'<mc:AlternateContent xmlns:mc="{mc_ns}">'
        f'<mc:Choice xmlns:am3d="{am3d_ns}" Requires="am3d">'
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="5" name="3D" descr="Cube"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
        '<p:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="1000"/></p:xfrm>'
        f'<a:graphic><a:graphicData uri="{am3d_ns}"><am3d:model3d/></a:graphicData></a:graphic></p:graphicFrame>'
        "</mc:Choice>"
        "<mc:Fallback>"
        '<p:pic><p:nvPicPr><p:cNvPr id="5" name="3D" descr="Cube"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>'
        '<p:blipFill><a:blip r:embed="rImg1"/></p:blipFill>'
        '<p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="1000"/></a:xfrm></p:spPr></p:pic>'
        "</mc:Fallback></mc:AlternateContent>"
    )
    slide3_3d_pic = (
        f'<mc:AlternateContent xmlns:mc="{mc_ns}">'
        f'<mc:Choice xmlns:am3d="{am3d_ns}" Requires="am3d">'
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="6" name="3D"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
        '<p:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="1000"/></p:xfrm>'
        f'<a:graphic><a:graphicData uri="{am3d_ns}"><am3d:model3d/></a:graphicData></a:graphic></p:graphicFrame>'
        "</mc:Choice>"
        "<mc:Fallback>"
        '<p:pic><p:nvPicPr><p:cNvPr id="6" name="3D"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>'
        '<p:blipFill><a:blip r:embed="rImg1"/></p:blipFill>'
        '<p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="1000"/></a:xfrm></p:spPr></p:pic>'
        "</mc:Fallback></mc:AlternateContent>"
    )
    data1 = (
        f'<dgm:dataModel xmlns:dgm="{dgm_ns}" xmlns:a="{DRAWING}">'
        "<dgm:ptLst>"
        '<dgm:pt modelId="doc" type="doc"/>'
        f'<mc:AlternateContent xmlns:mc="{mc_ns}" xmlns:a14="{a14_ns}">'
        '<mc:Choice Requires="a14"><dgm:pt modelId="n1"><dgm:t><a:bodyPr/><a:p>'
        f'<a14:m><m:oMath xmlns:m="{m_ns}"><m:sSup><m:e><m:r><m:t>a</m:t></m:r></m:e>'
        "<m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath></a14:m>"
        "</a:p></dgm:t></dgm:pt></mc:Choice>"
        '<mc:Fallback xmlns=""><dgm:pt modelId="n1"><dgm:t><a:bodyPr/><a:p>'
        "<a:r><a:t>FALLBACK_SMARTART_EQ</a:t></a:r>"
        "</a:p></dgm:t></dgm:pt></mc:Fallback>"
        "</mc:AlternateContent>"
        "</dgm:ptLst>"
        '<dgm:cxnLst><dgm:cxn modelId="c1" type="parOf" srcId="doc" destId="n1" srcOrd="0"/></dgm:cxnLst>'
        "</dgm:dataModel>"
    )
    png_1x1 = (
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90wS\xde"
        b"\x00\x00\x00\x0cIDATx\x9cc\xf8\xcf\xc0\x00\x00\x03\x01\x01\x00\x18\xdd\x8d\xb0\x00\x00\x00\x00IEND\xaeB`\x82"
    )
    pres = (
        f'<p:presentation xmlns:p="{SLIDES}" xmlns:r="{OFFICE}">'
        '<p:sldIdLst><p:sldId id="256" r:id="rS1"/><p:sldId id="257" r:id="rS2"/><p:sldId id="258" r:id="rS3"/></p:sldIdLst>'
        "</p:presentation>"
    )
    s1 = f'<p:sld xmlns:p="{SLIDES}" xmlns:a="{DRAWING}" xmlns:r="{OFFICE}"><p:cSld><p:spTree>{inline_math_sp}{smartart_frame}{unsupported_fallback}</p:spTree></p:cSld></p:sld>'
    s2 = f'<p:sld xmlns:p="{SLIDES}" xmlns:a="{DRAWING}" xmlns:r="{OFFICE}"><p:cSld><p:spTree>{slide2_3d_pic}</p:spTree></p:cSld></p:sld>'
    s3 = f'<p:sld xmlns:p="{SLIDES}" xmlns:a="{DRAWING}" xmlns:r="{OFFICE}"><p:cSld><p:spTree>{slide3_3d_pic}</p:spTree></p:cSld></p:sld>'
    raw = package(
        "ppt/presentation.xml",
        "presentationml.presentation",
        {
            "ppt/presentation.xml": pres,
            "ppt/slides/slide1.xml": s1,
            "ppt/slides/slide2.xml": s2,
            "ppt/slides/slide3.xml": s3,
            "ppt/diagrams/data1.xml": data1,
            "ppt/media/cube.png": png_1x1,
        },
        {
            "ppt/presentation.xml": [
                ("rS1", "slide", "slides/slide1.xml"),
                ("rS2", "slide", "slides/slide2.xml"),
                ("rS3", "slide", "slides/slide3.xml"),
            ],
            "ppt/slides/slide1.xml": [("rDgm1", "diagramData", "../diagrams/data1.xml")],
            "ppt/slides/slide2.xml": [("rImg1", "image", "../media/cube.png")],
            "ppt/slides/slide3.xml": [("rImg1", "image", "../media/cube.png")],
        },
    )
    doc = read(raw, "pptx_mce.pptx")
    assert "Value x^{2} done." in doc.content
    assert "FALLBACK_INLINE_EQ" not in doc.content
    assert "a^{2}" in doc.content
    assert "FALLBACK_SMARTART_EQ" not in doc.content
    assert "FALLBACK_3D_TEXT" in doc.content
    assert "<!-- picture: Cube -->" in doc.content
    assert any("slides 2-3: only pictures" in w for w in doc.warnings)
    assert not any("No text or picture in slide" in w for w in doc.warnings)
