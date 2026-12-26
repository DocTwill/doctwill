"""The document title leads the index text of a passage that does not show it."""

import random
import time
import zipfile
from types import SimpleNamespace

import doctwill
import pytest
from doctwill._title import _plain, lead, shows, title
from doctwill.layout import DocumentGraph


def _doc(stated=None):
    return SimpleNamespace(metadata={"properties": {"title": stated} if stated else {}})


def _graph(*blocks):
    graph = DocumentGraph("report.pdf", "d")
    parent = None
    for kind, text in blocks:
        block = graph.add(kind, text, {"page": 1}, None if kind == "heading" else parent)
        parent = block if kind == "heading" else parent
    return graph


def test_a_stated_title_counts_only_when_the_opening_text_bears_it_out():
    graph = _graph(("heading", "Water Use Report 2024"), ("text", "Monthly water use of the plant."))
    assert title(_doc("Water Use Report 2024"), graph) == "Water Use Report 2024"
    # Programs write default titles: a template, a file name, a number. The text does not show them.
    for stated in (
        "untitled",
        "Microsoft Word - draft7.doc",
        "0000000000-24-000001",
        "PowerPoint Presentation",
    ):
        assert title(_doc(stated), graph) == "Water Use Report 2024"


def test_a_title_that_is_the_name_of_a_file_says_neither_its_program_nor_its_ending():
    graph = _graph(("heading", "Policies"), ("text", "Fund balance policy: a reserve of 900 euros."))
    for stated, name in (
        ("Microsoft Word - Fund_Balance_Policy_900.doc", "Fund Balance Policy 900"),
        (
            "Microsoft Office Excel - Fund balance policy reserve euros.XLSX",
            "Fund balance policy reserve euros",
        ),
        ("Fund balance policy.indd", "Fund balance policy"),
        # A dot in a word is no ending, and an underscore in a title that is no file name stays.
        ("Fund balance policy of euros.example", "Fund balance policy of euros.example"),
        ("Fund_balance policy", "Fund_balance policy"),
    ):
        assert title(_doc(stated), graph) == name
    # A text about the program or the file has its name in the title.
    for stated, text in (
        ("Microsoft Word - Course for beginners", "Microsoft Word, a course for beginners"),
        (
            "How to write a robots.txt",
            "How to write a file for robots: a robots.txt says what they may read.",
        ),
    ):
        assert title(_doc(stated), _graph(("text", text))) == stated


def test_the_name_of_a_file_is_the_title_only_without_a_heading():
    stated = _doc("Microsoft Word - Minutes April.doc")
    assert title(stated, _graph(("text", "Minutes of 10 April"), ("text", "Present: all"))) == "Minutes April"
    opens = _graph(("heading", "Minutes of the board of 10 April"), ("text", "Present: all"))
    assert title(stated, opens) == "Minutes of the board of 10 April"
    assert title(stated, _graph(("text", "Accounts of May"))) == ""


def test_two_thirds_of_a_stated_title_may_stand_in_any_blocks(monkeypatch):
    for texts, found in (
        (["Water", "of the", "Report"], True),
        (["Intro", "the REPORT", "on water"], True),
        (["Water"], False),
        (["Wat", "er use"], False),
        ([], False),
    ):
        graph = _graph(*(("text", text) for text in texts))
        assert (title(_doc("Water Use Report"), graph) == "Water Use Report") is found, texts
    # The blocks after those that show the title are not read. A look at a text with a link takes the link out.
    read = []
    monkeypatch.setattr("doctwill._title._plain", lambda text: read.append(text) or text)
    lines = (("text", f"[Line {n}](lines.html)") for n in range(150))
    graph = _graph(("heading", "Water Use [Report](report.html)"), *lines)
    assert title(_doc("Water Use Report"), graph) == "Water Use Report" and len(read) == 2


def test_without_a_stated_title_the_opening_heading_names_the_document():
    assert title(_doc(), _graph(("heading", "Plant water manual"), ("text", "x"))) == "Plant water manual"
    assert title(_doc(), _graph(("heading", "[Plant water manual](https://example.org/m)"))) == (
        "Plant water manual"
    )
    assert title(_doc(), _graph(("heading", "交通部作業要點"))) == "交通部作業要點"
    assert title(_doc(), _graph(("heading", "รายงานประจำปี"))) == "รายงานประจำปี"
    assert title(_doc(), _graph(("heading", "Résumé des coûts"))) == "Résumé des coûts"
    # One word names a part of a document, in any script that puts spaces between words; an address
    # names a place.
    for word in ("Summary", "Résumé", "Übersicht", "Содержание", "Περίληψη"):
        assert title(_doc(), _graph(("heading", word), ("heading", "Plant water manual"))) == ""
    assert title(_doc(), _graph(("heading", "[www.example.org](https://www.example.org)"))) == ""
    assert title(_doc(), _graph(("text", "Plant water manual"))) == ""


