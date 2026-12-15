"""Two independently inspected drawing controls, with assertions on the original entity stream."""

CASES = {
    "48ceae21dc0dcb5dfc5970d805bf3d4be5060c1004429e01c2f90f5a28af49ea.dxf": (
        ("Trial", "Cohort", "Sample", "Volume", "Reading"),
        (
            (81032, 83092, 20731, 27248, 76145),
            (34380, 15794, 94228, 80896, 43188),
            (23992, 19458, 56234, 55688, 85244),
        ),
    ),
    "1a8a42a8e80754c6d4c284395624b61973877ada415845561ac6a7d9916f6a0c.dwg": (
        ("Assembly", "Order", "Shaft", "Bearing", "Quantity"),
        (
            (45630, 91118, 56986, 80816, 64933),
            (63819, 74825, 98528, 31986, 45836),
            (47024, 55326, 27187, 42260, 12675),
        ),
    ),
}


def review(name, doc):
    if name not in CASES:
        return []
    fields, values = CASES[name]
    entities = {e.dxf.handle: e for e in doc.modelspace()}
    rows = []

    def add(loc, question, answer):
        rows.append(
            {
                "origin": "agent",
                "file": name,
                "kind": "drawing_review",
                "locator": "Model/" + loc,
                "question": question,
                "answer": str(answer),
            }
        )

    for j, (layer, first) in enumerate([("Alder", 0x8B), ("Birch", 0x91), ("Cedar", 0x97)]):
        for i, field in enumerate(fields):
            handle = f"{first + i:X}"
            e = entities[handle]
            assert e.dxf.text == f"{field} {values[j][i]}" and e.dxf.layer == layer
            assert tuple(e.dxf.insert) == (30 * j, 100 - 7 * i, 0) and e.dxf.height == 3
            add(handle, f"模型空間中 {layer} 圖層的 {field} 標註值為何？", values[j][i])
        add(f"{first:X}", f"{layer} 第一個文字物件的 X 座標為何？", 30 * j)
        add(
            f"{first + 4:X}",
            f"圖元 {first + 4:X} 的完整顯示文字是什麼？",
            entities[f"{first + 4:X}"].dxf.text,
        )
        add(f"{first + 2:X}", f"代號 {first + 2:X} 的文字物件位於哪個圖層？", layer)
        add(f"{first + 3:X}", f"哪一個圖元在 {layer} 上標示 {fields[3]}？", f"{first + 3:X}")
    add("8B,8C", "圖元 8B 和 8C 的插入點相隔幾個圖面單位？", 7)
    add("8B,97", "由左欄到右欄第一筆標註的水平距離是多少？", 60)
    add("8B..9B", "三組文字標註共同的字高是多少？", 3)
    return rows
