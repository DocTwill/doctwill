"""Generated PDFs: one case for each condition of the links between pages, where only that condition decides."""

from itertools import pairwise

import pytest
from test_pdf_table_parts import PROSE, W, grid, link, make, parts, prose, site, unlinked


def lots(tag, start, count=20):
    """Rows of four columns. Nothing but their places says that they go on."""
    return [site(n, tag) for n in range(start, start + count)]


# The rows next to the break


def test_wide_gap_ends_the_rows(tmp_path):
    def second(page):
        page.rows(60, [("Ort, Datum", "Unterschrift"), ("Linz, 4. Mai", "für den Vorstand")], xs=(110, 370))
        page.rows(190, lots("Lager", 20))

    unlinked(make(tmp_path / "gap.pdf", lambda page: page.rows(490, lots("Lager", 0)), second))


def test_paragraph_above_the_rows_ends_them(tmp_path):
    def second(page):
        page.rows(prose(page, 60, PROSE[:2]) + 4, lots("Magazijn", 20))

    unlinked(make(tmp_path / "prose.pdf", lambda page: page.rows(490, lots("Magazijn", 0)), second))


def test_rows_of_many_lines_have_four_cells_once(tmp_path):
    note = ["zum Aushang", "mit Datum und", "Namen, in zwei", "Sprachen, gut", "lesbar auch bei", "Regen"]

    def page(y, start, count):
        def draw(page):
            for n in range(start, start + count):
                page.rows(y + 78 * (n - start), [(f"Punkt {n}", note[0], f"{n + 3} Tage", f"Halle {n % 4}")])
                for k, words in enumerate(note[1:], 1):
                    page.text(240, y + 78 * (n - start) + 11 * k, words)

        return draw

    part, _, _ = link(make(tmp_path / "lines.pdf", page(200, 0, 7), page(60, 7, 7)))
    assert part["signal"] == "aligned_columns"


def test_three_equal_places_of_eight_are_chance(tmp_path):
    def page(y, xs, start):
        rows = [tuple(f"A{100 * k + 7 * n}" for k in range(1, 9)) for n in range(start, start + 20)]
        return lambda page: page.rows(y, rows, xs=xs)

    first = page(490, (60, 112, 180, 232, 300, 352, 420, 472), 0)
    unlinked(make(tmp_path / "fit.pdf", first, page(60, (60, 141, 180, 261, 300, 381, 441, 501), 20)))


def test_panels_of_every_page_are_no_cells(tmp_path):
    words = ["Fiets te koop", "Kat vermist", "Kamer te huur", "Gratis hout", "Oppas gezocht", "Boot te koop"]

    def page(shift):
        def draw(page):
            page.box(50, 60, 246, 680)
            page.box(302, 60, 246, 680)
            page.rows(80, [(words[(n + shift) % 6], words[(n * 5 + 2) % 6]) for n in range(46)], xs=(60, 312))

        return draw

    unlinked(make(tmp_path / "panels.pdf", page(0), page(1)))


@pytest.mark.parametrize(
    "names", [None, ("Pflicht der Gemeinde", "Zuständige Behörde", "Frist und Nachweis")]
)
def test_cells_of_long_words_need_a_header_of_three_cells(tmp_path, names):
    def page(y, start, count):
        def draw(page):
            top = y
            if names:
                page.rows(y, [names], xs=(60, 230, 400), font="Helvetica-Bold")
                top += 16
            rows = [
                (
                    f"Anlagen {n} regelmäßig prüfen",
                    f"Amt {n} für Umwelt und Wasserbau",
                    f"jährlich bis zum Ende des {n}. Monats",
                )
                for n in range(start, start + count)
            ]
            page.rows(top, rows, xs=(60, 230, 400))

        return draw

    path = make(tmp_path / "long.pdf", page(420, 0, 22), page(90, 22, 30))
    if names:
        assert link(path)[0]["signal"] == "repeated_header"
    else:
        unlinked(path)


def test_rows_without_a_letter_are_no_running_text(tmp_path):
    times = [tuple(f"{n % 24:02d}:{minute}" for minute in ("04", "17", "29", "46")) for n in range(5, 45)]
    pages = (lambda page: page.rows(490, times[:19]), lambda page: page.rows(60, times[19:]))
    assert link(make(tmp_path / "times.pdf", *pages))[0]["signal"] == "aligned_columns"


def test_text_columns_that_go_on_are_no_table(tmp_path):
    def page(y, notice):
        def draw(page):
            if notice:
                page.text(60, 60, "(Fortsetzung)")
            left = [f"Der Verein lädt {y + n} alle Mitglieder" for n in range(20)]
            right = [f"am Abend {y + n} in das alte Haus ein" for n in range(20)]
            page.rows(y, zip(left, right, strict=True), xs=(60, 320))

        return draw

    unlinked(make(tmp_path / "story.pdf", page(490, False), page(80, True)))


