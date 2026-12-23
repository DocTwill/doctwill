"""A password that a macro hands on before it uses it is not told where the code writes it.

Each hidden word holds LEAK, and each one that has to come holds SEEN."""

import json
import re

import doctwill
import pytest
from test_macro_passages import macro_book
from test_macro_projects import project

USE = 'Worksheets("Data").Unprotect {}'
GIVE = 'Function Give() As String\nGive = "LEAK"\nEnd Function\n'


def sub(*lines, name="A"):
    return f"Sub {name}()\n" + "\n".join(lines) + "\nEnd Sub\n"


def told(tmp_path, *modules):
    """All words of the macros, in the text, the metadata, the passages and the records."""
    path = tmp_path / "flow.xlsm"
    path.write_bytes(macro_book(project(*modules, page=1252)))
    native = doctwill.load(path, include_workflows=True)
    assert native.metadata["workflows"]["vba"] == "parsed"
    docs = list(doctwill.ingest(path))
    records = [packet["text"] for doc in docs for _, packet in doc.records()]
    return json.dumps(
        [native.content, native.metadata, native.warnings, [doc.chunks for doc in docs], records],
        ensure_ascii=False,
        default=str,
    )


WAYS = {
    "function": GIVE + sub(USE.format("Give()"), 'MsgBox "SEEN"'),
    "function without brackets": GIVE + sub(USE.format("Give"), 'MsgBox "SEEN"'),
    "named argument": GIVE + sub('Workbooks.Open "SEEN.xlsx", Password:=Give()'),
    "choice": 'Function Give(n)\nIf n = 1 Then Give = "LEAK" Else Give = "LEAKb"\nEnd Function\n'
    + sub(USE.format("Give(1)"), 'MsgBox "SEEN"'),
    "function of a function": GIVE
    + "Function Outer()\nOuter = Give()\nEnd Function\n"
    + sub(USE.format("Outer()"), 'MsgBox "SEEN"'),
    "variable after a function": GIVE + sub("k = Give()", USE.format("k"), 'MsgBox "SEEN"'),
    "second use": sub('x = "LEAK"', "k = x", USE.format("k"), 'Range("B1").Value = x', 'MsgBox "SEEN"'),
    "loop": sub('p = Array("LEAK", "LEAKb")', "For Each k In p", USE.format("k"), "Next", 'MsgBox "SEEN"'),
    "entry": sub(
        'p = Array("SEENa", "SEENb", "LEAK")',
        "MsgBox p(0)",
        USE.format("p(2)"),
        "MsgBox p(1)",
        'MsgBox "SEEN"',
    ),
    "dictionary": sub(
        'Set d = CreateObject("Scripting.Dictionary")',
        'd("one") = "SEENa"',
        'd("two") = "LEAK"',
        USE.format('d("two")'),
        'MsgBox d("one") & "SEEN"',
    ),
    "record": "Private Type T\none As String\ntwo As String\nEnd Type\nDim cfg As T\n"
    + sub("With cfg", '.one = "SEENa"', '.two = "LEAK"', USE.format(".two"), "End With", 'MsgBox "SEEN"'),
    "parameter": f"Sub Lock1(x)\nk = x\n{USE.format('k')}\nEnd Sub\n"
    + sub('Lock1 "LEAK"', 'Application.Run "Lock1", "LEAKb"', 'MsgBox "SEEN"'),
    "filled": 'Sub Fill(x)\nx = "LEAK"\nEnd Sub\n' + sub("Fill k", USE.format("k"), 'MsgBox "SEEN"'),
    "number": "Function Give()\nGive = 4711815\nEnd Function\n" + sub(USE.format("Give()"), 'MsgBox "SEEN"'),
    "default of a question": sub('k = InputBox("SEENq", "", "LEAK")', USE.format("k"), 'MsgBox "SEEN"'),
    "compared": sub('k = InputBox("SEENq")', 'If k = "LEAK" Then ' + USE.format("k"), 'MsgBox "SEEN"'),
    "connection": sub(
        'x = "LEAK"', 'cn.Open "Provider=SQLOLEDB;Password=" & x', 'Range("B1").Value = x', 'MsgBox "SEEN"'
    ),
    "name": GIVE + sub("strPassword = Give()", "Send strPassword", 'MsgBox "SEEN"'),
    "elsewhere": GIVE
    + sub(USE.format("Give()"), 'MsgBox "SEEN"')
    + sub('If Range("A1") = "LEAK" Then MsgBox "SEENb"', name="B"),
}


