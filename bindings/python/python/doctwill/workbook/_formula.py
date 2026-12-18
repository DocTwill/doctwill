"""The reference operands of a worksheet formula, in order and exactly as written."""

import re

# ECMA-376 18.17. A signed exponent belongs to the number when written in
# normalized scientific notation. Other signs separate operands.
_EXPONENT = re.compile(r"[1-9](?:\.\d+)?[Ee]")
_ERRORS = ("#DIV/0!", "#GETTING_DATA", "#N/A", "#NAME?", "#NULL!", "#NUM!", "#REF!", "#VALUE!")


def _reference(value: str) -> bool:
    # A defined name can look like a cell, e.g. R1C1. Only literals are excluded.
    if not value or value in ("TRUE", "FALSE"):
        return False
    try:
        float(value)
    except ValueError:
        return True
    return False


def references(formula: str) -> list[str] | None:
    """Keep names, ranges and table selectors. None means the formula could not be scanned.

    The layout graph needs the original spelling, including sheet names, case and
    dollar signs. The native formula parser resolves cell addresses to coordinates.
    """
    if not formula.startswith("="):
        return []
    found, word, close = [], [], []
    i = 1
    while i < len(formula):
        c = formula[i]
        start = i
        i += 1
        if c == "[":
            # Commas, spaces and # within a structured reference are part of its name.
            depth = 1
            while depth and i < len(formula):
                depth += (formula[i] == "[") - (formula[i] == "]")
                i += 1
            if depth:
                return None
            word.append(formula[start:i])
        elif c in "\"'":
            # A quoted sheet may also start the second endpoint of a range.
            if word and word[-1] != ":":
                return None
            while True:
                end = formula.find(c, i)
                if end < 0:
                    return None
                i = end + 1
                if not formula.startswith(c, i):
                    break
                i += 1  # doubled quote
            if c == "'":
                word.append(formula[start:i])
        elif c == "#":
            error = next((e for e in _ERRORS if formula.startswith(e, start)), None)
            if not error or (word and word[-1] != "!"):
                return None
            if word:  # A sheet-qualified error still names its sheet.
                found.append("".join(word) + error)
                word.clear()
            i = start + len(error)
        elif c == "\n":
            # A line break and its indentation continue the current operand.
            while i < len(formula) and formula[i] in " \n":
                i += 1
        elif c in " +-*/^&=<>%,;(){}":
            value = "".join(word)
            if c in "+-" and _EXPONENT.fullmatch(value):
                word.append(c)
                continue
            word.clear()
            if c == "(":
                close.append(")")
                continue  # the word immediately before ( is a function
            if c == "{":
                if value:
                    return None
                close.append("}")
            elif c in ")}" and (not close or close.pop() != c):
                return None
            if _reference(value):
                found.append(value)
        else:
            word.append(c)
    value = "".join(word)
    if _reference(value):
        found.append(value)
    return found
