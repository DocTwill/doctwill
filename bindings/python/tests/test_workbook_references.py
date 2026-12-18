"""Formula references are the operands a layout graph can cite, with the file's spelling."""

from itertools import product

import doctwill
import xlsxwriter
from doctwill.workbook._formula import references
from openpyxl.formula import Tokenizer
from openpyxl.formula.tokenizer import TokenizerError


def previous(formula):
    try:
        return [t.value for t in Tokenizer(formula).items if t.type == "OPERAND" and t.subtype == "RANGE"]
    except (TokenizerError, IndexError):
        return None


def test_formula_operands_keep_names_ranges_and_sheet_spelling():
    operands = [
        "$A$1",
        "b2:$D4",
        "A:C",
        "$1:$3",
        "First:Last!A1",
        "'L''été à Paris'!B7",
        "'東京'!a1:'東京'!c1",
        "[2]Sales!$F3",
        "'[Rates.xlsx]Q 1'!A1",
        "Tax_rate",
        "R1C1",
        "R[-2]C[3]",
        "@Amount",
        "[@[Item name]]",
        "Sales[[#This Row],[Net price]:[Tax]]",
        "TRUE",
        "False",
        '"A1 ""quoted"" #REF!"',
        "{1,2;3,4}",
        "1.00E-5",
        "7e+22",
        "10E-2",
        "42%",
        "#DIV/0!",
        "Lost!#REF!",
        "INDEX(Prices,2,3)",
    ]
    templates = [
        "={0}+{1}",
        "=IF({0}<>{1},FALSE,#N/A)",
        "=SUM({0}, {1}, {0})",
        "={0} {1}",
        "=({0},{1})",
        "={0} & \n  {1}",
        "=IFERROR(OFFSET({0},1,-2),{1})",
        "=CHOOSE({{1,2}}, {0}, {1})",
    ]
    for template, a, b in product(templates, operands, operands):
        formula = template.format(a, b)
        assert references(formula) == previous(formula), formula


def test_formula_errors_and_broken_tokens():
    for formula in (
        "",
        "literal A2",
        "=#VALUE!+#NUM!+#NAME?+#NULL!+#GETTING_DATA",
        "=#REF!A1",
        "=A1#",
        "=#SPILL!",
        "=#CALC!",
        "=A1+#BAD!",
        "=A1)",
        "=SUM(A1",
        "={A1,B2)",
        "=SUM(A1,B2}",
        "=Table[[#Data],[Not closed]",
        "='No end!A1",
        '="Double ""',
        "=A2'B'!C2",
        "=A2:INDEX(C:C,3)",
        "=A1\n  B1",
        "=SUM (A2:A7)",
        "=TRUE+FALSE+true+NaN+Inf",
    ):
        assert references(formula) == previous(formula), formula
    assert references("=" + "[" * 8192) is None
    assert references("=" + "(" * 4000 + "X1" + ")" * 4000) == ["X1"]


def test_layout_reports_a_broken_formula_without_losing_the_next_cell(tmp_path):
    path = tmp_path / "rates.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Rate")
        sheet.write_row("A1", ["Value", "Broken", "Scaled"])
        sheet.write("A2", 4)
        sheet.write_formula("B2", "=A2+Bad[", None, 0)
        sheet.write_formula("C2", '=IF(A2>1,A2*3,"A3")', None, 12)
    graph = doctwill.read_layout(path)
    assert "Unparsed formula: Rate!B2" in graph.warnings
    row = next(b for b in graph.blocks if b.kind == "row" and "C2" in b.attributes["formulas"])
    assert row.attributes["references"] == {"C2": ["A2", "A2"]}
