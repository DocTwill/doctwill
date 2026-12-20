//! A small independent executable model of generated programs. No Office
//! automation: interpret the generator's own operations, never parse user code.
use super::*;
use std::collections::HashMap;
struct Dice(u64);
impl Dice {
    fn pick(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 as usize) % n
    }
}

#[derive(Clone, Copy)]
enum Op {
    EachSheet,
    EachCell,
    SheetAdd,
    AddAfter,
    CopyAfter,
    MoveOut,
    Delete,
    WithOpen,
    Find,
    Unknown,
    UnknownArg,
    UnknownSet,
    Pin,
    Step,
    Select,
    Move,
    Activate,
    Open,
    Add,
    Close,
    Copy,
    Home,
    Quiet,
    Pass,
    ByRef,
    Jump,
    WriteAlias,
    WriteCell,
    WriteSheet,
    WriteBook,
    BeginWith,
    InnerWith,
    WriteWith,
    EndWith,
    If,
    Case,
    Else,
    End,
    For,
    Do,
    Next,
}
use Op::*;

fn fragment(d: &mut Dice, out: &mut Vec<Op>, depth: usize) {
    let n = 3 + d.pick(5);
    for _ in 0..n {
        if d.pick(4) == 0 {
            let op = [
                SheetAdd, AddAfter, CopyAfter, MoveOut, Delete, WithOpen, Find, Unknown,
                UnknownArg, UnknownSet,
            ][d.pick(10)];
            out.push(op);
            if matches!(op, WithOpen) {
                out.push(EndWith);
            }
            continue;
        }
        let i = d.pick(if depth == 0 { 17 } else { 21 });
        match i {
            0..=15 => out.push(
                [
                    Pin, Step, Select, Move, Activate, Open, Add, Close, Copy, Home, Quiet, Pass,
                    ByRef, WriteAlias, WriteCell, WriteSheet,
                ][i],
            ),
            16 if d.pick(2) == 0 => out.extend([EachSheet, EachCell, Next]),
            16 => out.extend([BeginWith, InnerWith, WriteWith, EndWith, EndWith]),
            17 | 18 => {
                out.push(if i == 17 { If } else { Case });
                fragment(d, out, depth - 1);
                out.push(Else);
                fragment(d, out, depth - 1);
                out.push(End);
            }
            _ => {
                out.push(if i == 19 { For } else { Do });
                fragment(d, out, depth - 1);
                out.push(Next);
            }
        }
    }
}
fn emit(ops: &[Op]) -> String {
    let mut text = "Sub Perform()\nDim c, w\n".to_owned();
    let mut stack = Vec::new();
    for op in ops {
        let line = match op {
            EachSheet => {
                stack.push(*op);
                "For Each ws In ThisWorkbook.Worksheets"
            }
            EachCell => "ws.Range(\"A7\").Value = 3",
            SheetAdd => r#"Sheets.Add.Name = "Added""#,
            AddAfter => r#"Set sh = Worksheets.Add(After:=Sheets("Alpha"))"#,
            CopyAfter => r#"Sheets("Beta").Copy After:=Sheets("Alpha")"#,
            MoveOut => r#"Sheets("Beta").Move"#,
            Delete => "ActiveSheet.Delete",
            WithOpen => r#"With Workbooks.Open("other.xlsx")"#,
            Find => r#"Cells.Find(What:="go").Activate"#,
            Unknown => "Unknown.Move",
            UnknownArg => "x = Other.Add(2)",
            UnknownSet => "Set thing = Dummy.Show()",
            Pin => "Set c = Range(\"A1\")",
            Step => "Set c = c.Offset(1,0)",
            Select => "Range(\"A2\").Select",
            Move => "ActiveCell.Offset(1,0).Select",
            Activate => "Sheets(\"Beta\").Activate",
            Open => "Set w = Workbooks.Open(\"sales.xlsx\")",
            Add => "Workbooks.Add",
            Close => "ActiveWorkbook.Close False",
            Copy => "Sheets(\"Alpha\").Copy",
            Home => "ThisWorkbook.Activate",
            Quiet => "Quiet",
            Pass => "Call Inspect(c)",
            ByRef => "Advance c",
            Jump => "GoTo Done",
            WriteAlias => "c.Value = 9",
            WriteCell => "ActiveCell.Value = 7",
            WriteSheet => "Range(\"A3\") = 3",
            WriteBook => "w.Sheets(\"Alpha\").Range(\"A4\") = 4",
            BeginWith => "With ThisWorkbook.Sheets(\"Alpha\")",
            InnerWith => "With .Range(\"A6\")",
            WriteWith => ".Value = 5",
            EndWith => "End With",
            If => {
                stack.push(*op);
                "If flag Then"
            }
            Case => {
                stack.push(*op);
                "Select Case flag: Case 1"
            }
            Else => {
                if matches!(stack.last(), Some(Case)) {
                    "Case Else"
                } else {
                    "Else"
                }
            }
            End => {
                if matches!(stack.pop(), Some(Case)) {
                    "End Select"
                } else {
                    "End If"
                }
            }
            For => {
                stack.push(*op);
                if stack.len() == 1 {
                    "For i=1 To 3"
                } else {
                    "For j=1 To 3"
                }
            }
            Do => {
                stack.push(*op);
                "Do While flag"
            }
            Next => {
                if matches!(stack.pop(), Some(For | EachSheet)) {
                    "Next"
                } else {
                    "Loop"
                }
            }
        };
        text.push_str(line);
        text.push('\n');
    }
    text.push_str("Done:\nRange(\"A9\") = 9\nEnd Sub\nPrivate Sub Advance(ByRef c)\nSet c = c.Offset(1,0)\nEnd Sub\nPrivate Sub Quiet()\nDebug.Print 3\nEnd Sub\nPrivate Sub Inspect(ByVal c)\nDebug.Print c\nEnd Sub");
    text
}