@pytest.mark.parametrize("way", WAYS)
def test_a_password_that_goes_this_way_is_not_told(tmp_path, way):
    text = told(tmp_path, ("Module1", WAYS[way]))
    assert "LEAK" not in text and "4711815" not in text, re.findall(r".{60}LEAK.{20}", text)
    for word in set(re.findall(r"SEEN\w*", WAYS[way])):
        assert word in text, word


CLASSES = {
    "property": (sub("Set c = New Store", 'c.Way = "LEAK"', 'MsgBox "SEEN"'), "Private m\nProperty Let Way(x)\nm = x\nEnd Property\n" + sub(USE.format("m"), name="Go")),
    "property that gives": (sub("Set c = New Store", USE.format("c.Way"), 'MsgBox "SEEN"'), 'Property Get Way()\nWay = "LEAK"\nEnd Property\n'),
    "field": (sub("Set c = New Store", 'c.Way = "LEAK"', "c.Go", 'MsgBox "SEEN"'), "Public Way\n" + sub(USE.format("Way"), name="Go")),
    "method": (sub("Set c = New Store", 'c.Keep "SEENuser", "LEAK"', 'MsgBox "SEEN"'), f"Sub Keep(u, x)\n{USE.format('x')}\nEnd Sub\n"),
    "function": (sub("Set c = New Store", USE.format("c.Give"), 'MsgBox "SEEN"'), GIVE),
}  # fmt: skip


@pytest.mark.parametrize("way", CLASSES)
def test_a_password_in_a_class_is_not_told(tmp_path, way):
    main, store = CLASSES[way]
    text = told(tmp_path, ("Module1", main), ("Store", store))
    assert "LEAK" not in text
    for word in set(re.findall(r"SEEN\w*", main + store)):
        assert word in text, word


def test_what_goes_through_the_same_function_or_list_is_told(tmp_path):
    code = (
        "Function Clean(s)\nClean = Trim(s)\nEnd Function\n"
        "Sub Fix(ByRef s)\ns = Trim(s)\nEnd Sub\n"
        + 'Function Name1()\nName1 = "SEENname"\nEnd Function\n'
        + sub(
            USE.format('Clean("LEAK")'),
            'MsgBox Clean("SEENhello")',
            'k = "LEAKb"',
            "Fix k",
            USE.format("k"),
            'w = "SEENw"',
            "Fix w",
            'Range("A1").Value = w',
            'Range("A2").Value = Name1()',
            'Range("A3").Value = Sheets("SEENsheet").Range("SEENcell").Value',
            USE.format('Sheets("SEENsheet").Range("SEENcell").Value'),
        )
    )
    text = told(tmp_path, ("Module1", code))
    assert "LEAK" not in text
    for word in ("SEENhello", "SEENw", "SEENname", "SEENsheet", "SEENcell"):
        assert word in text, word


@pytest.mark.parametrize("name", ["LogInfo", "AssignInstance", "CryptoPrice"])
def test_names_that_only_look_like_a_login_hide_nothing(tmp_path, name):
    text = told(tmp_path, ("Module1", f'Sub {name}(x)\nEnd Sub\n{sub(f"""{name} "SEEN" """)}'))
    assert "SEEN" in text


def test_code_that_writes_code_is_told(tmp_path):
    code = sub('q = "SEENq"', 'code.Add "box.PasswordChar = " & q', 'code.Add "SEENa" & q', "code.Add w & q")
    text = told(tmp_path, ("Module1", code))
    assert "SEENq" in text and "SEENa” & q" in text
