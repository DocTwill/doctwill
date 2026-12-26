# Reading images

OCR is off by default. To read a scan locally, install Tesseract and select `ocr="tesseract"` or `ocr=True`.

~~~python
import doctwill

preview = doctwill.Loader().load("scan.pdf")
print(preview.warnings)
doc = doctwill.Loader(ocr="tesseract").load("scan.pdf")
print(doc.content, doc.warnings)
~~~

Hosted providers receive the images you request, including any neighboring pages. Set your credentials and choose one of the following alternatives. Nothing else has to be installed, except for [Vertex AI](#choose-one-provider).

~~~python
import os

import doctwill

doctwill.Loader(ocr="gemini").load("scan.pdf")
doctwill.Loader(ocr="openai:gpt-6.3-astra").load("scan.pdf")
# For a compatible endpoint, use your own service settings.
endpoint = doctwill.OCR(
    "openai-compatible",
    model=os.environ["VISION_MODEL"],
    base_url=os.environ["VISION_BASE_URL"],
    api_key=os.environ["VISION_API_KEY"],
)
doctwill.Loader(ocr=endpoint).load("scan.pdf")
~~~

Pass the same `ocr` setting to `Loader`, `load`, `load_bytes`, `convert`, `convert_all` or `ingest`. The settings object is `doctwill.OCR(provider="tesseract", *, model=None, language=None, scope="auto", config=None, **settings)`. You can also pass an [OCRAgent](#one-ocr-task-six-provider-routes) directly. Hosted settings include `base_url`, `api_key`, `project`, `location`, `timeout`, `max_retries`, `max_tokens`, `reasoning_effort` and [`before_send`](#before-anything-is-sent). Passing an `OCRConfig` alone selects local Tesseract with that language.

A custom reader implements `recognize(picture, neighbors)` and returns a string or a dictionary with `text`. Optional fields include `refused`, `cut`, `empty`, `confidence`, `model`, `input_tokens` and `output_tokens`, and those of [what a model says beside the text](#what-a-model-says-beside-the-text). Supply confidence on a **0 to 100** scale. The reader withholds answers below 55. The output reading reports confidence on a **0 to 1** scale. A recognizer can identify itself with `provider`, `model` and `picture_profile`. Set `markdown = False` for a plain transcript. Set `max_concurrency` if it may be called again while a call is under way, see [Many pictures at the same time](#many-pictures-at-the-same-time).

`scope="auto"` selects PDF pages without usable text and pictures likely to contain text. Use `"pages"` for those pages alone, `"pictures"` for separate pictures or `"all"` to broaden both. Standalone picture files are eligible in every scope. Local checks can still withhold blank images. On the command line, use `--ocr` and `--ocr-scope`.

An unknown provider or scope, a missing key, a setting that the provider does not know, or a missing Tesseract executable can raise `OCRSettingError` at setup. Tesseract checks languages during recognition. Install the language data or point `TESSDATA_PREFIX` to the folder containing its `.traineddata` file. Inspect document warnings and `readings` for runtime failures, including a provider failure after earlier successful requests.

| Provider | Default model | Key | Provider reference |
|---|---|---|---|
| `tesseract` | none (`language=`, default `eng`) | none | local program |
| `openai` | `gpt-6.3-astra` | `OPENAI_API_KEY` | <https://developers.openai.com/api/docs/models> |
| `openai-compatible` | none: `model=` and `base_url=` are required | `api_key=`, except for a [server near by](#a-server-of-your-own) | the endpoint's own list |
| `anthropic` | `claude-opus-5-5` | `ANTHROPIC_API_KEY` or `ANTHROPIC_AUTH_TOKEN` | <https://platform.claude.com/docs/en/models/overview> |
| `vertex-anthropic` | `claude-opus-5-5` | Google ADC and `ANTHROPIC_VERTEX_PROJECT_ID` or `GOOGLE_CLOUD_PROJECT` | <https://platform.claude.com/docs/en/build-with-claude/claude-models-on-google-cloud/google-managed> |
| `gemini` | `gemini-4-hydrogen` | `GEMINI_API_KEY` or `GOOGLE_API_KEY` | <https://aistudio.google.com/docs/models> |
| `vertex-gemini` | `gemini-3.8-flash` | Google ADC and `GOOGLE_CLOUD_PROJECT` | <https://docs.cloud.google.com/gemini/platform/models/capabilities/image-understanding> |

Vertex Anthropic uses `CLOUD_ML_REGION` when `location` is omitted, with `global` as the fallback.

With `workers=None`, `convert_all` and `ingest` use one worker for a supplied recognizer object or video callback and four otherwise. An explicit worker count takes precedence. [OCR read-ahead](loaders.md#reading-many-files) may incur charges even if you stop early.

## Many pictures at the same time

A file is first gone through for all of its pictures. Then they are asked for together, one request for each picture, and as soon as one answer is back the next picture goes out. The answers stand where their pictures stand, in the same order and with the same `readings` as if each picture had been asked for at its place.

`max_concurrency` is the number of requests under way at the same time. All calls of an agent share it, inside a file and over all files of a batch. An agent for a named provider uses 16. With 1, each picture is asked for when the reader comes to it, and the next one waits for its answer.

~~~python
import doctwill

agent = doctwill.OCR("openai", config=doctwill.OCRConfig(max_concurrency=8))
doctwill.Loader(ocr=agent).load("report.pdf")
~~~

- **Too many requests.** When a server answers 429 (or 529), the agent halves the number by itself, waits as long as the server says and asks for the same picture again. No picture is lost by it. After a minute without such an answer it tries more again. A wait of more than two minutes ends as a failed reading.
- **Failures.** A picture that fails or is refused does not stop the others. A wrong key, an unknown model or an account without quota stops the rest: at most the calls that were under way are made.
- **Nothing is sent before the file is through.** A damaged file or one that passes a limit fails before any request is made. If the pictures of a file reach 256 MiB, they are sent and the reading goes on.
- **All pieces of a picture go out together.** A large picture is cut into pieces. If one of them is refused or cut short, the others were asked for as well, and `metadata["ocr"]["calls"]` and `token_usage` count them.
- **Your own recognizer** is called for one picture after the other, because it can keep mutable state. With an attribute `max_concurrency = 8` it is called from up to eight threads. With a method `recognize_many(pictures, neighbors)` it gets all pictures of a file as a list and returns one entry for each, in the same order: what `recognize()` would return, or an exception. The same holds for a chat model that you pass to `OCRAgent`: it is called from one thread unless `OCRConfig(max_concurrency=...)` says more. Local Tesseract reads one picture after the other.

In Rust, `Recognizer::at_once` gives the number and `Recognizer::recognize_many` takes the list.

A file with pictures is read twice for this: once to collect them and once to write the document. Pages that were drawn for OCR are not drawn again.

## Every picture-like object

With OCR enabled, inspect `metadata["ocr"]` for counts and `readings` for individual outcomes. The reader never fetches linked pictures. Without OCR, picture-only inputs can still produce warnings or placeholders. An empty metafile or an EPS file without a supported preview can give a warning alone. Requesting pixels or OCR can instead raise an error.

| Object | Read with OCR | Where its text goes |
|---|---|---|
| [Supported image files](convert.md#what-goes-in), including the first frame of an animation | yes | the document |
| TIFF, DCX and JBIG2 with several pages | every page, up to `max_entries` | `page N` of the file |
| Scanned PDF page (no usable text, garbled text or a page filled by a picture) | yes, rendered at the resolution its smallest text needs | the page |
| Figures in a PDF page | yes, unless a cheap check finds no text | the page, after its text |
| Pictures in DOCX | yes | at the place of the picture; in a table cell, before the table |
| Pictures in DOC, in the lines of the text and beside it | yes | behind the text of the document |
| Pictures in RTF, in the lines of the text (`\pict`) and beside it (`\shp` with `pib`) | yes | after the paragraph that holds them; in a table cell, before the table |
| Pictures in PPTX, PPT, PPS, ODP | pictures placed on slides | the slide |
| Pictures in PPT and PPS that fill a shape or the background, or stand on a master | yes, those of the masters once | the slide, or the document for those of the masters |
| Pictures in XLSX and XLSM | yes | the sheet and cell of their anchor |
| Pictures in XLS | those that a sheet shows | the first sheet that shows them |
| Pictures in ODT | yes, also those written into `office:binary-data` | after the paragraph that holds them |
| Pictures in ODS | pictures of the shapes of a sheet | the sheet and the row of their anchor |
| HTML | visible pictures written as `data:image/...;base64` addresses | at their place in the page, with available alternative text when an announced picture cannot be read |
| HTML pictures shown from other addresses | never downloaded | counted (`metadata["ocr"]["linked"]`) and named in one warning |
| E-mail: pictures inside the text and attached, also those sent as `application/octet-stream` | yes | where their part stands, after the text before it; attachment names stay as they were |
| DXF and DWG: linked raster `IMAGE`, PDF, DWF and DGN underlays, `OLE2FRAME` | external files stay unopened | `skipped` reading at their layout and handle |
| EMF, WMF and static SVG, including gzip-compressed EMZ, WMZ and SVGZ | paths, shapes and text rendered locally, plus supported bitmap records in metafiles | the document or the place of the picture |
| Links from ODF to a picture outside of the file | never opened | `skipped` reading at their place |

Without OCR, an EMF or WMF picture in a text document or a slide deck still gives the text that it draws itself: its text records, joined into lines in reading order, or, where Office for Mac keeps a PDF of the picture beside them, the text of that PDF. DOCX, DOC, PPTX, PPT, RTF, ODT and ODP files are read this way. A run of text comes out only where the drawing surely shows it: inside the clips in force, on another colour than its own, large enough to be read, and with nothing painted over it later. Of a run that a clip cuts, the words that stand inside come out when the record says how wide each letter is. Other runs stay out, and the document says "Left out 2 runs of text in a picture: they may be hidden.". The crop of a picture in a DOCX, PPTX or PPT file counts like a clip. A picture that the file draws at no size, or crops in another way, gives no text, and neither does one without any run that surely shows; the document then says "The text of a picture is not read: parts of it may be hidden.". A crop, a clip or a hidden run beside a PDF leaves the text records alone to speak. The text stands at the place of the picture, and its reading names the provider `file` and the model `EMF text records`, `WMF text records` or `PDF in EMF`. An identical picture at another place has its text once, at the first place. Runs written as glyph numbers or in a symbol font do not say which characters they draw: they are left out and counted in one warning. White letters with nothing painted below them, letters outside the drawing and letters clipped to nothing stay out too. On a slide of a PPT or PPS file white letters come out where everything below the picture is surely dark: its own fill or, without one, the shapes drawn before it, those of the master and the background of the slide. With OCR, such a picture is read by OCR as before.

These pictures are not read:

- In DOCX and PPTX files, a picture that fills a shape or a cell of a table, lies behind a page or a slide, or stands on a layout, on a master, in a footnote, an endnote or a comment. Each has a reading with the status `skipped` and the reason, and one warning names them with their slides.
- In RTF files, the copy for old readers in `\nonshppict`. It is the same picture as `\shppict`.
- Pictures in XHTML that is read as XML.
- In PDF files, words whose letters are drawn as shapes, on a page that has other text. Logos, plans and some charts and tables are drawn like this. The file has neither letters nor a picture there, and no warning says so.
- In PDF files, the pictures of a page with text if together they are as large as 80 % of the page or larger. The reader takes such a page for a scan with its text layer. No warning says so.

For these two kinds in PDF files, `doctwill.OCR(..., scope="all")` reads every page as a whole, at the price of one request or more for each page. For the second kind `scope="pictures"` is enough.

Others are left out on purpose:

- Pictures on hidden slides and sheets. `metadata["hidden_content"]` counts these slides and sheets, and a warning gives the number of hidden slides.
- Pictures in PDF layers that are off. Nothing counts them.
- Pictures in deleted or moved text of a DOCX file. Like the deleted words they are not counted.
- Pictures that the file only links to. The reader opens no address and no other file. For OpenDocument files and drawings each link has a `skipped` reading, and `metadata["ocr"]["linked"]` counts those of a web page. DOCX and PPTX files give no notice of them.

Drawings use the fonts installed on the machine. The reader targets 42 pixels per line of small text at 100–600 dpi. Without a usable text size it starts at 200 dpi. It can reduce the resolution to fit `max_pixels` and keep the longer side at or below 65,535 pixels. A drawing that fits the canvas can still exceed the rendering work allowance. A dual EMF+ file uses its standard EMF representation once. Missing fonts, unavailable glyphs and unsupported metafile records can leave a partial picture. The document reports these omissions in its warnings.

An uncompressed SVG keeps its XML or plain text. With OCR enabled, the recognized text is added to that output, so the same words can appear twice. OCR and PNG export render paths, basic shapes, text, groups, transforms, gradients and bounded copies of elements in the same drawing. The renderer accepts simple inline presentation styles. It rejects stylesheets, scripts, embedded images, nested SVG, filters, masks, patterns, clips, markers, dashed strokes and recursive references. It never opens a file or network address named in a drawing. If the renderer rejects an SVG, OCR records a failed reading with the reason and sends no picture. An Office image that pairs an SVG with a PNG fallback yields just one reading.

## Pictures without OCR

Without a recognizer, `extract_images=True` hands you the pictures of a document as OCR would get them: upright, in RGB, with white behind transparent parts, each as a PNG file. It works for every format that can hold a picture, and gives the pages of a scanned PDF as pictures too. Nothing leaves your machine.

~~~python
import base64
from pathlib import Path

import doctwill

for doc in doctwill.ingest("scan.pdf", extract_images=True):
    for image in doc.images:
        Path(f"{image['id']}.png").write_bytes(base64.b64decode(image["data"]))
        print(image["id"], image["passages"], image["places"][0])
    for packet in doc.chunks:
        print(packet["id"], packet.get("images", []))
~~~

`load()` gives the same list as `Document.images`, `convert(..., to="json")` under `images`, and `convert(..., to="chunks")` as the attribute `images` of its list. Without the option no output changes.

| Field | What it holds |
| --- | --- |
| `id` | `img-` and twelve hex digits from the digest of its pixels. The same picture has the same id in every run and every format. An OCR reading of it has a `sha256` that begins with these digits. |
| `data`, `media_type`, `sha256` | The PNG file in base64, `image/png`, and the digest of the file. |
| `width`, `height` | Its size in pixels. |
| `object` | `page` for a rendered PDF page, `file` for a file that is a picture, `picture` for any other. |
| `source` | Where it stands first: its page, slide, sheet and cell, or element. |
| `places` | Every place that shows it, in the order of the text. Each has a `source` and, where they are known, `block` (the entry of `blocks` with its sign), `bbox_pt` (left, top, right and bottom in points, for PDF and in `ingest()` for PPTX), `alt` (the description that the file gives), `caption` (the title above or below it) and `frame` (the page of a TIFF file). |
| `skip` | Only for a picture that OCR would not get, with the reason: it is small, nothing in it can be text, or the text has what it shows. |
| `passages` | In `ingest()` and for chunks: the ids of the passages that show it. |

A picture that comes again is in the list once, with all its places. The text has a sign where it stands, `![a red pump](img-3f9c2a81b04d.png)`, with the description that the file gives. Save each picture under its id beside the Markdown, or beside the HTML of `Document.render("html")`, and a viewer shows it there. Passages have the signs too. Search texts keep the description and leave out the id. On a worksheet the rows beside a picture say what it shows, so their passage names it as well. No passage holds a picture itself.

Read the pictures with whatever you have, and give the texts back by their ids:

~~~python
import base64

import doctwill


def read(png: bytes) -> str:
    return "INVENTORY 78421"  # Put your own reader of pictures here.


texts = {}
for doc in doctwill.ingest("scan.pdf", extract_images=True):
    for image in doc.images:
        texts[image["id"]] = read(base64.b64decode(image["data"]))

for doc in doctwill.ingest("scan.pdf", readings=texts):
    print(doc.status, doc.chunks[0]["text"])
~~~

`readings` works in `load()`, `ingest()`, `convert()` and `convert_all()`. Each text stands where its picture does, as [one standard result](#one-standard-result) like the answer of a recognizer: Markdown becomes headings, lists and tables, `Document.readings` lists it with the provider `caller`, and the evidence of a passage leads to it. A text can also be a dictionary with `text` and, as you like, `model` and `confidence`. A picture that comes again is told once. The text for a whole page of a PDF takes the place of the page's own text, if OCR would read that page. The text for a drawing (EMF or WMF) takes the place of the words that the drawing tells itself. A picture without an entry stays as it is. One dictionary can serve many files, since an id that a file does not have changes nothing. With `ocr` as well, the recognizer is asked only for the other pictures.

A picture with `skip` has no sign and belongs to no passage. In `load()`, `force_ocr=True` gives small pictures a sign.

What [OCR does not read](#every-picture-like-object) is not given either: hidden and deleted pictures, those that fill a shape, and files that the document only links to. A warning names those that a reader of the document sees: `Left out 1 picture: slide 3 (it fills a shape).` The limits `max_pixels` and `max_media_bytes` apply as in [Loader options](loaders.md#loader-options). Pictures of DOCX and PPTX files share the part of `max_archive_bytes` that the text leaves.

## Any image as PNG

`doctwill.to_png(source, *, dpi=None)` returns a list of PNG byte strings without running OCR. Pass a local path, `bytes` or an open binary file. The reader detects the format by content and writes the pixels without source metadata. A binary file is read from its current position and stays open. Each page of a PDF, TIFF, DCX or JBIG2 file gives one PNG in page order. An icon uses the image with the largest pixel area, breaking ties by color depth and then by file order. An animation gives its first frame. An animated PNG can fall back to its default still picture when the first frame is unreadable.

~~~python
from pathlib import Path

import doctwill

for number, png in enumerate(doctwill.to_png("scan.pdf"), start=1):
    Path(f"page-{number}.png").write_bytes(png)
~~~

PDF pages use the OCR resolution described below. Pass a positive integer such as `dpi=200` to request a resolution. The pixel limit can reduce it. Image files ignore the requested resolution. Use [document conversion](convert.md) for Office files.

When a drawing has missing commands or unavailable fonts, `to_png()` raises `DocumentError` with the reason. OCR can still use a partial metafile and records the omission. PNG export refuses a damaged SVG even when [document conversion](convert.md#what-goes-in) recovers its text.

The whole list must fit in memory. The default [loader limits](loaders.md#loader-options) allow 64 MiB of input (`max_input_bytes`), 4,096 PDF or TIFF pages (`max_entries`), 32 million pixels per page (`max_pixels`), 64 MiB per encoded PNG (`max_media_bytes`) and 128 MiB for all PNGs together (`max_output_bytes`). `max_media_bytes` also bounds picture input. A `LimitError` names the limit. For example, use `doctwill.Loader(max_output_bytes=256 << 20).to_png(source)` to allow 256 MiB in total. If a page cannot be rendered, the call raises an error without returning a partial list.

If a JPEG ends before all rows can be read, `to_png()` raises `DocumentError`. A complete scan can still be read if only its end marker is missing. OCR can use recoverable pixels and warns when the JPEG ends early, including in Office files and PDFs.

For PDFs, the error names the page when an image cannot be decoded or the page reaches its drawing limit. If DocTwill had to rebuild the cross-reference table, export also requires the content streams, images and forms used to draw the visible page. Unused resources and resources in layers that are off can be absent. OCR records missing drawing content in the document warnings.

## Image formats

A format is told by the content of a file, never by its name, so a picture counts in every place: alone, in an Office file, on a web page or in a mail. Each is decoded by the reader itself. No other program is started, and nothing is sent as it is. A picture of another format gives a warning with its place and the name of the format, such as `OCR failed for slide 3 (a DjVu document).`

- **JPEG:** baseline, progressive, arithmetic, lossless, 8 to 16 bits a sample, and JPEG-LS. Not read: hierarchical files and JPEG-LS that mixes the samples of its colors.
- **TIFF:** samples of 1 to 64 bits, whole or floating point, in strips, tiles or planes, as gray, palette, RGB, CMYK, YCbCr or Lab. Packed as PackBits, LZW, Deflate, fax (groups 3 and 4), JPEG (both kinds), JPEG 2000, WebP, Zstandard or LZMA. Not read: LERC, JBIG, SGI log colors and the raw data of cameras.
- **PSD and PSB:** the merged picture. Not read: several inks without a color mode.
- **HDR, EXR and PFM** hold light, not steps between black and white. Up to white they look as in other programs. If more than one pixel in a hundred is brighter, the whole range is brought together so that both ends stay visible. Of an EXR file the first layer with colors is read, in every packing but DWA and HTJ2K. FITS files and TIFF files with measurements show the lowest value as black and the highest as white.
- **DPX and Cineon:** codes of film density are turned into light.
- **DICOM:** the first frame, with the window that the file names. Names and dates of patients never reach the output.
- **DDS:** the largest level of a texture, plain or packed as BC1 to BC7.
- **Photo CD:** the picture of 768 x 512 pixels that every file holds.
- **IFF:** the Amiga pictures ILBM, also in the modes HAM and half-bright, and PBM.
- **ICO, CUR, GIF, APNG, WebP, AVIF and MNG:** one picture, as described above. **DCX and JBIG2:** all pages.

Files without a header, such as raw YUV data or a fax page alone, do not say how wide they are and cannot be read.

## One standard image

The OCR pipeline normalizes orientation and converts to 8-bit RGB with transparency on white. It treats colors as sRGB without applying an embedded color profile. Your own recognizer on the default profile always receives PNG bytes. A provider that accepts JPEG can receive JPEG when required by its byte limit. TIFF, DCX and JBIG2 files can supply several pictures. The reader checks dimensions against `max_pixels` and enforces additional decoder limits. For the first JPEG XL picture, the decoder rejects more than 500 supporting frames or patch work above 64 image areas plus an allowance based on the channel count.

The provider profile controls scaling and tiling. The reader can split a large picture into overlapping tiles and join the answers. For local Tesseract, it enlarges lines of text below 16 pixels to that height. With language data for Chinese, Japanese or Korean, or for other scripts than Latin, Greek and Cyrillic, the height is 21 pixels, as before 0.3.1. Marks of fewer than four rows, such as the specks of a dirty scan, do not count as lines. For PDF rendering, it targets 42 pixels per line using text sizes of at least 4 points, with a target of 100–600 dpi. It also estimates scan resolution in the range 150–400 dpi, using the larger of the two targets when both are available. With neither signal the initial target is 200 dpi. The pixel budget can reduce the resolution.

A repeated picture can reuse a previous reading within a document. A `repeat` entry points to the original with `same_as`. Local checks can reject solid colors, line drawings or images with too little detail. Small embedded images (width below 48 pixels, height below 20 or area below 4,096 pixels) can be skipped. `scope="all"` or `force_ocr=True` relaxes this size filter.

In XLSX and XLSM, several cells or drawing anchors can refer to the same picture part. The reader unpacks the part once and records the location of each visible placement within the reading limits.

These are the profiles built into the reader. Providers can impose additional restrictions.

| Profile | Types | Largest side | Largest bytes | Useful size | Source |
|---|---|---|---|---|---|
| `tesseract` | PNG | 32,767 px | none | small text enlarged to 16 px a line (21 for scripts other than Latin, Greek and Cyrillic); pages rendered at 42 | <https://tesseract-ocr.github.io/tessdoc/ImproveQuality.html> |
| `openai` | PNG, JPEG, WebP, GIF | 65,535 px; 30,000 patches of 32 px | 512 MB a request | 30,000 patches | <https://developers.openai.com/api/docs/guides/images-vision> |
| `openai-compatible` | PNG, JPEG | 65,535 px | 20 MB | 2,048 px, 2,500 patches (high detail) | <https://developers.openai.com/api/docs/guides/images-vision> |
| `anthropic`, `vertex-anthropic` | PNG, JPEG, GIF, WebP | 8,000 px; at least 200 px | 10 MB in base64 (7.5 MB raw) | 2,576 px, 4,784 patches of 28 px | <https://platform.claude.com/docs/en/build-with-claude/vision> |
| `gemini` | PNG, JPEG, WebP, HEIC, HEIF | none stated | 20 MB a request (14 MB raw) | about 2.56 megapixels (1,120 tokens at 258 a 768 px tile) | <https://aistudio.google.com/docs/image-understanding>, <https://aistudio.google.com/docs/media-resolution> |
| `vertex-gemini` | PNG, JPEG, WebP, HEIC, HEIF | none stated | 256 MB a part in base64 | about 2.56 megapixels | <https://docs.cloud.google.com/gemini/platform/models/capabilities/image-understanding> |
| `default` (a caller's own recognizer) | PNG | none | none | as it is | no limit is known |

## One standard result

Whatever the provider, the answer becomes Markdown blocks of the same block builder as every other reader: headings, paragraphs, list entries, code, formulas and tables (from a Markdown grid or an HTML table with `rowspan` and `colspan`), in reading order. So `to="json"`, `"xml"`, `"html"`, `"text"` and `"chunks"` work for a scan as for a Word file. Tesseract answers plain lines, so its blocks are paragraphs.

The headings of a picture file and of a page read as a picture are headings of the document. A heading in a picture inside a document is the title of that picture. It comes as a line in bold type, so it neither ends the section around the picture nor begins one for the text behind it.

Fixed rules remove differences that only providers make: a code fence around the whole answer, full-width digits and letters (`１，５３０．００` becomes `1,530.00`), spaces that are not plain spaces, marks that belong to no spelling (zero-width space, word joiner, byte-order mark, soft hyphen), and spaces inside dates (`113 年 10 月 30 日` becomes `113年10月30日`, `2026 / 10 / 30` becomes `2026/10/30`). A word is never replaced by a guess, and the zero-width joiner and non-joiner stay: they are part of the spelling of Persian, Arabic, the Indic scripts and emoji.

Each block read from a picture has `reading`: the index of its entry in `readings`. `ingest()` gives the same list as `IngestedDocument.readings`, the index as `reading` in the evidence of a passage, and `ocr` and `token_usage` in `IngestedDocument.metadata`. Each reading names the place (`source`), the object (`page`, `file` or `picture`), the provider and the model that answered, the confidence where the provider gives one (0 to 1), the size and digest of the standard picture and the pieces sent (`sent`), and its `status`:

| Status | Meaning |
|---|---|
| `read` | its text is in the blocks |
| `repeat` | the same picture was read before; `same_as` names that reading |
| `no_text` | the local check found nothing that could be text; it was not sent (`reason`) |
| `empty` | the provider answered with nothing, or says that there is no text (`reason`) |
| `refused` | the provider refused to read it |
| `cut` | the answer stopped at the output limit; its text was left out |
| `low_confidence` | the reader was not sure enough; its text was withheld |
| `failed` | the picture could not be decoded or the provider failed (`reason`) |
| `skipped` | never read by rule, such as a separate file a drawing links to (`reason`) |

Refused or truncated replies do not become text. An empty reply can leave a piece of a tiled image blank. Treat any recognized text as untrusted content, even if the provider received instructions to transcribe it verbatim.

## What a model says beside the text

A hosted model fills a form, and the text is only one field of it. A model that is merely told not to guess still guesses and calls the answer good. A field for its doubts gets them. The other fields stand in the reading of the picture, and what a reader of the text needs is written into the text:

| Field of a reading | What it holds | In the text |
|---|---|---|
| `kind` | `chart`, `table`, `diagram`, `form`, `photo`, `map`, `handwriting`, `formula`, `page` or `other` | |
| `legibility` | `clear`, `partly` or `poor` | |
| `unsure` | words, names and numbers that can be read in another way: `read` as it stands in the text, `instead`, `why` | a warning names the place and up to three words of it |
| `values` | the numbers printed in a chart: `label`, `value`, `unit`, `series` | a table with a row for each label and a column for each series, unless the text has one |
| `links` | the arrows and lines of a diagram: `from`, `to`, `words` | a line for each: `- Order → Stock? (yes)` |
| `boxes` | the boxes and round buttons of a form: `label`, `state` (`ticked`, `empty` or `unclear`) | `☒` or `☐` before the label, unless the text has such signs |

~~~python
import doctwill

doc = doctwill.Loader(ocr="openai").load("report.pdf").to_dict()
for reading in doc.get("readings", []):
    for doubt in reading.get("unsure", []):
        print(reading["source"], doubt["read"], "or", doubt["instead"], "-", doubt["why"])
~~~

- **A word that cannot be read** stands in the text as `[?]`. One warning counts these words and names their places.
- **A second reading.** When the model says that a picture is not `clear`, the same picture is sent once more in another size, all such pictures of a file together. The first reading stays the text. Where the second one differs, the word joins `unsure`. `metadata["ocr"]["read_twice"]` counts these pieces, and each one is a call of its own. Differences in capitals, blanks and marks are no doubt.
- **Numbers of a chart** are those that are printed in it. The model is asked not to estimate values from an axis. When the table is built from `values`, the loose numbers and names that it holds leave the text. The numbers of an axis stay, on one line.
- **No text.** When the model says that a picture has no text, that is an answer: there is no second request, the document is not `incomplete`, and only a page or a file that is a picture gets a warning.
- **Your own recognizer** can return the same fields beside `text`. It is asked a second time only if it returns `legibility` as `partly` or `poor`. A model that does not fill the form is read as before.
- **A prompt of your own** (`default_prompt`) and `OCRConfig(structured=False)` do not ask for the form.

A model can be wrong and call the picture clear. The absence of a doubt is no proof. Check important numbers against the source.

## One OCR task, six provider routes

The reader selects the image, page or embedded picture to read. One agent, written in Rust like the reader, sends it with optional neighboring pages and the transcription instructions, and turns the answer into text, refusal status and input/output token counts. The Python package, the command line and the Rust crate use the same agent. This is a transcription task. The agent does not generate embeddings, and no search tools are enabled.

What has been tried with real services stands in [Tried with real services](#tried-with-real-services).

### Choose one provider

Choose a vision-capable model. Read the model ID, URL and secret from your own configuration. A hyphen and an underscore are interchangeable in provider names. Existing callers using `vertex_ai` select Vertex Gemini.

| Provider | Authentication and endpoint |
|---|---|
| `openai` or `openai-official` | OpenAI API key. Chat Completions by default, Responses with `use_responses_api=True`. `OPENAI_BASE_URL`, `OPENAI_ORG_ID` and `OPENAI_PROJECT_ID` count. |
| `openai-compatible` | Set `base_url` to the complete API prefix, normally ending in `/v1`, and the endpoint's `api_key`. |
| `anthropic` | Anthropic API key. The agent appends `/v1/messages`. `ANTHROPIC_BASE_URL` counts. |
| `gemini` | Gemini Developer API key. The agent appends the API version and the `generateContent` path. `GOOGLE_GEMINI_BASE_URL` counts. |
| `vertex-gemini` | Google project and location with Application Default Credentials or `credentials=`. An explicit `api_key` supplies a bearer token for the project endpoint. |
| `vertex-anthropic` | The same. The agent appends the project and the `rawPredict` path to the API prefix, normally ending in `/v1`. |

Only signing in at Google needs a package beside DocTwill: `pip install 'doctwill[vertex-gemini]'` or `'doctwill[vertex-anthropic]'` installs `google-auth`. Python fetches the token, and a new one before it runs out. The extras `openai`, `gemini` and `anthropic` are empty and stay so that old install lines work.

`api_key` can also be a function without arguments that returns the key. It is called before each request, and once for all pictures that wait for it at the same time.

~~~python
import os
from doctwill import Loader, OCRAgent, OCRConfig, UnifiedDocumentLoader

agent = OCRAgent.from_provider(
    "openai-compatible",
    model=os.environ["VISION_MODEL"],
    base_url=os.environ["VISION_BASE_URL"],
    api_key=os.environ["VISION_API_KEY"],
    config=OCRConfig(language="Traditional Chinese", max_concurrency=2),
    max_tokens=4096,
    timeout=60,
    max_retries=1,
)
result = Loader(ocr=agent).load("scan.pdf")
print(result.metadata.get("token_usage"), result.warnings)

vertex = UnifiedDocumentLoader(
    ocr_provider="vertex-gemini",
    model="gemini-2.5-flash",
    project=os.environ["GOOGLE_CLOUD_PROJECT"],
    location="global",
    thinking_budget=1024,
)
document = vertex.load("scan.pdf", ocr_images=True)
~~~

Each route accepts per-agent `base_url` and `api_key`. Custom URLs require explicit credentials to prevent accidental reuse of an unrelated account. Keep credentials out of the URL. The Vertex routes use project-scoped credentials. A static access token is not refreshed. Supply Google credentials for long-lived clients. Keep the deployment and tenant distinct in cache namespaces.

### A server of your own

Ollama, LM Studio, vLLM and other servers with the API of OpenAI work with `openai-compatible`. On this machine or in a network of your own they often have no key, and then none is needed and none is sent:

~~~python
import doctwill

local = doctwill.OCR(
    "openai-compatible", model="qwen2.5vl", base_url="http://localhost:11434/v1"
)
~~~

This holds for `localhost`, for loopback and private addresses, and for names without a dot or with `.local`, `.internal` or `.localhost` at the end. For any other address `api_key` is required. `api_key=""` says that the server has none. The agent warns once when pictures go to another machine over `http://`, because everybody on the way can read them.

### Before anything is sent

`before_send` is called with a dictionary before the pictures of a file leave this machine. An exception that it raises ends the read, and nothing is sent.

~~~python
import doctwill


def tell(sending):
    print(sending["pictures"], "pictures of", sending["file"], "go to", sending["host"])


careful = doctwill.OCR("openai", api_key="your key", before_send=tell)
~~~

The requests go to the provider and to nobody else, also where a variable such as `LANGSMITH_TRACING` is set. The other fields are `provider`, `model`, `beside` (whether pages beside a page go along) and `again` (whether pictures of the same file have gone out before, as with second readings). With `max_concurrency=1` it is called for each picture.

### Connections

- **Certificates** are checked by the system on macOS and Windows, and with the certificates of the system on Linux. `SSL_CERT_FILE` names a file of your own, for example for a company that inspects traffic. On Linux it takes the place of those of the system, as with other programs; on macOS and Windows it is added to them. The check cannot be switched off.
- **Proxies** come from `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY`, with a name and a password if need be. SOCKS proxies are not supported. This machine is never asked for through a proxy. The Python package also takes the proxy from the settings of macOS and Windows. The command line program takes the variables alone.
- **Redirects** are not followed, because the key and the pictures would go along. The error names the host that the server points to.
- **Time.** `timeout` is the most time in seconds for one request, from the connection to the last byte of the answer, 600 by default. A connection has to stand within 10 seconds.
- **Size.** An answer of more than 8 MiB is refused.
- **Ctrl-C** ends every wait at once. Requests that the provider has received can still be charged.

### When a request fails

| What happens | What the agent does |
|---|---|
| 429 or 529, too many requests | It slows down and asks again, up to eight times for a picture, see [Many pictures at the same time](#many-pictures-at-the-same-time). |
| No connection, no answer in time, 408, 409, 500 and above | It asks again as often as `max_retries` says: twice by default, five times for Gemini, with growing waits or those that the server names. |
| A wrong key, an unknown model, a model without eyes, an account without quota, a wrong address | The read ends with one sentence. After earlier answers the remaining pictures are failed readings with that sentence. |
| No connection before any answer | The read ends in the same way, so a folder of scans does not try a missing network for each of them. |
| Any other refusal | It belongs to its picture. |

The `reason` of a failed reading is a sentence such as `api.openai.com answered 500 (internal server error)`. `OCRAgent.recognize()` raises the classes of `doctwill.ocr.errors`: `NoConnection`, `NoAnswerInTime`, `RequestRejected`, `TooManyRequests`, `ServerError` and `UnreadableAnswer`, all of them `OCRRequestError` with `sentence` and `status_code`. No error holds the key or the words of the server, which can repeat a part of it.

### Model settings

- For [OpenAI reasoning models](https://developers.openai.com/api/docs/guides/reasoning), pass `reasoning_effort` directly. Responses requests use `reasoning.effort`. Omit sampling controls for reasoning configurations that reject them. Settings that the agent does not know go into the request as they are, so a compatible server can take its own, such as `top_k`. `extra_body` does the same.
- For [Gemini](https://aistudio.google.com/docs/thinking), the GenerateContent adapter uses a level for Gemini 3 and later and a budget for 2.5. Choose one setting. DocTwill offers optional 2.5 presets for `reasoning_effort`. The values for `none`, `minimal`, `low`, `medium`, and `high` are 0, 512, 1024, 4096, and 8192 tokens. These are DocTwill choices. Use `thinking_budget` for an exact limit. Gemini 2.5 Pro rejects zero. Gemini 3 Pro accepts low and high. The Vertex alias uses the same settings.
- For [Claude effort](https://platform.claude.com/docs/en/build-with-claude/effort), `reasoning_effort` maps to `output_config.effort`. Use `thinking={"type": "adaptive"}` where supported. For models with manual budgets, a positive `thinking_budget` must be at least 1024 and smaller than `max_tokens`. Use a model available on your [Vertex Claude endpoint](https://platform.claude.com/docs/en/build-with-claude/claude-models-on-google-cloud/google-managed). Without `max_tokens` an answer can be as long as the model allows: 128,000 tokens from version 4.6 on, 64,000 for 4.5, and 4,096 for a name that is not known.
- `OCRConfig` supports `reasoning_effort`, `thinking_budget`, `temperature`, `top_p`, `top_k` and `max_tokens`. Explicit agent settings override config defaults. No thinking preset is applied implicitly. Model availability and accepted options still depend on the server. Unknown deployment names cannot be validated exhaustively.

`default_headers`, `default_query` and `organization` add to every request. Settings that only LangChain and its clients had, such as `http_client` or `callbacks`, raise an error that says what to use instead.

You can also pass a chat model that you have made yourself with LangChain: `OCRAgent(chat_model, model_id="deployment-v3")`. Set `OCRConfig(structured=False)` for plain transcription. Structured mode asks for JSON with [the fields of a reading](#what-a-model-says-beside-the-text) and accepts plain-text replies from transports that return text directly. Reasoning blocks are ignored.

### In Rust

The same agent is in the crate behind the feature `hosted-ocr`. Without it the crate has no network code.

~~~toml
[dependencies]
doctwill = { version = "0.6.0", features = ["hosted-ocr"] }
serde_json = "1"
~~~

~~~rust
use std::sync::Arc;

fn main() -> doctwill::Result<()> {
    // The settings have the names of this page. The key comes from OPENAI_API_KEY.
    let mut settings = serde_json::Map::new();
    settings.insert("max_tokens".into(), 4096.into());
    let agent = doctwill::HostedOcr::new("openai", Some("gpt-6.3-astra"), settings)?;

    let mut loader = doctwill::Loader::default();
    loader.services.ocr = Some(Arc::new(agent));
    let doc = loader.load("scan.pdf")?;
    for reading in &doc.readings {
        println!("{:?} {:?}", reading.status, reading.reason);
    }
    Ok(())
}
~~~

The Vertex routes take an access token as `api_key` there, because only the Python package signs in at Google.

### Tried with real services

- **All six routes,** 15 December 2026: each read two made-up pages at the real service, through LangChain, which DocTwill used up to version 0.4.0. [What came out](../benchmarks/realworld/providers.md)
- **The agent of today against that one:** 901 cases with the same settings, pictures and answers on a server on the same machine. The requests are the same field by field, except where a fault was repaired; the changelog of 0.4.1 names these places.
- **`openai`, `anthropic` and `gemini`,** 24 December 2026: the agent of today at their real addresses with a made-up key, from Linux, Windows and macOS. The connection, the certificate and the sentence for a refused key are right.
- **`openai-compatible`,** 24 December 2026: the agent of today read five made-up pictures with `gpt-6.3-astra` behind such a server, four pages of a PDF through Python and one picture through the command line program. All 58 words that could be read in them were right. The font of one page had no umlauts and drew boxes in their place; the model marked these four words and said what it took them for. A wrong key gave its sentence.
- Everything else of Anthropic, Gemini and Vertex AI was tried with servers on the same machine that answer like theirs.

### What gets sent

By default the loader keeps legible PDF text. With OCR enabled, missing or garbled text or a dominant image with sparse text can trigger a full-page reading. Separate figures can be sent from other pages. `force_ocr=True` requests all PDF pages within a page-enabled scope. `context_pages=1` includes up to one neighboring page on each side. Set this keyword on `Loader` directly (default zero, maximum four). A failed reading can leave native text in place or an empty result for an image-only source.

The reader withholds pictures it identifies as hidden by a shape, group, layer or enclosing content. Where supported, [hidden content](ingestion.md#files-without-text) counts them under `metadata["hidden_content"]["pictures"]`. A visibly placed copy remains eligible for OCR.

For separate PDF figures, DocTwill can trim an aligned picture to the visible page or a simple rectangular clip. It skips a placement when it can verify that a later opaque rectangle covers it completely. A recognizer can receive pixels that a complex clip or partial cover conceals. A figure without its own mask can also be sent when the page draws it at zero opacity or through a graphics-state soft mask. A malformed PDF layer can leave the figure's visibility uncertain. Remove sensitive content from a PDF before using hosted OCR.

### How many calls one page costs

The loader can scale a page or picture or divide it into up to 16 pieces. Each piece counts as one recognizer call in `metadata["ocr"]["calls"]`. The hosted agent can try again without structured output if the first answer was cut short, could not be decoded or was empty without saying so. A piece whose answer is not `clear` is sent a second time in another size and counts as a second call. This gives at most four requests per piece before [repeated ones](#when-a-request-fails). Set `OCRConfig(structured=False)` for a single attempt. Neighboring pages travel in the same request and add input tokens. Embedded pictures can add separate calls.

A refusal, truncation or low confidence stops further pieces of that picture. A provider settings error after prior responses can stop later calls and leave the earlier results available. In-document repeats, cache hits and locally rejected images avoid new calls. `metadata["token_usage"]`, when present, sums usage reported by the recognizers, including answered attempts that yielded no usable text. With several requests at the same time, the other pieces of a picture are under way when one of them is refused, and they count.

### Accounting and cache lifetime

- `cache_dir` on the loader enables atomic local JSON document and OCR caches. Leave it unset for no persistent loader cache. Set `cache_ttl` in seconds for expiry. Use a separate private directory per authorization scope. Cache files contain document text and can include images.
- Cloud agents require an explicit `cache_namespace` before the loader writes persistent entries. Give each deployment, credential scope and answer-changing configuration its own non-secret namespace. A caller-provided `model_id` identifies an injected runnable. The model, prompt, schema, settings and image context participate in the cache identity.
- OCR refusals and empty responses prevent a complete-document cache write. The answer that a picture has no text does not. Answers from the document cache move historical token counts to `token_usage_cached`. Image cache hits report no new tokens.

### OCR preflight and incomplete documents

For a PDF, call `Loader(estimate_ocr=True).load(path)` without a provider to inspect `metadata["ocr_candidates"]`. With a provider configured and image extraction off, the compatibility loader’s text-only read can supply the estimate as `metadata.extra["image_count"]`. The estimate includes predicted full-page renders and distinct embedded figures. It is approximate. Shared pictures, different rendering options, refusals and transport retries can change usage. Use actual provider receipts for billing.

A failed decode can produce a warning, a failed reading and incomplete metadata. If a damaged PDF page cannot be drawn for OCR, the reader keeps its available text and continues with the other pages. It can omit a damaged page from neighboring context. An unreadable workbook picture or drawing part can leave the cells and other readable pictures available. Caller-set limits still apply. A `no_text` result from the local check is counted separately. Preserve the text already read and its token usage. Route incomplete documents to review and keep them out of the completed-result cache. Explicit image extraction without OCR still enforces hard resource limits. The reader can extract a single bitmap from an EMF screenshot without rasterizing it a second time.

Tesseract’s word confidence is weighted by character count. A nonempty answer with mean confidence below 55 is withheld. Check important numbers, handwriting and mixed scripts against the source.

The loader sets `OMP_THREAD_LIMIT=1` for each Tesseract process unless you supply a value in the environment.

#### Local orientation retry

The local provider first uses the requested language list. A low-confidence multilingual reading can be retried with its primary CJK language. If still necessary, the loader tries automatic orientation with page segmentation mode 1. Install Tesseract’s OSD data to enable that pass. The passes share the same timeout.