def test_links_lose_their_targets_and_keep_their_labels():
    assert (
        _plain("See [the manual](https://example.org/m) and [pumps](p.html).") == "See the manual and pumps."
    )
    # A target may hold one level of parentheses, as many encyclopaedia addresses do.
    assert (
        _plain("[Python](https://en.wikipedia.org/wiki/Python_(programming_language)) notes")
        == "Python notes"
    )
    assert _plain("[a [b](c)") == "[a b"
    # What opens no link stays as it is.
    for text in ("[draft]", "[a](b", "(a)[b]", "x ] ( y", "[[["):
        assert _plain(text) == text


def _cpu(fn, *args):
    best = None
    for _ in range(5):
        start = time.process_time_ns()
        fn(*args)
        spent = time.process_time_ns() - start
        best = spent if best is None else min(best, spent)
    return max(best, 1)


def test_the_title_of_a_text_of_brackets_takes_time_in_proportion_to_its_length():
    # A bracket that opens no link was read up to the end of the text for a `]`, and then for a `)`: eight
    # times the text took sixty-four times as long. Linear work takes about eight times as long.
    for unit in ("[", "[a](", "[a](x", "](", "[a](()", "[[a](", "[a](b)(", "[a]((b)"):
        small, large = unit * 1_000, unit * 8_000

        def name(text):
            return title(_doc(text), _graph(("heading", text), ("text", text)))

        assert _cpu(name, large) < 24 * _cpu(name, small), unit
        assert _cpu(_plain, "[" + "a" * 8_000 * len(unit)) < 24 * _cpu(_plain, "[" + "a" * 1_000 * len(unit))


def test_the_title_leads_each_index_text_that_lacks_it_and_can_carry_it():
    long = "Pump P-1 runs at 12 l/s. " * 8
    name = "Plant water manual"
    packet = {"kind": "text", "text": long, "evidence": []}
    assert lead(packet, name, len, 4096) == name + "\n" + long
    # A passage that shows the title already, or that the title would outweigh, keeps its index text.
    assert lead({"kind": "text", "text": name + "\n" + long, "evidence": []}, name, len, 4096) is None
    assert lead({"kind": "text", "text": "Page 3", "evidence": []}, name, len, 4096) is None
    # Nothing is added where it does not fit.
    assert lead(packet, name, len, len(long)) is None
    assert packet == {"kind": "text", "text": long, "evidence": []}


def test_a_title_parted_over_a_heading_and_the_line_below_counts_as_shown():
    # A reader parts a wrapped Spanish title into a heading and a line of its own, or into two headings of a path:
    # the passage still shows the whole title, so the title is not put above it a second time.
    name = "Informe anual de la junta de aguas de Cartagena 2019"
    body = "Las bombas movieron 12 litros por segundo durante el verano. " * 6
    for shown in (
        "Informe anual de la junta de aguas\nde Cartagena 2019\n" + body,
        "Informe anual de la junta de aguas › de Cartagena 2019\n" + body,
        "INFORME ANUAL DE LA JUNTA   DE AGUAS\n\nde Cartagena 2019\n" + body,
    ):
        assert lead({"kind": "text", "text": shown, "evidence": []}, name, len, 4096) is None
    # Words of the title spread over the passage, or in another order, do not show it.
    for apart in (
        "Informe anual de la junta de aguas\n" + body + "\nde Cartagena 2019",
        "de Cartagena 2019\nInforme anual de la junta de aguas\n" + body,
    ):
        assert lead({"kind": "text", "text": apart, "evidence": []}, name, len, 4096) == name + "\n" + apart


