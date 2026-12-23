"""Binary PowerPoint (.ppt / .pps) shapes hidden by [MS-ODRAW] 0x03BF (fHidden + fUsefHidden)."""

import hashlib
import io
import json
import struct
import zipfile

import doctwill
import pytest
from test_hidden_pictures import compound_file, padded, ppt_holder, ppt_record, ppt_shape
from test_ppt_outline import ppt_table_group

CLEAR = 0xE391C05F
FLAGS = 0x03BF
FHIDDEN = 0x0002_0002
FUSE_ONLY = 0x0002_0000
FHIDDEN_ONLY = 0x0000_0002
HIDE = [(FLAGS, FHIDDEN)]
MASTER, SLIDE, NOTES = 0x80000000, 256, 512


def chars(text: str) -> bytes:
    return ppt_record(0x0FA0, text.encode("utf-16-le"))


def text_header(kind: int) -> bytes:
    return ppt_record(0x0F9F, struct.pack("<I", kind))


def fopt(props: list[tuple[int, int]], rec_type: int = 0xF00B) -> bytes:
    body = b"".join(struct.pack("<HI", pid, val) for pid, val in props)
    return ppt_record(rec_type, body, instance=len(props), version=3)


def text_shape(text: str, props: list[tuple[int, int]] | None = None, *, extra_fopt: bytes = b"") -> bytes:
    children = [ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)]
    if props:
        children.append(fopt(props))
    if extra_fopt:
        children.append(extra_fopt)
    children.append(ppt_holder(0xF00D, text_header(4), chars(text)))
    return ppt_holder(0xF004, *children)


def outline_ref_shape(slot: int, props: list[tuple[int, int]] | None = None) -> bytes:
    children = [ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)]
    if props:
        children.append(fopt(props))
    children.append(ppt_holder(0xF00D, ppt_record(0x0F9E, struct.pack("<i", slot))))
    return ppt_holder(0xF004, *children)


def group_shape(*members: bytes, props: list[tuple[int, int]] | None = None) -> bytes:
    head_children = [ppt_record(0xF00A, struct.pack("<II", 1024, 1), instance=1, version=2)]
    if props:
        head_children.append(fopt(props))
    return ppt_holder(0xF003, ppt_holder(0xF004, *head_children), *members)


def persist(place: int, name: int, texts: int = 0) -> bytes:
    """SlidePersistAtom: persistIdRef, flags, numberTexts, slideId, reserved."""
    return ppt_record(0x03F3, struct.pack("<IIiII", place, 0, texts, name, 0))


def blip(png: bytes, name: bytes | None = None) -> bytes:
    """The record of a PNG in the Pictures stream, which begins with a digest."""
    return ppt_record(0xF01E, (name or hashlib.md5(png).digest()) + b"\xff" + png, instance=0x6E0)


def entry(record: bytes, at: int, *, name: bytes | None = None, size: int | None = None) -> bytes:
    """One entry of the list of pictures: the digest, the size and the place of a record."""
    size = len(record) if size is None else size
    fields = (6, 6, name or record[8:24], 0xFF, size, 1, at, 0)
    return ppt_record(0xF007, struct.pack("<BB16sH4I", *fields), instance=6, version=2)


def document(
    slides,
    outline=(),
    notes=(),
    first_number=1,
    fonts=(),
    listed=(),
    margins=b"",
    size=(0, 0),
    bare_titles=False,
) -> bytes:
    """The fonts, the list of the pictures, the headers and footers, and the lists of the masters, of the
    slides with the outline of the first, and of the notes."""
    atom = struct.pack("<ii24xHHBBH", *size, first_number, 0, 0, bare_titles, 0)
    atom = ppt_record(0x03E9, atom, version=1)
    names = [name.encode("utf-16-le").ljust(64, b"\0") + b"\0\0\4\0" for name in fonts]
    entities = (ppt_record(0x0FB7, name, instance=place) for place, name in enumerate(names))
    atom += ppt_holder(0x03F2, ppt_holder(0x07D5, *entities)) if fonts else b""
    atom += ppt_holder(0x040B, ppt_holder(0xF000, ppt_holder(0xF001, *listed))) if listed else b""
    lists = margins + ppt_record(0x0FF0, persist(2, MASTER), instance=1, version=0xF)
    entries = [persist(place, SLIDE + at, len(outline)) for at, place in enumerate(slides)]
    entries[1:1] = outline
    lists += ppt_record(0x0FF0, b"".join(entries), instance=0, version=0xF)
    if notes:
        named = b"".join(persist(place, NOTES + at) for at, place in enumerate(notes))
        lists += ppt_record(0x0FF0, named, instance=2, version=0xF)
    objects = ppt_record(0x0FC3, struct.pack("<IIIIII", 1, 0, 7, 3, 0, 0))
    return ppt_holder(0x03E8, atom, ppt_holder(0x0409, ppt_holder(0x0FCC, objects)), lists)


