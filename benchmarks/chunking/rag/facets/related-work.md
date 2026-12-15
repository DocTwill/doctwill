# Why spreadsheet evidence survives some exports

This review uses public development inputs with SHA-256 prefixes 0–3. The examples were chosen to explain differences in [the frozen per-file measurements](results/files.csv.gz). They cannot estimate prevalence. Counts below are recovered associations for one file, using the [existing scoring rules](README.md#matching-rules). No reader, candidate or scoring rule changed during this review.

| SHA-256 prefix | Association | DocTwill dev7 | MarkItDown | Xberg | Tika |
| --- | --- | ---: | ---: | ---: | ---: |
| 09748431 XLSM | Sheet, row label and displayed cross-sheet cache | 15/32 | 32/32 | 32/32 | 32/32 |
| 02ccf415 XLSX | Chart series, category and displayed point | 0/32 | 0/32 | 32/32 | 32/32 |
| 30cb57ef XLSM | Chart series, category and displayed point | 0/32 | 24/32 | 24/32 | 24/32 |
| 10fadd91 XLSX | Header, row label and displayed value | 7/32 | 32/32 | 26/32 | 7/32 |
| 374ab9eb XLSX | Header, row label and displayed value | 9/16 | 7/16 | 16/16 | 16/16 |
| 0ada41ab XLSX | Sheet, row label and displayed cross-sheet cache | 6/32 | 32/32 | 32/32 | 0/32 |

## Verified paths and observations

**Row continuity.** In 09748431, the label in A44 applies to measures in C–E, G, I, K and M. E44 holds a saved pivot result of 200463. MarkItDown preserves the gaps as missing values, Xberg as empty cells, and Tika as tab-separated blanks. All three retain E44 alongside A44. DocTwill dev7 emits the label and measures in different tables.

- [MarkItDown 0.1.10](https://github.com/microsoft/markitdown/blob/v0.1.10/packages/markitdown/src/markitdown/converters/_xlsx_converter.py#L149-L180) converts each sheet through an HTML table. Its [pandas 3.1.2 reader](https://github.com/pandas-dev/pandas/blob/v3.1.2/pandas/io/excel/_openpyxl.py#L690-L771) requests stored values and pads unequal rows to the widest retained row. A local, network-disabled Python call trace on 09748431, 02ccf415, 10fadd91 and 30cb57ef confirmed all four passed through XlsxConverter and OpenpyxlReader. The four Markdown outputs matched the frozen UTF-8 bytes.
- [Xberg 1.5.5](https://github.com/xberg-io/xberg/blob/v1.5.5/crates/xberg/src/extraction/excel.rs#L756-L879) builds Markdown and cell arrays together for dense ranges. It preserves empty cells and limits floating-point representation to 15 significant digits. [Formula metadata has a separate path](https://github.com/xberg-io/xberg/blob/v1.5.5/crates/xberg/src/extraction/excel.rs#L128-L165). The measured export is Markdown.
- [Tika 3.3.1](https://github.com/apache/tika/blob/3.3.1/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-microsoft-module/src/main/java/org/apache/tika/parser/microsoft/ooxml/XSSFExcelExtractorDecorator.java#L921-L939) fills skipped column positions using cell references before emitting formatted values. The [benchmark adapter](../../../engines/worker.py#L36-L71) retains plain text.

**Chart evidence has several possible sources.** In 02ccf415, chart 2, series 3, point index 11 links Large, Belgium and 11.554810166844982. Tika emits that exact value in a vector before the hidden chart_data table. The [Tika drawing traversal](https://github.com/apache/tika/blob/3.3.1/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-microsoft-module/src/main/java/org/apache/tika/parser/microsoft/ooxml/XSSFExcelExtractorDecorator.java#L722-L754) follows chart relationships and its [chart value handler](https://github.com/apache/tika/blob/3.3.1/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-microsoft-module/src/main/java/org/apache/tika/parser/microsoft/ooxml/OOXMLWordAndPowerPointTextHandler.java#L645-L661) consumes value nodes. Xberg exposes 11.554810166845 in a table labeled hidden. MarkItDown presents 11.55481 there. In 30cb57ef the hidden Chart DB sheet itself supplies Discharges, All Other and 29753. A match can come from backing data alone. These observations cannot establish which occurrence caused every hit.

**Three score caveats.** In 10fadd91, E22 uses the eight-digit identifier format 00000000. DocTwill and Tika correctly retain 00120000. The evaluator rewards the stored 120000 emitted by MarkItDown and Xberg. In 0ada41ab, H29 stores 1 with a French Canadian currency suffix. The evaluator misses the valid display 1.00 $ in DocTwill and Tika. In 374ab9eb, B23 belongs to the French subsection. The probe uses an earlier English header, while DocTwill starts another table with a French header. MarkItDown also escapes the underscore in the field name.

## Rules worth testing

1. Keep physical row coordinates through segmentation. Join separated measures when their occupied row bands agree and there is one shared label column. Reject a join when a new labeled panel starts. Test both 09748431 and the independent A–C, E–G and I–K panels of 263c1f66.
2. Follow visible drawing relationships, bind each series by explicit point index, and retain source range, cached scalar and display format separately. Record missing points and cache conflicts. Keep hidden worksheets out of the visible body. A useful follow-up would test chart attribution after excluding backing-sheet text.
3. Compare stored scalars and rendered identifiers separately. Test leading zeros, currency suffixes and local header changes before interpreting score improvements.

## Local reproduction

Run from the repository root with the frozen distribution unpacked. The snippet reads original evidence and exports without executing any workbook.

```sh
python - <<'PY'
import csv, gzip, hashlib, zlib
from pathlib import Path
from zipfile import ZipFile
from xml.etree import ElementTree as ET

base = Path("dist/benchmark-0.2.0.dev7")
root = Path("benchmarks/chunking/rag/facets/results")
with gzip.open(root / "files.csv.gz", "rt") as stream:
    rows = list(csv.DictReader(stream))
for prefix, needle in [
    ("09748431", "Congregate Living Health Facility"), ("02ccf415", "11.5548"),
    ("30cb57ef", "Chart DB"), ("10fadd91", "120000"),
    ("374ab9eb", "jour de l’année"), ("0ada41ab", "Porcs de marché"),
]:
    source, = (base / "corpus/files").glob(prefix + "*")
    assert hashlib.sha256(source.read_bytes()).hexdigest() == source.stem
    print(source.name)
    with ZipFile(source) as package:
        book = ET.fromstring(package.read("xl/workbook.xml"))
        print("hidden", [s.get("name") for s in book.findall(".//{*}sheet") if s.get("state") == "hidden"])
        if prefix in {"02ccf415", "30cb57ef"}:
            chart = ET.fromstring(package.read("xl/charts/chart2.xml"))
            ordinal, idx = (3, 11) if prefix == "02ccf415" else (1, 4)
            series = chart.findall(".//{*}ser")[ordinal - 1]
            print("series", series.findtext("{*}tx/.//{*}v"))
            for field in ("cat", "val"):
                node = series.find("{*}" + field)
                print(field, node.findtext(".//{*}f"), node.findtext(".//{*}pt[@idx='%s']/{*}v" % idx))
    for engine in ("doctwill", "markitdown", "xberg", "tika"):
        blob = (base / "output" / engine / (source.name + ".z")).read_bytes()
        lines = zlib.decompress(blob).decode().splitlines()
        hits = [(n, line[max(0, pos - 65):pos + 165]) for n, line in enumerate(lines, 1)
                if (pos := line.casefold().find(needle.casefold())) >= 0]
        print(engine, "first matching lines", hits[:3])
        print([(r["facet"], r["matched"], r["facts"]) for r in rows
               if r["file"] == source.name and r["engine"] == engine
               and r["facet"] in {"cache_display", "chart_display", "header_display"}])
PY
```
