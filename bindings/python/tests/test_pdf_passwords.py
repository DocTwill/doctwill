"""Only the current trailer determines whether the document is locked."""

import hashlib
import re
import struct
from io import BytesIO

import doctwill
import pytest
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from reportlab.lib.pdfencrypt import StandardEncryption
from reportlab.pdfgen.canvas import Canvas


def make_pdf(text, password):
    stream = BytesIO()
    lock = None
    if password is not None:
        lock = StandardEncryption(password, ownerPassword="publisher", canCopy=0, strength=128)
    page = Canvas(stream, encrypt=lock, invariant=1, pageCompression=0)
    page.drawString(40, 700, text)
    page.save()
    return stream.getvalue()


@pytest.mark.parametrize("prefix", [False, True])
@pytest.mark.parametrize("locked", [False, True])
def test_standard_revision_three_tries_only_the_empty_user_password(prefix, locked):
    # A concatenation can have duplicate object numbers and a second xref
    # measured from the later header. The stale prefix is not a fallback.
    current = make_pdf("Current issue", "restricted" if locked else "")
    assert b"/R 3" in current and b"/V 2" in current
    data = (make_pdf("Previous issue", None) if prefix else b"") + current
    if locked:
        with pytest.raises(doctwill.DocumentError, match="password"):
            doctwill.load_bytes("pages.pdf", data)
    else:
        doc = doctwill.load_bytes("pages.pdf", data)
        assert doc.content.strip() == "Current issue"
        assert doc.metadata["page_routes"] == ["native"]


def literal(data):
    """A PDF literal string holding `data` byte for byte, as some writers put the file identifier."""
    return b"(" + data.replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)") + b")"


@pytest.mark.parametrize("written", ["hex", "literal"])
def test_a_file_identifier_of_any_bytes_in_a_classic_trailer_opens_the_file(written):
    # The key of an encrypted file comes from the bytes of the first /ID string.
    data = make_pdf("Current issue", "")
    found = re.search(rb"/ID\s*\[\s*<([0-9a-fA-F]+)>\s*<([0-9a-fA-F]+)>\s*\]", data)
    first, second = (bytes.fromhex(part.decode()) for part in found.groups())
    assert b"trailer" in data[: found.start()] and max(first) >= 0x80
    if written == "literal":
        data = (
            data[: found.start()] + b"/ID [%s %s]" % (literal(first), literal(second)) + data[found.end() :]
        )
    doc = doctwill.load_bytes("pages.pdf", data)
    assert doc.content.strip() == "Current issue"


def aes(key, data, iv=bytes(16), pad=True):
    if pad:
        data = data + bytes([16 - len(data) % 16]) * (16 - len(data) % 16)
    coder = Cipher(algorithms.AES(key), modes.CBC(iv)).encryptor()
    return coder.update(data) + coder.finalize()


def revision_five(user, owner, key):
    """The /Encrypt entry of AES-256 revision 5 (Adobe's extension level 3, Algorithms 3.8 and 3.9)."""
    salts = [bytes([n]) * 8 for n in (1, 2, 3, 4)]
    u = hashlib.sha256(user + salts[0]).digest() + salts[0] + salts[1]
    ue = aes(hashlib.sha256(user + salts[1]).digest(), key, pad=False)
    o = hashlib.sha256(owner + salts[2] + u).digest() + salts[2] + salts[3]
    oe = aes(hashlib.sha256(owner + salts[3] + u).digest(), key, pad=False)
    hexed = b"/O<%s>/U<%s>/OE<%s>/UE<%s>" % tuple(v.hex().encode() for v in (o, u, oe, ue))
    crypt = b"/CF<</StdCF<</AuthEvent/DocOpen/CFM/AESV3/Length 32>>>>/StmF/StdCF/StrF/StdCF"
    return b"<</Filter/Standard/V 5/R 5/Length 256/P -3392%s%s>>" % (hexed, crypt)