#[derive(Clone, Copy, Debug)]
struct Point {
    book: &'static str,
    sheet: &'static str,
    row: usize,
}
impl Point {
    fn agrees(self, statement: &str) -> bool {
        let place = statement
            .strip_prefix("writes ")
            .and_then(|rest| Some(rest.split_once(" to ")?.1))
            .or_else(|| statement.strip_prefix("writes to "))
            .unwrap();
        let (area, book) = place.split_once(" in ").unwrap_or((place, "this workbook"));
        let (sheet, address) = area.split_once('!').unwrap_or(("", area));
        (book == "the active workbook" || book == self.book)
            && (sheet.is_empty() || sheet == self.sheet)
            && (address.starts_with("the ") || address == format!("A{}", self.row))
    }
}

/// Simulate only the state relevant to the asserted coordinates. A newly
/// activated workbook or sheet starts with a different arbitrary selected cell.
fn simulate(ops: &[Op], d: &mut Dice, claims: &HashMap<usize, &str>) -> Option<usize> {
    let home = Point {
        book: "this workbook",
        sheet: "Alpha",
        row: 12,
    };
    let mut cursor = home;
    let mut alias = home;
    let mut workbook = None;
    let mut enabled = true;
    let mut branches = vec![];
    let mut loops = vec![];
    let mut i = 0;
    while i < ops.len() {
        let mut write = None;
        match ops[i] {
            If | Case => {
                branches.push(enabled);
                enabled &= d.pick(2) == 1
            }
            Else => enabled = *branches.last().unwrap() && !enabled,
            End => enabled = branches.pop().unwrap(),
            For | Do | EachSheet => loops.push((i, 3)),
            EachCell if enabled => {
                if claims
                    .get(&(i + 3))
                    .is_none_or(|s| !s.contains("A7 of each worksheet of this workbook"))
                {
                    return Some(i + 3);
                }
            }
            EachCell => (),
            Next => {
                let (start, left) = loops.pop().unwrap();
                if left > 1 {
                    loops.push((start, left - 1));
                    i = start;
                }
            }
            _ if !enabled => (),
            SheetAdd => {
                cursor = Point {
                    sheet: "Added",
                    row: 1,
                    ..cursor
                }
            }
            AddAfter | CopyAfter | Delete => {
                cursor = Point {
                    sheet: "Other",
                    row: 11,
                    ..cursor
                }
            }
            MoveOut => {
                cursor = Point {
                    book: "the new workbook",
                    sheet: "Beta",
                    row: 12,
                }
            }
            WithOpen => {
                cursor = Point {
                    book: "workbook other.xlsx",
                    ..home
                }
            }
            Find => cursor.row = 23,
            Unknown | UnknownArg | UnknownSet => {
                cursor = Point {
                    book: "different workbook",
                    sheet: "Other",
                    row: 17,
                }
            }
            Pin => alias = Point { row: 1, ..cursor },
            Step | ByRef => alias.row += 1,
            Select => cursor.row = 2,
            Move => cursor.row += 1,
            Activate => {
                cursor.sheet = "Beta";
                cursor.row = 11
            }
            Open => {
                cursor = Point {
                    book: "workbook sales.xlsx",
                    ..home
                };
                workbook = Some(cursor)
            }
            Close => {
                if cursor.book == "this workbook" {
                    return None;
                }
                cursor = home;
                workbook = None;
            }
            Add | Copy => {
                cursor = Point {
                    book: "the new workbook",
                    ..home
                }
            }
            Home => cursor = home,
            Quiet | Pass | BeginWith | InnerWith | EndWith => (),
            Jump => break,
            WriteAlias => write = Some(alias),
            WriteCell => write = Some(cursor),
            WriteSheet => write = Some(Point { row: 3, ..cursor }),
            WriteBook => write = workbook.map(|p| Point { row: 4, ..p }),
            WriteWith => write = Some(Point { row: 6, ..home }),
        }
        if let Some(p) = write
            && let Some(text) = claims.get(&(i + 3))
            && !p.agrees(text)
        {
            return Some(i + 3);
        }
        i += 1;
    }
    let line = ops.len() + 4;
    if let Some(text) = claims.get(&line)
        && !(Point { row: 9, ..cursor }).agrees(text)
    {
        return Some(line);
    }
    None
}

