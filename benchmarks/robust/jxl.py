"""jxl.py : JPEG XL pictures alone and inside other files (finding 72 and after).

    jxl.py make OUT PICTURE... [--frames 100] [--width 8000] [--height 4000]
    jxl.py layers OUT [--frames 500] [--width 8000] [--height 4000] [--blend add]
    jxl.py check ENV OUT [--jobs 16] [--limit 60]

make needs imagecodecs (a JPEG XL encoder) in the Python that runs it; check needs only the reader of ENV. make writes:
- frames-N.jxl: N frames of WIDTH x HEIGHT grey (32 million pixels by default), black with a small white square,
  lossless, so a reader that draws each frame does N times the work of one;
- plain.jxl: one small picture, the control;
- for each PICTURE given (plain.jxl too) the same bytes as a picture of a workbook (XLSX), a Word file (DOCX), a
  presentation (PPTX), an ODT, a mail (an attachment and a picture of its HTML body) and a PDF (an attached file, and an
  image with the filter JXLDecode).
layers writes layers-N-BLEND.jxl: one still picture made of N frames (layers), each blended on the one before and kept
as a reference, so that drawing the picture draws all N frames. The encoder from PyPI writes several frames only as an
animation, so layers calls the libjxl it bundles (BSD) itself, through ctypes.
check reads each file with load and with a Loader that has tesseract and extract_images, each in a child of its own with
--limit seconds of processor time and 8 GiB, and prints the state, the seconds and the first notice.
"""

import argparse
import base64
import json
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import many

JXL_TYPE = '<Default Extension="jxl" ContentType="image/jxl"/>'


def with_jxl_type(data):
    """An OOXML package whose content types know the extension jxl."""
    import io
    import zipfile

    src = zipfile.ZipFile(io.BytesIO(data))
    parts = {i.filename: src.read(i.filename) for i in src.infolist()}
    parts["[Content_Types].xml"] = parts["[Content_Types].xml"].replace(
        b'<Default Extension="png" ContentType="image/png"/>',
        b'<Default Extension="png" ContentType="image/png"/>' + JXL_TYPE.encode(),
    )
    return many.zipped(parts)


def xlsx(pic):
    body = (
        '<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="p"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill>'
        '<a:blip r:embed="rId1"/></xdr:blipFill><xdr:spPr/></xdr:pic>'
    )
    return with_jxl_type(
        many.xlsx(
            1,
            lambda i: '<drawing r:id="rId1"/>',
            lambda i: [("rId1", "drawing", "../drawings/drawing1.xml")],
            {
                "xl/drawings/drawing1.xml": many.wsdr(many.anchor(body)),
                "xl/drawings/_rels/drawing1.xml.rels": many.rels([("rId1", "image", "../media/p.jxl")]),
                "xl/media/p.jxl": pic,
            },
        )
    )


def docx(pic):
    data = (
        f'<a:graphicData uri="{many.PIC}"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="p"/><pic:cNvPicPr/>'
        '</pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdP"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData>'
    )
    return with_jxl_type(
        many.docx(
            "<w:p><w:r><w:t>words beside the picture</w:t></w:r></w:p>" + many.inline(1, data),
            [("rIdP", "image", "media/p.jxl")],
            {"word/media/p.jxl": pic},
        )
    )


def pptx(pic):
    shape = (
        '<p:pic><p:nvPicPr><p:cNvPr id="3" name="p"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill>'
        '<a:blip r:embed="rIdP"/></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/>'
        "</a:xfrm></p:spPr></p:pic>"
    )
    return with_jxl_type(
        many.pptx(
            1,
            slide=lambda i: many.tree(many.ptext("words beside the picture") + shape),
            srels=lambda i: [("rIdP", "image", "../media/p.jxl")],
            parts={"ppt/media/p.jxl": pic},
        )
    )


def odt(pic):
    img = '<draw:image xlink:href="Pictures/p.jxl" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/>'
    return many.odf(
        "odt",
        f"<office:text><text:p>words beside the picture {many.odf_frames(1, img)}</text:p></office:text>",
        {"Pictures/p.jxl": ("image/jxl", pic)},
    )


