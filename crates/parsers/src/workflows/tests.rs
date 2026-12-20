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
        "writes to 報告!A2",
        "reads 資料!B3",
        "copies 報告!B2:C4",
        "result at 報告!C8",
        "data rows of table Ventas on 報告",
        "prints sheet 報告",
        "writes to First!C3",
        "sorts First!A1",
        "named range Amount on Sales",
        "if this branch is taken, calls RunJob",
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
        "not resolved",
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
    assert!(text.contains("if the condition holds during the loop, prints sheet ForEach"));
    for bad in [
        "Initial!",
        "Changed!",
        "X1",
        "After!B1",
        "Before!B1",
        "Secret",
        "D3",
        "writes to",
    ] {
        assert!(!text.contains(bad), "{bad} in {text}");
    }
    assert!(p[0].dynamic_lines.contains(&4));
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
        "writes to New!B1 in the new workbook",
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
    for wrong in ["B1", "C3", "Two!A5", "Three!A6"] {
        assert!(!text.contains(wrong), "{wrong} in {text}")
    }
    assert!(!p[0].dynamic_lines.contains(&20));
    assert!(
        p[0].steps
            .iter()
            .any(|s| s.text.contains("done") && s.condition.is_empty())
    );
    assert!(text.contains("for each iteration"));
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
        "AZ12 with value “Approved”",
        "=SUM(A1:A9)",
        "field 2 for “Open”",
        "C4 with value “7”",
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
        "Lines 6, 7 have unresolved actions or runtime values.",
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
    assert!(!p.description.contains("Unconfirmed"));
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
    assert!(
        text.contains("clears the contents of 2!C3 (line 5)"),
        "{text}"
    );
    assert!(
        text.contains("Lines 2, 4, 6 have unresolved actions or runtime values."),
        "{text}"
    );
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
        for wrong in ["Old!A1", "Old!B2"] {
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
        "Orders!H1 with value “Done”",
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
        "column B of sheet Entries, below the last filled row",
        "column C of sheet Entries, in a row found at run time",
        "row 9 of sheet Entries, in a column found at run time",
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
        "column A of sheet Entries, below the last filled row",
        "column B of sheet Entries, in a row found at run time",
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
    assert!(!text.contains("recipient") && !text.contains("private subject"));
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
