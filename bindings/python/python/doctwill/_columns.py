"""Spreadsheet column letters without a spreadsheet library."""

from functools import lru_cache


@lru_cache(maxsize=4096)
def get_column_letter(index: int) -> str:
    """The letters of a one-based column number, as Excel writes them: 1 is A, 28 is AB.

    Accepts 1 through 18,278 (ZZZ), the columns an A1 reference can name.
    """
    if isinstance(index, bool) or not isinstance(index, int) or not 1 <= index <= 18278:
        raise ValueError(f"Invalid column index {index!r}")
    letters = ""
    while index:
        index, rest = divmod(index - 1, 26)
        letters = chr(65 + rest) + letters
    return letters