def eml(pic):
    b64 = base64.encodebytes(pic).decode()
    return (
        "From: a@example.invalid\r\nTo: b@example.invalid\r\nSubject: a picture\r\nMIME-Version: 1.0\r\n"
        'Content-Type: multipart/mixed; boundary="M"\r\n\r\n--M\r\nContent-Type: multipart/related; boundary="R"\r\n\r\n'
        '--R\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>words beside the picture</p><img src="cid:p1">\r\n'
        f"--R\r\nContent-Type: image/jxl\r\nContent-ID: <p1>\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--R--\r\n"
        '--M\r\nContent-Type: image/jxl; name="p.jxl"\r\nContent-Disposition: attachment; filename="p.jxl"\r\n'
        f"Content-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--M--\r\n"
    ).encode()


def pdf(pic):
    """Page 1 draws the picture as an image with the filter JXLDecode; the file is also attached to the document."""
    img = (
        b"<</Type/XObject/Subtype/Image/Width 16/Height 16/ColorSpace/DeviceGray/BitsPerComponent 8/Filter/JXLDecode"
        b"/Length %d>>\nstream\n" % len(pic) + pic + b"\nendstream"
    )
    att = b"<</Type/EmbeddedFile/Subtype/image#2Fjxl/Length %d>>\nstream\n" % len(pic) + pic + b"\nendstream"
    objs = {
        1: b"<</Type/Catalog/Pages 2 0 R/Names<</EmbeddedFiles<</Names[(p.jxl) 7 0 R]>>>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R>>/XObject<</Im 6 0 R>>>>>>",
        4: many.stream(
            b"BT /F1 12 Tf 72 720 Td (words beside the picture) Tj ET q 200 0 0 200 72 400 cm /Im Do Q"
        ),
        5: many.FONT,
        6: img,
        7: b"<</Type/Filespec/F(p.jxl)/UF(p.jxl)/EF<</F 8 0 R>>>>",
        8: att,
    }
    return many.pdf(objs)


HOLDERS = {"xlsx": xlsx, "docx": docx, "pptx": pptx, "odt": odt, "eml": eml, "pdf": pdf}


def make(out, pictures, frames, width, height):
    import imagecodecs
    import numpy as np

    out.mkdir(parents=True, exist_ok=True)
    plain = imagecodecs.jpegxl_encode(np.full((16, 16), 128, np.uint8))
    (out / "plain.jxl").write_bytes(plain)
    stack = np.zeros((frames, height, width), np.uint8)
    stack[:, :64, :64] = (
        255  # a small square, the same on every frame: the file stays small (stripes made 24 MB)
    )
    data = imagecodecs.jpegxl_encode(stack, effort=1, numthreads=16)
    (out / f"frames-{frames}.jxl").write_bytes(data)
    print(f"frames-{frames}.jxl", len(data), "bytes,", frames, "frames of", width, "x", height)
    for path in [out / "plain.jxl"] + [Path(p) for p in pictures]:
        pic = path.read_bytes()
        for ext, f in HOLDERS.items():
            name = f"in-{ext}-{path.stem}.{ext}"
            (out / name).write_bytes(f(pic))
            print(name, len(pic), "bytes of picture")


CHILD = r"""
import json, resource, sys
mode, path = sys.argv[1], sys.argv[2]
out = {}
try:
    import doctwill
    loader = doctwill.Loader(ocr="tesseract", extract_images=True) if mode == "ocr" else doctwill.Loader()
    d = loader.load(path)
    out.update(state="ok", chars=len(d.content), said=[str(w)[:120] for w in d.warnings][:2])
except Exception as e:
    out.update(state=type(e).__name__, said=[str(e)[:120]])
me, kids = resource.getrusage(resource.RUSAGE_SELF), resource.getrusage(resource.RUSAGE_CHILDREN)
out.update(seconds=round(me.ru_utime + me.ru_stime + kids.ru_utime + kids.ru_stime, 1), mib=me.ru_maxrss // 1024)
print(json.dumps(out))
"""