def drawing(*shapes: bytes) -> bytes:
    patriarch = ppt_holder(0xF004, ppt_record(0xF00A, struct.pack("<II", 1024, 5), instance=0, version=2))
    return ppt_holder(0x040C, ppt_holder(0xF002, ppt_holder(0xF003, patriarch, *shapes)))


def slide(*shapes: bytes, notes: int = 0, follows_master: bool = True) -> bytes:
    # SlideAtom: geom(4), rgPlaceholderTypes(8), masterIdRef(4), notesIdRef(4), slideFlags(2), unused(2)
    atom = struct.pack("<I8sIIHH", 0, bytes(8), MASTER, notes, int(follows_master), 0)
    return ppt_holder(
        0x03EE,
        ppt_record(0x03EF, atom, version=2),
        drawing(*shapes),
        ppt_record(0x07F0, bytes(32), instance=1),
    )


def build_deck(
    *,
    slide_shapes: list[bytes],
    master_shapes: list[bytes] | None = None,
    outline_entries: list[bytes] | None = None,
    follows_master: bool = True,
    more_slides: tuple = (),
    notes_shapes: list[bytes] | None = None,
    earlier: bytes = b"",
    lost: tuple = (),
    pictures: tuple = (),
    listed: tuple | None = None,
    first_number: int = 1,
    fonts: tuple = (),
    margins: bytes = b"",
    size: tuple = (0, 0),
    styles: tuple = (),
    bare_titles: bool = False,
) -> bytes:
    """A deck with one master, which holds `styles`, and a directory of its parts. `earlier` is what
    earlier saves left in the file, and the directory names wrong places for the slides in `lost`.
    `pictures` are PNG files or records of the Pictures stream, and `listed` the entries of their list,
    which has their order otherwise."""
    kept = [blip(each) if each.startswith(b"\x89PNG") else each for each in pictures]
    if listed is None:
        listed = [entry(each, sum(map(len, kept[:at]))) for at, each in enumerate(kept)]
    texts = [slide_shapes, *more_slides]
    places = range(3, 3 + len(texts))
    notes = [] if notes_shapes is None else [3 + len(texts)]
    parts = [
        document(
            places,
            outline_entries or (),
            notes,
            first_number,
            fonts,
            listed,
            margins,
            size,
            bare_titles,
        ),
        ppt_holder(0x03F8, *styles, drawing(*(master_shapes or ()))),
        *(slide(*own, notes=NOTES * bool(notes), follows_master=follows_master) for own in texts),
    ]
    if notes:
        atom = ppt_record(0x03F1, struct.pack("<IHH", SLIDE, 0, 0), version=1)
        parts.append(ppt_holder(0x03F0, atom, drawing(*notes_shapes)))
    stream, offsets = earlier, []
    for place, part in enumerate(parts, 1):
        offsets.append(len(stream) + 4 * (place in lost))
        stream += part
    directory = len(stream)
    stream += ppt_record(0x1772, struct.pack(f"<{1 + len(parts)}I", 1 | len(parts) << 20, *offsets))
    edit = len(stream)
    stream += ppt_record(0x0FF5, struct.pack("<IHBBIIIIHH", 256, 0, 0, 3, 0, directory, 1, 4, 1, 0))
    user = ppt_record(0x0FF6, struct.pack("<IIIHHBBHI", 0x14, CLEAR, edit, 0, 0x03F4, 3, 0, 0, 8))
    streams = {"PowerPoint Document": padded(stream), "Current User": user.ljust(4096, b"\0")}
    if pictures:
        streams["Pictures"] = padded(b"".join(kept))
    return compound_file(streams)


