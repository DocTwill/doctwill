"""Small, independent dictionaries for the cells in a workbook's evidence."""

import sys


def templates():
    """Copies of instance dictionaries can share their keys, never their values.

    Prepare a separate layout for the common case without formatting or
    formulas. Keep the layouts local to the workbook. If a runtime does not
    provide a compact copy, use a regular dictionary at the binding instead.
    """
    if sys.implementation.name != "cpython":
        return None

    class Plain:
        def __init__(self):
            self.cell = self.value = self.field = None

    class Detailed:
        def __init__(self):
            self.cell = self.value = self.shown = self.field = self.value_source = None

    # CPython leaves extra room for attributes on the first instances.
    # Sample past that initial allocation and check the resulting copies.
    for _ in range(32):
        plain = vars(Plain())
        detailed = vars(Detailed())
    del plain["field"]
    del detailed["shown"], detailed["field"], detailed["value_source"]
    ordinary = sys.getsizeof({"cell": "", "value": ""})
    if max(sys.getsizeof(plain.copy()), sys.getsizeof(detailed.copy())) < ordinary:
        return plain, detailed
    return None
