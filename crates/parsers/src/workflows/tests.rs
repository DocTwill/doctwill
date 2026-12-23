use super::*;

fn read(code: &str) -> Option<Vec<analysis::Procedure>> {
    let ctx = Context {
        owners: HashMap::from([("inputtab".into(), "資料".into())]),
        names: HashMap::from([("amount".into(), Some(("Sales".into(), "$E$1".into())))]),
        ..Context::default()
    };
    let module = project::Module {
        name: "Actions".into(),
        standard: true,
        form: false,
        code: code.into(),
    };
    let (mut items, _) = analysis::procedures(&[module], &ctx, MAX_PART)?;
    describe::describe(&mut items, &ctx, MAX_PART)?;
    for item in &mut items {
        // Without the cells of a workbook no place has a name.
        item.description = places::named(&item.description, &mut |_, _, _| None);
        for step in &mut item.steps {
            step.text = places::named(&step.text, &mut |_, _, _| None);
        }
    }
    Some(items)
}

#[test]
fn aliases_offsets_and_nested_receivers() {
    let procedures = read(
        r#"Const N As Long = 3
Public Sub 更新()
Attribute 更新.VB_ProcData.VB_Invoke_Func = "U\n14"
Set dest = ThisWorkbook.Worksheets("報告")
With dest
    With .Range("A1").Offset(1, 0)
        .Value = InputTab.Cells(N, 2)
    End With
    .Range("B2:C4").Copy Destination:=.Cells(8, N)
    .ListObjects("Ventas").DataBodyRange.ClearContents
    .PrintOut
End With
Sheets("First").Select: [C3] = 7
ActiveSheet.Range("A1").Sort
Range("Amount").ClearContents
If Range("A3") = 5 Then RunJob: MsgBox "完了 ""OK"""
End Sub
Private Sub RunJob()
  Sheets("Report").Protect "must never show"
  Call 更新
End Sub"#,
    )
    .unwrap();
    let p = &procedures[0];
    for expected in [
        "Ctrl+Shift+U",
        "writes 資料!B3 to 報告!A2",
        "copies 報告!B2:C4",
        "result at 報告!C8",
        "data rows of table Ventas on 報告",
        "prints sheet 報告",
        "writes 7 to First!C3",
        "sorts First!A1",
        "named range Amount (Sales!E1)",
        "if First!A3 is 5, calls RunJob",
        "protects sheet Report",
        "完了 \"OK\"",
    ] {
        assert!(
            p.description.contains(expected),
            "{expected} missing from {}",
            p.description
        );
    }
    assert!(!procedures[1].entry);
    assert!(procedures[1].callers.contains("Actions.更新"));
    assert!(!p.description.contains("must never show"));
}

