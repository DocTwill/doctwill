"""A library that fails on a page is asked for a second opinion only. Its panic is no message for the user."""

import subprocess
import sys

from test_pdf_characters import stream, write

READ = "import sys, doctwill; sys.stdout.buffer.write(doctwill.load(sys.argv[1]).content.encode())"


def test_a_second_reader_fails_without_a_message(tmp_path):
    # Many numbers ask for a second opinion. The font has no name for the last letter, neither in
    # its character map nor in an encoding, and the second reader gives up on that.
    rows = [f"Station {n:03} {n * 37 % 1000:03} {n * 91 % 1000:03}Z" for n in range(40)]
    shown = [b"1 0 0 1 72 %d Tm (%s) Tj" % (740 - 16 * i, row.encode()) for i, row in enumerate(rows)]
    text = b"BT /F 10 Tf\n%s\nET\n%s" % (b"\n".join(shown), b"% no text\n" * 4000)
    signs = sorted(set("".join(rows)) - {"Z"})
    names = b"\n".join(b"<%02X> <%04X>" % (ord(c), ord(c)) for c in signs)
    cmap = b"""begincmap
1 begincodespacerange
<00> <FF>
endcodespacerange
%d beginbfchar
%s
endbfchar
endcmap""" % (len(signs), names)
    page = b"/Resources<</Font<</F 5 0 R>>>>"
    font = b"/Type/Font/Subtype/Type1/BaseFont/Sample/FirstChar 32/LastChar 126"
    path = write(
        tmp_path / "stations.pdf",
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R%s>>" % page,
            4: stream(text),
            5: b"<<%s/ToUnicode 6 0 R/Widths[%s]>>" % (font, b" 600" * 95),
            6: stream(cmap),
        },
    )
    done = subprocess.run([sys.executable, "-I", "-c", READ, str(path)], capture_output=True, check=False)
    assert done.returncode == 0, done.stderr
    assert b"Station 007 259 637" in done.stdout
    assert done.stderr == b""
