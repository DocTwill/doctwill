"""Numbers attached to a word can be set above the baseline by a CSS length."""

import doctwill
import pytest


@pytest.mark.parametrize(
    "style", ["vertical-align:3px", "position:relative; top:-4px", "vertical-align:0.3em"]
)
@pytest.mark.parametrize("css", [False, True])
def test_small_numerals_shifted_by_length(style, css):
    style += ";font-size:70%"
    rule = f"<style>.mark{{{style}}}</style>" if css else ""
    attr = 'class="mark"' if css else f'style="{style}"'
    html = f"{rule}<p>Rating 10<span {attr}>4</span> cycles</p>"
    assert "10<sup>4</sup>" in doctwill.load_bytes("rating.html", html.encode()).content


@pytest.mark.parametrize(
    "style", ["vertical-align:3px", "position: absolute; top:-5px", "vertical-align:0px"]
)
def test_normal_size_annotations_are_not_exponents(style):
    html = f'<p>Size 10<span style="{style}">3</span> units</p>'
    assert "103" in doctwill.load_bytes("rating.html", html.encode()).content
