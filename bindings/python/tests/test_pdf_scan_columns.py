"""The text layer of a scan: invisible, one matrix for each word, a font of size 1.

Programs for text recognition write such layers. The size stands in the matrix,
which also fits each word to its width in the picture.
"""

import itertools

import doctwill
import pytest
from test_pdf_characters import scan
from test_pdf_second_font import FIRST, write

FACES = FIRST | dict.fromkeys(b"bghq", 556) | dict.fromkeys(b"kvxyz", 500)
FACES |= {b"f"[0]: 278, b"l"[0]: 222, b"j"[0]: 222, b"w"[0]: 722}
STORY = (
    "the river falls slowly in late summer and the boats wait near the old mill while farmers bring grain from the"
    " hills to the market where traders weigh each load and write the price in a long book before the evening bell"
    " rings over the square and the last carts leave for the villages beyond the bridge"
)


def layer(path, starts, measure, size=9, lines=18):
    """Columns of `lines` lines at the given places. Returns the words of each."""
    out, columns, story = [scan(612, 792) + b"BT 3 Tr /F1 1 Tf"], [], STORY.split()
    for number, start in enumerate(starts):
        words, column = itertools.cycle(story[7 * number :] + story[: 7 * number]), []
        word = next(words)
        for line in range(lines):
            x = start
            while x == start or x + sum(FACES[c] for c in word.encode()) * size / 1000 <= start + measure:
                column.append(word)
                stretch = 1.02 if len(column) % 3 == 0 else 1
                place = size * stretch, size, x, 720 - 11 * line, word.encode()
                out.append(b"%.3f 0 0 %.3f %.2f %.2f Tm (%s )Tj" % place)
                x += (sum(FACES[c] for c in word.encode()) / 1000 + 0.3) * size
                word = next(words)
        columns.append(" ".join(column))
    content = b"\n".join([*out, b"ET"])
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        4: b"<</Length %d>>\nstream\n%s\nendstream" % (len(content), content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    }
    write(path, objects)
    return columns


@pytest.mark.parametrize("gutter", [8, 12, 16])
def test_three_columns_of_a_scan_are_read_one_after_another(tmp_path, gutter):
    columns = layer(tmp_path / "scan.pdf", [54 + n * (150 + gutter) for n in range(3)], 150)
    text = " ".join(doctwill.load(str(tmp_path / "scan.pdf")).content.split())
    assert [column in text for column in columns] == [True] * 3