#[test]
fn named_locations_agree_with_every_visit() {
    let mut d = Dice(20261217);
    let mut failed = 0;
    let mut checked = 0;
    for _ in 0..300 {
        let mut ops = vec![Pin, Select];
        fragment(&mut d, &mut ops, 2);
        ops.extend([WriteAlias, WriteCell, WriteSheet, WriteBook]);
        if d.pick(2) == 0 {
            ops.extend([Jump, Activate])
        }
        let code = emit(&ops);
        let module = project::Module {
            name: "Generated".into(),
            code: code.clone(),
            standard: true,
            form: false,
        };
        let (items, _) = analysis::procedures(&[module], &Context::default(), MAX_PART).unwrap();
        let texts: Vec<_> = items[0]
            .steps
            .iter()
            .filter(|s| s.action == "write")
            .map(|s| (s.line, places::named(&s.text, &mut |_, _, _| None)))
            .collect();
        let claims: HashMap<_, _> = texts.iter().map(|(n, s)| (*n, s.as_str())).collect();
        checked += claims.len();
        let mut choices = Dice(d.0);
        if let Some(line) = (0..4).find_map(|_| simulate(&ops, &mut choices, &claims)) {
            failed += 1;
            if failed <= 3 {
                eprintln!(
                    "line {line}: {}\n{code}",
                    claims.get(&line).unwrap_or(&"missing")
                );
            }
        }
    }
    eprintln!("{checked} claims, {failed} failing programs");
    assert!(checked > 300);
    assert_eq!(failed, 0);
}
