"""BM25 (k1 1.2, b 0.75) over the passages of one reader, exact, for a given list of questions.

Words: the text in NFKC and lower case, cut into runs of letters, marks and digits of any script. Chinese, Japanese,
Thai, Lao, Khmer and Burmese do not part their words: a run of them gives its pairs of neighbouring characters, and a
single character stands alone. A passage's score is Lucene's: the sum over the words of the question, as often as they
stand there, of

    ln(1 + (N - n + 0.5) / (n + 0.5)) * f / (f + k1 * (1 - b + b * length / mean length))

with f the times that the passage has the word, n the passages that have it and N all passages. N, n and the mean length
are those of the reader's whole index, also where only the passages of one file are ranked.

Only the words of the questions are counted, so an index of a million passages needs no more memory than its places of
these words.
"""

import functools
import itertools
import re
import sys
import unicodedata

import numpy as np

K1, B = 1.2, 0.75
# Han, Hiragana, Katakana, Thai, Lao, Khmer and Burmese, with their marks and digits
PAIRED = (
    "\u3005-\u3007\u3040-\u309f\u30a0-\u30ff\u31f0-\u31ff\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff"
    "\U00020000-\U0003ffff\u0e00-\u0e7f\u0e80-\u0eff\u1780-\u17ff\u19e0-\u19ff\u1000-\u109f\ua9e0-\ua9ff"
    "\uaa60-\uaa7f"
)


def ranges(points):
    """A character class, as text for a pattern, from code points in ascending order."""
    found = []
    for c in points:
        if found and c == found[-1][1] + 1:
            found[-1][1] = c
        else:
            found.append([c, c])
    return "".join(chr(a) if a == b else f"{chr(a)}-{chr(b)}" for a, b in found)


@functools.cache
def pattern():
    marks = ranges(c for c in range(0x300, sys.maxunicode + 1) if unicodedata.category(chr(c))[0] == "M")
    return re.compile(rf"([{PAIRED}]+)|((?:(?![{PAIRED}])(?:[^\W_]|[{marks}]))+)")


def words(text):
    """The words of a text, in order."""
    found = []
    for run, word in pattern().findall(unicodedata.normalize("NFKC", text).lower()):
        if word:
            found.append(word)
        elif len(run) == 1:
            found.append(run)
        else:
            found += [a + b for a, b in itertools.pairwise(run)]
    return found


def vocabulary(questions):
    """A number for every word of the questions."""
    return {w: i for i, w in enumerate(dict.fromkeys(w for q in questions for w in words(q)))}


def count(texts, numbers):
    """The passages' lengths in words, and one row (passage, word, times) for each word of `numbers` in a passage."""
    lengths, rows, columns, times = np.zeros(len(texts), np.int32), [], [], []
    for i, text in enumerate(texts):
        found, n = {}, 0
        for w in words(text):
            n += 1
            j = numbers.get(w)
            if j is not None:
                found[j] = found.get(j, 0) + 1
        lengths[i] = n
        rows += [i] * len(found)
        columns += found.keys()
        times += found.values()
    return lengths, np.asarray(rows, np.int64), np.asarray(columns, np.int32), np.asarray(times, np.int32)


class Index:
    """The counts of one reader's passages (from count()), ready to score a question."""

    def __init__(self, lengths, rows, columns, times, numbers):
        order = np.lexsort((rows, columns))
        self.rows, columns, times = rows[order], columns[order], times[order].astype(np.float64)
        self.at = np.searchsorted(columns, np.arange(len(numbers) + 1))
        self.numbers, self.passages = numbers, len(lengths)
        mean = max(float(lengths.mean()), 1e-9) if len(lengths) else 1.0
        self.part = times / (times + K1 * (1 - B + B * lengths[self.rows] / mean))
        have = np.diff(self.at)
        self.weight = np.log(1 + (self.passages - have + 0.5) / (have + 0.5))

    def scores(self, question):
        """The passages that have a word of the question, ascending, and their scores."""
        total = np.zeros(self.passages)
        for w in words(question):
            j = self.numbers.get(w)
            if j is not None:
                a, b = self.at[j], self.at[j + 1]
                total[self.rows[a:b]] += self.weight[j] * self.part[a:b]
        found = np.flatnonzero(total)
        return found, total[found]
