"""The size of a passage that grows by whole lines."""


class LineBudget:
    """Check the next part against the limit without joining every prefix of the passage."""

    def __init__(self, measure, limit):
        self.measure = measure
        self.limit = limit
        self.line = getattr(measure, "_line_tokens", None)
        self.clear()

    def clear(self):
        self.used = None
        self.bytes = None

    def _count(self, part):
        # Ingestion charges one token per newline, including the newlines inside a block.
        if "\n" not in part:
            return self.line(part) if part else 0
        lines = part.split("\n")
        return sum(self.line(line) for line in lines if line) + len(lines) - 1

    def fits(self, parts, extra):
        """The caller appends extra on success and clears the budget at each passage break."""
        if self.line is None:
            # An arbitrary measure can merge tokens across a line break.
            return self.measure("\n".join([*parts, extra])) <= self.limit
        if self.used is None:
            # Each token costs at least one byte. A short document needs no tokenizer.
            if self.bytes is None:
                self.bytes = sum(len(p.encode()) + 1 for p in parts) - 1
            size = self.bytes + 1 + (len(extra) if extra.isascii() else len(extra.encode()))
            if size <= self.limit:
                self.bytes = size
                return True
            self.used = sum(self._count(p) + 1 for p in parts) - 1
        total = self.used + 1 + self._count(extra)
        if total > self.limit:
            return False
        self.used = total
        return True