@pytest.mark.parametrize("ext", ["ppt", "pps"])
def test_hidden_master_and_slide_shapes_are_withheld(tmp_path, ext):
    data = build_deck(
        master_shapes=[
            text_shape("VISIBLE_MASTER_BANNER"),
            text_shape("HIDDEN_MASTER_SECRET", [(FLAGS, FHIDDEN)]),
        ],
        slide_shapes=[
            text_shape("VISIBLE_SLIDE_BODY"),
            text_shape("HIDDEN_SLIDE_SECRET", [(FLAGS, FHIDDEN)]),
        ],
    )
    path = tmp_path / f"hidden_master.{ext}"
    path.write_bytes(data)

    doc = doctwill.load(str(path))
    assert "VISIBLE_SLIDE_BODY" in doc.content
    assert "VISIBLE_MASTER_BANNER" in doc.content
    assert "HIDDEN_MASTER_SECRET" not in doc.content
    assert "HIDDEN_SLIDE_SECRET" not in doc.content
    assert doc.metadata["hidden_content"] == {"shapes": 2}
    assert not doc.warnings

    ing = next(iter(doctwill.ingest(str(path))))
    ing_text = "\n".join(c["text"] for c in ing.chunks)
    assert "VISIBLE_SLIDE_BODY" in ing_text
    assert "VISIBLE_MASTER_BANNER" in ing_text
    assert "HIDDEN_MASTER_SECRET" not in ing_text
    assert "HIDDEN_SLIDE_SECRET" not in ing_text
    assert ing.hidden_content == {"shapes": 2}


def test_hidden_groups_and_flag_semantics():
    data = build_deck(
        slide_shapes=[
            text_shape("FLAG_WITHOUT_USE_STAYS", [(FLAGS, FHIDDEN_ONLY)]),
            text_shape("USE_WITH_ZERO_STAYS", [(FLAGS, FUSE_ONLY)]),
            text_shape(
                "TERTIARY_UNHIDE_STAYS",
                [(FLAGS, FHIDDEN)],
                extra_fopt=fopt([(FLAGS, FUSE_ONLY)], rec_type=0xF122),
            ),
            text_shape(
                "UNRELATED_FLAG_KEEPS_HIDDEN",
                [(FLAGS, FHIDDEN)],
                extra_fopt=fopt([(FLAGS, 0x0001_0001)], rec_type=0xF122),
            ),
            group_shape(
                text_shape("VIS_GRP_CHILD_SHOWN"),
                text_shape("VIS_GRP_CHILD_HIDDEN", [(FLAGS, FHIDDEN)]),
            ),
            group_shape(
                text_shape("HID_GRP_CHILD_ONE"),
                text_shape("HID_GRP_CHILD_TWO"),
                props=[(FLAGS, FHIDDEN)],
            ),
        ]
    )
    doc = doctwill.load_bytes("groups.ppt", data)
    for visible in (
        "FLAG_WITHOUT_USE_STAYS",
        "USE_WITH_ZERO_STAYS",
        "TERTIARY_UNHIDE_STAYS",
        "VIS_GRP_CHILD_SHOWN",
    ):
        assert visible in doc.content
    for hidden in (
        "UNRELATED_FLAG_KEEPS_HIDDEN",
        "VIS_GRP_CHILD_HIDDEN",
        "HID_GRP_CHILD_ONE",
        "HID_GRP_CHILD_TWO",
    ):
        assert hidden not in doc.content
    # 1 standalone hidden + 1 hidden child in visible group + 1 hidden group (counted once) = 3.
    assert doc.metadata["hidden_content"] == {"shapes": 3}
    assert not doc.warnings


def test_hidden_shape_with_outline_text_ref_does_not_leak():
    data = build_deck(
        outline_entries=[
            text_header(1),
            chars("VISIBLE_OUTLINE_SLOT"),
            text_header(1),
            chars("HIDDEN_OUTLINE_SLOT"),
        ],
        slide_shapes=[
            outline_ref_shape(0),
            outline_ref_shape(1, [(FLAGS, FHIDDEN)]),
        ],
    )
    doc = doctwill.load_bytes("outline_hidden.ppt", data)
    assert "VISIBLE_OUTLINE_SLOT" in doc.content
    assert "HIDDEN_OUTLINE_SLOT" not in doc.content
    assert doc.metadata["hidden_content"] == {"shapes": 1}