def locked_pdf(text, user=b"", owner=b"publisher", key=bytes(range(32)), wrapped=None, handler=None):
    """The page tree sits in an encrypted object stream, as Acrobat writes it."""

    def sealed(data):
        return bytes(range(16, 32)) + aes(key, data, bytes(range(16, 32)))

    font = b"/Resources<</Font<</F1<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>>>"
    packed = [b"<</Type/Pages/Kids[3 0 R]/Count 1>>", b"<</Type/Page/Parent 2 0 R/Contents 4 0 R%s>>" % font]
    index = b"2 0 3 %d " % (len(packed[0]) + 1)
    stream = sealed(index + packed[0] + b"\n" + packed[1])
    content = sealed(b"BT /F1 12 Tf 72 700 Td (%s) Tj ET" % text)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        4: b"<</Length %d>>stream\n%s\nendstream" % (len(content), content),
        5: b"<</Type/ObjStm/N 2/First %d/Length %d>>stream\n%s\nendstream"
        % (len(index), len(stream), stream),
        6: handler or revision_five(user, owner, wrapped or key),
    }
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number, body in objects.items():
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    offsets[7] = len(out)
    rows = {0: (0, 0, 65535), 2: (2, 5, 0), 3: (2, 5, 1)} | {n: (1, at, 0) for n, at in offsets.items()}
    data = b"".join(struct.pack(">BIH", *rows[n]) for n in range(8))
    ident = b"<%s><%s>" % (b"ab" * 16, b"ab" * 16)
    entries = b"/Type/XRef/W[1 4 2]/Size 8/Root 1 0 R/Encrypt 6 0 R/ID[%s]/Length %d" % (ident, len(data))
    out += b"7 0 obj\n<<%s>>stream\n%s\nendstream\nendobj\n" % (entries, data)
    out += b"startxref\n%d\n%%%%EOF\n" % offsets[7]
    return bytes(out)


@pytest.mark.parametrize("empty", ["user", "owner"])
def test_aes_256_revision_five_opens_with_an_empty_password(empty):
    # The hash of the password and the key salt unwraps the file key from /UE or /OE;
    # it is not the key itself.
    passwords = {"user": b"secret", "owner": b"publisher"} | {empty: b""}
    doc = doctwill.load_bytes("rules.pdf", locked_pdf(b"Safety rules for users", **passwords))
    assert doc.content.strip() == "Safety rules for users"


def test_aes_256_revision_five_with_both_passwords_stays_locked():
    with pytest.raises(doctwill.DocumentError, match="rules.pdf is protected by a password"):
        doctwill.load_bytes("rules.pdf", locked_pdf(b"Safety rules for users", user=b"secret"))


def test_pages_that_do_not_decrypt_are_refused_in_plain_words():
    # The empty password matches, but /UE wraps another key: the object stream decrypts to noise.
    data = locked_pdf(b"Safety rules for users", wrapped=bytes(32))
    with pytest.raises(
        doctwill.DocumentError, match="rules.pdf is encrypted, and its pages could not be decrypted"
    ):
        doctwill.load_bytes("rules.pdf", data)


@pytest.mark.parametrize(
    "handler",
    [
        b"<</Filter/Standard/V 3/R 3/Length 128/P -4/O<%s>/U<%s>>>" % (b"00" * 32, b"00" * 32),
        b"<</Filter/Adobe.PubSec/SubFilter/adbe.pkcs7.s5/V 4/R 4/Recipients[<3082>]>>",
    ],
    ids=["unpublished algorithm", "certificate"],
)
def test_encryption_that_cannot_be_undone_is_refused_in_plain_words(handler):
    data = locked_pdf(b"Safety rules for users", handler=handler)
    with pytest.raises(
        doctwill.DocumentError, match="rules.pdf is encrypted in a way that cannot be undone here"
    ):
        doctwill.load_bytes("rules.pdf", data)
