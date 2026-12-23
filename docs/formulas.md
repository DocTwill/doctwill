# Formulas in PDF files

A PDF does not say what a formula means. It only draws signs at places, and the text of a page gives them as they come: `a ≥ √x + 1` and a lone `b` for a fraction and a root. With `math="latex"` DocTwill works out from the fonts and the places how the signs belong together, and writes the formula as LaTeX where it is sure:

~~~python
import doctwill

doc = doctwill.load("paper.pdf", math="latex")
print(doc.content)
print(doc.metadata.get("math"))
~~~

~~~text
of one variable, and $\frac{a}{b} \geq \sqrt{x+1}$ holds for all of these cases that we know of at this time. The

$$S_n = \sum_{i=1}^n\frac{x_i}{y_i+1} - \hat{x} \tag{1}$$

last of them is the one that we need.
{'latex': 2, 'text': 0}
~~~

A formula within a line stands between single dollar signs. One on lines of its own is a block of its own between double dollar signs, with its number as `\tag`. KaTeX and MathJax draw both forms.

This needs no model and no network. It works on the text of the PDF, not on pictures of formulas. The default is `math="text"`: every formula is the text of the page, `x<sub>i</sub><sup>2</sup> = a + b`.

## Where to ask for it

~~~python
import doctwill

doctwill.load("paper.pdf", math="latex")
doctwill.convert("paper.pdf", math="latex")
doctwill.convert("paper.pdf", to="chunks", math="latex")
doctwill.ingest("paper.pdf", math="latex")
~~~

On the command line this is `doctwill paper.pdf --math latex`, and in Rust `loader.options.math = doctwill::Math::Latex`.

`metadata["math"]` counts the formulas that came out as LaTeX and those that stayed text. A document without LaTeX does not have it.

## How far to trust it

Measured on 23 December 2026 with 105 papers from arXiv that nobody had looked at before, against the source of their authors:

| | Displayed | Within a line |
| --- | ---: | ---: |
| Formulas that came out as LaTeX | 8,328 | 74,660 |
| Right, of these | 97.3 % | 97.5 % |
| Right as LaTeX, of all formulas in the papers | 71.7 % | 85.9 % |

These are papers typeset with TeX. In other public PDFs, such as reports, slides and older papers, 105 of 118 formulas that we compared with the page one by one were right, so about nine in ten. Most of the faults there are a letter in the wrong style, such as an upright `x`.

A formula stays text where something speaks against the structure that was read. Examples are a sign that the font does not explain, a bracket without its partner, a script that hangs on nothing or is as large as its letter, a bar that belongs to no sign, and a formula that ends with `=` or goes on in the next line. Matrices, cases and other rows of cells stay text too, and so does a formula whose signs do not stand together in the text of the page.

**A wrong formula looks as good as a right one.** Compare those that matter with the page, whose number is in the source of each block.

## Where there is no LaTeX

- In plain text, HTML, XML and JSON from `convert()`. There `math="latex"` is an error. `render()` of a document that was loaded with LaTeX keeps it, so load without it for that.
- In tables: the text of a cell and the names of columns stay as they are.
- In code, and in text that [OCR](ocr.md) has read from a picture.
- In files of other formats.

## Signs that Markdown would take for its own

- In Markdown a dollar sign of the page has a backslash, `\$5`, if the file has a formula as LaTeX. So no amount opens a formula. A table with merged cells, which is HTML, and passages, which are plain text, keep `$5`.
- Within a formula, words stand for the signs that a Markdown viewer would change before the formula is drawn: `\lbrace` for `\{`, `\Vert` for `\|`, `\ast` for `*`, and `⟦` for a double bracket. A blank follows `<`.
- KaTeX and MathJax know every command that comes out. An operator without a command of its own is `\operatorname{name}`.

A formula has no letter and no digit that the text without LaTeX lacks. So text that a PDF hides stays out here as everywhere, and is counted in [`metadata["hidden_content"]`](ingestion.md#text-that-a-pdf-page-does-not-show).