def test_a_text_shows_a_title_when_its_words_stand_there_in_order():
    def plain(text, name):
        def flat(part):
            return " ".join(part.replace("\u203a", " ").split()).casefold()

        return flat(name) in flat(text)

    rng = random.Random(11)
    # Some words change their length or their letters when case is ignored; some hold another word.
    words = ["Pump", "PUMPS", "pum", "Stra\u00dfe", "STRASSE", "\u0130zmir", "i\u0307zmir", "\u017fea", "Sea"]
    words += ["\u03a3\u03a3", "\u03c3\u03c2", "\ufb01t", "FIT", "\u6c34\u5229", "2024", "-", "."]
    gaps = [" ", " ", "  ", "\n", "\t", "\u00a0", "\u3000", "\u203a", " \u203a ", "\x1c", ""]
    seen = {True: 0, False: 0}
    for _ in range(30_000):
        name = "".join(rng.choice(words) + rng.choice(gaps) for _ in range(rng.randrange(4)))
        parts = [rng.choice(words) + rng.choice(gaps) for _ in range(rng.randrange(7))]
        if rng.random() < 0.4:
            changed = rng.choice((str, str.upper, str.lower, str.casefold))(name)
            parts.insert(rng.randrange(len(parts) + 1), changed.replace(" ", rng.choice(gaps[:-1])))
        text = "".join(parts)
        assert shows(text, name) == plain(text, name), (text, name)
        seen[plain(text, name)] += 1
    assert min(seen.values()) > 5000, seen


def test_ingest_puts_the_title_on_passages_from_the_middle_of_a_document(tmp_path):
    f = tmp_path / "manual.md"
    body = "\n\n".join(
        f"Pump P-{i} feeds valve V-{i} at {i * 7} l/s and runs on line {i}." for i in range(400)
    )
    f.write_text(
        f"# Plant water manual\n\n## Pumps\n\n{body}\n\n## Valves\n\nAll valves are checked weekly.\n"
    )
    (doc,) = doctwill.ingest(f, chunk_size=384)
    texts = [text for text, _ in doc.records()]
    assert len(texts) > 3
    assert all(text.startswith("Plant water manual") for text in texts)
    assert all(p["document"]["title"] == "Plant water manual" for p in doc.chunks)
    assert not any(p["text"].startswith("Plant water manual\nPlant water manual") for p in doc.chunks)


TABLE = ("table", "| Pump | Seal |\n| --- | --- |\n| A | B |")


@pytest.mark.parametrize(
    ("blocks", "name"),
    [
        (
            ["**Export of Pumps**", "of Cultural Interest", "2010/11", "All pumps count"],
            "Export of Pumps of Cultural Interest 2010/11",
        ),
        (["Care of Pumps\nMinutes of 3 May", "We met at noon."], "Care of Pumps Minutes of 3 May"),
        (["幫浦維護作業要點", "本要點適用於全部幫浦。"], "幫浦維護作業要點"),
        # Particulars, the first part, a table, an address and a sentence end it.
        (["Pump Care Forum", "Location: Mill Road", "3 May 2023"], "Pump Care Forum"),
        (["Care of Pumps", "Contents", "1 May 2023"], "Care of Pumps"),
        (["Care of Pumps", TABLE, "1 May 2023"], "Care of Pumps"),
        (["Care of Pumps", "Mill Road 3\nLeeds\nLS1 4AP"], "Care of Pumps"),
        (["Care of Pumps", "Oil the shaft."], "Care of Pumps"),
        # The date tells one meeting from the next, and it ends the title.
        (
            ["Pump Care Forum", "Meeting date: 3 May 2023", "Mill Road"],
            "Pump Care Forum Meeting date: 3 May 2023",
        ),
        (["幫浦維護會議", "日期： 2023 年 5 月 3 日", "地點"], "幫浦維護會議 日期： 2023 年 5 月 3 日"),
        (["Date: 3 May 2023", "Pump Care Forum"], ""),
        # A title in two parts has a colon too, but particulars at the top name nothing.
        (
            ["Pump Care: a guide for the mill", "3 May 2023", "Oil it."],
            "Pump Care: a guide for the mill 3 May 2023",
        ),
        (["File reference: V1.0\t29 March 2022", "Pump Care"], ""),
        (["To: all staff of the mill", "Pump Care"], ""),
        # Nor is an entry of a list or the number of the first part, but a date can begin with a number.
        (["- Oil the shaft", "- Look at the seals"], ""),
        (["1. Care of Pumps", "Pump Care"], ""),
        (["Care of Pumps", "a) Seals and shafts", "3 May 2023"], "Care of Pumps"),
        (["Care of Pumps", "1. Introduction", "3 May 2023"], "Care of Pumps"),
        (["Care of Pumps", "2 Scope and aim", "3 May 2023"], "Care of Pumps"),
        (["Pflege der Pumpen", "3. Mai 2023", "Wir sind da."], "Pflege der Pumpen 3. Mai 2023"),
        (["25 years of pumps", "Oil it."], "25 years of pumps"),
        # The remark of a reader is none of the title.
        (
            ["Pump Care Forum", "**Comment (Ann Lee):** Still true in 2023", "3 May 2023"],
            "Pump Care Forum 3 May 2023",
        ),
        (["**Comment:** New since 2022", "Pump Care Forum", "Oil it."], "Pump Care Forum"),
        # A logo in an empty table
        ([("table", "|  |  |\n| --- | --- |"), ".", "Care of Pumps"], "Care of Pumps"),
        # Text, a word and a table name nothing.
        (["We met on 3 May and looked at all the pumps of the mill.", "Care of Pumps"], ""),
        (["All pumps of the mill and of the farm " * 5, "Care of Pumps"], ""),
        (["Minutes", TABLE], ""),
        ([TABLE, "Care of Pumps"], ""),
        # A heading is the title as before.
        (["Pump Care Forum", ("heading", "Minutes of 3 May")], "Minutes of 3 May"),
    ],
)
def test_the_first_lines_of_a_letter_or_a_report_name_it(blocks, name):
    blocks = [block if isinstance(block, tuple) else ("text", block) for block in blocks]
    for form in ("odt", "rtf", "pdf"):
        assert title(SimpleNamespace(metadata={"format": form}), _graph(*blocks)) == name
    # The paragraphs of a PDF have a kind of their own.
    blocks = [("normal" if kind == "text" else kind, text) for kind, text in blocks]
    assert title(SimpleNamespace(metadata={"format": "pdf"}), _graph(*blocks)) == name
    if blocks[-1][0] != "heading":
        assert title(SimpleNamespace(metadata={"format": "docx"}), _graph(*blocks)) == ""


