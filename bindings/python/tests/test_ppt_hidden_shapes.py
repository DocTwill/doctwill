"""Binary PowerPoint (.ppt / .pps) shapes hidden by [MS-ODRAW] 0x03BF (fHidden + fUsefHidden)."""

import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file, padded, ppt_holder, ppt_record

CLEAR = 0xE391C05F
FLAGS = 0x03BF
FHIDDEN = 0x0002_0002
FUSE_ONLY = 0x0002_0000
FHIDDEN_ONLY = 0x0000_0002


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


def build_deck(
    *,
    slide_shapes: list[bytes],
    master_shapes: list[bytes] | None = None,
    outline_entries: list[bytes] | None = None,
    follows_master: bool = True,
) -> bytes:
    """Build a valid binary PPT deck with PersistDirectory, one MainMaster (id=0x80000000), and one Slide."""
    master_id = 0x80000000
    slide_id = 256
    # SlidePersistAtom: persistIdRef, flags, numberTexts, slideId, reserved
    master_persist = ppt_record(0x03F3, struct.pack("<IIiII", 2, 0, 0, master_id, 0))
    slide_persist = ppt_record(0x03F3, struct.pack("<IIiII", 3, 0, len(outline_entries or ()), slide_id, 0))
    slwt_masters = ppt_record(0x0FF0, master_persist, instance=1, version=0xF)
    slwt_slides = ppt_record(0x0FF0, slide_persist + b"".join(outline_entries or ()), instance=0, version=0xF)
    document = ppt_holder(0x03E8, slwt_masters, slwt_slides)

    patriarch = ppt_holder(0xF004, ppt_record(0xF00A, struct.pack("<II", 1024, 5), instance=0, version=2))
    m_drawing = ppt_holder(0x040C, ppt_holder(0xF002, ppt_holder(0xF003, patriarch, *(master_shapes or ()))))
    main_master = ppt_holder(0x03F8, m_drawing)

    # SlideAtom: geom(4), rgPlaceholderTypes(8), masterIdRef(4), notesIdRef(4), slideFlags(2), unused(2)
    slide_flags = 1 if follows_master else 0
    slide_atom = ppt_record(
        0x03EF, struct.pack("<I8sIIHH", 0, bytes(8), master_id, 0, slide_flags, 0), version=2
    )
    s_drawing = ppt_holder(0x040C, ppt_holder(0xF002, ppt_holder(0xF003, patriarch, *slide_shapes)))
    slide = ppt_holder(0x03EE, slide_atom, s_drawing)

    off_doc = 0
    off_master = len(document)
    off_slide = off_master + len(main_master)
    stream = document + main_master + slide
    off_pdir = len(stream)
    pdir = ppt_record(0x1772, struct.pack("<IIII", 1 | (3 << 20), off_doc, off_master, off_slide))
    stream += pdir
    off_edit = len(stream)
    stream += ppt_record(0x0FF5, struct.pack("<IHBBIIIIHH", 256, 0, 0, 3, 0, off_pdir, 1, 4, 1, 0))
    user = ppt_record(0x0FF6, struct.pack("<IIIHHBBHI", 0x14, CLEAR, off_edit, 0, 0x03F4, 3, 0, 0, 8))
    return compound_file({"PowerPoint Document": padded(stream), "Current User": user.ljust(4096, b"\0")})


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