# The header


def halves(head):
    """Two tables that share two columns of four, with the same lines above the rows."""

    def page(y, xs, start):
        def draw(page):
            page.rows(head(page, y), lots("Posten", start, 18), xs=xs)

        return draw

    return page(480, (60, 150, 260, 370), 0), page(114, (60, 150, 290, 390), 18)


def test_lines_that_both_pages_print_above_the_rows_can_be_no_header(tmp_path):
    def far(page, y):
        page.rows(y, [("Haushalt", "Entwurf", "", "Blatt der Kämmerei")], xs=(60, 150, 260, 370))
        return y + 44

    def narrow(page, y):
        page.rows(y, [("Nummer", "Betrag")], xs=(60, 150))
        return y + 14

    def sentence(page, y):
        page.text(60, y, "Alle Beträge in tausend Euro, auf ganze Zahlen gerundet")
        return y + 14

    def header(page, y):
        page.rows(y, [("Nummer", "Betrag", "", "Stand im Dezember")], xs=(60, 150, 260, 370))
        return y + 14

    for head in (far, narrow, sentence):
        unlinked(make(tmp_path / f"{head.__name__}.pdf", *halves(head)))
    assert link(make(tmp_path / "header.pdf", *halves(header)))[0]["signal"] == "repeated_header"


def test_header_at_another_height_is_no_running_line(tmp_path):
    names = ("Kommune", "Besøg", "Prøver", "Andel")

    def first(page):
        page.text(60, 50, "Brønde i kommunen", 14)
        page.rows(92, [names], font="Helvetica-Bold")
        page.rows(106, lots("Brønd", 0, 45))

    def second(page):
        page.rows(50, [names], font="Helvetica-Bold")
        page.rows(64, lots("Brønd", 45, 30))

    part, _, _ = link(make(tmp_path / "height.pdf", first, second))
    assert part["signal"] == "repeated_header" and part["box"][1] < 50


def test_group_of_rows_in_a_merged_cell_and_a_lone_cell_are_rows(tmp_path):
    def second(label):
        def draw(page):
            page.box(60, 50, 360, 16)
            page.text(200, 61, label, font="Helvetica-Bold")
            grid(page, 66, lots("Saal", 20, 12), bold=0)

        return draw

    def alone(page):
        grid(page, 50, [("", "samt Bühne", "", ""), *lots("Saal", 20, 12)], bold=0)

    def first(page):
        grid(page, 420, lots("Saal", 0, 20), bold=0)

    link(make(tmp_path / "merged.pdf", first, second("Säle im Süden")))
    link(make(tmp_path / "alone.pdf", first, alone))


def test_names_of_the_columns(tmp_path):
    def page(head, rule=False, above=True):
        def first(page):
            if above:
                page.text(60, 440, "Table 4. Besøg og prøver")
            y = page.rows(456 if above else 60, head)
            if rule:
                page.rule(y - 9)
            page.rows(y + 2, lots("Brønd", 0, 18 if above else 46))

        def second(page):
            if above:
                page.text(60, 60, "Table 4 (continued)")
            page.rows(76, lots("Brønd", 60, 18))

        return first, second

    def names(name, *pages):
        return link(make(tmp_path / f"{name}.pdf", *pages))[0]["header"]

    # Words over several columns begin it and the line across the table ends it.
    head = [("", "i årets løb", "", ""), ("Kommune", "Besøg", "Prøver", "Andel")]
    assert names("rule", *page(head, True)) == "i årets løb / Kommune | Besøg | Prøver | Andel"
    # Words stand above numbers.
    assert names("words", *page(head[1:])) == "Kommune | Besøg | Prøver | Andel"
    # The first row of a page without a title can be one in the middle of a table.
    assert names("middle", *page([("Brønd X", "ukendt", "ukendt", "ukendt")], above=False)) is None


# The caption and the rows that belong to it


def test_caption_between_two_tables_names_neither(tmp_path):
    def first(between):
        def draw(page):
            if between:
                page.rows(440, lots("Quai", 0, 5), xs=(60, 200, 300))
            page.text(60, 512, "Tableau 7. Quais du port")
            page.rows(528, lots("Quai", 10, 16))

        return draw

    def second(page):
        page.rows(60, lots("Quai", 26, 20))

    for between, caption in ((True, None), (False, "Tableau 7. Quais du port")):
        path = make(tmp_path / f"{between}.pdf", first(between), second)
        assert link(path)[0]["caption"] == caption


