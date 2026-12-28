from base64 import b64encode

import doctwill
from test_ocr_objects import scan


def test_a_picture_in_a_grid_marks_the_right_row():
    uri = "data:image/png;base64," + b64encode(scan("CATALOG")).decode()
    data = f'<html><body><table><tr><th>Part</th><th>Photo</th><th>Price</th></tr><tr><td>Cable</td><td><img src="{uri}"></td><td>49</td></tr><tr><td>Clip</td><td>None</td><td>12</td></tr></table></body></html>'.encode()
    doc = doctwill.load_bytes("products.html", data, extract_images=True)
    row = next(line for line in doc.content.splitlines() if "Cable" in line)
    assert row.index("Cable") < row.index("img-") < row.index("49")
    assert doc.content.count("img-") == 1 and len(doc.images) == 1
