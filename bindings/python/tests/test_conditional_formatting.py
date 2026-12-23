"""Conditional formatting passages: highlights, thresholds, colors, and hidden-dependency redaction."""

import zipfile

import doctwill
import pytest

xlsxwriter = pytest.importorskip("xlsxwriter")


def test_conditional_formatting_cell_rules_formulas_and_colors(tmp_path):
    path = tmp_path / "cf.xlsx"
    with xlsxwriter.Workbook(path) as wb:
        ws = wb.add_worksheet("Margins")
        ws.write_row("A1", ["SKU", "Status", "Margin", "Score"])
        ws.write_row("A2", ["A-100", "Overdue", 0.12, 85])
        ws.write_row("A3", ["B-200", "OK", 0.28, 95])

        alert = wb.add_format({"bg_color": "#FFC7CE", "font_color": "#9C0006", "bold": True})
        good = wb.add_format({"bg_color": "#C6EFCE", "font_color": "#006100"})
        warn = wb.add_format({"bg_color": "#FFC000"})

        ws.conditional_format(
            "C2:C3",
            {"type": "cell", "criteria": "<", "value": 0.15, "format": alert},
        )
        ws.conditional_format(
            "B2:B3",
            {"type": "cell", "criteria": "==", "value": '"Overdue"', "format": warn},
        )
        ws.conditional_format(
            "A2:A3",
            {"type": "formula", "criteria": "=$C2>=0.25", "format": good},
        )
        ws.conditional_format("D2:D3", {"type": "2_color_scale"})

    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok"
    cf = [
        p for p in doc.chunks if p["kind"] == "rule" and p["context"] == ["Margins", "Conditional formatting"]
    ]
    assert len(cf) == 1
    text = cf[0]["text"]

    assert "Margins › Conditional formatting" in text
    assert "Margin (C2:C3): light red (#FFC7CE) fill, bold, dark red (#9C0006) text when below 0.15" in text
    assert "Status (B2:B3): orange (#FFC000) fill when equal to “Overdue”" in text
    expected_formula = (
        "SKU (A2:A3): light green (#C6EFCE) fill, dark green (#006100) text "
        "when =$C2>=0.25 (written for A2) is true"
    )
    assert expected_formula in text
    assert "Score (D2:D3): color scale" in text

    # Markdown output is unaffected.
    assert "Conditional formatting" not in doctwill.convert(path)


def test_conditional_formatting_redacts_hidden_dependencies_and_hidden_targets(tmp_path):
    path = tmp_path / "cf_hidden.xlsx"
    with xlsxwriter.Workbook(path) as wb:
        ws = wb.add_worksheet("Sales")
        ws.write_row("A1", ["Item", "Amount", "HiddenCol"])
        ws.write_row("A2", ["Alpha", 100, 999])
        ws.set_column("C:C", None, None, {"hidden": True})

        secret = wb.add_worksheet("SecretLimits")
        secret.hide()
        secret.write("A1", 500)

        red = wb.add_format({"bg_color": "#C00000"})
        # Rule targeting a hidden column must be omitted entirely.
        ws.conditional_format("C2:C2", {"type": "cell", "criteria": ">", "value": 10, "format": red})
        # Rule on visible cells referencing a hidden sheet must redact the hidden threshold.
        ws.conditional_format(
            "B2:B2",
            {"type": "cell", "criteria": "<", "value": "=SecretLimits!$A$1", "format": red},
        )
        ws.conditional_format(
            "A2:A2",
            {"type": "formula", "criteria": "=B2<SecretLimits!$A$1", "format": red},
        )

    (doc,) = doctwill.ingest(path)
    all_text = "\n".join(p["text"] for p in doc.chunks)
    assert "SecretLimits" not in all_text
    assert "HiddenCol" not in all_text
    assert "C2" not in all_text

    cf = [
        p for p in doc.chunks if p["kind"] == "rule" and p["context"] == ["Sales", "Conditional formatting"]
    ]
    assert len(cf) == 1
    assert "a value that the workbook hides" in cf[0]["text"]
    assert "a rule on hidden cells holds" in cf[0]["text"]


def test_a_colour_of_other_signs_leaves_the_rule_without_a_colour(tmp_path):
    """Six or eight bytes that are no plain letters ended the reading of the rules."""
    path, odd = tmp_path / "cf.xlsx", tmp_path / "odd.xlsx"
    with xlsxwriter.Workbook(path) as wb:
        ws = wb.add_worksheet("Margins")
        ws.write_column("A1", ["Margin", 0.12, 0.28])
        alert = wb.add_format({"bg_color": "#FFC7CE", "bold": True})
        ws.conditional_format("A2:A3", {"type": "cell", "criteria": "<", "value": 0.15, "format": alert})
    for colour in ("日本", "FF日本", "a日b"):
        with zipfile.ZipFile(path) as source, zipfile.ZipFile(odd, "w") as target:
            for item in source.infolist():
                text = source.read(item).decode()
                target.writestr(item, text.replace('rgb="FFFFC7CE"', f'rgb="{colour}"'))
        (doc,) = doctwill.ingest(odd)
        assert (doc.status, doc.warnings) == ("ok", [])
        (rule,) = [p for p in doc.chunks if p["kind"] == "rule"]
        assert "A2:A3: bold text when below 0.15" in rule["text"]
        assert "| 0.12 |" in doctwill.load(odd).content