def test_caption_below_the_last_part_names_all_parts(tmp_path):
    def last(page):
        page.text(60, page.rows(60, lots("Cais", 90, 12)) + 6, "Tabela 6. Cais do porto")

    pages = (
        lambda page: page.rows(90, lots("Cais", 0, 46)),
        lambda page: page.rows(60, lots("Cais", 46, 44)),
        last,
    )
    found = parts(make(tmp_path / "below.pdf", *pages))
    assert [p["caption"] for p in found] == ["Tabela 6. Cais do porto"] * 2


def test_title_of_a_caption_ends_at_a_line_that_is_drawn_behind_it(tmp_path):
    def page(caption, below, start):
        def draw(page):
            for n, words in enumerate(caption):
                page.text(60, 440 + 18 * n, words)
            y = 440 + 18 * len(caption)
            page.rule(y - 12)
            page.text(60, y, below)
            page.rows(y + 14, lots("Pozo", start, 18))

        return draw

    def second(page):
        page.rows(60, [("Tabla 4", "(continuación)")], xs=(60, 300))
        page.rows(76, lots("Pozo", 60, 12), xs=(60, 220, 300, 400))

    def caption(name, *args):
        return link(make(tmp_path / f"{name}.pdf", page(*args, 0), second))[0]["caption"]

    assert (
        caption("ends", ["Tabla 4. Pozos del distrito"], "Datos de la oficina")
        == "Tabla 4. Pozos del distrito"
    )
    # The line between the number and the title is part of the style.
    assert caption("bare", ["Tabla 4"], "Pozos del distrito") == "Tabla 4 Pozos del distrito"


@pytest.mark.parametrize("pieces", [False, True])
def test_lines_drawn_over_and_under_a_table_tell_its_size(tmp_path, pieces):
    def rule(page, y):
        sides = (60, 130, 200, 280) if pieces else (60, 280)
        for x0, x1 in pairwise(sides):
            page.rule(y, x0, x1 - pieces)

    def page(y, caption, start, count):
        def draw(page):
            page.text(60, y, caption)
            rule(page, y + 6)
            end = page.rows(
                y + 18, [site(n, "Szyb")[:3] for n in range(start, start + count)], xs=(60, 130, 200)
            )
            rule(page, end - 8)
            page.rows(end + 4, [("* dane wstępne",), ("** szacunek",)])
            prose(page, 60, [line[:40] for line in PROSE * 12], x=310)

        return draw

    path = make(
        tmp_path / "size.pdf", page(500, "Table 5. Szyby", 0, 12), page(60, "Table 5 (continued)", 12, 12)
    )
    (part,) = parts(path)
    x0, _, x1, y1 = part["box"]
    assert 55 < x0 < 62 and 200 < x1 < 285 and y1 < 60 + 18 + 14 * 12


def test_line_above_the_footer_closes_no_table(tmp_path):
    def page(y, caption, start):
        def draw(page):
            page.text(60, y, caption)
            page.rule(y + 6)
            end = page.rows(y + 18, lots("Kaivo", start, 8))
            prose(page, end + 30)
            page.rule(748)
            page.text(60, 760, "Vesilaitos")

        return draw

    path = make(tmp_path / "footer.pdf", page(400, "Table 5. Kaivot", 0), page(60, "Table 5 (continued)", 8))
    (part,) = parts(path)
    assert part["box"][3] < 60 + 18 + 14 * 8


def test_border_between_two_words_makes_two_cells(tmp_path):
    def page(y, start, count):
        rows = [(f"Nr. {n}", f"{n + 30} kg", f"{n + 11} m") for n in range(start, start + count)]
        return lambda page: grid(page, y, rows, xs=(60, 90, 118, 150), bold=0)

    part, _, _ = link(make(tmp_path / "narrow.pdf", page(520, 10, 14), page(50, 24, 14)))
    assert part["first_rows"].startswith("Nr. 24 | 54 kg | 35 m")


def test_sideways_table_beside_upright_lines(tmp_path):
    def page(caption, start):
        def draw(page):
            page.text(60, 40, "Rapport annuel sur les puits de la commune")
            page.canvas.translate(W, 0)
            page.canvas.rotate(90)
            page.canvas.setFont("Helvetica", 9)
            page.canvas.drawString(70, 500, caption)
            for n in range(start, start + 12):
                for x, value in zip((70, 250, 380, 520), site(n, "Puits"), strict=True):
                    page.canvas.drawString(x, 480 - 14 * (n - start), value)

        return draw

    (part,) = parts(make(tmp_path / "beside.pdf", page("Tableau 3. Puits", 0), page("Tableau 3 (suite)", 12)))
    assert "Puits 11" in part["last_rows"] and "Puits 12" in part["first_rows"]
