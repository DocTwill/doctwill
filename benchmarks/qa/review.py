"""Agent-authored questions. These are not human annotations. Check against original bytes only."""

import hashlib
from pathlib import Path

from lxml import etree

MONTHS = "0032b25432d0e3cacc0c74361ef779ad4f90c3bf6bbe5d43a109dc3bbaf7d8a0.xml"


def reviewed(path: Path):
    if path.name != MONTHS:
        return []
    raw = path.read_bytes()
    if hashlib.sha256(raw).hexdigest() != path.stem:
        raise ValueError(path.name)
    root = etree.fromstring(raw, etree.XMLParser(resolve_entities=False, no_network=True))
    matrix = [
        (3, 0, 21, 0, 24),
        (4, 0, 8, 0, 12),
        (5, 0, 23, 0, 28),
        (5, 0, 7, 0, 12),
        (4, 0, 4, 0, 8),
        (1, 0, 10, 0, 11),
    ]
    names = ["佑青動物醫院", "愛犬動物醫院", "防治所", "米克斯動物醫院", "合計"]
    assert len(root) == len(matrix)
    for i, row in enumerate(root, 1):
        assert row[0].text == f"111年{i}月"
        assert [v.tag for v in row[1:]] == [k + "-數量-" for k in names]
        assert tuple(int(v.text) for v in row[1:]) == matrix[i - 1]
    records = []

    def add(q, a, loc, kind="aggregation"):
        records.append(
            {
                "file": path.name,
                "kind": kind,
                "question": q,
                "answer": str(a),
                "locator": loc,
                "origin": "agent",
            }
        )

    for i, (hospital, _, office, _, total) in enumerate(matrix, 1):
        loc = f"/root/row_item[{i}]"
        add(f"民國111年{i}月的合計數量是多少？", total, loc + "/合計-數量-", "field")
        add(f"只看佑青動物醫院，111年{i}月登記了多少？", hospital, loc + "/佑青動物醫院-數量-", "field")
        add(f"防治所在民國111年{i}月的數量是多少？", office, loc + "/防治所-數量-", "field")
        if i > 1:
            add(
                f"民國111年{i}月與上月相比，合計數量的變化是多少？請用本月減上月。",
                total - matrix[i - 2][-1],
                f"/root/row_item[{i - 1}..{i}]",
            )
    loc = "/root/row_item[1..6]"
    add("這份資料最早和最晚的月份是什麼？", "111年1月至111年6月", loc)
    add("哪個月份的合計數量最高？", "111年3月", loc)
    add("合計數量最少的月份是哪個月？", "111年5月", loc)
    add("合計的最高月與最低月相差多少？", 20, loc)
    add("前半年合計總數是多少？", 95, loc)
    add("防治所上半年的累計數量是多少？", 73, loc)
    add("佑青動物醫院上半年登記的總數是多少？", 22, loc)
    add("第一季合計多少？", 64, "/root/row_item[1..3]")
    add("第二季合計多少？", 31, "/root/row_item[4..6]")
    add("第二季合計比第一季少多少？", 33, loc)
    add("哪兩個單位六個月的數量都是零？", "愛犬動物醫院、米克斯動物醫院", loc)
    add("哪個月佑青動物醫院和防治所數量相同？", "111年5月", loc)
    add("哪些月份的合計超過20？", "111年1月、111年3月", loc)
    add("防治所哪兩個相鄰月之間的降幅最大？", "111年3月至111年4月", loc)
    add("逐月比較四個單位的加總，有幾個月和合計欄不一致？", 0, loc)
    return records