def test_truncated_master_fopt_fails_closed():
    # Shape claims 4 FOPT entries (24 bytes) in a 6-byte body: cannot prove visibility, so master fails closed.
    bad_fopt = ppt_record(0xF00B, bytes(6), instance=4, version=3)
    bad_master_shape = ppt_holder(
        0xF004,
        ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2),
        bad_fopt,
        ppt_holder(0xF00D, text_header(4), chars("UNVERIFIED_MASTER_TEXT")),
    )
    data = build_deck(
        master_shapes=[bad_master_shape],
        slide_shapes=[text_shape("VISIBLE_SLIDE_STAYS")],
    )
    doc = doctwill.load_bytes("truncated_master.ppt", data)
    assert "VISIBLE_SLIDE_STAYS" in doc.content
    assert "UNVERIFIED_MASTER_TEXT" not in doc.content
    assert doc.metadata.get("incomplete") is True
    assert doc.warnings


def told(tmp_path, data: bytes, **options):
    """The document, and all that a reader or an index gets of it."""
    path = tmp_path / "deck.ppt"
    path.write_bytes(data)
    doc = doctwill.load(str(path), **options)
    passages = doctwill.convert(str(path), to="chunks")
    indexed = [each.chunks for each in doctwill.ingest(str(path))]
    return doc, json.dumps([doc.content, passages, indexed], default=str, ensure_ascii=False)


def places(doc):
    return [(block.get("source") or {}).get("slide") for block in doc.blocks]


def complex_fopt(pid: int, data: bytes, rec_type: int = 0xF00B) -> bytes:
    """A property table with one property whose value stands behind it."""
    return ppt_record(rec_type, struct.pack("<HI", pid | 0x8000, len(data)) + data, instance=1, version=3)


CUT_TABLE = ppt_record(0xF00B, bytes(6), instance=4, version=3)


def test_a_hidden_text_does_not_come_back_from_the_outline(tmp_path):
    # Where no slide has a text, the shared reader takes the outline of the deck for its slides.
    outline = [text_header(0), chars("LEAK title")]
    data = build_deck(slide_shapes=[outline_ref_shape(0, HIDE)], outline_entries=outline)
    doc, everything = told(tmp_path, data)
    assert "LEAK" not in everything and not doc.content.strip()
    assert doc.metadata["slide_count"] == 1 and doc.metadata["hidden_content"] == {"shapes": 1}
    master = [text_shape("LEAK banner", HIDE), text_shape("SEEN banner")]
    data = build_deck(slide_shapes=[], master_shapes=master, outline_entries=outline)
    doc, everything = told(tmp_path, data)
    assert "LEAK" not in everything and "SEEN banner" in doc.content


def test_a_deck_without_text_shows_nothing_of_earlier_saves(tmp_path):
    old = document([3], [text_header(0), chars("LEAK deleted title")])
    old += slide(text_shape("LEAK deleted words"), outline_ref_shape(0))
    doc, everything = told(tmp_path, build_deck(slide_shapes=[], more_slides=([], []), earlier=old))
    assert "LEAK" not in everything and not doc.content.strip()
    assert doc.metadata["slide_count"] == 3 and "hidden_content" not in doc.metadata


def test_a_table_alone_stays_on_its_slide(tmp_path):
    cells = [((0, 0, 100, 50), "Dose"), ((100, 0, 200, 50), "Mice")]
    cells += [((0, 50, 100, 90), "5 mg"), ((100, 50, 200, 90), "12")]
    old = document([3]) + slide(text_shape("LEAK deleted words"))
    more = ([ppt_table_group(cells)], [])
    doc, everything = told(tmp_path, build_deck(slide_shapes=[], more_slides=more, earlier=old))
    assert "LEAK" not in everything and "| 5 mg | 12 |" in doc.content
    assert doc.metadata["slide_count"] == 3 and set(places(doc)) == {2}