def check(env, out, jobs, limit):
    many.CHILD = CHILD
    python = str(Path(env) / "bin" / "python")
    work = [(f, m) for f in sorted(out.iterdir()) if f.suffix != ".jsonl" for m in ("load", "ocr")]
    with ThreadPoolExecutor(jobs) as pool:
        got = list(pool.map(lambda fm: many.run(python, fm[1], fm[0], limit), work))
    with open(out / "results.jsonl", "w") as f:
        for (p, m), r in zip(work, got):
            f.write(json.dumps({"file": p.name, "mode": m, **r}) + "\n")
            said = (r.get("said") or [""])[0]
            print(f"{p.name:42} {m:5} {r['state']:22} {r['seconds']:6} s {r.get('mib', '-'):>6} MiB  {said}")


def layers(out, frames, width, height, blend):
    """One still picture of WIDTH x HEIGHT grey, made of FRAMES layers: frame i > 0 is blended (BLEND: add, replace, ...)
    on reference 1, which holds the frames before it, and is kept there in turn."""
    import ctypes

    import imagecodecs

    libs = Path(imagecodecs.__file__).resolve().parent.parent / "imagecodecs.libs"
    ctypes.CDLL(str(next(libs.glob("libjxl_cms-*"))), mode=ctypes.RTLD_GLOBAL)
    jxl = ctypes.CDLL(str(next(libs.glob("libjxl-*"))))
    threads = ctypes.CDLL(str(next(libs.glob("libjxl_threads-*"))))
    vp, sz, u32 = ctypes.c_void_p, ctypes.c_size_t, ctypes.c_uint32
    jxl.JxlEncoderCreate.restype = vp
    jxl.JxlEncoderFrameSettingsCreate.restype = vp
    jxl.JxlEncoderFrameSettingsCreate.argtypes = [vp, vp]
    threads.JxlThreadParallelRunnerCreate.restype = vp
    threads.JxlThreadParallelRunnerCreate.argtypes = [vp, sz]
    for f in (
        "JxlEncoderSetParallelRunner",
        "JxlEncoderSetBasicInfo",
        "JxlEncoderSetColorEncoding",
        "JxlEncoderSetFrameLossless",
        "JxlEncoderFrameSettingsSetOption",
        "JxlEncoderSetFrameHeader",
        "JxlEncoderAddImageFrame",
        "JxlEncoderProcessOutput",
    ):
        getattr(jxl, f).restype = ctypes.c_int
    jxl.JxlEncoderSetParallelRunner.argtypes = [vp, vp, vp]
    jxl.JxlEncoderSetBasicInfo.argtypes = [vp, vp]
    jxl.JxlEncoderSetColorEncoding.argtypes = [vp, vp]
    jxl.JxlEncoderSetFrameLossless.argtypes = [vp, ctypes.c_int]
    jxl.JxlEncoderFrameSettingsSetOption.argtypes = [vp, ctypes.c_int, ctypes.c_int64]
    jxl.JxlEncoderSetFrameHeader.argtypes = [vp, vp]
    jxl.JxlEncoderAddImageFrame.argtypes = [vp, vp, vp, sz]
    jxl.JxlEncoderProcessOutput.argtypes = [
        vp,
        ctypes.POINTER(ctypes.POINTER(ctypes.c_uint8)),
        ctypes.POINTER(sz),
    ]
    jxl.JxlEncoderCloseInput.argtypes = [vp]
    jxl.JxlEncoderInitBasicInfo.argtypes = [vp]
    jxl.JxlEncoderInitFrameHeader.argtypes = [vp]
    jxl.JxlColorEncodingSetToSRGB.argtypes = [vp, ctypes.c_int]

    def ok(status, what):
        if status != 0:
            raise RuntimeError(f"{what} failed: {status}")

    def field(buf, offset, value, kind=u32):
        kind.from_buffer(buf, offset).value = value

    enc = jxl.JxlEncoderCreate(None)
    runner = threads.JxlThreadParallelRunnerCreate(None, 32)
    ok(
        jxl.JxlEncoderSetParallelRunner(enc, ctypes.cast(threads.JxlThreadParallelRunner, vp), runner),
        "runner",
    )
    info = (ctypes.c_uint8 * 512)()
    jxl.JxlEncoderInitBasicInfo(info)
    # JxlBasicInfo of libjxl 0.13: the defaults below prove the offsets (8 bits, orientation 1, 3 colours, 10 ticks)
    assert (
        u32.from_buffer(info, 12).value,
        u32.from_buffer(info, 48).value,
        u32.from_buffer(info, 52).value,
        u32.from_buffer(info, 80).value,
    ) == (8, 1, 3, 10), "JxlBasicInfo is laid out otherwise"
    for offset, value in ((4, width), (8, height), (36, 1), (44, 0), (52, 1), (56, 0), (60, 0)):
        field(
            info, offset, value
        )  # xsize, ysize, uses_original_profile, have_animation, grey, no extra channels
    ok(jxl.JxlEncoderSetBasicInfo(enc, info), "basic info")
    colour = (ctypes.c_uint8 * 512)()
    jxl.JxlColorEncodingSetToSRGB(colour, 1)
    ok(jxl.JxlEncoderSetColorEncoding(enc, colour), "colour")
    settings = jxl.JxlEncoderFrameSettingsCreate(enc, None)
    ok(jxl.JxlEncoderSetFrameLossless(settings, 1), "lossless")
    # effort 2: at effort 1 libjxl takes its fast lossless path, which writes plain frames and drops the blending
    ok(jxl.JxlEncoderFrameSettingsSetOption(settings, 0, 2), "effort")
    ok(
        jxl.JxlEncoderFrameSettingsSetOption(settings, 26, 3), "group size"
    )  # groups of 1024 x 1024: a smaller file
    pixels = (ctypes.c_uint8 * (width * height))()
    for y in range(min(64, height)):
        ctypes.memset(ctypes.addressof(pixels) + y * width, 1, min(64, width))
    fmt = (ctypes.c_uint8 * 32)()
    field(fmt, 0, 1)
    field(fmt, 4, 2)  # one channel of JXL_TYPE_UINT8
    mode = {"replace": 0, "add": 1, "blend": 2, "muladd": 3, "mul": 4}[blend]
    data, chunk = bytearray(), 1 << 22
    store = (ctypes.c_uint8 * chunk)()

    def drain():
        while True:
            at, room = ctypes.cast(store, ctypes.POINTER(ctypes.c_uint8)), sz(chunk)
            status = jxl.JxlEncoderProcessOutput(enc, ctypes.byref(at), ctypes.byref(room))
            data.extend(bytes(store[: chunk - room.value]))
            if status != 2:
                return ok(status, "output")

    for i in range(frames):
        head = (ctypes.c_uint8 * 256)()
        jxl.JxlEncoderInitFrameHeader(head)
        # JxlFrameHeader: duration, timecode, name_length, is_last, then JxlLayerInfo: have_crop, crop_x0, crop_y0,
        # xsize, ysize, JxlBlendInfo (blendmode, source, alpha, clamp), save_as_reference
        field(head, 36, mode if i else 0)
        field(head, 40, 1 if i else 0)
        field(head, 52, 1 if i < frames - 1 else 0)
        ok(jxl.JxlEncoderSetFrameHeader(settings, head), f"frame header {i}")
        ok(jxl.JxlEncoderAddImageFrame(settings, fmt, pixels, width * height), f"frame {i}")
        if i == frames - 1:
            jxl.JxlEncoderCloseInput(enc)
        drain()
    name = out / f"layers-{frames}-{blend}.jxl"
    out.mkdir(parents=True, exist_ok=True)
    name.write_bytes(bytes(data))
    print(name.name, len(data), "bytes,", frames, "layers of", width, "x", height)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("what", choices=["make", "layers", "check"])
    a.add_argument("--blend", default="add", choices=["replace", "add", "blend", "muladd", "mul"])
    a.add_argument("rest", nargs="+")
    a.add_argument("--frames", type=int, default=100)
    a.add_argument("--width", type=int, default=8000)
    a.add_argument("--height", type=int, default=4000)
    a.add_argument("--jobs", type=int, default=16)
    a.add_argument("--limit", type=int, default=60)
    o = a.parse_args()
    if o.what == "layers":
        layers(Path(o.rest[0]), o.frames, o.width, o.height, o.blend)
    elif o.what == "make":
        make(Path(o.rest[0]), o.rest[1:], o.frames, o.width, o.height)
    else:
        check(o.rest[0], Path(o.rest[1]), o.jobs, o.limit)


if __name__ == "__main__":
    sys.exit(main())
