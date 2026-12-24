"""A search unit holds the words of every row that it claims, also where several tables stand below one title.

A unit that stands alone says that title itself. When its room was counted without the title, the next unit was
joined to it, the whole was longer than a unit may be, and the last rows were cut off: in the passage, with a unit
that named their place, but found by no search.
"""

import itertools
import re

import doctwill
import pytest
from doctwill._native import count_tokens
from doctwill.layers import UNIT
from test_merged_sheets import book

WORDS = {
    "English": "the harbour office keeps a list of all repairs that were made in the last year and pays them late",
    "Japanese": "事業 計画 目標 設定 予算 執行 状況 確認 評価 委員会 結果 公表 次年度 改善 反映 施設 管理 点検 記録 保存",
    "Chinese": "项目 绩效 目标 设定 科学 合理 评价 要点 充分 调查 研究 论证 符合 国家 法律 法规 经济 社会 发展 规划",
}


def said(tongue, start, count):
    words = WORDS[tongue].split()
    return (" " if tongue == "English" else "").join(words[(start + n) % len(words)] for n in range(count))


def tables(path, tongue, long, groups, rules):
    """Two titles and three tables with blank rows between them. A label merged down the first column holds
    some rules of different lengths."""
    rows = [[said(tongue, 7 * n, 18 - 4 * n), None] for n in range(2)] + [["No.", "Rule"]]
    areas = ["A1:B1", "A2:B2"]
    for table in range(3):
        rows += [[None, None]] * 3
        for group in range(groups):
            areas.append(f"A{len(rows) + 1}:A{len(rows) + rules}")
            for n in range(rules):
                label = f"{said(tongue, group, 2)} {table}{group}" if n == 0 else None
                count = long - (7 * n + 3 * group) % (long // 2)
                rows.append(
                    [label, f"mark{table}{group}{n} {said(tongue, table + 3 * group + 5 * n, count)}"]
                )
    return book(path, rows, areas, heads=3)


@pytest.mark.parametrize("tongue", WORDS)
def test_a_unit_holds_every_row_that_it_claims(tmp_path, tongue):
    lost, seen = [], 0
    for long, groups, rules in itertools.product(range(4, 40), (2, 3), (3, 4)):
        path = tables(tmp_path / f"{long}-{groups}-{rules}.xlsx", tongue, long, groups, rules)
        (item,) = doctwill.ingest(path)
        for packet in item.chunks:
            for unit in packet.units:
                claimed = re.findall(r"mark\d+", packet["text"][slice(*unit["span"])])
                seen += len(claimed)
                lost += [(long, groups, rules, mark) for mark in claimed if mark not in unit["text"]]
                assert count_tokens(unit["text"]) <= UNIT
    assert not lost
    assert seen == 36 * 3 * (2 + 3) * (3 + 4)