def test_pictures_alone_stay_on_their_slides_and_a_hidden_one_does_not_show(tmp_path):
    image = pytest.importorskip("PIL.Image")
    pictures = []
    for colour in ("red", "green", "blue"):
        image.new("RGB", (40, 30), colour).save(out := io.BytesIO(), format="PNG")
        pictures.append(out.getvalue())
    # A later table that says nothing about hiding leaves the word of the first.
    again = fopt([(FLAGS, 0x0400_0400)], rec_type=0xF122)
    secret = ppt_holder(0xF004, ppt_shape(pib=2, flags=FHIDDEN)[8:] + again)
    slides = ([], [secret], [ppt_shape(pib=3)])
    data = build_deck(slide_shapes=[ppt_shape(pib=1)], more_slides=slides, pictures=pictures)
    doc, _ = told(tmp_path, data, extract_images=True)
    assert doc.metadata["slide_count"] == 4 and doc.metadata["hidden_content"] == {"pictures": 1}
    # Nothing in them can be text, so they leave no sign in it.
    assert [image["source"]["slide"] for image in doc.images] == [1, 4] and places(doc) == []


def test_a_damaged_shape_is_withheld_and_its_neighbours_stay(tmp_path):
    head = ppt_holder(0xF004, ppt_record(0xF00A, struct.pack("<II", 1024, 1), version=2), CUT_TABLE)
    curved = complex_fopt(0x00C0, "LEAK curved".encode("utf-16-le"), 0xF121)
    shapes = [
        text_shape("SEEN one"),
        text_shape("LEAK one", extra_fopt=CUT_TABLE),
        ppt_holder(0xF003, head, text_shape("LEAK two"), group_shape(text_shape("LEAK three"))),
        ppt_holder(0xF004, ppt_record(0xF00A, struct.pack("<II", 1024, 0), version=2), curved, CUT_TABLE),
        text_shape("SEEN two"),
    ]
    data = build_deck(slide_shapes=shapes, more_slides=([text_shape("SEEN three")],))
    doc, everything = told(tmp_path, data)
    assert "LEAK" not in everything
    assert all(f"SEEN {n}" in everything for n in ("one", "two", "three"))
    assert doc.metadata["incomplete"] is True and len(doc.warnings) == 1
    assert "hidden_content" not in doc.metadata


def test_a_shape_with_a_damaged_length_does_not_speak_for_its_neighbours(tmp_path):
    # Its flags can be read, and so can those of the shapes behind it, which seem to stand in it.
    first = text_shape("SEEN one")
    first = first[:4] + struct.pack("<I", 0x7FFF_FFFF) + first[8:]
    hidden = group_shape(text_shape("LEAK two"), props=HIDE)
    shapes = [first, text_shape("LEAK one", HIDE), text_shape("SEEN two"), hidden, text_shape("SEEN three")]
    doc, everything = told(tmp_path, build_deck(slide_shapes=shapes))
    assert "LEAK" not in everything and all(f"SEEN {n}" in everything for n in ("one", "two", "three"))
    assert doc.metadata["hidden_content"] == {"shapes": 2} and not doc.warnings


@pytest.mark.parametrize("cut", ["shape", "cell"])
def test_a_table_beside_a_damaged_and_a_hidden_shape_stays_whole(tmp_path, cut):
    rows = [("Year", "Ayr", "Hol"), ("1998", "3", "41"), ("1999", "5", "38")]
    cells = [
        ((100 * x, 50 * y, 100 * x + 100, 50 * y + 50), text)
        for y, row in enumerate(rows)
        for x, text in enumerate(row)
    ]
    table = ppt_table_group(cells)
    if cut == "cell":
        # The table keeps its grid around a cell that may be hidden.
        damaged, last = text_shape("SEEN one"), ppt_holder(0xF00D, text_header(4), chars("38"))
        at = table.index(last)
        cell = table.rindex(ppt_holder(0xF004)[:4], 0, at)
        body = table[cell + 8 : at] + CUT_TABLE + ppt_holder(0xF00D, text_header(4), chars("LEAK cell"))
        table = ppt_holder(0xF003, table[8:cell] + ppt_holder(0xF004, body))
    else:
        damaged = text_shape("LEAK one", extra_fopt=CUT_TABLE)
    shapes = [damaged, table, text_shape("LEAK two", HIDE), text_shape("SEEN two")]
    doc, everything = told(tmp_path, build_deck(slide_shapes=shapes))
    assert "LEAK" not in everything and "SEEN two" in everything
    lines = [line for line in doc.content.splitlines() if line.startswith("|") and "---" not in line]
    seen = [tuple(cell.strip() for cell in line.strip("|").split("|")) for line in lines]
    assert seen == (rows if cut == "shape" else [*rows[:2], ("1999", "5", "")])
    assert doc.metadata["incomplete"] is True and len(doc.warnings) == 1
    assert doc.metadata["hidden_content"] == {"shapes": 1}