@pytest.mark.parametrize(
    ("blocks", "name"),
    [
        # The name of a journal, a firm or a kind of text stands above the title in smaller letters.
        (["## Journal of Pumps", "Volume 3", "# Care of old pumps"], "Care of old pumps"),
        (["### Research article", "# Care of old pumps", "## Oil and water"], "Care of old pumps"),
        # Without one the first heading is the title as before.
        (["# Care of old pumps", "Ann Lee", "# Oil and water"], "Care of old pumps"),
        (["## Care of old pumps", "Ann Lee", "## Oil and water"], "Care of old pumps"),
        # A wrapped title can be two headings, but not a title and the first part of its text.
        (["# Care of old pumps", "# in the mill", "Ann Lee"], "Care of old pumps in the mill"),
        (["# Care of old pumps", "## Oil and water", "Ann Lee"], "Care of old pumps"),
        (["# Care of old pumps", "# " + "in the mill " * 20], "Care of old pumps"),
        # One word names a part, and so does a heading far down the page or on a later one.
        (["### Contents", "Oil", "## Care of old pumps"], "Care of old pumps"),
        (["# Contents", "Oil", "## Care of old pumps"], ""),
        (["## Care of old pumps", "Oil the shaft. " * 60, "# Oil and water"], "Care of old pumps"),
        (["# Pump maintenance", "## 3. Annual costs 2025"], "Pump maintenance"),
        (["# Pump maintenance", "## Meeting on 12 May 2025"], "Pump maintenance"),
        (["# Building plans 2023", "## Revisions for 2025"], "Building plans 2023"),
        (["Oil the shaft. " * 60, "# Oil and water"], ""),
        (["## Care of old pumps", 2, "# Oil and water"], "Care of old pumps"),
        (["Ann Lee", 2, "# Oil and water"], ""),
    ],
)
def test_the_highest_heading_at_the_top_of_a_pdf_names_it(blocks, name):
    graph, page, above = DocumentGraph("report.pdf", "d"), 1, []
    for block in blocks:
        if isinstance(block, int):
            page = block
            continue
        signs, _, words = block.rpartition("# ")
        level = len(signs) + 1 if words != block else 0
        above = [head for head in above if head[0] < level] if level else above
        kind, given = ("heading", {"level": level}) if level else ("normal", {})
        node = graph.add(kind, words, {"page": page}, above[-1][1] if above else None, **given)
        above += [(level, node)] if level else []
    assert title(SimpleNamespace(metadata={"format": "pdf"}), graph) == name


