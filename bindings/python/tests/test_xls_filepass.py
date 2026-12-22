"""Build BIFF8 streams from the MS-XLS and MS-OFFCRYPTO record descriptions."""

import hashlib
import struct

import doctwill
import pytest
from test_damaged_xls import compound, excel_95, packed, wages, workbook, xlwt

DEFAULT = "VelvetSweatshop"
FILEPASS = 0x002F
CLEAR = {0x0809, FILEPASS, 0x0194, 0x0195, 0x00E1, 0x0196, 0x0138}
SALT, VERIFIER = bytes(range(16)), bytes(range(16, 32))


def rc4(key, data):
    """The published cipher, so that the tests need no package for it."""
    state = list(range(256))
    j = 0
    for i in range(256):
        j = (j + state[i] + key[i % len(key)]) % 256
        state[i], state[j] = state[j], state[i]
    i = j = 0
    out = bytearray()
    for byte in data:
        i = (i + 1) % 256
        j = (j + state[i]) % 256
        state[i], state[j] = state[j], state[i]
        out.append(byte ^ state[(state[i] + state[j]) % 256])
    return bytes(out)


def test_the_cipher_of_the_tests_is_the_published_one():
    # RFC 6229, a key of 40 bits.
    assert rc4(bytes([1, 2, 3, 4, 5]), bytes(16)).hex() == "b2396305f03dc027ccc3524a0a1118a8"


