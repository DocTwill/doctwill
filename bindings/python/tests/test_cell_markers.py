import doctwill
import pytest
from test_inner_tables import KINDS, PORTS, Grids, grid, write


@pytest.mark.parametrize("kind", KINDS)
def test_markers_identify_the_parent_table_and_cell(tmp_path, kind):
    path = write(tmp_path / f"ports.{kind}", PORTS)
    plain = doctwill.load(path)
    marked = doctwill.load(path, location_markers=True)
    words = doctwill.convert(path, to="text", location_markers=True)
    for row, table in enumerate(marked.tables[1:], 2):
        label = f"Table 1, row {row}, column 4"
        assert label not in plain.content
        assert f"<!-- {label} -->" in marked.content
        assert label in words
        start = marked.blocks[table["start_block"]]["start"]
        assert marked.content.encode()[:start].rstrip().endswith(f"<!-- {label} -->".encode())
    assert Grids(doctwill.convert(path, to="html", location_markers=True)).tables == [grid(PORTS)]
