"""Compare typed workbooks without writing any original or extracted document content."""

import hashlib
import sys
from pathlib import Path

import doc2mark
import doctwill


def snapshot(reader, path):
    with reader.read_workbook(path, include_formulas=True) as book:
        data = [("model", reader.render_for_model(book))]
        for sheet in book.sheets:
            data.append(("sheet", repr(sheet)))
            for image in sheet.images:
                data.append(("image", hashlib.sha256(image.read()).digest()))
            for table in sheet.tables:
                data.append(
                    (
                        "rows",
                        [
                            repr(row.values)
                            + repr(
                                (
                                    row.number,
                                    row.hidden,
                                    row.summary,
                                    row.filled_from,
                                    row.links,
                                    row.comments,
                                    row.uncached_formulas,
                                )
                            )
                            for row in table.iter_rows()
                        ],
                    )
                )
        return data


def main(paths):
    for name in paths:
        path = Path(name)
        reference = snapshot(doc2mark, path)
        actual = snapshot(doctwill, path)
        assert len(reference) == len(actual), path.name
        for expected, found in zip(reference, actual):
            assert expected == found, (path.name, expected[0])
        print(path.name, "matches", sum(len(rows) for kind, rows in actual if kind == "rows"), "typed rows")


if __name__ == "__main__":
    main(sys.argv[1:])