def package(words: str) -> bytes:
    """A shape as DrawingML in the table of a shape without a text of its own (`metroBlob`)."""
    names = 'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"'
    names += ' xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"'
    body = f"<p:txBody><a:p><a:r><a:t>{words}</a:t></a:r></a:p></p:txBody>"
    with zipfile.ZipFile(out := io.BytesIO(), "w") as archive:
        archive.writestr("drs/shapexml.xml", f"<p:sp {names}>{body}</p:sp>")
    return complex_fopt(0x03A9, out.getvalue(), 0xF122)


@pytest.mark.parametrize("hide", [False, True])
def test_all_that_a_hidden_shape_can_say_is_withheld(tmp_path, hide):
    says = "LEAK" if hide else "SEEN"
    flags = fopt(HIDE, 0xF121) if hide else b""

    def bare(*records):
        return ppt_holder(0xF004, ppt_record(0xF00A, struct.pack("<II", 1024, 0), version=2), *records, flags)

    cells = [((0, 0, 100, 50), f"{says} head"), ((100, 0, 200, 50), f"{says} side")]
    cells += [((0, 50, 100, 90), f"{says} 5"), ((100, 50, 200, 90), f"{says} 12")]
    table = ppt_table_group(cells)
    if hide:
        first = ppt_holder(0xF004)[:4]
        at = table.index(first, 8)
        size = struct.unpack_from("<I", table, at + 4)[0]
        table = ppt_holder(
            0xF003, ppt_holder(0xF004, table[at + 8 : at + 8 + size], flags), table[at + 8 + size :]
        )
    shapes = [
        text_shape("SEEN first"),
        bare(package(f"{says} package")),
        bare(complex_fopt(0x00C0, f"{says} curved".encode("utf-16-le"))),
        bare(ppt_holder(0xF011, ppt_record(0x0BC1, struct.pack("<I", 7)))),
        table,
    ]
    notes = [text_shape("SEEN note"), text_shape(f"{says} aside", extra_fopt=flags)]
    notes = [each.replace(text_header(4), text_header(2)) for each in notes]
    doc, everything = told(tmp_path, build_deck(slide_shapes=shapes, notes_shapes=notes))
    assert "SEEN first" in everything and "SEEN note" in everything
    if hide:
        assert "LEAK" not in everything and "worksheet" not in everything and "|" not in doc.content
        assert doc.metadata["hidden_content"] == {"shapes": 3, "notes": 1}
    else:
        assert all(f"SEEN {n}" in everything for n in ("package", "curved", "aside", "head", "side", "12"))
        assert "worksheet" in everything and "| SEEN 5 | SEEN 12 |" in doc.content


def test_a_deleted_shape_does_not_show(tmp_path):
    gone = text_shape("LEAK deleted").replace(struct.pack("<II", 1024, 0), struct.pack("<II", 1024, 8))
    doc, everything = told(tmp_path, build_deck(slide_shapes=[gone, text_shape("SEEN")]))
    assert "LEAK" not in everything and "SEEN" in doc.content


def test_a_deck_that_hides_words_and_lost_a_slide_gives_no_text(tmp_path):
    # An older slide may show what the last save hides, and nobody can tell which slide is the older.
    more = ([text_shape("SEEN two")],)
    doc, everything = told(
        tmp_path, build_deck(slide_shapes=[text_shape("SEEN one")], more_slides=more, lost=(4,))
    )
    assert "SEEN one" in doc.content
    hides = [text_shape("LEAK", HIDE), text_shape("Yield")]
    doc, everything = told(tmp_path, build_deck(slide_shapes=hides, more_slides=more, lost=(4,)))
    assert "LEAK" not in everything and not doc.content.strip()
    assert doc.metadata["incomplete"] is True and doc.warnings
