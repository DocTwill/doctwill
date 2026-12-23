# Rule-based PDF extraction in DocTwill

PDF extraction runs locally by default. Each stage uses evidence from the page to decide whether it needs a specialized reader. PDF OCR can use a local or hosted provider when requested. [Reading images](ocr.md)

## Research and implementation

| Source | Rule to consider | Use in DocTwill |
|---|---|---|
| [PDFMiner layout analysis](https://pdfminersix.readthedocs.io/en/latest/topic/converting_pdf_to_text.html) | Measure separation relative to glyph size and group characters into lines. | A second reading uses measured origins on damaged single-flow pages. Skip rotated glyphs and ambiguous columns. |
| [pdfplumber table detection](https://github.com/jsvine/pdfplumber/blob/stable/pdfplumber/table.py) | Combine nearly continuous rulings before calculating intersections. | The ruled parser reconstructs spans from borders. A supported larger numeric grid may include a partial border grid. |
| [Camelot Network and Hybrid](https://github.com/camelot-dev/camelot/blob/master/docs/user/how-it-works.rst) | Use evidence of alignment along both axes, then reconcile it with drawn borders. | Require a header and at least three contiguous rows with stable column positions. Preserve a ruled merge if an inferred grid competes with it. |
| [PdfPig document layout analysis](https://github.com/UglyToad/PdfPig/wiki/Document-Layout-Analysis) and [Kempf, Segmentation of Layout-Based Documents](https://ad-publications.cs.uni-freiburg.de/theses/Bachelor_Elias_Kempf_2021.pdf) | Use whitespace to separate text blocks before reading them. | The existing panel separator uses a central gutter on rotated pages. Full recursive segmentation remains a candidate for documents with asymmetric columns. |
| [Tesseract quality guidance](https://tesseract-ocr.github.io/tessdoc/ImproveQuality.html) | Treat image quality, page segmentation and language selection as separate variables. | The local reader keeps an accepted multilingual result and can retry a rejected reading in its primary CJK language within the existing deadline. |

These references informed the design. The Rust parser implements its own constrained rules. Reading a PDF requires no Python reference parser.

## Where the rules apply

1. **Drawn borders.** In [ruled.rs](../crates/parsers/src/ruled.rs), connected horizontal and vertical edges define rectangular cells. A drawn cell that holds several rows or columns, as in papers with rules only around the head and the groups, is split where the order of the paint proves them ([pdf_inner.rs](../crates/parsers/src/pdf_inner.rs)); lines that can be those of a wrapped text stay one cell. Adjacent digits can be joined only within the same cell.
2. **Aligned tables.** In [pdf_aligned.rs](../crates/parsers/src/pdf_aligned.rs), row labels and numeric columns must align across several rows. Two rows of headings can imply column groups when their centers uniquely match the child columns. A larger table can absorb a smaller border grid only when the smaller grid is an unmerged submatrix. This current rule targets fully populated numeric rows. Sparse tables, wrapped labels and arbitrary forms need separate treatment.
3. **Damaged text.** [pdf_glyphs.rs](../crates/parsers/src/pdf_glyphs.rs) sorts a bounded set of glyphs on stable baselines. It checks the visible character inventory and previously retained fields before replacing the page. This fallback keeps the primary reading on pages with right-to-left text. [pdf_fields.rs](../crates/parsers/src/pdf_fields.rs) handles separate punctuation runs and broken dates.
4. **Placed graphics.** [text.rs](../crates/pdf/src/extractors/text.rs) reads the text of each sequence marked `PlacedPDF` with its own fonts and leaves out what its layer or clip hides. An invisible text layer that the clip shows is kept, as outside placements. [pdf_figure.rs](../crates/parsers/src/pdf_figure.rs) gives each graphic a block at its place, one line per label, unless the page already prints the same text. Placed labels have bounding boxes. Their appearance together does not prove which series or bar each value describes.
5. **Page breaks.** [pdf_parts.rs](../crates/parsers/src/pdf_parts.rs) compares the rows next to a page break. [pdf_break.rs](../crates/parsers/src/pdf_break.rs) weighs the evidence. See [tables over several pages](tables.md#tables-over-several-pdf-pages) for the signals. A link never moves a row or changes its number.
6. **Retrieval.** [The merged-table packer](../bindings/python/python/doctwill/_merged.py) repeats compact two-tier headings for short, regular numeric tables. It keeps row anchors together when the token budget permits. The streaming path remains available for large or irregular grids.

When glyph positions establish an amount or date beside Hebrew or Arabic text, the reader keeps its digits and separators together. It can use joined letter forms in simple and composite Arabic fonts to resolve word order. A mark drawn on the blank between two words goes to the nearer letter. Separately tagged letters or words can keep matching replacement text when the glyphs confirm each occurrence.

## Replacement scope

Test new reader versions on a separate copy of the index. Keep historical extracted text, citations, existing vectors and source offsets intact. Evaluate numeric and chart-heavy documents separately. For high-consequence fields, show the source page and review missing values or low-confidence OCR. Neither a successful parse nor a high token-recall score proves correct field assignment.

[Benchmark method and limitations](../benchmarks/realworld/README.md) · [OCR provider configuration](ocr.md)