def lock(method, password):
    """The FilePass payload and the key for a given BIFF block."""
    if method == "xor":
        assert password == DEFAULT
        # Method 1 with the 15-byte default and a single pad byte.
        check = 0
        for byte in reversed(bytes([len(password)]) + password.encode()):
            check = ((check << 1) & 0x7FFF) ^ (check >> 14) ^ byte
        return struct.pack("<HHH", 0, 0xB359, check ^ 0xCE4B), None

    password = password.encode("utf-16-le")
    if method == "rc4":
        first = hashlib.md5(password).digest()[:5]
        seed = hashlib.md5((first + SALT) * 16).digest()[:5]

        def key(block):
            return hashlib.md5(seed + struct.pack("<I", block)).digest()

        proof = rc4(key(0), VERIFIER + hashlib.md5(VERIFIER).digest())
        return struct.pack("<HHH", 1, 1, 1) + SALT + proof, key

    version, bits = method
    seed = hashlib.sha1(SALT + password).digest()

    def key(block):
        digest = hashlib.sha1(seed + struct.pack("<I", block)).digest()
        return digest[:5].ljust(16, b"\0") if bits in (0, 40) else digest[: bits // 8]

    name = "Microsoft Enhanced Cryptographic Provider v1.0\0".encode("utf-16-le")
    header = struct.pack("<8I", 12, 0, 0x6801, 0x8004, bits, 1, 0, 0) + name
    proof = rc4(key(0), VERIFIER + hashlib.sha1(VERIFIER).digest())
    prefix = struct.pack("<HHHII", 1, version, 2, 12, len(header))
    verifier = struct.pack("<I16s16sI20s", 16, SALT, proof[:16], 20, proof[16:])
    return prefix + header + verifier, key


def plain(formula=False):
    book = xlwt.Workbook()
    sheet = book.add_sheet("Entrepôt")
    sheet.write(0, 0, "Zone")
    sheet.write(0, 1, "Stock")
    for i in range(1, 125):
        sheet.write(i, 0, "internal-row" if i == 5 else f"倉庫 {i}")
        sheet.write(i, 1, 17 * i)
    sheet.row(5).hidden = True
    if formula:
        sheet.write(125, 0, "Sum")
        sheet.write(125, 1, xlwt.Formula("B2+B3"))
    hidden = book.add_sheet("internal-name")
    hidden.write(0, 0, "internal-sheet")
    hidden.visibility = 2
    return book.get_biff_data()


def protected(raw, method, password=DEFAULT, damage=False, write_protect=False):
    info, key = lock(method, password)
    biff5 = raw[4:6] == b"\0\x05"
    if biff5:
        info = info[2:]
    if damage:
        info = info[:-1] + bytes([info[-1] ^ 1])
    extra = struct.pack("<HH", FILEPASS, len(info)) + info
    if write_protect:
        extra = struct.pack("<HH", 0x0086, 0) + extra
    first = 4 + struct.unpack_from("<H", raw, 2)[0]
    data = bytearray(raw[:first] + extra + raw[first:])
    if key:
        mask = b"".join(rc4(key(i), bytes(1024)) for i in range((len(data) + 1023) // 1024))
    else:
        mask = bytes.fromhex("87 6b 9a e2 1e e3 05 62 1e 69 96 60 98 6e 94 04")
    at = 0
    while at < len(data):
        tag, size = struct.unpack_from("<HH", data, at)
        start = at + 4
        at = start + size
        if tag in CLEAR:
            continue
        if tag == 0x0085:
            old = struct.unpack_from("<I", data, start)[0]
            struct.pack_into("<I", data, start, old + len(extra))
            start += 4
        for i in range(start, at):
            if key:
                data[i] ^= mask[i]
            else:
                rotated = ((data[i] << 5) | (data[i] >> 3)) & 255
                data[i] = rotated ^ mask[(size + i) % 16]
    return compound(data, name="Book" if biff5 else "Workbook")


@pytest.mark.parametrize("method", ["xor", "rc4", (2, 0), (3, 40), (4, 64), (4, 128)])
def test_fixed_password_preserves_cells_and_hidden_content(method):
    raw = plain()
    assert len(raw) > 3 * 1024
    data = protected(raw, method, write_protect=True)
    doc = doctwill.load_bytes("stock.xls", data, include_table_cells=True)
    control = doctwill.load_bytes("stock.xls", compound(raw), include_table_cells=True)
    assert "倉庫 124" in doc.content and doc.content == control.content
    assert doc.tables == control.tables
    assert doc.metadata["sha256"] == hashlib.sha256(data).hexdigest()
    assert doc.metadata["hidden_content"]["sheets"] == 1
    assert "internal" not in repr(doc.to_dict())
    with doctwill.read_workbook(data, xls_engine="native") as book:
        visible, hidden = book.sheets
        assert visible.name == "Entrepôt" and visible.hidden_rows == (6,)
        assert hidden.state == "veryHidden"
        assert list(visible.tables[0].iter_rows())[-1].values == ("倉庫 124", 2108)


@pytest.mark.parametrize("method", ["xor", "rc4", (4, 128)])
def test_rich_workbook_keeps_the_same_formula_route(method):
    raw = plain(formula=True)
    data = protected(raw, method)
    doc = doctwill.load_bytes("stock.xls", data, include_formulas=True)
    control = doctwill.load_bytes("stock.xls", compound(raw), include_formulas=True)
    assert "Sum" in doc.content and doc.content == control.content
    assert "internal" not in repr(doc.to_dict())
    with doctwill.read_workbook(data, include_formulas=True) as book:
        visible, hidden = book.sheets
        assert visible.formulas == {"B126": "=B2+B3"} and visible.hidden_rows == (6,)
        assert hidden.state == "veryHidden"
        assert list(visible.tables[0].iter_rows())[123].values == ("倉庫 124", 2108)


@pytest.mark.parametrize("method", ["xor", "rc4", (4, 128)])
def test_verifier_damage_is_a_password_refusal(method):
    refused(protected(plain(), method, damage=True))


@pytest.mark.parametrize("method", ["rc4", (4, 128)])
def test_other_open_password_is_never_used(method):
    refused(protected(plain(), method, password="other"))


@pytest.mark.parametrize(
    ("offset", "value"),
    [
        (2, 5),  # unsupported major version
        (4, 1),  # wrong minor version
        (6, 0x24),  # AES flag
        (10, 0xFFFFFFFF),  # header extends past FilePass
        (14, 4),  # conflicting flags
        (22, 0x660E),  # not RC4
        (26, 0x800C),  # not SHA-1
        (30, 129),  # key outside the allowed range
        (34, 24),  # provider is not an RC4 provider
    ],
)
def test_invalid_cryptoapi_header_stays_refused(offset, value):
    data = bytearray(protected(plain(), (4, 128)))
    start = data.index(struct.pack("<HHHH", FILEPASS, 200, 1, 4)) + 4
    struct.pack_into("<H" if offset < 6 else "<I", data, start + offset, value)
    refused(bytes(data))


def refused(data):
    with pytest.raises(doctwill.DocumentError) as e:
        doctwill.load_bytes("stock.xls", data)
    assert str(e.value) == (
        "invalid document: stock.xls is encrypted or protected by a password. Save a copy without encryption and read that"
    )
    with pytest.raises(doctwill.InvalidWorkbookError, match="password-protected workbook"):
        doctwill.read_workbook(data)


def test_protection_keeps_workbook_limits():
    data = protected(plain(), "rc4")
    with pytest.raises(doctwill.WorkbookLimitError, match="max_cells"):
        doctwill.read_workbook(data, limits=doctwill.WorkbookLimits(max_cells=5))


def test_excel_95_has_no_encryption_type_word():
    records = list(excel_95(wages()))
    control = workbook(records, name="Book")
    # The test CFB writer starts its one stream immediately after the header.
    raw = control[512 : 512 + len(packed(records))]
    doc = doctwill.load_bytes("ledger.xls", protected(raw, "xor"))
    assert "Tainan" in doc.content and "secret" not in repr(doc.to_dict())
    assert doc.content == doctwill.load_bytes("ledger.xls", control).content
    with pytest.raises(doctwill.DocumentError, match="password"):
        doctwill.load_bytes("ledger.xls", protected(raw, "xor", damage=True))
