"""Macro projects as other programs, Excel for Mac and East Asian versions of Excel write them. All parts are synthetic."""

import struct

import doctwill
import pytest
from test_macro_passages import macro_book, packed

FREE, END, FAT = 0xFFFFFFFF, 0xFFFFFFFE, 0xFFFFFFFD
CODE = 'Sub {name}()\r\nWorksheets("Data").Range("B2").Value = "{word}"\r\nEnd Sub\r\n'


def record(tag, data=b"", size=None):
    return struct.pack("<HI", tag, len(data) if size is None else size) + data


def by_length(stream):
    # Shorter names come first in a compound file.
    return len(stream[0]), stream[0].upper()


def container(*streams, order=by_length):
    """A compound file with the storage VBA. Every stream takes whole sectors, eight of them at least."""
    table, body, entries = [1, END, FAT], b"", []
    streams = sorted(streams, key=order)
    for name, data in [("Root Entry", None), ("VBA", None), *streams]:
        start, size = END, 0
        if data is not None:
            sectors = max(8, (len(data) + 511) // 512)
            size, start = sectors * 512, len(table)
            table += [*range(start + 1, start + sectors), END]
            body += data.ljust(size, b"\0")
        entries.append(
            [name, 5 if name == "Root Entry" else 1 if data is None else 2, FREE, FREE, start, size]
        )
    assert len(entries) <= 8 and len(table) <= 128
    entries[0][3], entries[1][3] = 1, 2
    for i in range(2, len(entries) - 1):
        entries[i][2] = i + 1
    listed = b""
    for name, kind, right, child, start, size in entries:
        text = (name + "\0").encode("utf-16-le")
        listed += struct.pack("<64sHBBIII36xIQ", text, len(text), kind, 1, FREE, right, child, start, size)
    header = bytearray(512)
    header[:8] = bytes.fromhex("d0cf11e0a1b11ae1")
    struct.pack_into("<5H", header, 24, 62, 3, 0xFFFE, 9, 6)
    struct.pack_into("<9I", header, 40, 0, 1, 0, 0, 4096, END, 0, END, 0)
    struct.pack_into("<109I", header, 76, 2, *([FREE] * 108))
    table = struct.pack("<128I", *table, *([FREE] * (128 - len(table))))
    return bytes(header) + listed.ljust(1024, b"\0") + table + body


def project(*modules, page=936, codec=None, characters=False, references=b"", order=by_length):
    """`modules` are (name, code). With `characters` the sizes of names count these and not their bytes."""
    codec = codec or f"cp{page}"

    def name(tag, text):
        data = text.encode(codec, "replace")
        return record(tag, data, len(text) if characters else None)

    directory = record(3, struct.pack("<H", page)) + name(4, "工程" if characters else "Project")
    directory += references + record(15, struct.pack("<H", len(modules)))
    streams = []
    for title, code in modules:
        wide = title.encode("utf-16-le")
        directory += name(0x19, title) + record(0x47, wide) + name(0x1A, title) + record(0x32, wide)
        directory += record(0x31, bytes(4)) + record(0x21) + record(0x2B)
        streams.append((title, packed(code.encode(codec))))
    return container(("dir", packed(directory + record(0x10) + bytes(4))), *streams, order=order)


def macros(path):
    """Names and descriptions of all macros, and the passages about them."""
    flows = doctwill.load(path, include_workflows=True).metadata["workflows"]
    assert flows["vba"] == "parsed" and not flows["partial"]
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    text = "\n".join(p["text"] for p in doc.chunks if p["kind"] == "procedure")
    return {f"{p['module']}.{p['name']}": p["description"] for p in flows["procedures"]}, text


@pytest.mark.parametrize("characters", [False, True], ids=["bytes", "characters"])
@pytest.mark.parametrize(
    "page, module, word",
    [(936, "模块1", "单价"), (950, "模組1", "單價"), (932, "標準1", "単価"), (949, "모듈1", "단가")],
)
def test_modules_with_east_asian_names_are_read(tmp_path, page, module, word, characters):
    # Some programs count the characters of such a name where its bytes are to be counted.
    path = tmp_path / "names.xlsm"
    parts = (module, CODE.format(name="First", word=word)), ("Plan", CODE.format(name="Second", word="x"))
    path.write_bytes(macro_book(project(*parts, page=page, characters=characters)))
    told, text = macros(path)
    assert list(told) == ["Plan.Second", f"{module}.First"]
    assert word in told[f"{module}.First"] and word in text and f"{module}.First" in text


@pytest.mark.parametrize(
    "page, codec, module, word",
    [(10003, "cp949", "모듈1", "단가"), (10001, "cp932", "標準1", "単価"), (10002, "cp950", "模組1", "單價")],
)
def test_projects_of_excel_for_mac_in_east_asia_are_read(tmp_path, page, codec, module, word):
    path = tmp_path / "mac.xlsm"
    path.write_bytes(
        macro_book(project((module, CODE.format(name="First", word=word)), page=page, codec=codec))
    )
    told, text = macros(path)
    assert word in told[f"{module}.First"] and word in text


def test_an_unknown_code_page_keeps_what_is_safe(tmp_path):
    path = tmp_path / "czech.xlsm"
    code = CODE.format(name="First", word="Cena") + CODE.format(name="Second", word="Příjem")
    path.write_bytes(macro_book(project(("Module1", code), page=10029, codec="mac_latin2")))
    told, text = macros(path)
    assert "writes “Příjem” to Data!B2" in told["Module1.Second"] and "Příjem" in text
    code = CODE.format(name="First", word="Cena") + CODE.format(name="Second", word="Primărie")
    path.write_bytes(macro_book(project(("Module1", code), page=10010, codec="mac_romanian")))
    told, text = macros(path)
    assert "Cena" in told["Module1.First"] and "Cena" in text
    # A text that is not fully known is not told, but where it goes is.
    assert "writes to Data!B2" in told["Module1.Second"] and "�" not in text


GERMAN = (
    "Größe Übersicht Änderung geändert ausgewählt möchten prüfen Gültigkeit löschen zurück Menü Währung "
    "können ungültig Beträge Schlüssel ausfüllen nächste"
)
POLISH = (
    "użytkownik błąd zakończone proszę dzień miesiąc ilość wartość są można usunąć złożone część główna "
    "śrubka źródło książka łącznie"
)
RUSSIAN = (
    "ошибка файл найден выберите значение лист данные сохранить отчет сумма дата строка готово нет год "
    "месяц цена"
)
JAPANESE = "シート データ 入力 エラー 日付 保存 ファイル 選択 実行 完了 単価 数量 計算 確認 削除 合計 品名"


@pytest.mark.parametrize(
    "codec, words",
    [("cp1252", GERMAN), ("cp1250", POLISH), ("cp1251", RUSSIAN), ("cp932", JAPANESE), ("utf-8", POLISH)],
)
def test_the_words_of_a_project_tell_the_code_page_that_it_does_not_name(tmp_path, codec, words):
    # Code page 0 is the one of the computer that wrote the project.
    path = tmp_path / "none.xlsm"
    words = [*words.split(), "Übung" if codec == "cp1252" else "Plan"]
    code = "".join(CODE.format(name=f"Step{i}", word=word) for i, word in enumerate(words))
    code += f"Sub {words[0]}()\r\nEnd Sub\r\n"
    path.write_bytes(macro_book(project(("Module1", code), page=0, codec=codec)))
    told, text = macros(path)
    for i, word in enumerate(words):
        assert f"“{word}”" in told[f"Module1.Step{i}"] and word in text
    assert f"Module1.{words[0]}" in told


def test_few_words_do_not_tell_a_code_page(tmp_path):
    path = tmp_path / "few.xlsm"
    code = CODE.format(name="First", word="Cena") + CODE.format(name="Second", word="Příjem")
    path.write_bytes(macro_book(project(("Module1", code), page=0, codec="cp1250")))
    told, text = macros(path)
    assert "“Cena”" in told["Module1.First"]
    assert "writes to Data!B2" in told["Module1.Second"] and "jem" not in text


def test_a_container_whose_names_stand_in_another_order(tmp_path):
    # Shorter names come first in a compound file. Some programs put capital letters first.
    path = tmp_path / "order.xlsm"
    code = CODE.format(name="First", word="Price")
    path.write_bytes(macro_book(project(("Module1", code), page=1252, order=lambda stream: stream[0])))
    told, text = macros(path)
    assert "“Price”" in told["Module1.First"] and "Price" in text


def test_a_reference_to_a_workbook_in_a_folder_with_an_east_asian_name(tmp_path):
    # Excel counts the characters of both paths in the whole size, and their bytes in their own sizes.
    whole, near = "*\\CD:\\專案資料\\工具.xlam", "*\\C..\\專案資料\\工具.xlam"
    paths = b"".join(struct.pack("<I", len(p.encode("cp950"))) + p.encode("cp950") for p in (whole, near))
    data = paths + struct.pack("<IH", 1, 7)
    link = record(0x16, "工具".encode("cp950")) + record(0x3E, "工具".encode("utf-16-le"))
    link += record(0x0E, data, 8 + len(whole) + len(near) + 6)
    path = tmp_path / "linked.xlsm"
    code = CODE.format(name="First", word="單價")
    path.write_bytes(macro_book(project(("模組1", code), page=950, references=link)))
    told, text = macros(path)
    assert "單價" in told["模組1.First"]
    assert "專案資料" not in text


def test_a_project_with_large_pictures_is_read(tmp_path):
    path = tmp_path / "large.xlsm"
    # The code takes some hundred bytes of the nine megabytes.
    path.write_bytes(
        macro_book(project(("Module1", CODE.format(name="First", word="Cena"))) + bytes(9 << 20))
    )
    told, text = macros(path)
    assert "Cena" in told["Module1.First"] and "Module1.First" in text


@pytest.mark.parametrize(
    ("page", "module", "name", "prompt", "harmless"),
    [
        (949, "모듈1", "비밀번호", "비밀번호를 입력하세요", "설비번호"),
        (932, "標準", "暗証番号", "パスワードを入力してください", "品番"),
        (936, "模块1", "授权码", "请输入密码", "编码"),
        (950, "模組1", "密碼", "請輸入密碼", "數量"),
    ],
)
def test_a_password_is_known_by_its_word_in_the_language_of_the_project(
    tmp_path, page, module, name, prompt, harmless
):
    code = f"""Sub Opens()
{name} = "LEAK1"
If Range("A1").Value = {name} Then MsgBox "SEEN1"
If InputBox("{prompt}") = "LEAK2" Then MsgBox "SEEN2"
MsgBox "{name}: LEAK3"
{harmless} = "SEEN3"
MsgBox {harmless}
Workbooks.Open "C:\\Users\\LEAK4 {module}\\SEEN4 {harmless}.xlsx"
End Sub
""".replace("\n", "\r\n")
    for characters in (False, True):
        path = tmp_path / f"{characters}.xlsm"
        path.write_bytes(macro_book(project((module, code), page=page, characters=characters)))
        loaded = doctwill.load(path, include_workflows=True)
        (doc,) = doctwill.ingest(path)
        units = [unit["text"] for _, packet in doc.records() for unit in packet.units]
        for out in (str(loaded.metadata["workflows"]["procedures"]), str(doc.chunks), str(units)):
            assert "LEAK" not in out
            assert all(f"SEEN{i}" in out for i in range(1, 5)), out