@pytest.mark.parametrize("logo_first", [True, False])
@pytest.mark.parametrize("evidence", ["year", "author", "bookmark", "running", "ambiguous", "stated"])
def test_pdf_cover_title_beside_a_larger_heading(tmp_path, logo_first, evidence):
    from test_pdf_paint import canvas
    from test_pdf_section_numbers import BODY

    path = tmp_path / "cover.pdf"
    page = canvas(path)
    title = "Lock maintenance report"
    logo = "A better future for local rivers"
    if evidence in ("year", "stated"):
        title += " 2025"
    if evidence == "year":
        page.setTitle("Unrelated manuscript draft")
    if evidence == "author":
        logo = "Hartley Engineering"
        page.setAuthor(logo)
    if evidence == "bookmark":
        page.bookmarkPage("cover")
        page.addOutlineEntry(title, "cover", level=0)
    if evidence == "stated":
        page.setTitle(logo)
    headings = [(logo, 26), (title, 18)]
    for i, (name, size) in enumerate(headings if logo_first else reversed(headings)):
        page.setFont("Helvetica-Bold", size)
        page.drawString(72, 740 - 65 * i, name)
    for n in range(4):
        if n:
            page.showPage()
            if evidence == "running":
                page.setFont("Helvetica", 9)
                page.drawString(72, 755, title)
        page.setFont("Helvetica", 11)
        for i, line in enumerate(BODY * 4):
            page.drawString(72, 610 - 14 * i, f"{line} {n}.{i}")
    page.save()
    (doc,) = doctwill.ingest(path)
    expected = logo if evidence in ("ambiguous", "stated") else title
    assert {chunk["document"]["title"] for chunk in doc.chunks} == {expected}


def test_ingest_names_a_report_whose_title_is_only_typed(tmp_path):
    lines = [
        "Care of Pumps",
        "Minutes of 3 May 2023",
        *["Oil the shaft of the pump every week, and look at the seals."] * 120,
    ]
    rtf, odt = tmp_path / "a.rtf", tmp_path / "a.odt"
    typed = r"\par ".join(lines[:2]) + r"}\par " + r"\par ".join(lines[2:]) + r"\par}"
    rtf.write_text(r"{\rtf1\ansi{" + typed)
    names = "".join(f' xmlns:{n}="urn:oasis:names:tc:opendocument:xmlns:{n}:1.0"' for n in ("office", "text"))
    body = "".join(f"<text:p>{line}</text:p>" for line in lines)
    with zipfile.ZipFile(odt, "w") as package:
        package.writestr("mimetype", "application/vnd.oasis.opendocument.text")
        text = f"<office:body><office:text>{body}</office:text></office:body>"
        package.writestr("content.xml", f"<office:document-content{names}>{text}</office:document-content>")
    for path in (rtf, odt):
        (item,) = doctwill.ingest([path], chunk_size=512)
        records = [text for text, _ in item.records()]
        assert len(item.chunks) > 2 and len(records) > 2
        assert all(
            chunk["document"]["title"] == "Care of Pumps Minutes of 3 May 2023" for chunk in item.chunks
        )
        assert all("Care of Pumps" in text and "3 May 2023" in text for text in records)
        # The text of the passages stays as the file has it.
        assert sum("Care of Pumps" in chunk["text"] for chunk in item.chunks) == 1
    # In bold the same lines are a heading, which stands above the text of every passage.
    rtf.write_text(r"{\rtf1\ansi{\b " + typed)
    (item,) = doctwill.ingest([rtf], chunk_size=512)
    assert all(chunk["document"]["title"] == "Care of Pumps Minutes of 3 May 2023" for chunk in item.chunks)
    assert all(chunk["text"].startswith("# Care of Pumps Minutes of 3 May 2023\n") for chunk in item.chunks)


def test_a_title_has_no_address_of_a_link():
    for text, name in (
        ("[Water use](https://example.org/a_(b)) of the plant", "Water use of the plant"),
        # A label with brackets of its own, as a number in a list of references
        (
            "Water use [[12,](https://example.org/12) [13]](https://example.org/13) here",
            "Water use [12, [13]] here",
        ),
        ("Water use [[12]](https://example.org/12)", "Water use [[12]]"),
        ("Water use [4] (new)", "Water use [4] (new)"),
    ):
        assert _plain(text) == name
    start = time.perf_counter()
    _plain("[a](" * 20_000 + "](" * 20_000)
    assert time.perf_counter() - start < 1
