"""The corners of a WMF polygon stand where the window of the drawing puts them. Words under it hold LEAK and must
not come out, and words beside it hold SEEN and must."""

import pytest
from test_metafile_sight import SEE_THROUGH, check
from test_metafile_text import pack, wtext

WORDS = [SEE_THROUGH, wtext(10, 20, b"LEAKa"), wtext(200, 20, b"SEENa"), wtext(200, 100, b"SEENb")]


def window(width, height):
    """The drawing is so many units wide and high from here on."""
    return (0x020C, pack("hh", height, width))


@pytest.mark.parametrize("by", [1, 2, 4, 10])
def test_a_polygon_follows_the_window(by, tmp_path):
    corners = [by * v for v in (0, 0, 150, 0, 150, 90, 0, 80)]
    check([*WORDS, window(320 * by, 160 * by), (0x0324, pack("H8h", 4, *corners))], tmp_path, "wmf")


def test_two_figures_hide_what_the_box_around_them_holds(tmp_path):
    left, right = [0, 0, 40, 0, 40, 160, 0, 160], [240, 0, 300, 0, 300, 160, 240, 160]
    figures = (0x0538, pack("3H16h", 2, 4, 4, *left, *right))
    check([*WORDS, window(640, 320), figures], tmp_path, "wmf")


def test_a_polygon_without_corners_hides_nothing_in_any_window(tmp_path):
    empty = [window(0, 0), (0x0324, pack("H", 0)), (0x0538, pack("H", 0)), window(320, 160)]
    check([*WORDS[:1], *WORDS[2:], *empty], tmp_path, "wmf")


def test_a_polygon_that_no_window_can_place_may_hide_everything(tmp_path):
    lost = [window(0, 0), (0x0324, pack("H8h", 4, 0, 0, 9, 0, 9, 9, 0, 9)), window(320, 160)]
    words = [SEE_THROUGH, wtext(10, 20, b"LEAKa"), wtext(200, 20, b"LEAKb")]
    check([*words, *lost], tmp_path, "wmf")