#[test]
fn secrets_and_commands_never_become_prose() {
    let procedures=read(r#"Sub Start()
   password = "abcdef"
   MsgBox password
   x = "pass" & "word=" & "doNotPublish"
   MsgBox x
   MsgBox "to" & "ken: part"
   MsgBox "server=" & other & "private"
   MsgBox "C:\people\local"
   MsgBox "user@host"
   MsgBox "not resolved " & name
   Set db = CreateObject("ADODB.Connection")
   db.Open "Driver={example};Database=" & ThisWorkbook.Path & "\orders.sqlite;uid=private;pwd=secret"
   Sheets("Reports").Unprotect Password:="gone"
   Shell "viewer.exe --credential ""not public"""
   Open ThisWorkbook.Path & "\out_" & Format(Now, "yyyy_mm") & ".csv" For Output As #2
   Workbooks.Open Filename:="archive.xlsx", Password:="sensitive"
   Application.Calculation = xlCalculationManual
   Application.ScreenUpdating = False
   Application.ScreenUpdating = True
End Sub"#).unwrap();
    let text = serde_json::to_string(&procedures).unwrap();
    for secret in [
        "abcdef",
        "doNotPublish",
        "part",
        "private",
        "people",
        "host",
        "Driver",
        "uid=",
        "pwd=",
        "secret",
        "gone",
        "not public",
        "sensitive",
        "screen updates",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    assert!(text.contains("shows a message “not resolved ” & name"));
    assert!(text.contains("orders.sqlite"));
    assert!(text.contains("out_[yyyy_mm].csv"));
    assert!(text.contains("archive.xlsx"));
    assert!(text.contains("sets calculation to manual"));
}

#[test]
fn unknown_receivers_branches_and_calls_do_not_inherit_a_target() {
    let p = read(
        r#"Sub Choose()
Set dst = Sheets("Initial")
If ready Then Set dst = Sheets("Changed")
dst.Cells(1, 1) = 1
With unknown
.Range("X1").Value = 7
End With
Sheets("Before").Activate
If other Then Sheets("After").Activate
ActiveSheet.Range("B1").ClearContents
For Each item In things
Select Case item
Case 3
Sheets("ForEach").PrintOut
End Select
Next item
Workbooks("Other").Sheets("Secret").Range("D3") = 1
Range("A1").Offset(-1,0).Value = 3
Cells(2000000,1) = 2
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(
        text.contains("\n• for each item in things (line 11):"),
        "{text}"
    );
    assert!(
        text.contains("\n  • if item is 3 (line 13):\n    • prints sheet ForEach"),
        "{text}"
    );
    for bad in [
        "Initial!",
        "Changed!",
        "After!B1",
        "Before!B1",
        "Secret",
        "D3",
        "writes to",
    ] {
        assert!(!text.contains(bad), "{bad} in {text}");
    }
    // Cells that nothing resolves stand as the code names them.
    assert!(
        text.contains("• writes 1 to dst.Cells(1, 1) (line 4)"),
        "{text}"
    );
    assert!(
        text.contains("• writes 7 to unknown.Range(“X1”) (line 6)"),
        "{text}"
    );
    for line in [4, 6, 17, 18, 19] {
        assert!(p[0].dynamic_lines.contains(&line), "{line} in {text}");
    }
    assert_eq!(text.matches("runtime values").count(), 1);
}

#[test]
fn large_projects_keep_bounded_prefixes_without_recursion() {
    assert!(read(&format!("Sub A()\n{}End Sub", "'\n".repeat(1_000_000))).is_some());
    assert!(read(&"X".repeat(1_000_000)).unwrap().is_empty());
    assert!(read(&"Sub S(): End Sub\n".repeat(100_000)).unwrap().len() == 4096);
    assert!(
        read(&format!(
            "Sub S()\n{}End Sub",
            "With ActiveSheet\n".repeat(10_000)
        ))
        .unwrap()[0]
            .stopped_at
            .is_some()
    );
    let mut code = String::new();
    for i in 0..1000 {
        code.push_str(&format!("Sub S{i}(): Call S{}: End Sub\n", (i + 1) % 1000));
    }
    assert_eq!(read(&code).unwrap().len(), 1000);
    assert!(
        read(&format!("Sub A()\n{}End Sub", "[A1]=1\n".repeat(100_000))).unwrap()[0]
            .stopped_at
            .is_some()
    );
}

#[test]
fn only_local_targets_become_cell_links() {
    let procedures = read(
        r#"Sub Import()
Workbooks.Open "rates.xlsx"
Sheets("Import").Range("A1:B4").Copy
ActiveWorkbook.Sheets("Import").Range("C1").ClearContents
ThisWorkbook.Sheets("Output").Range("A1").PasteSpecial
Workbooks.Add
Sheets("New").Range("B1").Value = 7
ThisWorkbook.Activate
Sheets("Report").Copy
ActiveSheet.Range("C1").ClearContents
ActiveWorkbook.SaveAs "summary.xlsx"
Windows("different").Activate
Range("D1") = 3
InputTab.Range("D2") = 4
ThisWorkbook.Activate
Worksheets("Local").Range("C3").Clear
End Sub"#,
    )
    .unwrap();
    let p = &procedures[0];
    for expected in [
        "copies Import!A1:B4 in workbook rates.xlsx",
        "clears the contents of Import!C1 in workbook rates.xlsx",
        "pastes into Output!A1",
        "writes 7 to New!B1 in the new workbook",
        "saves the new workbook to summary.xlsx",
        "D1 in the active workbook",
        "資料!D2",
        "Local!C3",
    ] {
        assert!(
            p.description.contains(expected),
            "{expected} missing from {}",
            p.description
        );
    }
    let refs = serde_json::to_value(p).unwrap()["references"].clone();
    assert_eq!(refs.as_array().unwrap().len(), 3);
    assert_eq!(refs[0]["sheet"], "Output");
}

#[test]
fn mutations_across_iterations_joins_and_jumps() {
    let p = read(
        r#"Sub Advance()
Set cursor = Range("A1")
Do Until finished
cursor.Offset(0,1).Value = 3
Set cursor = cursor.Offset(1,0)
Loop
Range("C3").Select
Do Until finished
ActiveCell.Value = 4
ActiveCell.Offset(1,0).Select
Loop
For i = 1 To 3
For j = 1 To 5
[A4] = 1
Next j, i
MsgBox "done"
On Error GoTo Handler
Sheets("One").Activate
Sheets("Two").Activate
Handler:
Range("A5") = 3
Sheets("Three").Activate
unknown.Build
[A6] = 7
End Sub
Private Sub Build()
Sheets("Elsewhere").Activate
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for wrong in ["B1", "to C3", "Two!A5", "Three!A6"] {
        assert!(!text.contains(wrong), "{wrong} in {text}")
    }
    assert!(!p[0].dynamic_lines.contains(&20));
    assert!(
        p[0].steps
            .iter()
            .any(|s| s.text.contains("done") && s.condition.is_empty())
    );
    assert!(
        text.contains("until finished is true or not 0 (line 8)"),
        "{text}"
    );
}

#[test]
fn a_variable_can_have_the_name_property() {
    let read = |code: &str| {
        let module = project::Module {
            name: "Tests".into(),
            standard: true,
            form: false,
            code: code.into(),
        };
        let (mut items, symbols) =
            analysis::procedures(&[module], &Context::default(), MAX_PART).unwrap();
        describe::describe(&mut items, &Context::default(), MAX_PART).unwrap();
        assert!(!symbols.incomplete, "{code}");
        items
    };
    let items = read(
        "Sub First()\nDim property As Variant\nproperty = shape.GetProperty(\"z\")\nproperty.Clear\nProperty Get, Let\nMsgBox \"SEEN1\"\nEnd Sub\n\
         Public Property Get Property(ByVal Name As String) As Variant\nProperty = All.Item(Name)\nMsgBox \"SEEN2\"\nEnd Property\n\
         Property Let Colour(value)\nMsgBox \"SEEN3\"\nEnd Property",
    );
    let names: Vec<_> = items.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["First", "Property", "Colour"]);
    for (p, seen) in items.iter().zip(["SEEN1", "SEEN2", "SEEN3"]) {
        assert!(p.description.contains(seen), "{}", p.description);
    }
    // Excel takes the end of any kind of procedure for that of the one before it.
    let items = read(
        "Property Get Size() As Long\nMsgBox \"SEEN1\"\nEnd Function\nMsgBox \"LEAK\"\n\
         Sub Last()\nMsgBox \"SEEN2\"\nEnd Property\nFunction Two()\nMsgBox \"SEEN3\"\nEnd Sub",
    );
    assert_eq!(items.len(), 3);
    for (p, seen) in items.iter().zip(["SEEN1", "SEEN2", "SEEN3"]) {
        assert!(p.description.contains(seen) && !p.description.contains("LEAK"));
    }
}

#[test]
fn a_block_behind_an_exit_ends_there_too() {
    let blocks = [
        ("With Sheets(1)", "End With"),
        ("If b Then", "End If"),
        (
            "If b Then\nMsgBox \"LEAK\"\nElseIf c Then\nMsgBox \"LEAK\"\nElse",
            "End If",
        ),
        ("Select Case b\nCase 1", "End Select"),
        ("For i = 1 To 3", "Next i"),
        ("For i = 1 To 3\nFor j = 1 To 3", "Next j, i"),
        ("For Each c In d", "Next"),
        ("Do While b", "Loop"),
        ("Do", "Loop Until b"),
        ("While b", "Wend"),
        (
            "With Sheets(1)\nIf b Then\nFor i = 1 To 3",
            "Next\nEnd If\nEnd With",
        ),
        ("If b Then MsgBox \"LEAK\"", "MsgBox \"LEAK\""),
        ("If b Then: MsgBox \"LEAK\"", "End"),
    ];
    for leaves in ["Exit Sub", "GoTo Out", "GoTo Out: MsgBox \"LEAK\""] {
        for (open, close) in blocks {
            let behind = format!("{open}\nMsgBox \"LEAK\"\n{close}\nMsgBox \"LEAK\"");
            let told = |behind: &str| {
                let code = format!(
                    "Sub A()\nIf a Then\nMsgBox \"SEEN1\"\n{leaves}\n{behind}\nElse\nMsgBox \"SEEN2\"\nEnd If\nMsgBox \"SEEN3\"\nOut:\nMsgBox \"SEEN4\"\nEnd Sub"
                );
                let p = read(&code).unwrap();
                assert!(p[0].stopped_at.is_none(), "{code}");
                p[0].description.clone()
            };
            // As if nothing stood there.
            let text = told(&"\n".repeat(behind.lines().count() - 1));
            assert!((1..5).all(|n| text.contains(&format!("SEEN{n}"))), "{text}");
            assert!(!text.contains("LEAK"), "{text}");
            assert_eq!(told(&behind), text, "{open}");
        }
    }
    // Nobody can tell what holds at a mark inside of such a block.
    let p = read("Sub A()\nGoTo Out\nWith Sheets(1)\nOut:\nMsgBox \"LEAK\"\nEnd With\nEnd Sub")
        .unwrap();
    assert!(p[0].stopped_at == Some(4) && !p[0].description.contains("LEAK"));
}

#[test]
fn branches_comments_and_unreachable_restorations() {
    let p = read(
        r##"Sub Choose()
Application.EnableEvents = False
#If Mac Then
MsgBox "platform A"
#Else
MsgBox "platform B"
#End If
If ok Then: MsgBox "maybe"
MsgBox "always"
' historic code _
[A1] = 5
Rem ignore _
"unbalanced
x = #10:31:00 AM#
d = DateAdd("h",2,#10:45:00 AM#)
f = "previous.xlsx"
f$ = "current.xlsx"
Workbooks.Open f
Exit Sub
Application.EnableEvents = True
MsgBox "unreachable"
End Sub"##,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(
        text.contains("current.xlsx") && text.contains("disables events"),
        "{text}"
    );
    for wrong in ["unreachable", "A1", "unbalanced", "previous.xlsx"] {
        assert!(!text.contains(wrong))
    }
    let messages: Vec<_> = p[0]
        .steps
        .iter()
        .filter(|s| s.action == "message")
        .map(|s| !s.condition.is_empty())
        .collect();
    assert_eq!(messages, [true, true, true, false]);
}

#[test]
fn damage_stops_at_the_next_declaration() {
    let p = read(
        r##"#If VBA7 Then
Sub Native(x As LongPtr)
#Else
Sub Native(x As Long)
#End If
MsgBox "native message"
End Sub
Sub Damaged()
MsgBox "before"
MsgBox "oops
MsgBox "bogus"
End Sub
Sub Last()
MsgBox "retained""##,
    )
    .unwrap();
    assert_eq!(p.len(), 3);
    assert!(p.iter().any(|p| p.description.contains("native message")));
    let bad = &p[p.len() - 2];
    assert!(bad.description.contains("before") && !bad.description.contains("bogus"));
    assert_eq!(bad.stopped_at, Some(10));
    let last = p.last().unwrap();
    assert!(last.incomplete && last.description.contains("retained"));
}

#[test]
fn no_cut_at_many_spaces_or_long_procedures() {
    let spaces = " ".repeat(24000);
    let code = format!(
        "Sub A()\n{}{}\nEnd Sub\nSub B()\n{}End Sub",
        "s ".repeat(4000),
        spaces,
        "MsgBox \"short\"\n".repeat(800)
    );
    let p = read(&code).unwrap();
    assert_eq!(p[1].steps.len(), 800);
    assert_eq!(p[1].description.matches("short").count(), 800);
}

#[test]
fn literal_range_unions_columns_prompts_and_searchable_values() {
    let p = read(
        r#"Sub Approve()
Range("A1:A3, D1:D3").ClearContents
Range("'March plan'!B3:C9").ClearContents
Cells(12, "AZ").Value = "Approved"
Range("D5").Formula = "=SUM(A1:A9)"
Range("B4").AutoFilter Field:=2, Criteria1:="Open"
Range("B6").Value = "se" & "cret=omit"
Range("B7").Value = "C:\omit\staff.xls"
Range("B8").Formula = "=HYPERLINK(""https://omit"")"
Range("A1").Offset(ColumnOffset:=2, RowOffset:=3) = 7
Cells(13, "XFE").ClearContents
End Sub"#,
    )
    .unwrap();
    for expected in [
        "A1:A3, D1:D3",
        "March plan!B3:C9",
        "writes “Approved” to AZ12",
        "=SUM(A1:A9)",
        "field 2 for “Open”",
        "writes 7 to C4",
    ] {
        assert!(
            p[0].description.contains(expected),
            "{expected} in {}",
            p[0].description
        )
    }
    assert!(!p[0].description.contains("omit"));
    assert!(p[0].dynamic_lines.contains(&11));
}

#[test]
fn a_column_by_its_number_is_no_row() {
    let p = read(
        r#"Sub Tidy()
Worksheets("Data").Columns(2).ClearContents
Worksheets("Data").Rows(2).ClearContents
Worksheets("Data").Columns(28).PrintOut
Worksheets("Data").Columns("C:D").ClearContents
Worksheets("Data").Columns(16385).ClearContents
Worksheets("Data").Columns(0).ClearContents
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "clears the contents of Data!B:B (line 2)",
        "clears the contents of Data!2:2 (line 3)",
        "prints Data!AB:AB (line 4)",
        "clears the contents of Data!C:D (line 5)",
        "clears the contents of Columns(16385) of sheet Data (line 6)",
        "clears the contents of Columns(0) of sheet Data (line 7)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert_eq!(text.matches("2:2").count(), 1, "{text}");
}

#[test]
fn form_events_require_a_designer_module() {
    let mut ctx = Context::default();
    ctx.forms.insert("orders".into());
    let module = project::Module {
        name: "Orders".into(),
        standard: false,
        form: true,
        code: "Private Sub Enviar_Click()\nOrders.Show\nUnconfirmed.Show\nEnd Sub".into(),
    };
    let (mut items, _) = analysis::procedures(&[module], &ctx, MAX_PART).unwrap();
    describe::describe(&mut items, &ctx, MAX_PART).unwrap();
    let p = &items[0];
    assert!(p.description.contains("click Enviar on form Orders"));
    assert!(p.description.contains("opens form Orders"));
    assert!(!p.description.contains("form Unconfirmed"));
    assert!(p.description.contains("shows Unconfirmed"));
}

#[test]
fn a_sheet_by_its_position_has_no_name() {
    let p = read(
        r#"Sub Second()
Sheets(2).Range("A1").Value = 1
n = 3
Worksheets(n).Range("B2").ClearContents
Sheets("2").Range("C3").ClearContents
Sheets(1).PrintOut
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "writes 1 to A1 of the sheet at position 2 (line 2)",
        "clears the contents of B2 of the sheet at position n (line 4)",
        "clears the contents of 2!C3 (line 5)",
        "prints the sheet at position 1 (line 6)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    for wrong in ["2!A1", "3!B2", "sheet 1"] {
        assert!(!text.contains(wrong), "{wrong} in {text}");
    }
}

#[test]
fn menu_and_key_assignments_are_not_calls() {
    let items = read(
        r#"Sub Setup()
With Application.CommandBars("Tools").Controls("Apply")
.OnAction = "Go"
End With
Application.OnKey "^u", "Go"
Application.OnKey "^v", variable
End Sub
Sub Go()
Sheets("Reports").PrintOut
End Sub"#,
    )
    .unwrap();
    assert!(items[1].description.contains("menu control “Apply”"));
    assert!(items[1].description.contains("shortcut ^u"));
    assert!(!items[1].description.contains("^v"));
    assert!(items[1].callers.is_empty());
}

#[test]
fn calls_and_nested_loops_use_the_same_effects_as_direct_statements() {
    let p = read(
        r#"Sub Job()
Dim c
Sheets("One").Activate
Quiet
Debug.Print "still here"
[A7] = 1
For i=1 To 3
Set c = Range("A1")
Do While running
c.Value = 4
Advance c
Loop
Range("A2").Select
Do While updating
ActiveCell.Value = 5
ActiveCell.Offset(1,0).Select
Loop
Next
Set c = Range("A1")
For i=1 To 3
c.Value = 2
For Each c In Range("B1:B3")
Next c,i
Sheets("Two").Activate
Wrapper
Range("A8")=2
End Sub
Private Sub Advance(ByRef c)
Set c = c.Offset(1,0)
End Sub
Private Sub Wrapper()
Switch
End Sub
Private Sub Switch()
Sheets("Three").Activate
End Sub
Private Sub Quiet()
Application.ScreenUpdating=False
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(text.contains("One!A7"), "{text}");
    for wrong in ["writes to One!A1", "writes to A1", "writes to A2", "Two!A8"] {
        assert!(!text.contains(wrong), "{wrong} in {text}")
    }
}

#[test]
fn workbook_aliases_and_selections_expire_at_joins_and_close() {
    let p = read(
        r#"Sub Job()
If choice Then
Set w=Workbooks.Open("bookA.xlsx")
Else
Set w=Workbooks.Open("bookB.xlsx")
End If
w.Sheets("Data").Range("B1").Value=7
If duplicate Then Sheets("Plan").Copy
Range("C1")=8
Set w=Workbooks.Open("external.xlsx")
w.Close False
Sheets("Data").Range("A1").PasteSpecial
Open "output.txt" For Output As #1: Print #1, "private": MsgBox "done": Close #1
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(
        !text.contains("Data!B1") && !text.contains("C1 in the new workbook"),
        "{text}"
    );
    assert!(
        text.contains("pastes into Data!A1 in the active workbook"),
        "{text}"
    );
    assert!(text.contains("done") && !text.contains("private"));
}

#[test]
fn unknown_methods_in_expressions_cannot_preserve_stale_selections() {
    for change in [
        "Cells.Find(What:=\"old\").Activate",
        "With Workbooks.Open(\"orders.xlsx\")\nEnd With",
        "x = Unfamiliar.Add(1)",
        "Set x = widget.Show()",
        "Application.Goto Worksheets(\"End\").Range(\"D4\")",
        "Sheets(\"Copy\").Copy After:=Sheets(\"Old\")",
        "ActiveSheet.Delete",
        "Sheets(\"Two\").Move",
        "Worksheets.Add After:=Sheets(\"Old\")",
    ] {
        let code = format!(
            "Sub Test()\nSheets(\"Old\").Activate\nRange(\"A1\").Select\n{change}\nActiveCell = 4\n[B2]=5\nEnd Sub"
        );
        let p = read(&code).unwrap();
        for wrong in ["to Old!A1", "Old!B2"] {
            assert!(
                !p[0].description.contains(wrong),
                "{change} left {wrong} in {}",
                p[0].description
            )
        }
    }
}

#[test]
fn preserve_import_destination_but_discard_shifted_addresses() {
    let p = read(
        r#"Sub Import()
Set ws=ThisWorkbook.Sheets("Orders")
Set source=Workbooks.Open("input.xlsx")
source.Sheets("Input").Range("A1:C9").Copy ws.Range("D1")
source.Close False
ws.Range("H1")="Done"
Set cursor=ws.Range("A5")
ws.Rows("1:1").Insert
cursor.Value = 3
End Sub"#,
    )
    .unwrap();
    for phrase in [
        "Input!A1:C9 in workbook input.xlsx",
        "Orders!D1",
        "writes “Done” to Orders!H1",
    ] {
        assert!(
            p[0].description.contains(phrase),
            "{phrase} in {}",
            p[0].description
        )
    }
    assert!(!p[0].description.contains("Orders!A5"));
}

#[test]
fn additions_and_runtime_rows_are_qualified_only_by_proven_coordinates() {
    let p = read(
        r#"Sub Record()
Sheets.Add.Name="Entries"
n=Cells(Rows.Count, 2).End(xlUp).Row+1
Cells(n,2)=Date
Range("C" & n)=Time
Cells(9,col)=1
ActiveSheet.Name="Log"
Range("G4")=42
Set sh=Worksheets.Add(After:=Sheets("Log"))
Sheets("Form").Copy After:=Sheets("Log")
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "adds sheet Entries",
        "writes today's date to column B of sheet Entries, row n (below the last filled row)",
        "writes the time now to column C of sheet Entries, row n",
        "writes 1 to row 9 of sheet Entries, column col",
        "renames sheet Entries to Log",
        "Log!G4",
        "adds a sheet after sheet Log",
        "copies sheet Form after sheet Log",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}")
    }
    assert_eq!(text.matches("below the last filled row").count(), 1);
}

#[test]
fn guarded_import_and_append_preserve_verified_owners() {
    let p = read(
        r#"Sub Import()
On Error GoTo Failed
Sheets("Source").Select
Range("B3:B10").Select
Selection.Copy
Sheets("Archive").Select
Range("A2").Select
Selection.End(xlDown).Select
ActiveCell.Offset(1,0).Select
ActiveSheet.Paste
With ThisWorkbook.Sheets("Entries")
n = .Cells(.Rows.Count, "A").End(xlUp).Row + 1
.Range("A" & n) = Sheets("Form").Range("B2")
.Cells(n,2) = Now
End With
For Each ws In ThisWorkbook.Worksheets
ws.Protect "private"
Next ws
Sheets("Help").Visible = True
Sheets("Help").Activate
Rows("5:9").Hidden = True
Sheets("Pivot").PivotTables("Counts").PivotCache.Refresh
Exit Sub
Failed:
MsgBox "Stopped"
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "copies Source!B3:B10",
        "the cell below the end of the list from A2 going down on Archive",
        "writes Form!B2 to column A of sheet Entries, row n (below the last filled row)",
        "writes the date and time now to column B of sheet Entries, row n",
        "protects each worksheet of this workbook",
        "shows sheet Help",
        "hides Help!5:9",
        "refreshes pivot table Counts on Pivot",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("private") && !text.contains("in the active workbook"));
}

#[test]
fn passwords_stay_untold_wherever_a_macro_uses_them() {
    // Each text with a flower is a password or a user. Nothing but its place says so.
    let module = |name: &str, code: &str, form: bool| project::Module {
        name: name.into(),
        code: code.into(),
        standard: !form,
        form,
    };
    let modules = [
        module(
            "Doors",
            r#"Public Const KNOCK = "tulip one"
Public Door As String
Sub ByVariable()
k = "tulip two"
Worksheets("Data").Unprotect k
MsgBox k
Range("A1").Value = k & "x"
MsgBox KNOCK
MsgBox "Ready one"
End Sub
Sub ByPlace()
f = "tulip three"
Set wb = Workbooks.Open("Report.xlsx", , , , f)
MsgBox f
g = "tulip four"
ActiveWorkbook.SaveAs "Copy.xlsx", 51, g
MsgBox g
u = "rose one"
p = "tulip five"
conn.Open source, u, p
MsgBox u & " is " & p
link = "Ready two"
rs.Open query, link, adOpenStatic
MsgBox link
End Sub
Sub ByHelper()
q = "tulip six"
Release q, "Ready three"
Release "tulip seven", "Ready four"
If Fits("tulip eight") Then Range("A2").Value = 1
MsgBox q
End Sub
Sub Release(a, note)
Again a
MsgBox note
End Sub
Sub Again(b)
Worksheets("Data").Protect b
End Sub
Function Fits(c)
Worksheets("Data").Unprotect c
Fits = True
End Function
Sub ByConstant()
Worksheets("Data").Unprotect KNOCK
Worksheets("Data").Unprotect "tulip nine"
Door = "tulip ten"
Worksheets("Data").Protect Door
End Sub
Sub ByQuestion()
s = InputBox("Please enter the password")
If s = "tulip eleven" Then Range("A3").Value = 1
n = InputBox("How many rows?")
If n = "Ready five" Then Range("A4").Value = 1
If Range("B1").Value = "tulip nine" Then Range("A5").Value = 1
x = Decrypt("tulip twelve", 5)
MsgBox x
End Sub"#,
            false,
        ),
        module(
            "Entrance",
            r#"Private Sub Enter_Click()
If TextBox1.Value = "rose two" And TextBox2.Text = "tulip thirteen" Then
Range("A1").Value = 1
Else
MsgBox "Wrong password"
End If
t = Trim(TextBox2.Text)
If t = "tulip fourteen" Then Range("A2").Value = 1
Select Case TextBox2.Text
Case "tulip fifteen"
Range("A3").Value = 1
End Select
If TextBox3.Value = 47110815 Then Range("A5").Value = 1
person = TextBox4.Value
Worksheets("Data").Range("B2").Value = "Ready seven " & person
End Sub
Private Sub Look_Click()
If TextBox3.Value = "Ready six" Then Range("A4").Value = 1
End Sub"#,
            true,
        ),
    ];
    let context = Context {
        forms: ["entrance".to_owned()].into(),
        ..Context::default()
    };
    let (mut items, _) = analysis::procedures(&modules, &context, MAX_PART).unwrap();
    describe::describe(&mut items, &context, MAX_PART).unwrap();
    let all = serde_json::to_string(&items).unwrap();
    for secret in ["tulip", "rose"] {
        let at = all.find(secret);
        assert!(
            at.is_none(),
            "{}",
            &all[at.unwrap().saturating_sub(300)..][..340]
        );
    }
    assert!(!all.contains("47110815"), "{all}");
    for seen in ["one", "two", "three", "four", "five", "six", "seven"] {
        assert!(
            all.contains(&format!("Ready {seen}")),
            "Ready {seen} in {all}"
        );
    }
    for seen in [
        "if TextBox1 is a text that is not shown and TextBox2 is a text that is not shown",
        "“Ready seven ” & person to",
        "calls Release with a value that is not shown and “Ready four”",
    ] {
        assert!(all.contains(seen), "{seen} in {all}");
    }
}

#[test]
fn mail_requires_both_known_outlook_objects_and_hides_recipients() {
    let p = read(
        r#"Sub Notify()
Set a = ThisWorkbook
Set b = Workbooks.Open(a.Path & "\prices.xlsx",ReadOnly:=True)
a.Sheets("Local").Range("C1") = b.Sheets("Prices").Range("B1")
Set app = CreateObject("Outlook.Application")
Set mail = app.CreateItem(0)
mail.To = "recipient@example.invalid"
mail.Subject = "private subject"
mail.Display
mail.Send
other.Send
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(
        text.contains("opens file [workbook folder]\\prices.xlsx")
            && text.contains("Prices!B1 in workbook"),
        "{text}"
    );
    assert!(text.contains("displays an email through Outlook"));
    assert_eq!(text.matches("sends an email").count(), 1);
    // The address in the code stays out, the subject is a text like any other.
    assert!(!text.contains("recipient"), "{text}");
    for phrase in [
        "• addresses the email to something that is not shown (line 7)",
        "• gives the email the subject “private subject” (line 8)",
        "• calls other.Send (line 11)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
}

#[test]
fn a_mail_tells_who_gets_it_and_what_it_says() {
    let p = read(
        r#"Sub Remind(row As Long, item As Outlook.MailItem)
Dim ol As Outlook.Application
With Sheets("Clients")
Set msg = CreateObject("Outlook.Application").CreateItem(olMailItem)
With msg
.To = Sheets("Clients").Range("C" & row).Value
.CC = office
.Subject = "Invoice " & Sheets("Clients").Range("A" & row).Value & " is due"
.Body = "Dear customer"
.Body = .Body & vbCrLf & "please pay."
.HTMLBody = "server=LEAK"
.Attachments.Add report
.Importance = 2
If ready Then .Send Else .Display
End With
End With
Set msg = ol.CreateItem(0)
msg.Recipients.Add boss
item.Subject = "Copy"
Set old = GetObject(, "Outlook.Application")
Set msg = old.CreateItem(0)
msg.Display
With other
.Subject = "Unknown"
.Send
End With
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• addresses the email to column C of sheet Clients, row row (line 6)",
        "• sends a copy of the email (CC) to office (line 7)",
        "• gives the email the subject “Invoice ” & (column A of sheet Clients, row row) & “ is due” (line 8)",
        "• gives the email the text “Dear customer” (line 9)",
        "• puts a line break & “please pay.” behind the Body of the email (line 10)",
        "• gives the email the text something that is not shown (line 11)",
        "• attaches to the email report (line 12)",
        "• sets msg.Importance to 2 (line 13)",
        "• if ready is true or not 0, sends an email through Outlook (line 14)",
        "• otherwise, displays an email through Outlook (line 14)",
        "• addresses the email to boss (line 18)",
        "• gives the email the subject “Copy” (line 19)",
        "• displays an email through Outlook (line 22)",
        "• sets other.Subject to “Unknown” (line 24)",
        "• calls other.Send (line 25)",
        "Line 11 has unresolved actions or runtime values.",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("LEAK"), "{text}");
}

#[test]
fn texts_with_the_signs_of_paths_and_settings_are_told_where_they_are_none() {
    let p = read(
        r#"Sub Report(folder As String, who As String)
MsgBox folder & "\" & who & ".xlsx"
Workbooks.Open folder & "\Archive\" & who & ".xlsx"
ActiveWorkbook.SaveCopyAs folder & "\Report " & Format(Now(), "yyyy-mm-dd") & ".xlsx"
If who = "n/a" Then MsgBox "Total = " & who & " on " & Format(Date, "dd/mm/yyyy")
Range("A1").Formula = "=ROUND(B" & n & "*1.2,2)/4"
MsgBox "SELECT * FROM Orders WHERE Region = '" & who & "'"
Set mail = CreateObject("Outlook.Application").CreateItem(0)
mail.HTMLBody = "<p>Dear " & who & ",</p><p>Your order <b>is late</b>.</p><a href=""https://LEAK.example/x"">Help</a>"
mail.Attachments.Add folder & "\" & who & ".pdf"
MsgBox "https:" & "//LEAK1.example/" & who
MsgBox "Mode=LEAK2;Level=" & who
MsgBox "C:\LEAK3\" & who
MsgBox "Server" & "=" & "LEAK4"
MsgBox "\" & "\LEAK5\" & who
MsgBox folder & "\LEAK6\" & who
MsgBox "reports/LEAK7"
MsgBox who & "/LEAK8/" & who
Kill "\\LEAK9\share\" & who
Range("A2").Formula = "=HYPERLINK(""LEAK10"" & " & n & ")"
Range("A3").Formula = "='C:\LEAK11\[book.xlsx]Sheet'!A" & n
copies = InputBox("How many copies?", "Print", 5)
region = Application.InputBox(Prompt:="Which region?", Default:=who)
code = InputBox("Enter the password", "Log in", "LEAK12")
MsgBox copies & region
MsgBox code
MsgBox "Pass = LEAK13" & who
MsgBox "Login" & " = " & "LEAK14"
Workbooks.Open "Daily " & Format(Date - 1, "yyyymmdd") & ".xlsx"
folder = InputBox("Which folder?", "Report", "C:\LEAK15\")
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• shows a message folder & “\\” & who & “.xlsx” (line 2)",
        "• opens the file folder & “\\Archive\\” & who & “.xlsx” (line 3)",
        "& “\\Report ” & (the date and time now in the form yyyy-mm-dd) & “.xlsx” (line 4)",
        "• if who is “n/a”, shows a message “Total = ” & who & “ on ” & (today's date in the form dd/mm/yyyy) (line 5)",
        "• writes the formula “=ROUND(B” & n & “*1.2,2)/4” to A1",
        "• shows a message “SELECT * FROM Orders WHERE Region = '” & who & “'” (line 7)",
        "• gives the email the text “Dear” & who & “, Your order is late. Help” (line 9)",
        "• attaches to the email folder & “\\” & who & “.pdf” (line 10)",
        "• shows a message (line 11)",
        "• deletes the file “[folder]\\” & who (line 19)",
        "• asks for input “How many copies?” with 5 as the default (line 22)",
        "• sets region to the answer to “Which region?” (by default who) (line 23)",
        "• asks for input (line 24)",
        "• opens the file “Daily ” & (today's date − 1 in the form yyyymmdd) & “.xlsx” (line 29)",
        "• asks for input “Which folder?” (line 30)",
        ", 28, 30 have unresolved actions or runtime values.",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    let all = serde_json::to_string(&p).unwrap();
    assert!(!all.contains("LEAK"), "{all}");
}

#[test]
fn numbers_entries_blanks_and_patterns_of_code_have_words() {
    let p = read(
        r#"Sub Convert(line As String, folder As String)
Range("A1").Value = 0#
If gap > 150# Then Range("A2").Value = 1.5# * 1000&
If gap < 1E-07 Or gap > 2.5E+15 Then Range("A3").Value = 5! + 2@
Range("A4").Value = Split(line, ";")(2)
Range("A5").Value = Split(line, ";", -1)(n + 1)
If Split(line)(0) = "Total" Then MsgBox "Sum"
If boxes(n)(3) <> "" Then Range("A6").Value = boxes(n)(3)
If lots(n)(1).Value > 5 Then Range("A7").Value = 7
Range("A8").Value = Array("one", "two")(1)
Range("A9").Value = Replace(line, "  ", " ") & "    " & part
Range("A10").Value = "        <result>" & part & "</result>"
target = ThisWorkbook.Path & "\Slips\2026\"
web.setRequestHeader "Content-Type", "application/json"
sign = "\b"
finder.Pattern = "^(\d{4})[-/](\d{1,2})$"
Range("B1").Value = "C:\LEAK1\x"
Range("B2").Value = folder & "C:\LEAK2\"
Range("B3").Value = "\LEAK3\x" & folder & "\LEAK3b\"
Range("B4").Value = Environ("SystemDrive") & "\Users\LEAK4\Desktop\"
Range("B5").Value = "application/LEAK5/x"
Range("B6").Value = "data/LEAK6"
finder.Pattern = "token: LEAK7"
Range("B7").Value = Split("Server=LEAK8;Uid=LEAK9", ";")(0)
Range("B8").Value = folder & "\share\https://LEAK10"
pw = Split(line, ";")(3)
If Split(line, ";")(4) = pw Then MsgBox "ok"
web.Login Split("LEAK11 LEAK12", " ")(0)
Range("B9").Value = "x" & "\" & "\LEAK13\share"
Range("B10").Value = target & sign
home = ThisWorkbook.Path
Range("B11").Value = home & "\logs\vba\"
Range("B12").Value = Environ("TEMP") & "\Slips"
Range("B13").Value = home & "\..\Users\LEAK14\"
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• writes 0 to A1 (line 2)",
        "• if gap is more than 150, writes 1.5 × 1000 to A2 (line 3)",
        "• if gap is less than 1E-07 or gap is more than 2.5E+15, writes 5 + 2 to A3 (line 4)",
        "• writes part 3 of line between “;” to A4 (line 5)",
        "• writes entry n + 1 (from 0) of the parts of line between “;” to A5 (line 6)",
        "• if part 1 of line between spaces is “Total”, shows a message “Sum” (line 7)",
        "• if boxes(n)(3) is not empty, writes boxes(n)(3) to A6 (line 8)",
        "• if lots(n)(1) is more than 5, writes 7 to A7 (line 9)",
        "• writes entry 1 of the list “one”, “two” to A8 (line 10)",
        "(line with a space in place of 2 spaces) & 4 spaces & part to A9 (line 11)",
        "• writes “        <result>” & part & “</result>” to A10 (line 12)",
        "• sets target to ThisWorkbook.Path & “\\Slips\\2026\\” (line 13)",
        "• calls web.setRequestHeader with “Content-Type” and “application/json” (line 14)",
        "• sets sign to “\\b” (line 15)",
        "• sets finder.Pattern to “^(\\d{4})[-/](\\d{1,2})$” (line 16)",
        "• writes home & “\\logs\\vba\\” to B11 (line 32)",
        "• writes Environ(“TEMP”) & “\\[folder]” to B12 (line 33)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    let all = serde_json::to_string(&p).unwrap();
    assert!(!all.contains("LEAK"), "{all}");
}

#[test]
fn a_condition_may_ask_whether_there_is_a_password() {
    let p = read(
        r#"Const CODE = "LEAK1"
Sub Connect(apiKey As String, typed As String)
If apiKey = "" Then Range("A1").Value = 1
If Len(Trim(apiKey)) = 0 Then Range("A2").Value = 1
If Me.txtPassword.Value = "" Or amount.Value = "" Then Range("A3").Value = 1
If token Is Nothing Then Range("A4").Value = 1
If typed <> password Then Range("A5").Value = 1
If Not IsEmpty(pw) Then Range("A6").Value = 1
If pw = "LEAK2" Then Range("B1").Value = 1
If pw = CODE Then Range("B2").Value = 1
If person = "LEAK3" And pw = "" Then Range("B3").Value = 1
If pw = 4711 Then Range("B4").Value = 1
If pw = Range("Z9").Value Then Range("B5").Value = 1
If Left(pw, 2) = typed Then Range("B6").Value = 1
If Check("LEAK5", pw) = "" Then Range("B7").Value = 1
If "LEAK6" = pw Or pw = "" Then Range("B8").Value = 1
Select Case True
Case pw = "LEAK7", pw = ""
Range("B9").Value = 1
End Select
Columns(3).NumberFormat = "@"
Range("C1").Value = name & "@" & domain
Range("C2").Value = "LEAK8" & "@" & "x.org"
Range("C3").Value = "LEAK9@" & domain
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• if apiKey is empty, writes 1 to A1 (line 3)",
        "• if length of (apiKey without spaces at its ends) is 0, writes 1 to A2 (line 4)",
        "Password is empty or amount is empty, writes 1 to A3 (line 5)",
        "• if token is nothing, writes 1 to A4 (line 6)",
        "• if typed is not password, writes 1 to A5 (line 7)",
        "• if pw is not empty, writes 1 to A6 (line 8)",
        "• if the condition holds, writes 1 to B1 (line 9)",
        "• if the condition holds, writes 1 to B2 (line 10)",
        "• if the condition holds, writes 1 to B3 (line 11)",
        "• if the condition holds, writes 1 to B4 (line 12)",
        "• if the condition holds, writes 1 to B5 (line 13)",
        "• if the condition holds, writes 1 to B7 (line 15)",
        "• if the condition holds, writes 1 to B8 (line 16)",
        "• writes name & “@” & domain to C1 (line 22)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    let all = serde_json::to_string(&p).unwrap();
    for secret in ["LEAK", "4711"] {
        assert!(!all.contains(secret), "{secret} in {all}");
    }
}

#[test]
fn files_waits_schedules_and_lists_have_words() {
    let p = read(
        r#"Sub Daily(box As Object)
Kill folder & report & ".csv"
MkDir backup
FileCopy Source:=report, Destination:=backup & report
Name report As report & ".old"
Application.OnTime Now + TimeValue("00:10:00"), "Daily"
Application.OnTime EarliestTime:=due, Procedure:="Daily", Schedule:=False
Application.Wait due
Sleep 500
box.AddItem "Open"
box.AddItem "Closed"
box.AddItem state
other.AddItem "Late"
If box.Count > 3 Then If state = "Late" Then Range("A1").Value = 1
If box.Count > 4 Then If state = "Lost" Then Range("A2").Value = 1 Else Range("A3").Value = 1
If box.Count > 4 Then If state = "Lost" Then a = 1 Else a = 2 Else Range("A4").Value = 1
If box.Count > 5 Then Range("A5").Value = 1 Else If state = "Lost" Then Range("A6").Value = 1 Else Range("A7").Value = 1
If box.Count > 6 Then If state = "Lost" Then Range("A8").Value = 1: Range("A8").Value = 2 Else Range("A9").Value = 1
shape.Visible = msoFalse
shape.Fill.ForeColor.RGB = RGB(1, 2, 3)
If state = "Late" Then shape.Fill.ForeColor.RGB = vbRed
Application.DisplayFormulaBar = False
Application.SendKeys "LEAK~"
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• deletes the file folder & report & “.csv” (line 2)",
        "• creates the folder backup (line 3)",
        "• copies the file report to backup & report (line 4)",
        "• renames the file report to report & “.old” (line 5)",
        "• runs Daily at the date and time now + TimeValue(“00:10:00”) (line 6)",
        "• no longer runs Daily at due (line 7)",
        "• waits until due (line 8)",
        "• waits 500 milliseconds (line 9)",
        "• adds “Open”, “Closed”, state to the list of box (line 10)",
        "• adds “Late” to the list of other (line 13)",
        "• if box.Count is more than 3, and if state is “Late”, writes 1 to A1 (line 14)",
        "• if box.Count is more than 4, and if state is “Lost”, writes 1 to A2 (line 15)",
        "• if box.Count is more than 4, but not if state is “Lost”, writes 1 to A3 (line 15)",
        "• otherwise, writes 1 to A4 (line 16)",
        "• if box.Count is more than 5, writes 1 to A5 (line 17)",
        "• otherwise, if state is “Lost”, writes 1 to A6 (line 17)",
        "• otherwise, but not if state is “Lost”, writes 1 to A7 (line 17)",
        "• if box.Count is more than 6, and if state is “Lost”, writes 1 to A8 (line 18)",
        "• if box.Count is more than 6, and if state is “Lost”, writes 2 to A8 (line 18)",
        "• if the condition holds, writes 1 to A9 (line 18)",
        "• hides shape (line 19)",
        "• if state is “Late”, sets shape.Fill.ForeColor.RGB to vbRed (line 21)",
        "• calls Application.SendKeys with a value that is not shown (line 23)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    let all = serde_json::to_string(&p).unwrap();
    assert!(!all.contains("LEAK"), "{all}");
    assert!(
        !text.contains("RGB(1") && !text.contains("DisplayFormulaBar"),
        "{text}"
    );
}

#[test]
fn a_statement_about_something_without_words_stands_as_the_code_writes_it() {
    let p = read(
        r#"Sub Publish()
Set word = CreateObject("Word.Application")
Set doc = word.Documents.Open(ThisWorkbook.Path & "\\letter.docx")
doc.Bookmarks("Name").Range.Text = Sheets("Clients").Range("A2").Value
doc.SaveAs2 title & ".docx", 12
doc.Close
With Sheets("Clients").PageSetup
.PrintArea = "$A$1:$F$40"
.Orientation = xlLandscape
End With
With ActiveSheet.QueryTables.Add(Connection:=source, Destination:=Range("A1"), Sql:="select everything")
.TextFileTabDelimiter = True
.Refresh BackgroundQuery:=False
End With
With charts.Item(1)
.HasTitle = True
End With
rs.MoveNext
rs.AddNew
rs!Name = "x"
vault.Open "Main", owner, "LEAK2"
vault.Password = "LEAK3"
vault.Note = "server=LEAK4"
Notify "late", 3
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• saves doc as title & “.docx” with 12 (line 5)",
        "• sets doc.Bookmarks(“Name”).Range.Text to Clients!A2 (line 4)",
        "• sets PageSetup.PrintArea of sheet Clients to “$A$1:$F$40” (line 8)",
        "• sets PageSetup.Orientation of sheet Clients to xlLandscape (line 9)",
        "• sets QueryTables.Add.TextFileTabDelimiter of the active sheet to true (line 12)",
        "• refreshes QueryTables.Add of the active sheet with BackgroundQuery = false (line 13)",
        "• sets charts.Item(1).HasTitle to true (line 16)",
        "• adds a record to rs (line 19)",
        "• sets rs!Name to “x” (line 20)",
        "• calls vault.Open with “Main”, a value that is not shown and a value that is not shown (line 21)",
        "• calls Notify with “late” and 3 (line 24)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    let all = serde_json::to_string(&p).unwrap();
    assert!(!all.contains("LEAK"), "{all}");
    assert!(
        !text.contains("MoveNext") && !text.contains("doc.Close"),
        "{text}"
    );
}

#[test]
fn every_derived_range_keeps_the_worksheet_iteration() {
    let items = read(
        r#"Sub AllTabs()
Sheets("Before").Activate
For Each ws In ThisWorkbook.Worksheets
ws.Range("A1").Value=4
ws.Cells(2,3).ClearContents
With ws
.Range("A1:B9").Sort
.Columns("A").ClearContents
End With
ws.Activate
Range("D2")=8
ActiveSheet.Cells(4,4)=1
Next ws
Range("B5")=8
End Sub"#,
    )
    .unwrap();
    let text = &items[0].description;
    for location in ["A1", "C2", "A1:B9", "A:A", "D2", "D4"] {
        assert!(
            text.contains(&format!("{location} of each worksheet of this workbook")),
            "{text}"
        )
    }
    assert!(!text.contains("Before!A1") && !text.contains("B5 of each worksheet"));
}

#[test]
fn direct_append_and_horizontal_navigation() {
    let items = read(
        r#"Sub Extend()
Sheets("Orders").Cells(Rows.Count,2).End(xlUp).Offset(1)=42
Range("C3").End(xlToRight).Offset(0,1)=3
Range("C3").End(xlDown).Offset(2,0)=1
End Sub"#,
    )
    .unwrap();
    let text = &items[0].description;
    for phrase in [
        "below the last filled row of column B",
        "on Orders",
        "to the right of the end of the list from C3 going right",
        "2 rows below",
    ] {
        assert!(text.contains(phrase), "{text}")
    }
}

#[test]
fn conditions_loops_and_values_are_told_in_words() {
    let p = read(
        r#"Sub Post()
Dim r As Long, sum As Double, found As Boolean, name As String
sum = 0
For r = 4 To Worksheets("Stock").Cells(Rows.Count, 1).End(xlUp).Row
    If Worksheets("Stock").Cells(r, 6).Value > 0.5 And Not found Then
        sum = sum + Worksheets("Stock").Cells(r, 6).Value * 2 - 1
    ElseIf Worksheets("Stock").Cells(r, 2).Value = "" Then
        found = True
    Else
        Worksheets("Stock").Cells(r, 7).Value = Round(sum / 3, 2) & " kg"
    End If
Next r
For r = 9 To 1 Step -2
    Worksheets("Stock").Rows(r).Delete
Next r
Do Until r >= 12
    r = r + 1
Loop
Select Case Worksheets("Stock").Range("B1").Value
    Case 1, 3 To 5: name = "low"
    Case Is > 9: name = "high"
    Case Else: name = Left(UCase("x"), 1)
End Select
Worksheets("Stock").Range("B2").Value = name
Worksheets("Stock").Range("B3").Value = sum
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    let expected = r#"
• sets sum to 0 (line 3)
• for each r from 4 to the last filled row of column A of sheet Stock (line 4):
  • if column F of sheet Stock, row r is more than 0.5 and found is not true (line 5):
    • adds (column F of sheet Stock, row r) × 2 − 1 to sum (line 6)
  • otherwise, if column B of sheet Stock, row r is empty (line 7):
    • sets found to true (line 8)
  • otherwise (line 9):
    • writes ((sum ÷ 3) rounded to 2 decimals (a half goes to the even digit)) & “ kg” to column G of sheet Stock, row r (line 10)
• for each r from 9 down to 1 in steps of 2 (line 13):
  • deletes row r of sheet Stock (line 14)
• until r is at least 12 (line 16):
  • adds 1 to r (line 17)
• if Stock!B1 is 1 or Stock!B1 is from 3 to 5 (line 20):
  • sets name to “low” (line 20)
• otherwise, if Stock!B1 is more than 9 (line 21):
  • sets name to “high” (line 21)
• otherwise (line 22):
  • sets name to first character of (“x” in capitals) (line 22)
• writes name to Stock!B2 (line 24)
• writes sum to Stock!B3 (line 25)"#;
    assert!(text.contains(expected), "{text}");
    assert!(!text.contains("unresolved"), "{text}");
    let write = p[0]
        .steps
        .iter()
        .find(|s| s.line == 10 && s.action == "write");
    assert_eq!(
        write.unwrap().condition,
        "otherwise, for each r from 4 to the last filled row of column A of sheet Stock"
    );
}

#[test]
fn an_unknown_part_of_an_expression_stands_as_the_code_writes_it() {
    let p = read(
        r#"Sub Mixed()
If rs.Fields("state").Value > 3 Then Sheets("A").Range("A1").Value = 1
If Sheets("A").Range("B1").Value > limitElsewhere Then Sheets("A").Range("A2").Value = 2
x = other.Total * 2
Sheets("A").Range("A3").Value = x
Sheets("A").Range("A4").Value = x + Unknown(3)
For i = 1 To things.Count
Sheets("A").Range("A5").Value = i
Next i
If TypeOf Selection Is Range Then Sheets("A").Range("A6").Value = 3
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• if rs.Fields(“state”) is more than 3, writes 1 to A!A1 (line 2)",
        "• if A!B1 is more than limitElsewhere, writes 2 to A!A2 (line 3)",
        "• sets x to other.Total × 2 (line 4)",
        "• writes x to A!A3 (line 5)",
        "• writes x + Unknown(3) to A!A4 (line 6)",
        "• for each i from 1 to things.Count (line 7):\n  • writes i to A!A5 (line 8)",
        "• if the selection is a Range, writes 3 to A!A6 (line 10)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("unresolved"), "{text}");
}

#[test]
fn an_unknown_part_keeps_its_arguments_and_its_secrets() {
    let p = read(
        r#"Sub Parts()
If Not fso.FileExists(Sheets("A").Range("B1").Value) Then Sheets("A").Range("A1").Value = 1
Sheets("A").Range("A2").Value = Lookup(What:="x", , Mode:=2).Offset(1).Value
Sheets("A").Range("A3").Value = Sheets("A").Range("B2").MergeCells
If Sheets("A").ProtectContents Then Sheets("A").Range("A4").Value = 1
Set box = New Tools.Box
Sheets("A").Range("A5").Value = box
Sheets("A").Range("A6").Value = shade And &HFF
Sheets("A").Range("A7").Value = VBA.Left(VBA.Environ("TEMP"), 3)
Sheets("A").Range("B1").Value = vault.Fetch(Password:="tulip", Name:="Main")
Sheets("A").Range("B2").Value = vault.UserPassword & "rose"
Sheets("A").Range("B3").Value = Reads("server=lily", 5)
Sheets("A").Range("B4").Value = "pass" & Glue("word") & "daisy"
Sheets("A").Range("B5").Value = session.Logon("rose", "tulip", True)
Set door = Workhouse.Open("Main.xlsx", , , , "tulip")
If door.Unprotect("tulip") Then Sheets("A").Range("B6").Value = door.State
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• if fso.FileExists(A!B1) is not true, writes 1 to A!A1 (line 2)",
        "• writes Lookup(What = “x”, , Mode = 2).Offset(1) to A!A2 (line 3)",
        "• writes MergeCells of A!B2 to A!A3 (line 4)",
        // The bits of a number are neither true nor false.
        "• writes shade And &HFF to A!A6 (line 8)",
        "• if ProtectContents of sheet A is true, writes 1 to A!A4 (line 5)",
        "• writes first 3 characters of Environ(“TEMP”) to A!A7 (line 9)",
        "• writes vault.Fetch(Password = a value that is not shown, Name = “Main”) to A!B1 (line 10)",
        "• writes to A!B2 (line 11)",
        "• writes to A!B3 (line 12)",
        "• writes to A!B4 (line 13)",
        "• writes session.Logon(a value that is not shown, a value that is not shown, True) to A!B5 (line 14)",
        "• sets door to Workhouse.Open(“Main.xlsx”, , , , a value that is not shown) (line 15)",
        "• if door.Unprotect(a value that is not shown) is true, writes door.State to A!B6 in the active workbook (line 16)",
        "Lines 11, 12, 13 have unresolved actions or runtime values.",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    let all = serde_json::to_string(&p).unwrap();
    for secret in ["tulip", "rose", "lily", "daisy"] {
        assert!(!all.contains(secret), "{secret} in {all}");
    }
}

#[test]
fn calls_inside_of_each_other_are_read_once() {
    // Each of them has no words of its own. Trying twice on every level would take 2^20 times as long.
    let deep = |inner: &str| format!("{}{inner}{}", "Fold(".repeat(20), ")".repeat(20));
    let masks = "Format(".repeat(20) + "1" + &", \"@\")".repeat(20);
    let code = format!(
        "Sub Deep()\nRange(\"A1\").Value = {}\nRange(\"A2\").Value = {}\nRange(\"A3\").Value = {masks}\nEnd Sub",
        deep("1"),
        deep("\"server=x\""),
    );
    let start = std::time::Instant::now();
    let p = read(&code).unwrap();
    assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
    let text = &p[0].description;
    assert!(
        text.contains(&format!("writes {} to A1", deep("1"))),
        "{text}"
    );
    assert!(text.contains("• writes to A2 (line 3)"), "{text}");
}

#[test]
fn columns_and_sheets_by_number_keep_their_kind() {
    let p = read(
        r#"Sub Tidy()
Worksheets("Data").Columns(2).ClearContents
Worksheets("Data").Rows(2).ClearContents
Worksheets("Data").Columns("C:D").ClearContents
Sheets(2).Range("A1").Value = 1
For k = 1 To 3
Worksheets(k).Range("B1").ClearContents
Next k
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "clears the contents of Data!B:B (line 2)",
        "clears the contents of Data!2:2 (line 3)",
        "clears the contents of Data!C:D (line 4)",
        "writes 1 to A1 of the sheet at position 2 (line 5)",
        "clears the contents of B1 of the sheet at position k (line 7)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    let refs = serde_json::to_value(&p[0]).unwrap()["references"].clone();
    assert!(
        refs.as_array()
            .unwrap()
            .iter()
            .all(|r| r["sheet"] == "Data")
    );
}

#[test]
fn words_never_show_what_may_be_a_secret() {
    let p = read(
        r#"Const PIN = 4711
Sub Start()
pw = InputBox("Your word")
If pw <> "opensesame" Then Exit Sub
word = "hunter2"
Sheets("A").Unprotect word
Login "maria", "letmein"
If Sheets("A").Range("A1").Value = PIN Then MsgBox "ok"
If note = "tok" & "en: abc" Then MsgBox "ok"
Sheets("A").Range("A2").Value = "pass" & "word " & word
strPin = 99
Sheets("A").Range("A3").Value = strPin
End Sub
Private Sub Login(user, password)
MsgBox user
End Sub"#,
    )
    .unwrap();
    let text = serde_json::to_string(&p).unwrap();
    for secret in ["opensesame", "hunter2", "letmein", "4711", "abc", "99"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    assert!(text.contains("a value that is not shown"), "{text}");
}

#[test]
fn what_is_known_before_a_branch_stays_known_behind_it() {
    let p = read(
        r#"Sub Keep()
Set ws = Worksheets("One")
Set other = Worksheets("One")
For r = 1 To 3
Set c = ws.Range("B2")
If ws.Cells(r, 1).Value = 1 Then
    Set other = Worksheets("Two")
    k = 1
Else
    c.Value = 5
End If
ws.Cells(r, 2).Value = 6
other.Cells(r, 3).Value = 7
Use ws.Cells(r, 1).Value, other
ws.Cells(r, 4).Value = 8
Next r
End Sub
Private Sub Use(a, b)
MsgBox a
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "writes 5 to One!B2 (line 10)",
        "writes 6 to column B of sheet One, row r (line 12)",
        "writes 8 to column D of sheet One, row r (line 15)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    // Either sheet can be in this one.
    for wrong in ["column C of sheet One", "column C of sheet Two"] {
        assert!(!text.contains(wrong), "{wrong} in {text}");
    }
}

#[test]
fn lists_searches_and_what_procedures_share() {
    let p = read(
        r#"Option Compare Text
Dim seen As Object
Dim count As Long
Sub Collect()
Dim c As Range, key As Variant
Set seen = CreateObject("Scripting.Dictionary")
Set c = Worksheets("List").Columns(1).Find(What:="x", LookAt:=xlWhole)
If Not c Is Nothing Then count = c.Offset(0, 2).Value
For Each c In Worksheets("List").Range("A2:A9")
If seen.Exists(c.Value) Then
seen(c.Value) = seen(c.Value) + 1
Else
seen.Add c.Value, 1
End If
Next c
For Each key In seen.Keys
Worksheets("Out").Range("A1").Value = seen(key) + count
Next key
Bump count
End Sub
Private Sub Bump(n As Long, Optional ByVal by As Long)
n = n + 1
Worksheets("Out").Range("B1").Value = n
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "Shares count and seen with other procedures",
        "Capitals and small letters are the same in its comparisons",
        "• starts an empty list seen (line 6)",
        "• sets c to a cell of List!A:A that holds “x”, or to nothing (line 7)",
        "• if c is not nothing, sets count to column C of sheet List, row of c (line 8)",
        "• for each cell c of List!A2:A9 (line 9):\n  • if seen has an entry for c (line 10):\n    • adds 1 to the entry of seen for c (line 11)",
        "    • adds an entry to seen with c and 1 (line 13)",
        "• for each key in the keys of seen (line 16):\n  • writes (the entry of seen for key) + count to Out!A1 (line 17)",
        "• calls Bump with count (line 19)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(
        p[1].description
            .contains("\nGets n, and changes n for its caller\n"),
        "{}",
        p[1].description
    );
}

#[test]
fn a_value_for_other_procedures_is_told() {
    let p = read(
        r#"Dim waiting As Long
Sub Plan()
waiting = 0
Share 3
Worksheets("Plan").Range("B1").Value = waiting
End Sub
Private Sub Share(ByVal n As Long, Optional left As Long)
If n > 2 Then waiting = waiting + 1
left = n - 1
own = 5
End Sub"#,
    )
    .unwrap();
    let text = &p[1].description;
    for phrase in [
        "\nGets n and left, and changes left for its caller\nShares waiting with other procedures\n",
        "• if n is more than 2, adds 1 to waiting (line 8)",
        "• sets left to n − 1 (line 9)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("own"), "{text}");
}

#[test]
fn colours_and_formats_belong_to_their_condition() {
    let p = read(
        r#"Sub Mark()
Dim r As Long
For r = 2 To 9
If Worksheets("Items").Cells(r, 3).Value < 10 Then
Worksheets("Items").Rows(r).Interior.Color = RGB(255, 199, 206)
Worksheets("Items").Cells(r, 3).Font.Bold = True
ElseIf Worksheets("Items").Cells(r, 3).Interior.ColorIndex = 3 Then
Worksheets("Items").Cells(r, 3).Interior.ColorIndex = xlNone
Worksheets("Items").Cells(r, 3).Font.Color = 255
End If
Next r
Worksheets("Items").Range("A1:C9").Borders.LineStyle = xlContinuous
Worksheets("Items").Range("A1:C9").Borders(xlEdgeTop).Weight = xlThin
Worksheets("Items").Columns("B:B").NumberFormat = "dd/mm/yyyy"
Worksheets("Items").Columns(2).EntireColumn.AutoFit
With Worksheets("Items").Range("A1:C1").Interior
.Pattern = xlSolid
.PatternColorIndex = xlAutomatic
.ThemeColor = xlThemeColorAccent1
.TintAndShade = 0
End With
With Worksheets("Items").Range("A1:C1").Font
.Name = "Arial"
.Size = 12
End With
Worksheets("Items").Range("D1").Interior.Color = shade.Value
ActiveWindow.ScrollRow = 1
Application.CutCopyMode = False
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    let expected = r#"
• for each r from 2 to 9 (line 3):
  • if column C of sheet Items, row r is less than 10 (line 4):
    • fills row r of sheet Items with light red (RGB 255, 199, 206) (line 5)
    • makes the text in column C of sheet Items, row r bold (line 6)
  • otherwise, if the number of the fill colour of column C of sheet Items, row r is 3 (line 7):
    • takes the fill colour from column C of sheet Items, row r (line 8)
    • gives the text in column C of sheet Items, row r the colour red (RGB 255, 0, 0) (line 9)
• changes the borders of Items!A1:C9 (line 12)
• shows Items!B:B in the form dd/mm/yyyy (line 14)
• fits the width or height of Items!B:B (line 15)
• fills Items!A1:C1 with a colour of the theme (line 19)
• changes the font of Items!A1:C1 (line 23)
• fills Items!D1 with the colour shade (line 26)"#;
    assert!(text.ends_with(expected), "{text}");
}

#[test]
fn the_steps_of_a_recorded_sort_are_one_sort() {
    let p = read(
        r#"Sub Order()
ActiveWorkbook.Worksheets("Data").Sort.SortFields.Clear
ActiveWorkbook.Worksheets("Data").Sort.SortFields.Add Key:=Worksheets("Data").Range("B2:B10"), _
SortOn:=xlSortOnValues, Order:=xlDescending, DataOption:=xlSortNormal
ActiveWorkbook.Worksheets("Data").Sort.SortFields.Add2 Key:=Worksheets("Data").Range("A2"), Order:=xlAscending
With ActiveWorkbook.Worksheets("Data").Sort
.SetRange Worksheets("Data").Range("A1:C10")
.Header = xlYes
.MatchCase = False
.Orientation = xlTopToBottom
.SortMethod = xlPinYin
.Apply
End With
Worksheets("Other").Sort.SortFields.Clear
If late Then Worksheets("Other").Sort.SortFields.Add Key:=Worksheets("Other").Range("A1")
Worksheets("Other").Sort.Apply
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(
        text.contains("• sorts Data!A1:C10 by column B, largest first, then by column A, smallest first, with a heading in the first row (line 12)"),
        "{text}"
    );
    // It sorts by a key that only one of two ways gives.
    assert!(text.contains("• sorts sheet Other (line 16)"), "{text}");
    assert_eq!(text.matches("sorts").count(), 2, "{text}");
    assert!(
        text.ends_with("Line 16 has unresolved actions or runtime values."),
        "{text}"
    );
}

#[test]
fn new_sheets_arrays_and_sizes_are_told() {
    let p = read(
        r#"Sub Build()
Dim out As Worksheet, v As Variant, n As Long, i As Long
Set out = Worksheets.Add
v = Worksheets("List").Range("A2:C" & n).Value
For i = 1 To UBound(v, 1)
out.Cells(i, 1).Value = v(i, 3)
Next i
out.Range("B1").Resize(i, 2).Value = v
out.Activate
If Application.Intersect(out.Range("A1"), out.Range("A1:A9")) Is Nothing Then MsgBox "no"
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• adds a sheet (line 3)",
        "• sets v to List!A2:C[n], with the columns A, B, C (line 4)",
        "• for each i from 1 to the last index of v (line 5):\n  • writes v(i, 3) to column A of the sheet in out, row i (line 6)",
        "• writes v to i rows and 2 columns from B1 of the sheet in out (line 8)",
        "• switches to the sheet in out (line 9)",
        "• if no cell of A1 of the sheet in out is in A1:A9 of the sheet in out, shows a message “no” (line 10)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
}

#[test]
fn the_way_of_the_active_cell_is_told() {
    let p = read(
        r#"Sub Walk()
Worksheets("Items").Select
Range("B3").Select
Do Until IsEmpty(ActiveCell)
If ActiveCell.Offset(0, 1).Value = 0 Then ActiveCell.Offset(0, 2).Value = "none"
ActiveCell.Offset(1, 0).Select
Loop
Selection.Font.Bold = True
Range("A1").Select
End Sub
Sub Fixed()
Worksheets("Items").Select
Range("B3").Select
ActiveCell.Value = 1
Range("A1").Select
End Sub
Sub First()
Range("D9").Select
Second
End Sub
Sub Second()
ActiveCell.Value = 2
End Sub"#,
    )
    .unwrap();
    let walk = &p[0].description;
    let expected = r#"
• switches to sheet Items (line 2)
• selects Items!B3 (line 3)
• until the active cell on Items is empty (line 4):
  • if the cell to the right of the active cell on Items is 0 (or empty), writes “none” to the cell 2 columns to the right of the active cell on Items (line 5)
  • selects the cell below the active cell on Items (line 6)
• makes the text in the selection on Items bold (line 8)
• selects Items!A1 (line 9)"#;
    assert!(walk.contains(expected), "{walk}");
    assert!(!walk.contains("unresolved"), "{walk}");
    // The words of the step name the cell, so that the way there says nothing more.
    let fixed = &p[1].description;
    assert!(fixed.contains("writes 1 to Items!B3 (line 14)"), "{fixed}");
    assert!(!fixed.contains("selects"), "{fixed}");
    // What another procedure goes on from.
    assert!(
        p[2].description.contains("• selects D9 "),
        "{}",
        p[2].description
    );
}

#[test]
fn words_for_a_password_count_in_any_language() {
    let names = "비밀번호 새비밀번호 비번 패스워드 비밀키 API키 토큰 パスワード ﾊﾟｽﾜｰﾄﾞ 暗証番号 暗号キー \
                 APIキー トークン 密码 密碼 密钥 金鑰 授权码 令牌 sifre yeniSifre SIFRE ŞİFRE şifresi parola haslo \
                 noweHasło heslo jelszó lozinka wachtwoord lösenord losenord adgangskode kodeord passord \
                 salasana contrasena contrasenya MatKhau kataSandi passcode accessCode Пароль НовыйПароль \
                 סיסמה كلمة_المرور รหัสผ่าน";
    for name in names.split_whitespace() {
        assert!(values::private(name), "{name}");
        // Names come in small letters too.
        assert!(values::private(&name.to_lowercase()), "{name}");
    }
    let harmless = "설비번호 장비번호 비밀 번호 키 番号 暗号化 パス 品番キー 密度 授权日期 编码 金額 hasLower \
                    classIfRequested throwsifrequested parole heslogan passengers compass accessCount \
                    keyFigure Количество";
    for name in harmless.split_whitespace() {
        assert!(!values::private(name), "{name}");
    }
    for prompt in [
        "비밀번호를 입력하세요",
        "비밀 번호?",
        "暗証番号を入力してください",
        "请输入授权码",
        "密 码",
        "Şifreyi giriniz",
        "ŞİFRE",
        "Podaj hasło",
        "Kérem a jelszót",
        "Voer het wachtwoord in",
        "Masukkan kata sandi baru:",
        "Nhập mật khẩu",
        "Проверка пароля",
        "أدخل كلمة المرور",
        "Enter access code",
    ] {
        assert!(values::asks(prompt), "{prompt}");
    }
    for prompt in [
        "설비번호를 입력",
        "品番を入力",
        "Closes if ready",
        "Une parole",
        "Pass or defer?",
    ] {
        assert!(!values::asks(prompt), "{prompt}");
    }
    for text in [
        "비밀번호: 1234",
        "sifre=1234",
        "yeni_sifre: 1234",
        "Hasło 1234",
        "Closes if ready, sifre 12",
    ] {
        assert!(!values::safe(text), "{text}");
    }
    for text in [
        "설비번호: 1234",
        "Pass or defer",
        "Closes if ready",
        "Has location",
        "ThrowsIfRequested",
    ] {
        assert!(values::safe(text), "{text}");
    }
}

#[test]
fn passwords_inside_of_texts_and_formulas() {
    let told = |code: &str| {
        let code = format!("Sub Runs()\n{code}\nEnd Sub");
        read(&code).unwrap().remove(0).description
    };
    for shape in [
        "MsgBox \"{}: LEAK\"",
        "MsgBox \"{} = LEAK\"",
        "MsgBox \"The {} is LEAK.\"",
        "MsgBox \"Dein {} lautet: LEAK\"",
        "MsgBox \"{}: \" & \"LEAK\"",
        "Const Start = \"LEAK\"\nMsgBox \"{}: \" & Start",
        "start = \"LEAK\"\nMsgBox \"Your {} is \" & start & \".\"",
        "MsgBox \"User: maria\" & vbCrLf & \"{}: LEAK\"",
        "Range(\"A1\").Value = \"{}: LEAK\"",
        "Err.Raise 513, , \"{} 90210 is wrong\"",
        "x = InputBox(\"Enter the {} (default 90210)\")",
        "x = InputBox(\"Enter the {}\", \"Start\", \"LEAK\")",
        "If x = \"{}: LEAK\" Then MsgBox \"SEEN\"",
        "Range(\"A1\").Formula = \"=IF({}=\"\"LEAK\"\",1,2)\"",
        "Range(\"A1\").Formula = \"=IF(\"\"LEAK\"\"={},1,2)\"",
        "Range(\"A1\").Formula = \"=IF({}=90210,1,2)\"",
        "x = Evaluate(\"=EXACT({},\"\"LEAK\"\")\")",
        "ThisWorkbook.Names.Add Name:=\"{}\", RefersTo:=\"=\"\"LEAK\"\"\"",
        "ThisWorkbook.Names(\"{}\").RefersTo = \"=\"\"LEAK\"\"\"",
    ] {
        for name in ["gmailPw", "strUserPin", "pw", "user_pass", "HasloAdmin"] {
            let code = shape.replace("{}", name);
            let text = told(&code);
            let leaks = text.contains("LEAK") || text.contains("90210");
            assert!(!leaks, "{code}: {text}");
            assert!(
                !shape.contains("SEEN") || text.contains("SEEN"),
                "{code}: {text}"
            );
        }
    }
    for text in [
        "PIN: 4711",
        "PIN code is 4711",
        "Your PIN 4711 is new",
        "4711 is your PIN",
        "PIN: x7!kQ",
        "PIN: hunTer",
        "Pass: ab12cd",
        "Clave: 4711",
    ] {
        assert!(!values::safe(text), "{text}");
    }
    for text in [
        "Enter your PIN",
        "PIN: wrong",
        "The PIN must have 4 digits",
        "Pin 13 of the plug",
        "Pins: 4711",
        "Pass: 12 of 15 rows",
        "Pass 1: 4711 rows",
        "Login: please wait",
        "Login 2026",
        "KW: 2026",
        "Opinion: 4711",
        "Mapping: 4711",
        "Kwota: 4711",
        "=VLOOKUP(PIN,List,2,0)",
        "=VLOOKUP(PIN,A2:D1200,2,0)",
        "=IF(A1=\"yes\",1,2)",
    ] {
        assert!(values::safe(text), "{text}");
    }
    for text in [
        "PIN: ",
        "Your PIN is ",
        "Kennwort = '",
        "PIN code: ",
        "user_pw=",
        "비밀번호: ",
    ] {
        assert!(values::leads(text), "{text}");
    }
    for text in [
        "Enter the password",
        "Password attempts: ",
        "Login: ",
        "Clave: ",
        ": ",
        "",
        "is ",
    ] {
        assert!(!values::leads(text), "{text}");
    }
    // A variable that counts keeps its words, and so does a list.
    let text = told("For i = 1 To 5\nMsgBox \"Pin: \" & i\nCells(i, 1).Value = 12\nNext i");
    assert!(text.contains("12"), "{text}");
    let text = told(
        "Dim ws As Worksheet, failed As String\nFor Each ws In ThisWorkbook.Worksheets\nIf ws.ProtectContents Then failed = failed & \"; \" & ws.Name\nNext\nIf failed = \"\" Then MsgBox \"done\"\nMsgBox \"No password: \" & failed",
    );
    assert!(text.contains("behind failed"), "{text}");
}

#[test]
fn names_that_speak_of_a_password_by_their_capitals() {
    for name in [
        "gmailPw",
        "strUserPin",
        "cfgAdminPass",
        "SAPPin",
        "PINCode",
        "oldPinCode",
        "passCount",
    ] {
        assert!(values::private(name), "{name}");
    }
    for name in [
        "UpWindow",
        "SpinCount",
        "compassNorth",
        "HTTPInput",
        "bookwork",
    ] {
        assert!(!values::private(name), "{name}");
    }
    for shape in [
        "{} = \"LEAK\"\nMsgBox {}",
        "{} = \"LEAK\"\nRange(\"A1\").Value = {}",
        "{} = \"LEAK\"\nWorkbooks.Open ThisWorkbook.Path & \"\\\" & {} & \".xlsx\"",
        "Const {} = \"LEAK\"\nRange(\"A1\").Value = {}",
        "Dim {}\nIf {} = \"LEAK\" Then MsgBox \"SEEN\"",
        "Dim {}\nIf {} = 90210 Then MsgBox \"SEEN\"",
        "Dim {}(3)\n{}(1) = \"LEAK\"\nIf {}(2) = \"LEAK\" Then MsgBox \"SEEN\"",
        "Dim {}\nSelect Case {}\nCase 1, \"LEAK\"\nMsgBox \"SEEN\"\nEnd Select",
        "Settings.{} = \"LEAK\"",
        "{} = 90210",
        "For Each {} In Array(\"LEAK\", \"b\")\nMsgBox \"SEEN\"\nNext",
        "Set {} = CreateObject(\"Scripting.Dictionary\")\n{}.Add \"x\", \"LEAK\"",
        "cfg(\"{}\") = \"LEAK\"\nIf cfg(\"{}\") = \"LEAK\" Then MsgBox \"SEEN\"",
        "Range(\"{}\").Value = \"LEAK\"\nMe.Controls(\"{}\").Text = \"LEAK\"",
        "SaveValue \"App\", \"{}\", \"LEAK\"",
    ] {
        for name in [
            "gmailPw",
            "strUserPin",
            "SAPPwProd",
            "txtHasloNowe",
            "userPassword",
        ] {
            let code = format!("Sub Runs()\n{}\nEnd Sub", shape.replace("{}", name));
            let text = &read(&code).unwrap()[0].description;
            assert!(
                !text.contains("LEAK") && !text.contains("90210"),
                "{code}: {text}"
            );
            assert!(
                !shape.contains("SEEN") || text.contains("SEEN"),
                "{code}: {text}"
            );
        }
    }
    for name in ["gmailPw", "user_pin", "adminPass", "pw", "txtLoginPw"] {
        assert!(values::entry(name), "{name}");
    }
    for name in [
        "PASS",
        "PassCount",
        "lastLogin",
        "claveProducto",
        "KW",
        "Header",
        "TokenKeys",
    ] {
        assert!(!values::entry(name), "{name}");
    }
    let p = read(
        r#"Function GetUserPassword() As String
GetUserPassword = "LEAK"
End Function
Function IsPasswordValid(entry) As Boolean
IsPasswordValid = True
End Function
Sub Tests()
Dim passCount As Long
passCount = 0
passCount = passCount + 1
If passCount > 3 Then MsgBox "done"
Select Case passCount
Case 1, 2: MsgBox "few"
End Select
gmailPw = "LEAK"
If gmailPw = "" Then MsgBox "none"
End Sub"#,
    )
    .unwrap();
    assert!(!p[0].description.contains("LEAK"), "{}", p[0].description);
    let text = &p[1].description;
    assert!(text.contains("sets the return value to true"), "{text}");
    let text = &p[2].description;
    for expected in [
        "sets passCount to 0",
        "adds 1 to passCount",
        "if passCount is more than 3, shows a message “done”",
        "if passCount is 1 or 2",
        "sets gmailPw to a value that is not shown",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
}

#[test]
fn names_hold_all_characters_of_a_code_page() {
    let p = read(
        r#"Sub เพิ่มข้อมูล(№ As Long)
ค่า = Sheets("Plan").Range("B1").Value
Sheets("Plan").Cells(№, 2).Value = ค่า
Me.Label€.Caption = "x"
№Row = 4
Sheets("Plan").Cells(№ROW, 3).Value = 1
End Sub
Sub Start1()
เพิ่มข้อมูล 3
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for expected in [
        "Macro Actions.เพิ่มข้อมูล (lines 1–7)",
        "Called by Actions.Start1",
        "Gets №",
        "writes ค่า to column B of sheet Plan, row №",
        "Label€.Caption",
        "writes 1 to Plan!C4",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
}

#[test]
fn a_long_folder_with_a_number_hides_no_name_of_a_file() {
    let p = read(
        r#"Sub Opens()
Workbooks.Open "C:\Users\maria\Documents\Reports2026\prices2026.xlsx"
MsgBox "4f2a9c1b7e3d5a8f0c6b2e9d4a7f1c3b5e8d0a6f"
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(text.contains(r"[folder]\prices2026.xlsx"), "{text}");
    assert!(
        !text.contains("4f2a9c1b") && !text.contains("maria"),
        "{text}"
    );
}

#[test]
fn numbers_before_statements_change_nothing_but_the_places_of_jumps() {
    let numbered = r#"Sub Check()
10
20    On Error GoTo 900
30:   Sheets("Plan").Range("B2").Value = 5
40    If Sheets("Plan").Range("A1").Value > 3 Then Sheets("Plan").Range("C2").Value = "big"
50    If Sheets("Plan").Range("A1").Value > 4 Then
60       Sheets("Plan").Range("C3").Value = "bigger"
70    ElseIf Sheets("Plan").Range("A1").Value > 2 Then
80       Sheets("Plan").Range("C4").Value = "small"
90    End If
100   Select Case Sheets("Plan").Range("A3").Value
110      Case 1
120         Sheets("Plan").Range("C7").Value = "one"
130   End Select
140   If Sheets("Plan").Range("A4").Value > 1 Then: Sheets("Plan").Range("C8").Value = 1
150   Exit Sub
900
160   MsgBox "Error"
170 End Sub
Sub Next1()
1   Sheets("Plan").Range("D2").Value = 7
2 End Sub"#;
    let items = read(numbered).unwrap();
    let told: Vec<_> = items[0].description.lines().skip(2).collect();
    assert_eq!(
        told,
        [
            "• from here on, goes to 900 after an error (line 3)",
            "• writes 5 to Plan!B2 (line 4)",
            "• if Plan!A1 is more than 3, writes “big” to Plan!C2 (line 5)",
            "• if Plan!A1 is more than 4 (line 6):",
            "  • writes “bigger” to Plan!C3 (line 7)",
            "• otherwise, if Plan!A1 is more than 2 (line 8):",
            "  • writes “small” to Plan!C4 (line 9)",
            "• if Plan!A3 is 1 (line 12):",
            "  • writes “one” to Plan!C7 (line 13)",
            "• if Plan!A4 is more than 1, writes 1 to Plan!C8 (line 15)",
            "• exits the procedure (line 16)",
            "• 900: (line 17)",
            "• shows a message “Error” (line 18)",
        ]
    );
    for (item, lines) in items.iter().zip(["(lines 1–19)", "(lines 20–22)"]) {
        assert!(item.description.contains(lines), "{}", item.description);
    }
    assert!(
        items[1]
            .description
            .ends_with("• writes 7 to Plan!D2 (line 21)")
    );
    // The same without numbers, apart from the place that the handler has.
    let plain: Vec<_> = numbered
        .lines()
        .map(|line| match line {
            "900" => "Failed:",
            line => line.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':'),
        })
        .collect();
    let plain = plain.join("\n").replace("GoTo 900", "GoTo Failed");
    let plain = read(&plain).unwrap();
    for (one, other) in items.iter().zip(&plain) {
        assert_eq!(one.description, other.description.replace("Failed", "900"));
    }
}

#[test]
fn jumps_behind_a_condition_and_numbers_of_lines_are_told() {
    let p = read(
        r#"Sub Old()
Dim s As Worksheet
Set s = Worksheets("Settings")
r = 5
10 again:
If r > 20 Then GoTo fin
If s.Cells(r, 1) = "" Then GoTo 40
20 s.Cells(r, 2).Value = s.Range("B1").Value
30 r = r + 1
GoTo again
40 s.Range("C1").Value = r
If r < 9 Then 10
fin:
s.Range("C2").Value = "end"
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    let expected = r#"
• sets r to 5 (line 4)
• 10: (line 5)
• again: (line 5)
• if r is more than 20, goes on at fin (line 6)
• if column A of sheet Settings, row r is empty, goes on at 40 (line 7)
• writes Settings!B1 to column B of sheet Settings, row r (line 8)
• adds 1 to r (line 9)
• goes on at again (line 10)
• 40: (line 11)
• writes r to Settings!C1 (line 11)
• if r is less than 9, goes on at 10 (line 12)
• fin: (line 13)
• writes “end” to Settings!C2 (line 14)"#;
    assert!(text.contains(expected), "{text}");
    assert!(!text.contains("unresolved"), "{text}");
}

#[test]
fn a_cell_in_a_row_is_another_one_when_the_row_changes() {
    let p = read(
        r#"Sub Moves()
Dim c As Range, r As Long
r = Worksheets("List").Range("F1").Value
Set c = Worksheets("List").Cells(r, 1)
c.Value = "first"
r = r + 1
c.Value = "second"
With Worksheets("List").Cells(r, 2)
.Value = "third"
r = r + 1
.Value = "fourth"
End With
Worksheets("List").Select
Cells(r, 3).Select
r = 1
ActiveCell.Value = "fifth"
Set c = ActiveCell
Range("A1").Select
c.Value = "sixth"
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "writes “first” to column A of sheet List, row r (line 5)",
        "writes “second” to c (line 7)",
        "writes “third” to column B of sheet List, row r (line 9)",
        "writes “fifth” to the active cell on List (line 16)",
        "writes “sixth” to c (line 19)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("fourth"), "{text}");
    assert!(text.contains("Line 11 has unresolved"), "{text}");
}

#[test]
fn a_sheet_that_one_statement_sets_is_known_behind_every_label() {
    let p = read(
        r#"Sub Once(t As Worksheet)
Dim s As Worksheet, u As Worksheet
Set s = Worksheets("Plan")
Set u = Worksheets("One")
Set t = Worksheets("Two")
begin:
s.Range("A1").Value = 1
u.Range("A1").Value = 2
t.Range("A1").Value = 3
If s.Range("B1").Value = "" Then
Set u = Worksheets("Other")
GoTo begin
End If
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(text.contains("writes 1 to Plan!A1 (line 7)"), "{text}");
    assert!(
        text.contains("writes 2 to A1 of the sheet in u (line 8)"),
        "{text}"
    );
    assert!(
        text.contains("writes 3 to A1 of the sheet in t (line 9)"),
        "{text}"
    );
}

#[test]
fn a_sheet_that_the_project_sets_once_is_known_everywhere() {
    let module = |name: &str, code: &str| project::Module {
        name: name.into(),
        code: code.into(),
        standard: true,
        form: false,
    };
    let read = |other: &str| {
        let modules = [
            module(
                "Setup",
                "Public wsPlan As Worksheet\nPrivate wsLog As Worksheet\nPublic wsTwo As Worksheet\nPublic area As Range\nSub Start()\nSet wsPlan = Worksheets(\"Plan\")\nSet wsLog = Worksheets(\"Log\")\nSet wsTwo = Worksheets(\"One\")\nSet area = wsPlan.Range(\"B2:B9\")\nFill\nSet wsLog = Nothing\nEnd Sub\nSub Note()\nwsLog.Range(\"A1\").Value = 1\nEnd Sub",
            ),
            module("Work", other),
        ];
        let (mut items, _) = analysis::procedures(&modules, &Context::default(), MAX_PART).unwrap();
        describe::describe(&mut items, &Context::default(), MAX_PART).unwrap();
        let text: Vec<_> = items.iter().map(|p| p.description.clone()).collect();
        places::named(&text.join("\n"), &mut |_, _, _| None)
    };
    let work = "Sub Fill()\nwsPlan.Range(\"A1\").Value = 1\nwsTwo.Range(\"A1\").Value = 2\narea.ClearContents\nDim wsLog As Worksheet\nwsLog.Range(\"A1\").Value = 3\nEnd Sub\n";
    let text = read(&format!(
        "{work}Sub Change()\nSet wsTwo = Worksheets(\"Two\")\nEnd Sub"
    ));
    for phrase in [
        "writes 1 to Plan!A1",
        "writes 2 to A1 of the sheet in wsTwo",
        "clears the contents of Plan!B2:B9",
        "writes 3 to A1 of the sheet in wsLog",
        "writes 1 to Log!A1",
        "Shares wsTwo with other procedures",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    // Another module can set it as well, also by its full name or as an argument.
    for change in [
        "Set Setup.wsPlan = Worksheets(\"Two\")",
        "For Each wsPlan In Worksheets\nNext",
        "Other wsPlan",
    ] {
        let more = format!(
            "{work}Sub Change()\n{change}\nEnd Sub\nSub Other(x)\nSet x = Sheets(2)\nEnd Sub"
        );
        let text = read(&more);
        assert!(!text.contains("writes 1 to Plan!A1"), "{change}: {text}");
    }
}

#[test]
fn the_one_sheet_that_a_macro_switches_to_stays_active_behind_labels() {
    let p = read(
        r#"Sub Once()
On Error Resume Next
Sheets("Plan").Select
again:
Range("A1").Value = 1
If Range("B1").Value = "" Then GoTo again
End Sub
Sub Twice()
Sheets("Plan").Select
again:
Range("A1").Value = 1
Sheets("Other").Select
GoTo again
End Sub
Sub Around()
If Range("C1").Value = 1 Then GoTo again
Sheets("Plan").Select
again:
Range("A1").Value = 1
End Sub
Sub Fails()
On Error GoTo again
Sheets("Plan").Select
again:
Range("A1").Value = 1
End Sub
Sub Given()
n = Worksheets("Plan").Range("C1").Value
For Each s In Array("a", "b")
Sheets(s).Range("A1").Value = 1
Sheets("Week " & n).Range("A2").Value = 1
Next
End Sub"#,
    )
    .unwrap();
    assert!(
        p[0].description.contains("writes 1 to Plan!A1"),
        "{}",
        p[0].description
    );
    for p in &p[1..4] {
        assert!(!p.description.contains("Plan!A1"), "{}", p.description);
    }
    let given = &p[4].description;
    assert!(
        given.contains("writes 1 to A1 of the sheet given by s (line 30)"),
        "{given}"
    );
    assert!(
        given.contains("writes 1 to A2 of the sheet given by “Week ” & n (line 31)"),
        "{given}"
    );
}

#[test]
fn last_columns_and_areas_between_computed_corners_have_words() {
    let p = read(
        r#"Sub Cross()
Dim ws As Worksheet
Set ws = Worksheets("Cross")
lastCol = ws.Cells(4, ws.Columns.Count).End(xlToLeft).Column - 1
lastRow = ws.Range("A" & ws.Rows.Count).End(xlUp).Row
ws.Range(ws.Cells(5, 2), ws.Cells(lastRow + 1, lastCol + 1)).Value = 0
ws.Range(ws.Cells(5, 2), ws.Cells(lastRow, 3)).ClearContents
ws.Range("A5", ws.Range("A" & ws.Rows.Count).End(xlUp)).ClearContents
ws.Range("IV1").End(xlToLeft).Offset(0, 1).Value = Date
ws.Select
Range(Selection, Selection.End(xlDown)).ClearContents
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "sets lastCol to (the last filled column of row 4 of sheet Cross) − 1 (line 4)",
        "writes 0 to the cells from B5 to row lastRow + 1, column lastCol + 1 on Cross (line 6)",
        "clears the contents of Cross!B5:C[lastRow] (line 7)",
        "clears the contents of Cross!A5:A[the last filled row of column A of sheet Cross] (line 8)",
        "writes today's date to the cell to the right of the last filled cell of row 1 on Cross (line 9)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
}

#[test]
fn empty_cells_count_as_excel_counts_them() {
    let p = read(
        r#"Sub Blank()
Dim n As Double
n = Worksheets("In").Range("B1").Value
If Worksheets("In").Range("A1").Value = 0 Then Worksheets("In").Range("C1").Value = 1
If Worksheets("In").Range("A2") <> 0 Then Worksheets("In").Range("C2").Value = 1
If n = 0 Then Worksheets("In").Range("C3").Value = 1
If Not IsNumeric(Worksheets("In").Range("A4").Value) Then Worksheets("In").Range("C4").Value = 1
If IsNumeric(Trim(Worksheets("In").Range("A5").Value)) Then Worksheets("In").Range("C5").Value = 1
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "if In!A1 is 0 (or empty), writes",
        "if In!A2 is not 0 (nor empty), writes",
        "if n is 0, writes",
        "if In!A4 neither reads as a number nor is empty, writes",
        "if In!A5 without spaces at its ends reads as a number, writes",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
}

#[test]
fn a_value_that_nothing_needs_leaves_no_open_line() {
    let p = read(
        r#"Sub Quiet()
Set shape = ActiveSheet.Shapes("x").Foo
zoom = Window.Something
If zoom = Window.Other Then width = 3
Worksheets("In").Range("A1").Value = 5
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    assert!(text.ends_with("• writes 5 to In!A1 (line 5)"), "{text}");
}

#[test]
fn filters_tell_their_column_and_all_that_they_leave() {
    let p = read(
        r#"Sub Show()
With Worksheets("List").Range("A4:F90")
.AutoFilter Field:=3, Criteria1:="Open"
.AutoFilter Field:=3, Criteria1:="Open", Operator:=xlOr, Criteria2:="New"
.AutoFilter Field:=2, Criteria1:=">=" & limit, Operator:=xlAnd, Criteria2:="<100"
.AutoFilter Field:=4, Criteria1:=Array("1", "3", "x"), Operator:=xlFilterValues
.AutoFilter Field:=5, Criteria1:="10", Operator:=xlTop10Items
.AutoFilter Field:=6, Criteria1:="<>"
.AutoFilter Field:=6
.AutoFilter Field:=7, Criteria1:="Open"
.AutoFilter
End With
limit = Worksheets("List").Range("H1").Value
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "filters List!A4:F90 by column C for “Open” (line 3)",
        "filters List!A4:F90 by column C for “Open” or “New” (line 4)",
        "filters List!A4:F90 by column D for “1”, “3” or “x” (line 6)",
        "filters List!A4:F90 by column E (line 7)",
        "filters List!A4:F90 by column F for cells that are not empty (line 8)",
        "filters List!A4:F90 by column F for all values (line 9)",
        "filters List!A4:F90 by field 7 for “Open” (line 10)",
        "toggles filter arrows for List!A4:F90 (line 11)",
        "• filters List!A4:F90 by column B for “>=” & limit and “<100” (line 5)",
        "Line 7 has unresolved actions or runtime values.",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
}

#[test]
fn a_dialog_for_files_says_what_people_see_in_it() {
    let p = read(
        r#"Sub Pick()
a = Application.GetOpenFilename("Harvest lists (*.csv),*.csv,Old lists (*.txt),*.txt", , "Which harvest?")
b = Application.GetOpenFilename(FileFilter:="All files (*.*), *.*", Title:="Which " & kind & " list?", MultiSelect:=True)
c = Application.GetSaveAsFilename(InitialFileName:="Harvest " & Range("B2").Value & ".xlsx", FileFilter:="Excel (*.xlsx), *.xlsx", Title:="Keep the harvest")
d = Application.GetSaveAsFilename("Weights.xlsx")
e = Application.GetOpenFilename("Every file, *.*")
f = Application.GetSaveAsFilename("C:\Users\LEAK1\Weights.xlsx", , , "Password LEAK2")
g = Application.GetOpenFilename("Lists (*.csv),*.csv", , "\\LEAK3\lists")
h = Application.GetSaveAsFilename(InitialFileName:=password, Title:="Keep " & apiKey)
Range("A1").Value = a & b & c & d & e & f & g & h
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "sets a to the file that the user picks from “Harvest lists (*.csv)” or “Old lists (*.txt)” in the dialog “Which harvest?” (line 2)",
        "sets b to the file that the user picks in the dialog “Which ” & kind & “ list?” (line 3)",
        "sets c to the file name that the user gives for “Excel (*.xlsx)” in the dialog “Keep the harvest” (by default “Harvest ” & B2 & “.xlsx”) (line 4)",
        "sets d to the file name that the user gives (by default “Weights.xlsx”) (line 5)",
        "sets e to the file that the user picks (line 6)",
        "sets f to the file name that the user gives (line 7)",
        "sets g to the file that the user picks from “Lists (*.csv)” (line 8)",
        "sets h to the file name that the user gives (line 9)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("LEAK") && !text.contains("apiKey"), "{text}");
}

#[test]
fn dialogs_of_office_for_files_have_plain_names() {
    let p = read(
        r#"Sub Photos()
With Application.FileDialog(msoFileDialogFilePicker)
.Title = "Which trees?"
.Filters.Add "Pictures", "*.jpg"
If .Show = -1 Then Range("A1").Value = .SelectedItems(1)
End With
Set fd = Application.FileDialog(msoFileDialogFolderPicker)
If fd.Show Then Range("A2").Value = fd.SelectedItems(1)
Application.FileDialog(3).InitialFileName = "Orchard"
Application.FileDialog(msoFileDialogSaveAs).Show
Application.FileDialog(kind).Title = "Any"
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "sets Title of the dialog for picking files to “Which trees?” (line 3)",
        "adds “Pictures” and “*.jpg” to Filters of the dialog for picking files (line 4)",
        "if the answer to the dialog for picking files is −1, writes SelectedItems(1) of the dialog for picking files to A1 in the active workbook (line 5)",
        "sets fd to the dialog for picking a folder (line 7)",
        "if fd.Show is true, writes fd.SelectedItems(1) to A2 in the active workbook (line 8)",
        "sets InitialFileName of the dialog for picking files to “Orchard” (line 9)",
        "shows the dialog for saving a file (line 10)",
        "sets Application.FileDialog(kind).Title to “Any” (line 11)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
}

#[test]
fn members_of_excel_itself_are_no_functions_of_a_sheet() {
    let p = read(
        r#"Sub Ask()
n = Application.InputBox("How many?", Type:=1)
f = Application.GetOpenFilename("Text (*.txt), *.txt")
x = Application.GetCustomListContents(1)
y = Application.VLookup("a", Worksheets("List").Range("A1:B9"), 2, False)
r = Application.Cells(Rows.Count, 1).End(xlUp).Row
Application.Range("A1").Value = n & f & x & y & r
End Sub
Function Grade(p)
Grade = "none"
If p >= 90 Then
Grade = "A"
ElseIf p >= 50 Then
Grade = "B"
End If
End Function"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "sets n to the answer to “How many?” (line 2)",
        "sets f to the file that the user picks from “Text (*.txt)” (line 3)",
        "sets x to Application.GetCustomListContents(1) (line 4)",
        "sets y to column 2 of List!A1:B9 in the row whose first cell is “a” (line 5)",
        "sets r to the last filled row of column A (line 6)",
        "writes n & f & x & y & r to A1 (line 7)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert_eq!(
        p[1].summary,
        "This procedure sets the return value to “none”, or to “A” if p is at least 90, or to “B” in other cases if p is at least 50."
    );
}

#[test]
fn areas_that_a_variable_names_and_parts_of_excel_are_told() {
    let module = |name: &str, code: &str, standard: bool| project::Module {
        name: name.into(),
        code: code.into(),
        standard,
        form: false,
    };
    let modules = [
        module(
            "Info",
            "Public Wide, Level As String\nPublic DbPass, Door As String\nPrivate Own As String",
            false,
        ),
        module(
            "Work",
            r#"Sub Zoom()
Worksheets("Report").Select
If Columns(Info.Wide).EntireColumn.Hidden = True Then
Columns(Info.Wide).EntireColumn.Hidden = False
Range(Info.Level).Value = Range(Info.Level).Value + 1
End If
If Rows(5).Hidden <> True Then Rows(5).Hidden = True
For c = 1 To 3
Columns(c).ClearContents
Next
Range(Info.Own).ClearContents
Worksheets("Report").Range("B4:E9").Columns(2).ClearContents
Worksheets("Report").Range("B4:E9").Rows(1).ClearContents
CommandBars("Tools").Controls("More").Enabled = False
bar.Controls("Less").Visible = True
bar.Controls(n).Visible = True
If Info.DbPass = "tulip" Then Range("A1").Value = 1
Worksheets("Report").Unprotect Info.Door
If Info.Door = "rose" Then Range("A2").Value = 1
End Sub"#,
            true,
        ),
    ];
    let (mut items, _) = analysis::procedures(&modules, &Context::default(), MAX_PART).unwrap();
    describe::describe(&mut items, &Context::default(), MAX_PART).unwrap();
    let text = places::named(&items[0].description, &mut |_, _, _| None);
    for phrase in [
        "• if the columns given by Info.Wide on Report are hidden (line 3):",
        "  • shows the columns given by Info.Wide on Report (line 4)",
        "  • adds 1 to the cells given by Info.Level on Report (line 5)",
        "• if Report!5:5 is not hidden, hides Report!5:5 (line 7)",
        "  • clears the contents of column c of sheet Report (line 9)",
        "• clears the contents of Report!C4:C9 (line 12)",
        "• clears the contents of Report!B4:E4 (line 13)",
        "• disables the control “More” of a menu or toolbar (line 14)",
        "• shows the control “Less” of a menu or toolbar (line 15)",
        "• clears the contents of the cells given by Info.Own on Report (line 11)",
        "• shows bar.Controls(n) (line 16)",
        "Lines 17, 19 have unresolved actions or runtime values.",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    let all = serde_json::to_string(&items).unwrap();
    assert!(!all.contains("tulip") && !all.contains("rose"), "{all}");
}

#[test]
fn what_a_helper_does_to_an_array_and_a_sheet_is_told() {
    let p = read(
        r#"Sub Report()
Dim ws As Worksheet, last As Range, names(1 To 5), before As Long
Set ws = Worksheets("List")
Load ws, names
Sort names, 5
ws.Range("A5:E" & ws.Rows.Count).ClearContents
Set last = ws.Columns(2).Find("*", SearchDirection:=xlPrevious)
r = last.Row
ws.Cells(r, 1).Resize(1, 4).ClearContents
ws.Range("G1").Value = Format(TimeSerial(0, r * 15, 0), "hh:mm")
Application.Calculation = before
End Sub
Sub Sort(w, n)
For a = 1 To n - 1
If w(a) > w(a + 1) Then x = w(a): w(a) = w(a + 1): w(a + 1) = x
Next
End Sub
Sub Load(s As Worksheet, w)
w(1) = s.Range("A1").Value
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "calls Load with sheet List and names (line 4)",
        "clears the contents of List!A5:E[the last row of the sheet] (line 6)",
        "sets last to the last filled cell of List!B:B, or to nothing (line 7)",
        "clears the contents of List!A[r]:D[r] (line 9)",
        "Actions.Load (lines 18–20). This procedure sets w(1) to A1 of the sheet in s.",
        "writes (the time 0 hours, (r × 15) minutes and 0 seconds after midnight) in the form hh:mm to List!G1 (line 10)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("unresolved"), "{text}");
    let sort = &p[1].description;
    let expected = r#"
Gets w and n, and changes w for its caller
• for each a from 1 to n − 1 (line 14):
  • if w(a) is more than w(a + 1), sets x to w(a) (line 15)
  • if w(a) is more than w(a + 1), sets w(a) to w(a + 1) (line 15)
  • if w(a) is more than w(a + 1), sets w(a + 1) to x (line 15)"#;
    assert!(sort.contains(expected), "{sort}");
    assert!(
        p[2].description
            .contains("sets w(1) to A1 of the sheet in s"),
        "{}",
        p[2].description
    );
}

#[test]
fn a_sheet_stays_known_where_a_helper_only_reads_it() {
    let p = read(
        r#"Sub Main()
Dim a As Worksheet, b As Worksheet, c As Worksheet, d As Worksheet
Set a = Worksheets("A")
Set b = Worksheets("B")
Set c = Worksheets("C")
Set d = Worksheets("D")
Reads a
Hands b
Turns d:=d
Copies c
Missing
a.Range("A1").Value = 1
b.Range("A1").Value = 2
c.Range("A1").Value = 3
d.Range("A1").Value = 4
End Sub
Sub Reads(x As Worksheet)
x.Range("B1").Value = 5
Copies x
End Sub
Sub Hands(x As Worksheet)
Reads x
Turns x
End Sub
Sub Turns(d As Worksheet)
Set d = Worksheets("Other")
End Sub
Sub Copies(ByVal x As Worksheet)
Set x = Worksheets("Other")
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "writes 1 to A!A1 (line 12)",
        "writes 2 to A1 of the sheet in b (line 13)",
        "writes 3 to C!A1 (line 14)",
        "writes 4 to A1 of the sheet in d (line 15)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
}

#[test]
fn forms_tell_what_they_check_and_where_it_goes() {
    let module = project::Module {
        name: "frmOrder".into(),
        code: r#"Private Sub cmdOK_Click()
Dim ws As Worksheet, n As Long
If Trim(txtItem.Value) = "" Then
MsgBox "Please enter an item."
txtItem.SetFocus
Exit Sub
End If
If Not IsNumeric(Me.txtQuantity.Text) Or Val(txtQuantity.Value) < 0 Then Exit Sub
If cboGroup.ListIndex = -1 Then Exit Sub
Set ws = Worksheets("Orders")
n = ws.Cells(ws.Rows.Count, 1).End(xlUp).Row + 1
ws.Cells(n, 1).Value = txtItem.Value
ws.Cells(n, 2).Value = CDbl(txtQuantity.Value)
txtItem.Value = ""
lblState.Caption = "Saved in row " & n
cboGroup.AddItem txtItem.Text
lstOld.Clear
cmdOK.Enabled = False
If txtPassword.Value = "rosebud" Then ws.Range("A1").Value = 1
Unload Me
End Sub"#
            .into(),
        standard: false,
        form: true,
    };
    let context = Context {
        forms: ["frmorder".to_owned()].into(),
        ..Context::default()
    };
    let (mut items, _) = analysis::procedures(&[module], &context, MAX_PART).unwrap();
    describe::describe(&mut items, &context, MAX_PART).unwrap();
    let text = places::named(&items[0].description, &mut |_, _, _| None);
    for phrase in [
        "Starts when you click cmdOK on form frmOrder",
        "• if txtItem without spaces at its ends is empty (line 3):",
        "• if txtQuantity does not read as a number or the number at the start of txtQuantity is less than 0, exits the procedure (line 8)",
        "• if the index of the chosen entry of cboGroup is −1, exits the procedure (line 9)",
        "• writes txtItem to column A of sheet Orders, row n (below the last filled row) (line 12)",
        "• writes txtQuantity as a number to column B of sheet Orders, row n",
        "• sets txtItem on the form to empty text (line 14)",
        "• sets the caption of lblState on the form to “Saved in row ” & n (line 15)",
        "• adds txtItem to the list of cboGroup (line 16)",
        "• empties the list of lstOld (line 17)",
        "• disables cmdOK on the form (line 18)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("rosebud"), "{text}");
    assert!(
        text.ends_with("Line 19 has unresolved actions or runtime values."),
        "{text}"
    );
}

#[test]
fn a_database_is_no_workbook_and_a_loop_can_take_rows_or_columns() {
    let p = read(
        r#"Sub Fetch()
Dim conn As Object, area As Range, part As Range, one As Range
Set conn = CreateObject("ADODB.Connection")
Worksheets("Plan").Select
conn.Open "Driver={x};Database=" & ThisWorkbook.Path & "\orders.sqlite"
Range("A1").Value = 1
ActiveCell.Value = 2
Set area = Worksheets("Plan").Range("B2:F9")
For Each part In area.Columns
For Each one In part.Cells
If IsError(one.Value) Then one.Font.Color = vbWhite
Next
Next
End Sub"#,
    )
    .unwrap();
    let text = &p[0].description;
    for phrase in [
        "• writes 1 to Plan!A1 (line 6)",
        "• for each column part of Plan!B2:F9 (line 9):",
        "  • for each cell one of part (line 10):",
        "    • if one is an error, gives the text in one the colour white (RGB 255, 255, 255) (line 11)",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("can select other cells"), "{text}");
}

#[test]
fn long_and_deep_expressions_end_without_words() {
    let deep = format!("x = {}1{}", "(".repeat(2000), ")".repeat(2000));
    let long = format!("x = {}1", "a1 + ".repeat(2000));
    let wide = format!("If {}True Then MsgBox \"no\"", "a = b And ".repeat(1000));
    let row = format!(
        "Cells({}r{}, 1).Value = 2",
        "Cells(".repeat(900),
        ", 1)".repeat(900)
    );
    let lines = [deep, long, wide, row].join("\n").repeat(40);
    let start = std::time::Instant::now();
    let p = read(&format!("Sub A()\n{lines}\nEnd Sub")).unwrap();
    assert!(p[0].steps.iter().all(|step| step.text.len() < 2000));
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

#[test]
fn workbook_worksheet_form_and_activex_events_are_described() {
    let mut ctx = Context {
        workbook: "thisworkbook".into(),
        forms: ["frmorder".into()].into(),
        ..Context::default()
    };
    ctx.owners.insert("sheet1".into(), "Orders".into());
    ctx.sheet_modules.insert("orders".into(), "Sheet1".into());
    let modules = [
        project::Module {
            name: "ThisWorkbook".into(),
            standard: false,
            form: false,
            code: r#"Private Sub Workbook_AfterSave(ByVal Success As Boolean)
If Success Then Sheets("Orders").Range("A1").Value = "Saved"
End Sub
Private Sub Workbook_SheetCalculate(ByVal Sh As Object)
Sheets("Orders").Range("A2").Value = 1
End Sub"#
                .into(),
        },
        project::Module {
            name: "Sheet1".into(),
            standard: false,
            form: false,
            code: r#"Private Sub Worksheet_TableUpdate(ByVal Target As TableObject)
Sheets("Orders").Range("A3").Value = 2
End Sub
Private Sub chkTax_Change()
Sheets("Orders").Range("A4").Value = 3
End Sub"#
                .into(),
        },
        project::Module {
            name: "frmOrder".into(),
            standard: false,
            form: true,
            code: r#"Private Sub UserForm_Activate()
txtNote.Value = "open"
End Sub
Private Sub UserForm_QueryClose(Cancel As Integer, CloseMode As Integer)
Sheets("Orders").Range("A5").Value = 4
End Sub
Private Sub cboShip_Change()
txtLead.Value = "2"
End Sub
Private Sub txtQty_AfterUpdate()
txtLead.Value = "3"
End Sub"#
                .into(),
        },
    ];
    let (mut items, symbols) = analysis::procedures(&modules, &ctx, MAX_PART).unwrap();
    let shapes = vec![vec![crate::sheet_shapes::Shape {
        at: Some((0, 4)),
        lines: vec!["Include Tax".into()],
        action: None,
        control: Some("chkTax".into()),
        kind: Some("Checkbox".into()),
        ..Default::default()
    }]];
    let buttons = super::controls(&["Orders".into()], &shapes, &ctx, &mut items, &symbols);
    describe::describe(&mut items, &ctx, MAX_PART).unwrap();
    assert_eq!(buttons.len(), 1);
    assert_eq!(buttons[0]["procedure"], "chkTax_Change");
    let by_name: HashMap<_, _> = items
        .iter()
        .map(|p| (p.id(), p.description.as_str()))
        .collect();
    for (id, expected) in [
        (
            "ThisWorkbook.Workbook_AfterSave",
            "Starts after the workbook is saved",
        ),
        (
            "ThisWorkbook.Workbook_SheetCalculate",
            "Starts after Excel recalculates a worksheet",
        ),
        (
            "Sheet1.Worksheet_TableUpdate",
            "Starts after a table updates on sheet Orders",
        ),
        (
            "Sheet1.chkTax_Change",
            "Starts when you change the control “Include Tax” at E1 on sheet Orders",
        ),
        (
            "frmOrder.UserForm_Activate",
            "Starts when form frmOrder becomes active",
        ),
        (
            "frmOrder.UserForm_QueryClose",
            "Starts before form frmOrder closes",
        ),
        (
            "frmOrder.cboShip_Change",
            "Starts when cboShip changes on form frmOrder",
        ),
        (
            "frmOrder.txtQty_AfterUpdate",
            "Starts after txtQty is updated on form frmOrder",
        ),
    ] {
        assert!(
            by_name[id].contains(expected),
            "{id}: expected {expected} in {}",
            by_name[id]
        );
    }
}

#[test]
fn handles_calculate_quit_end_autofill_createobject_save_format_and_qualified_writes() {
    let modules = vec![
        project::Module {
            name: "SharedState".into(),
            standard: true,
            form: false,
            code: "Public ready As Boolean\nPublic apiKey As String\n".into(),
        },
        project::Module {
            name: "Main".into(),
            standard: true,
            form: false,
            code: r#"Sub RunExport()
    Dim xmlDoc As Object
    Set xmlDoc = CreateObject("Microsoft.XMLDOM")
    SharedState.ready = True
    SharedState.apiKey = "secret123"
    Worksheets("Data").Range("B2").AutoFill Destination:=Worksheets("Data").Range("B2:B20")
    Worksheets("Data").Range("A1").Offset(0, 1).Range("A1").Select
    Selection.ClearContents
    Calculate
    Worksheets("Data").Calculate
    ActiveWorkbook.SaveAs Filename:="out.csv", FileFormat:=xlCSV
    Application.Quit
    End
End Sub"#
                .into(),
        },
    ];
    let (mut items, _) = analysis::procedures(&modules, &Context::default(), MAX_PART).unwrap();
    describe::describe(&mut items, &Context::default(), MAX_PART).unwrap();
    let desc = places::named(&items[0].description, &mut |_, _, _| None);
    assert!(
        desc.contains("creates a Microsoft.XMLDOM object in xmlDoc"),
        "{desc}"
    );
    assert!(desc.contains("sets SharedState.ready to true"), "{desc}");
    assert!(
        desc.contains("sets SharedState.apiKey to a value that is not shown"),
        "{desc}"
    );
    assert!(!desc.contains("secret123"), "{desc}");
    assert!(desc.contains("fills Data!B2:B20 from Data!B2"), "{desc}");
    assert!(desc.contains("clears the contents of Data!B1"), "{desc}");
    assert!(desc.contains("recalculates open workbooks"), "{desc}");
    assert!(desc.contains("recalculates sheet Data"), "{desc}");
    assert!(
        desc.contains("saves this workbook to out.csv as CSV"),
        "{desc}"
    );
    assert!(desc.contains("closes Excel"), "{desc}");
    assert!(desc.contains("stops all running macros"), "{desc}");
}

#[test]
fn userform_titles_and_control_captions_appear_in_triggers_and_open_steps() {
    let modules = vec![
        project::Module {
            name: "Launcher".into(),
            standard: true,
            form: false,
            code: "Sub ShowDialog()\n    frmOrder.Show\nEnd Sub\n".into(),
        },
        project::Module {
            name: "frmOrder".into(),
            standard: false,
            form: true,
            code: concat!(
                "Private Sub UserForm_Initialize()\n",
                "    cboWarehouse.AddItem \"Tokyo\"\n",
                "End Sub\n",
                "Private Sub cmdSubmit_Click()\n",
                "    Worksheets(\"Orders\").Range(\"A2\").Value = \"OK\"\n",
                "End Sub\n",
                "Private Sub CommandButton1_Click()\n",
                "    Unload Me\n",
                "End Sub\n",
            )
            .into(),
        },
    ];
    let mut ctx = Context::default();
    ctx.forms.insert("frmorder".into());
    ctx.form_titles
        .insert("frmorder".into(), "Order Entry".into());
    ctx.form_captions.insert(
        ("frmorder".into(), "cmdsubmit".into()),
        "Submit Order".into(),
    );
    ctx.form_captions.insert(
        ("frmorder".into(), "commandbutton1".into()),
        "CommandButton1".into(),
    );
    let (mut items, _) = analysis::procedures(&modules, &ctx, MAX_PART).unwrap();
    describe::describe(&mut items, &ctx, MAX_PART).unwrap();
    let by_name: HashMap<_, _> = items
        .iter()
        .map(|p| (p.name.as_str(), p.description.as_str()))
        .collect();
    assert!(
        by_name["ShowDialog"].contains("opens form “Order Entry” (frmOrder)"),
        "{}",
        by_name["ShowDialog"]
    );
    assert!(
        by_name["UserForm_Initialize"]
            .contains("Starts when form “Order Entry” (frmOrder) initializes"),
        "{}",
        by_name["UserForm_Initialize"]
    );
    assert!(
        by_name["cmdSubmit_Click"].contains(
            "Starts when you click “Submit Order” (cmdSubmit) on form “Order Entry” (frmOrder)"
        ),
        "{}",
        by_name["cmdSubmit_Click"]
    );
    // When a control caption matches its name verbatim, avoid repeating it.
    assert!(
        by_name["CommandButton1_Click"]
            .contains("Starts when you click CommandButton1 on form “Order Entry” (frmOrder)"),
        "{}",
        by_name["CommandButton1_Click"]
    );
}

#[test]
fn cell_insert_keeps_active_sheet_and_chained_offset_end_resolves() {
    let procs = read(
        r#"Sub ReformatColumn()
    Sheets("Payroll").Select
    Range("H19:H40").Select
    Selection.Insert Shift:=xlToRight
    Range("H19").Select
    Selection.Copy
    Range("H19:H40").Select
    Selection.PasteSpecial Paste:=xlPasteFormulas
    Selection.Copy
    Selection.PasteSpecial Paste:=xlPasteValues
    Range("I19:I40").Select
    Selection.Delete Shift:=xlToLeft
    ActiveSheet.Protect
    ActiveCell.Offset(0, 1).Range("A1").Select
    Selection.End(xlDown).Select
    Range(Selection, Selection.End(xlDown)).Select
    Selection.ClearContents
End Sub"#,
    )
    .unwrap();
    let desc = &procs[0].description;
    assert!(desc.contains("inserts cells at Payroll!H19:H40"), "{desc}");
    assert!(desc.contains("copies Payroll!H19"), "{desc}");
    assert!(
        desc.contains("pastes formulas into Payroll!H19:H40"),
        "{desc}"
    );
    assert!(
        desc.contains("pastes values into Payroll!H19:H40"),
        "{desc}"
    );
    assert!(desc.contains("deletes Payroll!I19:I40"), "{desc}");
    assert!(desc.contains("protects sheet Payroll"), "{desc}");
    assert!(!desc.contains("in the active workbook"), "{desc}");
    assert!(!desc.contains("can select other cells"), "{desc}");
    assert!(
        !desc.contains("unresolved actions or runtime values"),
        "{desc}"
    );
}

#[test]
fn safe_local_formulas_addins_and_error_message_are_described_while_secrets_stay_out() {
    let procs = read(
        r#"Sub Normalize()
    Worksheets("Data").Range("H19").FormulaR1C1 = "=IF(RC[1]<>"""",IF(LEFT(RC[1],1)>""9"",VLOOKUP(LEFT(RC[1],1),R10C88:R15C89,2)&MID(RC[1],2,50),RC[1]),"""")"
    Worksheets("Data").Range("A2").Formula = "=IF(B2>100,""High"",""Low"")"
    Worksheets("Data").Range("A3").Formula = "=[secret.xlsx]Sheet1!A1"
    Worksheets("Data").Range("A4").Formula = "=HYPERLINK(""https://example.com"",""go"")"
    Worksheets("Data").Range("A5").Formula = "=IF(A1=""password=123"",1,0)"
    AddIns("Analysis ToolPak").Installed = False
    AddIns("Analysis ToolPak").Installed = True
    MsgBox "Failed: " & Err.Description
    MsgBox "Err: " + Error
End Sub"#,
    )
    .unwrap();
    let desc = &procs[0].description;
    assert!(
        desc.contains(
            r#"with formula =IF(RC[1]<>"",IF(LEFT(RC[1],1)>"9",VLOOKUP(LEFT(RC[1],1),R10C88:R15C89,2)&MID(RC[1],2,50),RC[1]),"")"#
        ),
        "{desc}"
    );
    assert!(
        desc.contains(r#"with formula =IF(B2>100,"High","Low")"#),
        "{desc}"
    );
    assert!(!desc.contains("secret.xlsx"), "{desc}");
    assert!(!desc.contains("example.com"), "{desc}");
    assert!(!desc.contains("password"), "{desc}");
    assert!(
        desc.contains("disables add-in “Analysis ToolPak”"),
        "{desc}"
    );
    assert!(desc.contains("enables add-in “Analysis ToolPak”"), "{desc}");
    assert!(
        desc.contains("shows a message “Failed: ” & the error message"),
        "{desc}"
    );
    assert!(
        desc.contains("shows a message “Err: ” + the error message"),
        "{desc}"
    );
}

#[test]
fn loops_say_what_they_go_through() {
    let read = |loops: &[(&str, &str)]| {
        let code: String = loops.iter().fold(String::new(), |code, (all, _)| {
            code + &format!("For Each one In {all}\nMsgBox one.Name\nNext\n")
        });
        let head = "Sub Walk()\nDim ws As Worksheet, folder As Object, src As Object\nSet ws = Worksheets(\"Plan\")\n";
        let procs = read(&format!("{head}{code}End Sub")).unwrap();
        for (i, (_, told)) in loops.iter().enumerate() {
            let line = format!("• for each {told} (line {}):", 4 + 3 * i);
            assert!(
                procs[0].description.contains(&line),
                "{line} in {}",
                procs[0].description
            );
        }
        assert!(
            !procs[0].description.contains("unresolved"),
            "{}",
            procs[0].description
        );
    };
    read(&[
        ("Worksheets", "sheet one of this workbook"),
        ("ThisWorkbook.Sheets", "sheet one of this workbook"),
        ("ActiveWorkbook.Worksheets", "sheet one of this workbook"),
        ("src.Worksheets", "sheet one of src"),
        ("Workbooks", "open workbook one"),
        ("Application.Workbooks", "open workbook one"),
        ("ActiveSheet.Shapes", "shape one of the active sheet"),
        (
            "Worksheets(\"Plan\").ChartObjects",
            "chart one of sheet Plan",
        ),
        ("ws.PivotTables", "pivot table one of sheet Plan"),
        (
            "ws.ListObjects(\"Orders\").ListRows",
            "table row one of table Orders on Plan",
        ),
        ("ws.Hyperlinks", "link one of sheet Plan"),
        ("ws.Rows", "row one of sheet Plan"),
        ("ws.Range(\"B2:C9\").Areas", "area one of Plan!B2:C9"),
        ("Selection.Areas", "area one of the selection"),
        ("ThisWorkbook.Names", "defined name one of this workbook"),
        ("folder.Files", "file one of folder"),
        ("folder.SubFolders", "folder one of folder"),
        ("chart.SeriesCollection", "data series one of chart"),
    ]);
}

#[test]
fn a_loop_variable_that_was_a_cell_can_become_something_else() {
    let procs = read(
        r#"Sub Mix()
For Each it In Worksheets("Plan").Range("A2:A9")
it.Value = 0
Next
For Each it In Worksheets("Plan").Shapes
it.Rotation = 0
Next
For Each it In Worksheets("Plan").Range("B2:B9").SpecialCells(xlCellTypeBlanks)
MsgBox it.Address
Next
End Sub"#,
    )
    .unwrap();
    let text = &procs[0].description;
    for phrase in [
        "• for each cell it of Plan!A2:A9 (line 2):\n  • writes 0 to it (line 3)",
        "• for each shape it of sheet Plan (line 5):\n  • sets it.Rotation to 0 (line 6)",
        "• for each it in SpecialCells(xlCellTypeBlanks) of Plan!B2:B9 (line 8):",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
}

#[test]
fn errors_of_the_macro_itself_and_built_names_of_sheets_are_told() {
    let procs = read(
        r#"Sub Check()
Dim ws As Worksheet, prices() As Double
Const TOO_LATE = "The month is closed"
If n > 9 Then ReDim prices(n)
If n > 9 Then ReDim Preserve prices(n + 1)
If n > 9 Then Erase prices
If n = 0 Then Err.Raise 513, "Check", "No price for " & item
If n = 1 Then Err.Raise Number:=514, Description:=TOO_LATE
If n = 2 Then Err.Raise 5
If n = 3 Then Err.Raise Err.Number, Err.Source, Err.Description
If n = 4 Then Err.Raise 515, , "The password is LEAK-7"
Set ws = Worksheets("Raw")
ws.Name = "Week " & Format(Date, "ww")
Worksheets.Add.Name = "Copy of " & n
End Sub"#,
    )
    .unwrap();
    let text = &procs[0].description;
    for phrase in [
        "• if n is 0, raises the error “No price for ” & item (line 7)",
        "• if n is 1, raises the error “The month is closed” (line 8)",
        "• if n is 2, raises an error (line 9)",
        "• if n is 3, passes the error on (line 10)",
        "• if n is 4, raises an error (line 11)",
        "• renames sheet Raw to “Week ” & Format(today's date, “ww”) (line 13)",
        "• adds a sheet named “Copy of ” & n (line 14)",
        "\nLine 11 has unresolved actions or runtime values.",
    ] {
        assert!(text.contains(phrase), "{phrase} in {text}");
    }
    assert!(!text.contains("LEAK"), "{text}");
}
