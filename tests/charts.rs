//! Charts in XLSX, PPTX and DOCX packages that are built part by part.
use doctwill::{Document, Kind, Loader, Room, Source, Style, Titles, passages, table_pieces};
use std::{
    fmt::Display,
    io::{Cursor, Write},
    time::{Duration, Instant},
};
use zip::{ZipWriter, write::SimpleFileOptions};

const NAMES: &str = "xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" \
    xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
    xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
    xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" \
    xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
    xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
    xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" \
    xmlns:cx=\"http://schemas.microsoft.com/office/drawing/2014/chartex\" \
    xmlns:c15=\"http://schemas.microsoft.com/office/drawing/2012/chart\"";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const EXTENDED: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";

/// The parts of a package by name, which a test may change before it is read.
struct Package(Vec<(String, String)>);

impl Package {
    fn new(parts: &[(&str, String)]) -> Self {
        let mut all = Self(Vec::new());
        for (name, text) in parts {
            all.add(name, text.clone());
        }
        all
    }

    fn add(&mut self, name: &str, text: String) {
        self.0.push((name.into(), text));
    }

    /// Replace text that must be there, so that a test cannot miss its subject.
    fn edit(mut self, name: &str, from: &str, to: &str) -> Self {
        let part = self.0.iter_mut().find(|(n, _)| n == name).unwrap();
        assert!(part.1.contains(from), "{from} is not in {}", part.1);
        part.1 = part.1.replace(from, to);
        self
    }

    fn load(self, name: &str) -> Document {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in self.0 {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let mut loader = Loader::default();
        loader.options.include_table_cells = true;
        loader.load_bytes(name, bytes).unwrap()
    }
}

/// Relationships `rId1`, `rId2`, … of the given kinds and targets.
fn rels(links: &[(&str, impl Display)]) -> String {
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut text = String::from(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for (n, (kind, target)) in links.iter().enumerate() {
        let space = match *kind {
            "chartEx" => "http://schemas.microsoft.com/office/2014/relationships",
            _ => office,
        };
        text += &format!(
            "<Relationship Id=\"rId{}\" Type=\"{space}/{kind}\" Target=\"{target}\"/>",
            n + 1
        );
    }
    text + "</Relationships>"
}

fn types(overrides: &[(impl Display, &str)]) -> String {
    let mut text = String::from(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>",
    );
    for (name, kind) in overrides {
        let space = match *kind {
            "chartex+xml" => "application/vnd.ms-office.",
            _ => "application/vnd.openxmlformats-officedocument.",
        };
        text += &format!("<Override PartName=\"/{name}\" ContentType=\"{space}{kind}\"/>");
    }
    text + "</Types>"
}

/// A drawing frame that refers to a chart. `uri` tells the two chart families apart.
fn graphic(uri: &str, id: usize) -> String {
    let prefix = if uri == EXTENDED { "cx" } else { "c" };
    format!(
        "<a:graphic><a:graphicData uri=\"{uri}\"><{prefix}:chart r:id=\"rId{id}\"/>\
         </a:graphicData></a:graphic>"
    )
}

/// A workbook with the visible sheets `Data` and `Plan B`. The charts stand on
/// `Data`, the last one highest.
fn workbook(charts: &[String]) -> Package {
    let sheet = |cell: &str, rest: &str| {
        format!(
            "<worksheet xmlns=\"{MAIN}\" {NAMES}><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\">\
             <is><t>{cell}</t></is></c></row></sheetData>{rest}</worksheet>"
        )
    };
    let mut anchors = String::new();
    let mut targets = Vec::new();
    for n in 1..=charts.len() {
        let top = 20 * (charts.len() - n) + 2;
        anchors += &format!(
            "<xdr:twoCellAnchor><xdr:from><xdr:col>2</xdr:col><xdr:row>{top}</xdr:row></xdr:from>\
             <xdr:to><xdr:col>9</xdr:col><xdr:row>{}</xdr:row></xdr:to>\
             <xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{n}\" name=\"Chart {n}\"/>\
             </xdr:nvGraphicFramePr>{}</xdr:graphicFrame></xdr:twoCellAnchor>",
            top + 15,
            graphic(CHART, n)
        );
        targets.push(format!("../charts/chart{n}.xml"));
    }
    let links: Vec<_> = targets.iter().map(|t| ("chart", t.as_str())).collect();
    let mut package = Package::new(&[
        (
            "[Content_Types].xml",
            types(&[("xl/workbook.xml", "spreadsheetml.sheet.main+xml")]),
        ),
        (
            "_rels/.rels",
            rels(&[("officeDocument", "xl/workbook.xml")]),
        ),
        (
            "xl/workbook.xml",
            format!(
                "<workbook xmlns=\"{MAIN}\" {NAMES}><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/>\
                 <sheet name=\"Plan B\" sheetId=\"2\" r:id=\"rId2\"/></sheets></workbook>"
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            rels(&[
                ("worksheet", "worksheets/sheet1.xml"),
                ("worksheet", "worksheets/sheet2.xml"),
            ]),
        ),
        (
            "xl/worksheets/sheet1.xml",
            sheet("first cell", "<drawing r:id=\"rId1\"/>"),
        ),
        ("xl/worksheets/sheet2.xml", sheet("second cell", "")),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            rels(&[("drawing", "../drawings/drawing1.xml")]),
        ),
        (
            "xl/drawings/drawing1.xml",
            format!("<xdr:wsDr {NAMES}>{anchors}</xdr:wsDr>"),
        ),
        ("xl/drawings/_rels/drawing1.xml.rels", rels(&links)),
    ]);
    for (n, chart) in charts.iter().enumerate() {
        package.add(&format!("xl/charts/chart{}.xml", n + 1), chart.clone());
    }
    package
}

fn space(chart: &str) -> String {
    format!("<c:chartSpace {NAMES}><c:chart>{chart}</c:chart></c:chartSpace>")
}

fn title(text: &str) -> String {
    format!(
        "<c:title><c:tx><c:rich><a:p><a:r><a:t>{text}</a:t></a:r></a:p></c:rich></c:tx></c:title>"
    )
}

/// A reference with cached points. `-` stands for a point that the cache leaves out.
fn cached(owner: &str, range: &str, format: &str, points: &[&str]) -> String {
    let kind = if format.is_empty() { "str" } else { "num" };
    let code = match format {
        "" => String::new(),
        _ => format!("<c:formatCode>{format}</c:formatCode>"),
    };
    let points: String = points
        .iter()
        .enumerate()
        .filter(|(_, v)| **v != "-")
        .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
        .collect();
    format!(
        "<c:{owner}><c:{kind}Ref><c:f>{range}</c:f><c:{kind}Cache>{code}{points}</c:{kind}Cache>\
         </c:{kind}Ref></c:{owner}>"
    )
}

fn series(name: &str, parts: &[String]) -> String {
    let name = cached("tx", "Data!$B$1", "", &[name]);
    format!("<c:ser>{name}{}</c:ser>", parts.concat())
}

fn axis(kind: &str, id: u32, position: &str, rest: &str) -> String {
    format!("<c:{kind}><c:axId val=\"{id}\"/><c:axPos val=\"{position}\"/>{rest}</c:{kind}>")
}

fn simple_series() -> String {
    let parts = [
        cached("cat", "Data!$A$2:$A$3", "", &["North", "South"]),
        cached("val", "Data!$B$2:$B$3", "General", &["12.5", "7"]),
    ];
    series("Output", &parts)
}

/// A column chart with one series of two points and the given title.
fn simple(name: &str) -> String {
    space(&format!(
        "{}<c:plotArea><c:barChart><c:barDir val=\"col\"/>{}</c:barChart></c:plotArea>",
        title(name),
        simple_series()
    ))
}

fn text_of(doc: &Document, kind: Kind) -> Vec<&str> {
    let blocks = doc.blocks.iter().filter(|b| b.kind == kind);
    blocks.map(|b| doc.block_text(b).unwrap()).collect()
}

#[test]
fn a_sheet_chart_binds_series_category_and_value() {
    let quarters = cached("cat", "Data!$A$2:$A$5", "", &["Q1", "Q2", "Q3", "Q4"]);
    let label = "<c:dLbls><c:showVal val=\"1\"/></c:dLbls>".to_owned();
    let chart = space(&format!(
        "{}<c:plotArea><c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{}\
         <c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart><c:lineChart>{}\
         <c:axId val=\"1\"/><c:axId val=\"3\"/></c:lineChart>{}{}{}</c:plotArea>",
        title("Sales &amp; margin *"),
        series(
            "Revenue",
            &[
                quarters.clone(),
                cached(
                    "val",
                    "Data!$B$2:$B$5",
                    "General",
                    &["10", "-", "30.5", "41.200000000000003"]
                ),
            ]
        ),
        series(
            "Margin",
            &[
                label,
                quarters,
                cached(
                    "val",
                    "Data!$C$2:$C$5",
                    "0.0%",
                    &["0.1234", "0.2", "-", "0.31"]
                ),
            ]
        ),
        axis("catAx", 1, "b", &title("Quarter")),
        axis("valAx", 2, "l", &title("USD million")),
        // The title of a removed axis is not part of the drawing.
        axis(
            "valAx",
            3,
            "r",
            &format!("<c:delete val=\"1\"/>{}", title("Removed"))
        ),
    ));
    let doc = workbook(&[chart]).load("combo.xlsx");
    let expected = "## Column and line chart: Sales & margin \\*\n\n\
        Chart 1, Data!C3:J18. Value axis of Revenue: USD million. Categories: Data!$A$2:$A$5. \
        Values: Revenue Data!$B$2:$B$5; Margin Data!$C$2:$C$5.\n\n\
        | Quarter | Revenue | Margin |\n\
        | --- | --- | --- |\n\
        | Q1 | 10 | 12.3% |\n\
        | Q2 |  | 20.0% |\n\
        | Q3 | 30.5 |  |\n\
        | Q4 | 41.2 | 31.0% |\n\n# Plan B";
    assert!(doc.content.contains(expected), "{}", doc.content);
    let source = Source::Sheet {
        sheet: "Data".into(),
        row: Some(3),
    };
    let table = &doc.tables[1];
    assert_eq!((table.rows, table.columns, &table.source), (5, 3, &source));
    assert_eq!(table.headers, ["Quarter", "Revenue", "Margin"]);
    assert!(table.range.is_none() && table.parent_cell.is_none());
    let cell = |row, column| {
        let mut cells = table.cells.iter().flatten();
        cells
            .find(|c| (c.row, c.column) == (row, column))
            .map(|c| (&*c.text, c.value.as_deref()))
    };
    assert_eq!((cell(5, 2), cell(3, 2)), (Some(("41.2", None)), None));
    assert_eq!(cell(2, 3), Some(("12.3%", Some("0.1234"))));
    let chart = &doc.metadata.fields["charts"][0];
    assert_eq!(chart["kind"], "column, line");
    assert_eq!(chart["title"], "Sales & margin *");
    assert_eq!(chart["tables"][0], 1);
    assert_eq!(chart["source"]["sheet"], "Data");
    assert_eq!(chart["series"][0]["name"], "Revenue");
    assert_eq!(chart["series"][0]["points"], 3);
    assert_eq!(chart["series"][1]["values"], "Data!$C$2:$C$5");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

/// A plot of a combined chart, which names the axes that it is drawn on.
fn plot(kind: &str, series: &[String], along: u32, measure: u32) -> String {
    format!(
        "<c:{kind}>{}<c:axId val=\"{along}\"/><c:axId val=\"{measure}\"/></c:{kind}>",
        series.concat()
    )
}

const REMOVED: &str = "<c:delete val=\"1\"/>";

#[test]
fn each_series_is_bound_to_the_axis_it_is_drawn_along() {
    let values = |range: &str, values: &[&str]| cached("val", range, "General", values);
    let regions = cached("cat", "Data!$A$2:$A$3", "", &["North", "South"]);
    let sides = cached("cat", "Data!$D$2:$D$3", "", &["East", "West"]);
    let columns = [series(
        "A",
        &[regions, values("Data!$B$2:$B$3", &["1", "2"])],
    )];
    // The second line has no categories of its own.
    let lines = [
        series("B", &[sides.clone(), values("Data!$C$2:$C$3", &["3", "4"])]),
        series("C", &[values("Data!$G$2:$G$3", &["5", "6"])]),
    ];
    let chart = |removed: &str| {
        let parts = [
            plot("barChart", &columns, 1, 2),
            plot("lineChart", &lines, 3, 4),
            // A plot without series is not drawn.
            plot("areaChart", &[], 1, 2),
            axis("catAx", 3, "t", &(removed.to_owned() + &title("Side"))),
            axis("valAx", 4, "r", &title("Share")),
            axis("catAx", 1, "b", &title("Region")),
            axis("valAx", 2, "l", &title("Units")),
        ];
        space(&format!("<c:plotArea>{}</c:plotArea>", parts.concat()))
    };
    let doc = workbook(&[chart("")]).load("sides.xlsx");
    let expected = "## Column and line chart\n\nChart 1, Data!C3:J18. Value axis of A: Units. \
        Value axis of B, C: Share. Values: A Data!$B$2:$B$3 by Data!$A$2:$A$3; \
        B Data!$C$2:$C$3 by Data!$D$2:$D$3; C Data!$G$2:$G$3.\n\n\
        | Region | A |\n| --- | --- |\n| North | 1 |\n| South | 2 |\n\n\
        | Side | B | C |\n| --- | --- | --- |\n| East | 3 | 5 |\n| West | 4 | 6 |";
    assert!(doc.content.contains(expected), "{}", doc.content);
    // Without an axis of their own, the lines run along that of the columns.
    let doc = workbook(&[chart(REMOVED).replace(&sides, "")]).load("shared.xlsx");
    let expected = "| Region | A | B | C |\n| --- | --- | --- | --- |\n\
        | North | 1 | 3 | 5 |\n| South | 2 | 4 | 6 |";
    assert!(doc.content.contains(expected), "{}", doc.content);
    // Categories along another axis say nothing about points that have none.
    let doc = workbook(&[chart("").replace(&sides, "")]).load("numbered.xlsx");
    let expected = "| Region | A |\n| --- | --- |\n| North | 1 |\n| South | 2 |\n\n\
        | Point | B | C |\n| --- | --- | --- |\n| 1 | 3 | 5 |\n| 2 | 4 | 6 |";
    assert!(doc.content.contains(expected), "{}", doc.content);
}

#[test]
fn points_are_read_on_the_axes_of_their_plot() {
    let points = |name: &str, x: &[&str], y: &[&str]| {
        let x = cached("xVal", "Data!$E$2:$E$3", "General", x);
        [series(
            name,
            &[x, cached("yVal", "Data!$F$2:$F$3", "General", y)],
        )]
    };
    let load = |parts: &[String]| {
        let chart = space(&format!("<c:plotArea>{}</c:plotArea>", parts.concat()));
        workbook(&[chart]).load("points.xlsx").content
    };
    // Two value axes cannot both name one column. The points keep the precision
    // that the axis rounds away.
    let whole = "<c:numFmt formatCode=\"0\" sourceLinked=\"0\"/>";
    let text = load(&[
        plot(
            "scatterChart",
            &points("Inlet", &["1.25", "2"], &["20", "21"]),
            1,
            2,
        ),
        plot("scatterChart", &points("Pump", &["3"], &["7"]), 3, 4),
        axis("valAx", 1, "b", &(title("Hour") + whole)),
        axis("valAx", 2, "l", &title("Degrees")),
        axis("valAx", 3, "b", REMOVED),
        axis("valAx", 4, "r", &title("Bar")),
    ]);
    for expected in [
        "Value axis of Inlet: Degrees. Value axis of Pump: Bar.",
        "| Series | Hour | Y |\n| --- | --- | --- |\n| Inlet | 1.25 | 20 |\n| Inlet | 2 | 21 |\n| Pump | 3 | 7 |",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    // Some writers put every axis on the same side. The axis of x comes first.
    let text = load(&[
        plot(
            "scatterChart",
            &points("Inlet", &["1", "2"], &["20", "21"]),
            1,
            2,
        ),
        axis("valAx", 1, "l", &title("Hour")),
        axis("valAx", 2, "l", &title("Degrees")),
    ]);
    for expected in [
        "Value axis: Degrees. ",
        "| Hour | Inlet |\n| --- | --- |\n| 1 | 20 |\n| 2 | 21 |",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    // A median over bars is measured as they are. Over columns, it is no category.
    for (category, value, x) in [("l", "b", "Price"), ("b", "l", "X")] {
        let text = load(&[
            plot("barChart", &[simple_series()], 1, 2),
            plot("scatterChart", &points("Median", &["9.5"], &["0"]), 3, 4),
            axis("catAx", 1, category, &title("Region")),
            axis("valAx", 2, value, &title("Price")),
            axis("valAx", 3, "b", REMOVED),
            axis("valAx", 4, "r", REMOVED),
        ]);
        let expected = format!("| {x} | Median |\n| --- | --- |\n| 9.5 | 0 |");
        assert!(text.contains(&expected), "{text}");
    }
}

#[test]
fn dates_read_as_on_the_axis_until_that_would_merge_points() {
    let chart = |format: &str, dates: &[&str], rest: &str| {
        let values: Vec<_> = (1..=dates.len()).map(|n| n.to_string()).collect();
        let values: Vec<_> = values.iter().map(String::as_str).collect();
        let parts = [
            cached("cat", "Data!$A$2:$A$4", "m/d/yyyy", dates),
            cached("val", "Data!$B$2:$B$4", "General", &values),
        ];
        let format = format!("<c:numFmt formatCode=\"{format}\" sourceLinked=\"0\"/>");
        space(&format!(
            "<c:plotArea><c:lineChart>{}<c:axId val=\"1\"/></c:lineChart>{}</c:plotArea>",
            series("Price", &parts),
            axis("dateAx", 1, "b", &format)
        ))
        .replace("<c:chart>", &format!("{rest}<c:chart>"))
    };
    let months = ["45292", "45323", "45352"];
    let weeks = ["45292", "45299", "45306"];
    let first = |chart| {
        let doc = workbook(&[chart]).load("dates.xlsx");
        let cells = doc.tables[1].cells.as_ref().unwrap();
        let labels = cells
            .iter()
            .filter(|c| c.column == 1)
            .map(|c| c.text.clone());
        labels.skip(1).collect::<Vec<_>>()
    };
    assert_eq!(
        first(chart("mmm\\-yy", &months, "")),
        ["Jan-24", "Feb-24", "Mar-24"]
    );
    assert_eq!(
        first(chart("mmm\\-yy", &weeks, "")),
        ["2024-01-01", "2024-01-08", "2024-01-15"]
    );
    assert_eq!(
        first(chart(
            "yyyy\\-mm\\-dd",
            &["1", "31"],
            "<c:date1904 val=\"1\"/>"
        )),
        ["1904-01-02", "1904-02-01"]
    );
    // A chart that names no date system has that of its workbook.
    let old = "<workbookPr date1904=\"1\"/><sheets>";
    let days = |rest| {
        let chart = chart("yyyy\\-mm\\-dd", &["1", "31"], rest);
        let doc = workbook(&[chart])
            .edit("xl/workbook.xml", "<sheets>", old)
            .load("old.xlsx");
        let start = doc.content.find("| Category |").unwrap();
        doc.content[start..].to_owned()
    };
    assert!(days("").contains("| 1904-01-02 | 1 |\n| 1904-02-01 | 2 |"));
    assert!(days("<c:date1904 val=\"0\"/>").contains("| 1900-01-01 | 1 |\n| 1900-01-31 | 2 |"));
    // A year that is typed as text is no day of 1905.
    let typed = chart("m/d/yyyy", &["2019", "2020"], "")
        .replacen("numRef", "strRef", 2)
        .replacen("numCache", "strCache", 2);
    assert_eq!(first(typed), ["2019", "2020"]);
}

#[test]
fn every_level_of_a_category_has_its_own_column() {
    let level = |points: &[(usize, &str)]| {
        let points = points
            .iter()
            .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"));
        format!("<c:lvl>{}</c:lvl>", points.collect::<String>())
    };
    // The third place has no region, so the region before it must not reach it.
    let levels = [
        level(&[(0, "Oslo"), (1, "Bergen"), (2, "Riga"), (3, "Liepaja")]),
        level(&[(0, "East"), (1, "West"), (3, "Coast")]),
        level(&[(0, "Norway"), (2, "Latvia")]),
    ];
    let parts = [
        format!(
            "<c:cat><c:multiLvlStrRef><c:f>Data!$A$2:$C$5</c:f><c:multiLvlStrCache>{}\
             </c:multiLvlStrCache></c:multiLvlStrRef></c:cat>",
            levels.concat()
        ),
        cached("val", "Data!$D$2:$D$5", "General", &["1", "2", "3", "4"]),
    ];
    let doc = workbook(&[space(&format!(
        "<c:autoTitleDeleted val=\"1\"/><c:plotArea><c:areaChart><c:grouping val=\"stacked\"/>{}\
         </c:areaChart></c:plotArea>",
        series("People", &parts)
    ))])
    .load("levels.xlsx");
    let expected = "## Stacked area chart\n\nChart 1, Data!C3:J18. Categories: Data!$A$2:$C$5. \
        Values: People Data!$D$2:$D$5.\n\n\
        | Category 1 | Category 2 | Category 3 | People |\n| --- | --- | --- | --- |\n\
        | Norway | East | Oslo | 1 |\n| Norway | West | Bergen | 2 |\n\
        | Latvia |  | Riga | 3 |\n| Latvia | Coast | Liepaja | 4 |";
    assert!(doc.content.contains(expected), "{}", doc.content);
}

#[test]
fn points_with_two_numbers_keep_them_in_one_row() {
    let points = |x: &[&str], y: &[&str]| {
        [
            cached("xVal", "Data!$A$2:$A$4", "General", x),
            cached("yVal", "Data!$B$2:$B$4", "General", y),
        ]
    };
    let axes =
        axis("valAx", 1, "b", &title("Longitude")) + &axis("valAx", 2, "l", &title("Latitude"));
    let chart = |plot: &str, series: String| {
        space(&format!(
            "<c:plotArea><c:{plot}>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:{plot}>{axes}</c:plotArea>"
        ))
    };
    let shared = series("A", &points(&["1", "2"], &["5", "6"]))
        + &series("B", &points(&["1", "2"], &["7", "-"]));
    let own =
        series("A", &points(&["1", "2"], &["5", "6"])) + &series("B", &points(&["9"], &["7"]));
    let size = [cached(
        "bubbleSize",
        "Data!$C$2:$C$4",
        "General",
        &["40", "50"],
    )];
    let sized = series(
        "A",
        &[&points(&["1", "2"], &["5", "6"])[..], &size].concat(),
    );
    let doc = workbook(&[
        chart("bubbleChart", sized),
        chart("scatterChart", own),
        chart("scatterChart", shared),
    ])
    .load("points.xlsx");
    for expected in [
        "| Longitude | A | B |\n| --- | --- | --- |\n| 1 | 5 | 7 |\n| 2 | 6 |  |",
        "| Series | Longitude | Latitude |\n| --- | --- | --- |\n| A | 1 | 5 |\n| A | 2 | 6 |\n| B | 9 | 7 |",
        "| Series | Longitude | Latitude | Size |\n| --- | --- | --- | --- |\n| A | 1 | 5 | 40 |\n| A | 2 | 6 | 50 |",
        "Values: A Data!$B$2:$B$4 sized by Data!$C$2:$C$4.",
    ] {
        assert!(doc.content.contains(expected), "{}", doc.content);
    }
    // The drawing lists the charts from the bottom up. The text follows the sheet.
    let place = |text| doc.content.find(text).unwrap();
    assert!(place("Chart 3, Data!C3:J18.") < place("Chart 2, Data!C23:J38."));
    assert!(place("Chart 2, Data!C23:J38.") < place("Chart 1, Data!C43:J58."));
}

#[test]
fn labels_appear_when_they_say_more_than_the_value() {
    let field = |kind: &str| format!("<a:fld type=\"{kind}\"><a:t>[{kind}]</a:t></a:fld>");
    let typed = |i: usize, text: &str| {
        format!(
            "<c:dLbl><c:idx val=\"{i}\"/><c:tx><c:rich><a:p>{text}</a:p></c:rich></c:tx></c:dLbl>"
        )
    };
    let labels = format!(
        "<c:dLbls>{}{}{}<c:dLbl><c:idx val=\"3\"/><c:delete val=\"1\"/></c:dLbl>\
         <c:numFmt formatCode=\"0%\" sourceLinked=\"0\"/><c:showVal val=\"1\"/></c:dLbls>",
        typed(0, "<a:r><a:t>about half</a:t></a:r>"),
        typed(
            1,
            &(field("CELLRANGE") + "<a:r><a:t> of </a:t></a:r>" + &field("VALUE"))
        ),
        // Office computes a percentage while it draws, so only the name is left.
        typed(2, &(field("CATEGORYNAME") + &field("PERCENTAGE"))),
    );
    let cells = "<c:extLst><c:ext><c15:datalabelsRange><c15:f>Data!$D$2:$D$6</c15:f><c15:dlblRangeCache>\
        <c:pt idx=\"1\"><c:v>n=8</c:v></c:pt></c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst>";
    let parts = [
        labels,
        cached("cat", "Data!$A$2:$A$6", "", &["v", "w", "x", "y", "z"]),
        cached(
            "val",
            "Data!$B$2:$B$6",
            "General",
            &["0.51", "0.24", "0.1", "0.1", "0.05"],
        ),
        cells.to_owned(),
    ];
    let pie = space(&format!(
        "<c:plotArea><c:pieChart>{}</c:pieChart></c:plotArea>",
        series("Share", &parts)
    ));
    // A thousands separator is another notation, not more information.
    let same = simple("Same").replace("12.5", "1250").replace(
        "<c:cat>",
        "<c:dLbls><c:numFmt formatCode=\"#,##0\" sourceLinked=\"0\"/><c:showVal val=\"1\"/></c:dLbls><c:cat>",
    );
    // Office computes the label of an axis in millions while it draws.
    let units = "<c:dispUnits><c:builtInUnit val=\"millions\"/></c:dispUnits>";
    let scaled = simple("Scaled")
        .replace("12.5", "12500000")
        .replace(
            "<c:cat>",
            "<c:dLbls><c:numFmt formatCode=\"$0\" sourceLinked=\"0\"/><c:showVal val=\"1\"/></c:dLbls><c:cat>",
        )
        .replace(
            "</c:barChart>",
            &format!("<c:axId val=\"1\"/></c:barChart>{}", axis("valAx", 1, "l", units)),
        );
    // One label takes the format of the cells, the others have their own.
    let linked = simple("Linked").replace("12.5", "0.125").replace("General", "0.000").replace(
        "<c:cat>",
        "<c:dLbls><c:dLbl><c:idx val=\"0\"/><c:numFmt formatCode=\"General\" sourceLinked=\"1\"/>\
         <c:showVal val=\"1\"/></c:dLbl><c:numFmt formatCode=\"0%\" sourceLinked=\"0\"/>\
         <c:showVal val=\"1\"/></c:dLbls><c:cat>",
    );
    let doc = workbook(&[linked]).load("linked.xlsx");
    let expected = "| Category | Output | Output (label) |\n| --- | --- | --- |\n\
        | North | 0.125 | 0.125 |\n| South | 7.000 | 700% |";
    assert!(doc.content.contains(expected), "{}", doc.content);
    // Labels from chosen cells, of which the author removed the second.
    let cells = "<c:extLst><c:ext><c15:showDataLabelsRange val=\"1\"/></c:ext></c:extLst>";
    let range = "<c:extLst><c:ext><c15:datalabelsRange><c15:dlblRangeCache><c:pt idx=\"0\"><c:v>n=8</c:v></c:pt>\
        <c:pt idx=\"1\"><c:v>n=9</c:v></c:pt></c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst>";
    let chosen = simple("Chosen")
        .replace(
            "<c:cat>",
            &format!("<c:dLbls><c:dLbl><c:idx val=\"1\"/>{REMOVED}{cells}</c:dLbl>{cells}</c:dLbls><c:cat>"),
        )
        .replace("</c:ser>", &format!("{range}</c:ser>"));
    let doc = workbook(&[chosen]).load("chosen.xlsx");
    let expected = "| Category | Output | Output (label) |\n| --- | --- | --- |\n\
        | North | 12.5 | n=8 |\n| South | 7 |  |";
    assert!(doc.content.contains(expected), "{}", doc.content);
    // A data table under the plot prints every value.
    let tabled = simple("Tabled")
        .replace("General", "0.0%")
        .replace("</c:plotArea>", "<c:dTable/></c:plotArea>");
    let doc = workbook(&[tabled]).load("tabled.xlsx");
    let expected = "| North | 1250.0% |\n| South | 700.0% |";
    assert!(doc.content.contains(expected), "{}", doc.content);
    let doc = workbook(&[pie, same, scaled]).load("labels.xlsx");
    let expected = "## Pie chart: Share\n\nChart 1, Data!C43:J58. Categories: Data!$A$2:$A$6. \
        Values: Share Data!$B$2:$B$6.\n\n\
        | Category | Share | Share (label) |\n| --- | --- | --- |\n\
        | v | 0.51 | about half |\n| w | 0.24 | n=8 of 24% |\n| x | 0.1 |  |\n| y | 0.1 |  |\n| z | 0.05 | 5% |";
    assert!(doc.content.contains(expected), "{}", doc.content);
    for north in ["1250", "12500000"] {
        let table = format!("| Category | Output |\n| --- | --- |\n| North | {north} |");
        assert!(doc.content.contains(&table), "{}", doc.content);
    }
}

/// The values of a chart with one series, and the numbers behind them.
fn numbers(format: &str, values: &[&str]) -> Vec<(String, Option<String>)> {
    let names: Vec<_> = (0..values.len()).map(|n| format!("N{n}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let parts = [
        cached("cat", "Data!$A$2:$A$9", "", &names),
        cached("val", "Data!$B$2:$B$9", format, values),
    ];
    let chart = space(&format!(
        "<c:plotArea><c:barChart>{}</c:barChart></c:plotArea>",
        series("Output", &parts)
    ));
    let doc = workbook(&[chart]).load("numbers.xlsx");
    let table = doc
        .tables
        .iter()
        .find(|t| t.headers.contains(&"Output".into()));
    let cells = table.unwrap().cells.as_ref().unwrap().iter();
    let cells = cells.filter(|c| c.column == 2 && c.row > 1);
    cells.map(|c| (c.text.clone(), c.value.clone())).collect()
}

#[test]
fn numbers_show_as_in_office_and_keep_what_is_stored() {
    let plain = |format: &str, values: &[&str], shown: &[&str]| {
        let shown: Vec<_> = shown
            .iter()
            .map(|text| ((*text).to_owned(), None))
            .collect();
        assert_eq!(numbers(format, values), shown, "{format}");
    };
    let behind = |format: &str, values: &[&str], shown: &[(&str, &str)]| {
        let own = |&(text, number): &(&str, &str)| {
            let number = Some(number.to_owned()).filter(|number| !number.is_empty());
            (text.to_owned(), number)
        };
        let shown: Vec<_> = shown.iter().map(own).collect();
        assert_eq!(numbers(format, values), shown, "{format}");
    };
    // Fifteen digits, and a text as it is.
    let long = ["4.4000000000000004", "9.6491228070175433E-2", "1E3", "#N/A"];
    plain(
        "General",
        &long,
        &["4.4", "0.0964912280701754", "1000", "#N/A"],
    );
    behind(
        "0.0%",
        &["9.6491228070175433E-2", "0.5", "-0.25"],
        &[
            ("9.6%", "0.0964912280701754"),
            ("50.0%", "0.5"),
            ("-25.0%", "-0.25"),
        ],
    );
    behind(
        "#,##0;(#,##0);\"-\"",
        &["-1234.4", "5000", "0"],
        &[("(1,234)", "-1234.4"), ("5,000", "5000"), ("0", "")],
    );
    behind(
        "h:mm",
        &["6.25E-2", "0.5"],
        &[("1:30", "01:30:00"), ("12:00", "12:00:00")],
    );
    // A format that says much less than the drawing: shares of a few percent without decimals, thousands
    // without a word for it, other words, and years that make one of two days.
    plain("0%", &["0.004", "0.031"], &["0.004", "0.031"]);
    plain("#,##0,", &["1234567", "2000"], &["1234567", "2000"]);
    plain("\"many\"", &["12", "13"], &["12", "13"]);
    plain("yyyy", &["45292", "45323"], &["45292", "45323"]);
    // The German name of General. Read as a format it has a second and two days in it.
    plain("Standard", &["4", "7.5"], &["4", "7.5"]);
}

#[test]
fn literal_values_and_missing_names_need_no_cells() {
    let chart = space(
        "<c:plotArea><c:doughnutChart><c:ser><c:cat><c:strLit><c:pt idx=\"0\"><c:v>yes</c:v></c:pt>\
         <c:pt idx=\"1\"><c:v>no</c:v></c:pt></c:strLit></c:cat><c:val><c:numLit><c:pt idx=\"0\"><c:v>3</c:v></c:pt>\
         <c:pt idx=\"1\"><c:v>4</c:v></c:pt></c:numLit></c:val></c:ser></c:doughnutChart></c:plotArea>",
    );
    let bare = space(
        "<c:plotArea><c:radarChart><c:ser><c:val><c:numLit><c:pt idx=\"1\"><c:v>8</c:v></c:pt></c:numLit></c:val>\
         </c:ser></c:radarChart></c:plotArea>",
    );
    let doc = workbook(&[chart, bare]).load("literal.xlsx");
    for expected in [
        "## Doughnut chart\n\nChart 1, Data!C23:J38.\n\n| Category | Series1 |\n| --- | --- |\n| yes | 3 |\n| no | 4 |",
        "## Radar chart\n\nChart 2, Data!C3:J18.\n\n| Point | Series1 |\n| --- | --- |\n| 2 | 8 |",
    ] {
        assert!(doc.content.contains(expected), "{}", doc.content);
    }
}

#[test]
fn concealed_charts_and_series_stay_out() {
    let hidden_sheet = workbook(&[simple("Secret")]).edit(
        "xl/workbook.xml",
        "name=\"Data\"",
        "name=\"Data\" state=\"hidden\"",
    );
    let hidden_frame = workbook(&[simple("Secret")]).edit(
        "xl/drawings/drawing1.xml",
        "name=\"Chart 1\"",
        "name=\"Chart 1\" hidden=\"1\"",
    );
    let fallback = workbook(&[simple("Secret")])
        .edit(
            "xl/drawings/drawing1.xml",
            "<xdr:graphicFrame>",
            "<mc:Fallback><xdr:graphicFrame>",
        )
        .edit(
            "xl/drawings/drawing1.xml",
            "</xdr:graphicFrame>",
            "</xdr:graphicFrame></mc:Fallback>",
        );
    let hidden_columns = |range: &str| {
        workbook(&[simple("Secret")]).edit(
            "xl/worksheets/sheet1.xml",
            "<sheetData>",
            &format!("<cols><col {range} hidden=\"1\"/></cols><sheetData>"),
        )
    };
    for package in [
        hidden_sheet,
        hidden_frame,
        fallback,
        hidden_columns("min=\"3\" max=\"10\""),
    ] {
        let doc = package.load("concealed.xlsx");
        assert!(doc.content.contains("second cell"), "{}", doc.content);
        assert!(
            !doc.content.contains("Secret") && !doc.content.contains("North"),
            "{}",
            doc.content
        );
        assert!(!doc.metadata.fields.contains_key("charts"));
    }
    // One visible column is enough to see the chart.
    let doc = hidden_columns("min=\"3\" max=\"9\"").load("narrow.xlsx");
    assert!(
        doc.content.contains("## Column chart: Secret"),
        "{}",
        doc.content
    );
    // A frame that ends on the left edge of a column does not cover it.
    let edge = "<xdr:col>9</xdr:col><xdr:colOff>";
    for (offset, shown) in [(0, false), (9_525, true)] {
        let doc = hidden_columns("min=\"3\" max=\"9\"")
            .edit(
                "xl/drawings/drawing1.xml",
                "<xdr:col>9</xdr:col>",
                &format!("{edge}{offset}</xdr:colOff>"),
            )
            .load("edge.xlsx");
        assert_eq!(doc.content.contains("Secret"), shown, "{}", doc.content);
    }
    // A chart that keeps its size when its cells go stays visible.
    let doc = hidden_columns("min=\"3\" max=\"10\"")
        .edit(
            "xl/drawings/drawing1.xml",
            "<xdr:twoCellAnchor>",
            "<xdr:twoCellAnchor editAs=\"oneCell\">",
        )
        .load("fixed.xlsx");
    assert!(
        doc.content.contains("## Column chart: Secret"),
        "{}",
        doc.content
    );
    // A series that the author filtered out is kept in an extension only.
    let filtered = simple("Open").replace(
        "</c:barChart>",
        &format!(
            "<c:extLst><c:ext><c15:filteredBarSeries>{}</c15:filteredBarSeries></c:ext></c:extLst></c:barChart>",
            series("Secret", &[]).replace("c:ser>", "c15:ser>")
        ),
    );
    let doc = workbook(&[filtered]).load("filtered.xlsx");
    assert!(doc.content.contains("## Column chart: Open") && !doc.content.contains("Secret"));
}

#[test]
fn a_chart_without_values_invents_none() {
    let empty = simple("Plan")
        .replace("<c:pt idx=\"0\"><c:v>12.5</c:v></c:pt>", "")
        .replace("<c:v>7</c:v>", "<c:v> </c:v>");
    let nothing = space("<c:plotArea><c:lineChart/></c:plotArea>");
    let doc = workbook(&[empty, nothing]).load("empty.xlsx");
    // The names along its axis show, and the cells beside them stay empty.
    let expected = "## Column chart: Plan\n\nChart 1, Data!C23:J38. \
        The file stores no values for this chart. Categories: Data!$A$2:$A$3. Values: Output Data!$B$2:$B$3.\n\n\
        | Category | Output |\n| --- | --- |\n| North |  |\n| South |  |\n\n# Plan B";
    assert!(doc.content.contains(expected), "{}", doc.content);
    assert_eq!(doc.content.matches("chart").count(), 2);
    assert_eq!(doc.tables.len(), 3);
}

#[test]
fn a_chartsheet_follows_the_worksheets_under_its_own_name() {
    let mut package = workbook(&[simple("Inline")])
        .edit(
            "xl/workbook.xml",
            "<sheets>",
            "<sheets><sheet name=\"Big &amp; tall's\" sheetId=\"7\" r:id=\"rId3\"/>\
             <sheet name=\"Old\" sheetId=\"8\" state=\"hidden\" r:id=\"rId4\"/>",
        )
        .edit(
            "xl/_rels/workbook.xml.rels",
            "</Relationships>",
            "<Relationship Id=\"rId3\" Type=\"x/chartsheet\" Target=\"chartsheets/sheet1.xml\"/>\
             <Relationship Id=\"rId4\" Type=\"x/chartsheet\" Target=\"chartsheets/sheet2.xml\"/></Relationships>",
        );
    for (n, name) in [(1, "Shown"), (2, "Secret")] {
        let frame = format!(
            "<xdr:wsDr {NAMES}><xdr:absoluteAnchor><xdr:graphicFrame>{}</xdr:graphicFrame></xdr:absoluteAnchor></xdr:wsDr>",
            graphic(CHART, 1)
        );
        let drawing = format!("drawing{}.xml", n + 1);
        let chart = format!("chart{}.xml", n + 1);
        package.add(
            &format!("xl/chartsheets/sheet{n}.xml"),
            format!("<chartsheet xmlns=\"{MAIN}\"/>"),
        );
        package.add(
            &format!("xl/chartsheets/_rels/sheet{n}.xml.rels"),
            rels(&[("drawing", &format!("../drawings/{drawing}"))]),
        );
        package.add(&format!("xl/drawings/{drawing}"), frame);
        package.add(
            &format!("xl/drawings/_rels/{drawing}.rels"),
            rels(&[("chart", &format!("../charts/{chart}"))]),
        );
        package.add(&format!("xl/charts/{chart}"), simple(name));
    }
    let doc = package.load("chartsheet.xlsx");
    let end = "# Big & tall's\n\n## Column chart: Shown\n\nChart, 'Big & tall''s'. Categories: Data!$A$2:$A$3. \
        Values: Output Data!$B$2:$B$3.\n\n| Category | Output |\n| --- | --- |\n| North | 12.5 |\n| South | 7 |";
    assert!(doc.content.ends_with(end), "{}", doc.content);
    assert!(!doc.content.contains("Secret") && !doc.content.contains("# Old"));
    assert_eq!(
        doc.metadata.fields["sheet_names"].to_string(),
        "[\"Data\",\"Plan B\",\"Big & tall's\"]"
    );
}

#[test]
fn text_boxes_on_a_chart_follow_its_table() {
    let shape = |state: &str, text: &str| {
        format!(
            "<c:relSizeAnchor><c:sp><c:nvSpPr><c:cNvPr id=\"2\" name=\"Box\" {state}/></c:nvSpPr>\
             <c:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p><a:p/></c:txBody></c:sp></c:relSizeAnchor>"
        )
    };
    let shapes = shape("", "Strike in *May*") + &shape("hidden=\"1\"", "Secret");
    let mut package = workbook(&[simple("Boxes")]);
    package.add(
        "xl/charts/_rels/chart1.xml.rels",
        rels(&[("chartUserShapes", "../drawings/drawing2.xml")]),
    );
    package.add(
        "xl/drawings/drawing2.xml",
        format!("<c:userShapes {NAMES}>{shapes}</c:userShapes>"),
    );
    let doc = package.load("boxes.xlsx");
    let expected = "| South | 7 |\n\nStrike in \\*May\\*\n\n# Plan B";
    assert!(doc.content.contains(expected), "{}", doc.content);
    assert!(!doc.content.contains("Secret"), "{}", doc.content);
}

#[test]
fn a_long_series_keeps_both_ends_and_says_so() {
    let text: Vec<_> = (0..1_502).map(|n| n.to_string()).collect();
    let names: Vec<_> = text.iter().map(|n| format!("day {n}")).collect();
    let chart = |count: usize| {
        let values: Vec<_> = text[..count].iter().map(String::as_str).collect();
        let names: Vec<_> = names[..count].iter().map(String::as_str).collect();
        let parts = [
            cached("cat", "Data!$A$2:$A$1503", "", &names),
            cached("val", "Data!$B$2:$B$1503", "General", &values),
        ];
        space(&format!(
            "<c:plotArea><c:lineChart>{}</c:lineChart></c:plotArea>",
            series("Price", &parts)
        ))
    };
    let doc = workbook(&[chart(1_502)]).load("long.xlsx");
    assert!(doc.content.contains("The table lists 1000 of 1502 points."));
    assert!(
        doc.content
            .contains("| day 499 | 499 |\n| … | … |\n| day 1002 | 1002 |")
    );
    assert!(doc.content.contains("| day 0 | 0 |") && doc.content.contains("| day 1501 | 1501 |"));
    assert!(!doc.content.contains("day 500 ") && !doc.content.contains("day 1001 "));
    assert_eq!(doc.tables[1].rows, 1_002);
    assert_eq!(
        doc.metadata.fields["charts"][0]["series"][0]["points"],
        1_502
    );
    let doc = workbook(&[chart(1_000)]).load("full.xlsx");
    assert!(!doc.content.contains("The table lists") && !doc.content.contains('…'));
    assert_eq!(doc.tables[1].rows, 1_001);
    // Only a category without a value went, so the values have no gap.
    let last = "<c:pt idx=\"1000\"><c:v>1000</c:v></c:pt>";
    let doc = workbook(&[chart(1_001).replace(last, "")]).load("bare.xlsx");
    assert!(doc.content.contains("The table lists 1000 of 1001 points."));
    assert!(!doc.content.contains('…') && !doc.content.contains("day 1000"));
    assert_eq!(doc.tables[1].rows, 1_001);
    let wide = simple("Wide").replace(&simple_series(), &simple_series().repeat(256));
    let doc = workbook(&[wide]).load("wide.xlsx");
    assert!(doc.content.contains("Series left out: 1. "));
    assert_eq!(doc.tables[1].columns, 256);
}

#[test]
fn a_damaged_chart_leaves_the_workbook_readable() {
    let cut = simple("Cut").replace("</c:chartSpace>", "");
    let doc = workbook(&[cut, simple("Whole")]).load("damaged.xlsx");
    assert!(doc.content.contains("first cell") && doc.content.contains("second cell"));
    assert!(doc.content.contains("## Column chart: Whole") && !doc.content.contains("Cut"));
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.starts_with("xl/charts/chart1.xml skipped: ")),
        "{:?}",
        doc.warnings
    );
    // No sheet has a row of this number.
    let doc = workbook(&[simple("Far")])
        .edit(
            "xl/drawings/drawing1.xml",
            "<xdr:row>17</xdr:row>",
            "<xdr:row>4294967295</xdr:row>",
        )
        .load("far.xlsx");
    assert!(
        doc.content.contains("Chart 1, Data!C3. Categories: "),
        "{}",
        doc.content
    );
    let doc = workbook(&[simple("Lost")])
        .edit("xl/drawings/drawing1.xml", "</xdr:wsDr>", "")
        .load("drawing.xlsx");
    assert!(doc.content.contains("second cell") && !doc.content.contains("Lost"));
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.starts_with("Charts on sheet Data skipped: ")),
        "{:?}",
        doc.warnings
    );
}

#[test]
fn names_of_an_author_stay_text() {
    let chart = simple("A *new* plan").replace("Output", "Oil|gas");
    let doc = workbook(&[chart])
        .edit(
            "xl/drawings/drawing1.xml",
            "name=\"Chart 1\"",
            "name=\"*One*\" descr=\"Less&#10;&lt;b&gt;\"",
        )
        .load("names.xlsx");
    let expected = "## Column chart: A \\*new\\* plan\n\n\\*One\\*, Data!C3:J18. Alt text: Less \\<b\\>. \
        Categories: Data!$A$2:$A$3. Values: Oil\\|gas Data!$B$2:$B$3.\n\n| Category | Oil\\|gas |";
    assert!(doc.content.contains(expected), "{}", doc.content);
}

#[test]
fn names_and_formats_cannot_multiply_the_text() {
    let points = 0..2_000;
    let values: Vec<_> = points.clone().map(|n| n.to_string()).collect();
    let values: Vec<_> = values.iter().map(String::as_str).collect();
    let numbers = |owner, format: &str| cached(owner, "Data!$B$2:$B$2001", format, &values);
    let bounded = |name: &str, parts: &[String]| {
        let series = series(name, parts);
        let chart = space(&format!(
            "<c:plotArea><c:lineChart>{series}</c:lineChart></c:plotArea>"
        ));
        let size = chart.len();
        let doc = workbook(&[chart]).load("bounded.xlsx");
        assert_eq!(doc.tables[1].rows, 1_002);
        assert!(
            doc.content.len() < 2 * size,
            "{} of {size}",
            doc.content.len()
        );
    };
    let start = Instant::now();
    // Labels that name a long series twenty times at every point.
    let fields = "<a:fld type=\"SERIESNAME\"><a:t/></a:fld><a:r><a:t>.</a:t></a:r>".repeat(20);
    let labels: String = points
        .map(|i| format!("<c:dLbl><c:idx val=\"{i}\"/><c:tx><c:rich><a:p>{fields}</a:p></c:rich></c:tx></c:dLbl>"))
        .collect();
    let labels = format!("<c:dLbls>{labels}</c:dLbls>");
    bounded(&"n".repeat(50_000), &[labels, numbers("val", "General")]);
    // A number format that adds a long text to every category.
    let format = format!("&quot;{}&quot;0", "x".repeat(900));
    bounded(
        "Price",
        &[numbers("cat", &format), numbers("val", "General")],
    );
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_long_axis_title_stands_in_the_note_only() {
    let plot = |count: usize, name: &str| {
        let series: String = (0..count)
            .map(|n| {
                let category = cached("cat", "Data!$A$2", "", &[&format!("place {n}")]);
                series(
                    &format!("s{n}"),
                    &[category, cached("val", "Data!$B$2", "General", &["1"])],
                )
            })
            .collect();
        let axis = axis("catAx", 1, "b", &title(name));
        space(&format!(
            "<c:plotArea><c:barChart>{series}<c:axId val=\"1\"/></c:barChart>{axis}</c:plotArea>"
        ))
    };
    // The longest title that Excel takes from a cell.
    let long = "量".repeat(255);
    let doc = workbook(&[plot(2, &long)]).load("title.xlsx");
    let table = format!("| {long} | s1 |\n| --- | --- |\n| place 1 | 1 |");
    assert!(doc.content.contains(&table), "{}", doc.content);
    assert!(!doc.content.contains("Category axis"), "{}", doc.content);
    let long = "量".repeat(256);
    let doc = workbook(&[plot(2, &long)]).load("title.xlsx");
    let note = format!("Chart 1, Data!C3:J18. Category axis: {long}. Categories: Data!$A$2. ");
    assert!(doc.content.contains(&note), "{}", doc.content);
    let table = "| Category | s1 |\n| --- | --- |\n| place 1 | 1 |";
    assert!(doc.content.contains(table), "{}", doc.content);
    // However many tables the chart has, the title appears once.
    let doc = workbook(&[plot(255, &long)]).load("titles.xlsx");
    assert_eq!(doc.tables.len(), 257);
    assert_eq!(doc.content.matches(&long).count(), 1);
}

#[test]
fn a_point_without_a_number_of_its_own_is_damage() {
    let bars = |index: &str| {
        let point = format!("<c:pt idx=\"{index}\"><c:v>7</c:v></c:pt>");
        let chart = simple("Far").replace("<c:pt idx=\"1\"><c:v>7</c:v></c:pt>", &point);
        let categories = cached("cat", "Data!$A$2:$A$3", "", &["North", "South"]);
        chart.replace(&categories, "")
    };
    let doc = workbook(&[bars("4294967295")]).load("far.xlsx");
    let expected = "| Point | Output |\n| --- | --- |\n| 1 | 12.5 |\n| 4294967296 | 7 |";
    assert!(doc.content.contains(expected), "{}", doc.content);
    // The format counts in 32 bits. The last of these is the number of the first point.
    for index in ["4294967296", "18446744073709551615", "-1", "", "0"] {
        let doc = workbook(&[bars(index)]).load("lost.xlsx");
        assert!(!doc.content.contains("Far"), "{}", doc.content);
        assert!(
            doc.warnings[0].starts_with("xl/charts/chart1.xml skipped: "),
            "{:?}",
            doc.warnings
        );
        // A document keeps the plain list, which has every value.
        let body = format!("<w:p><w:r>{}</w:r></w:p>", drawing(CHART, 1));
        let doc = word(&body, &[("chart", bars(index))]).load("lost.docx");
        assert_eq!(doc.content, "Title: Far\n\nOutput: 12.5, 7");
        assert_eq!(doc.warnings.len(), 1, "{:?}", doc.warnings);
    }
}

/// The sunburst, with its innermost level first as Office writes it.
fn sunburst() -> String {
    format!(
        "<cx:chartSpace {NAMES}><cx:chartData><cx:data id=\"0\"><cx:strDim type=\"cat\"><cx:f>Sheet1!$A$2:$B$4</cx:f>\
         <cx:lvl ptCount=\"3\"><cx:pt idx=\"0\">Leaf 1</cx:pt><cx:pt idx=\"1\">Leaf 2</cx:pt></cx:lvl>\
         <cx:lvl ptCount=\"3\"><cx:pt idx=\"0\">Branch 1</cx:pt><cx:pt idx=\"1\">Branch 1</cx:pt>\
         <cx:pt idx=\"2\">Branch 2</cx:pt></cx:lvl></cx:strDim><cx:numDim type=\"size\"><cx:f>Sheet1!$C$2:$C$4</cx:f>\
         <cx:lvl ptCount=\"3\" formatCode=\"General\"><cx:pt idx=\"0\">22</cx:pt><cx:pt idx=\"1\">12</cx:pt>\
         <cx:pt idx=\"2\">18</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart>\
         <cx:title><cx:tx><cx:txData><cx:v>Tree</cx:v></cx:txData></cx:tx></cx:title><cx:plotArea><cx:plotAreaRegion>\
         <cx:series layoutId=\"sunburst\"><cx:tx><cx:txData><cx:v>Weight</cx:v></cx:txData></cx:tx><cx:dataId val=\"0\"/></cx:series>\
         <cx:series layoutId=\"sunburst\" hidden=\"1\"><cx:tx><cx:txData><cx:v>Secret</cx:v></cx:txData></cx:tx><cx:dataId val=\"0\"/></cx:series>\
         </cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"
    )
}

const TREE: &str = "| Category 1 | Category 2 | Weight |\n| --- | --- | --- |\n\
    | Branch 1 | Leaf 1 | 22 |\n| Branch 1 | Leaf 2 | 12 |\n| Branch 2 |  | 18 |";

#[test]
fn chart_types_of_2016_read_in_a_sheet() {
    let tree = |chart| {
        workbook(&[chart])
            .edit(
                "xl/drawings/_rels/drawing1.xml.rels",
                "relationships/chart\"",
                "relationships/chartEx\"",
            )
            .edit("xl/drawings/drawing1.xml", CHART, EXTENDED)
            .load("tree.xlsx")
    };
    let doc = tree(sunburst());
    let expected = format!(
        "## Sunburst chart: Tree\n\nChart 1, Data!C3:J18. Categories: Sheet1!$A$2:$B$4. Values: Weight Sheet1!$C$2:$C$4.\n\n{TREE}"
    );
    assert!(doc.content.contains(&expected), "{}", doc.content);
    assert!(!doc.content.contains("Secret"));
    let axis = |state: &str, kind: &str, text: &str| {
        format!(
            "<cx:axis {state}><cx:{kind}/><cx:title><cx:tx><cx:rich><a:p><a:r><a:t>{text}</a:t></a:r></a:p>\
             </cx:rich></cx:tx></cx:title></cx:axis>"
        )
    };
    let axes = axis("", "catScaling", "Species")
        + &axis("", "valScaling", "Height")
        + &axis("hidden=\"1\"", "valScaling", "Secret");
    let columns = sunburst()
        .replace("layoutId=\"sunburst\"", "layoutId=\"clusteredColumn\"")
        .replace("</cx:plotArea>", &format!("{axes}</cx:plotArea>"));
    let doc = tree(columns);
    let expected =
        "## Column chart: Tree\n\nChart 1, Data!C3:J18. Value axis: Height. Categories: ";
    assert!(doc.content.contains(expected), "{}", doc.content);
    let expected = "| Species 1 | Species 2 | Weight |";
    assert!(doc.content.contains(expected), "{}", doc.content);
    assert!(!doc.content.contains("Secret"), "{}", doc.content);
    // Office stores a set of data for each series, so a second claim is a fault.
    let doc = tree(sunburst().replace("hidden=\"1\"", ""));
    assert!(
        doc.content
            .contains("Chart 1, Data!C3:J18. Series left out: 1. Categories")
    );
    assert!(doc.content.contains(TREE) && !doc.content.contains("Secret"));
}

fn drawing(uri: &str, id: usize) -> String {
    format!(
        "<w:drawing><wp:inline><wp:docPr id=\"{id}\" name=\"Chart {id}\"/>{}</wp:inline></w:drawing>",
        graphic(uri, id)
    )
}

/// Add the chart parts of a document. Returns their content types and the
/// relationships that lead to them.
fn add_charts(
    package: &mut Package,
    folder: &str,
    charts: &[(&str, String)],
) -> (Vec<(String, &'static str)>, String) {
    let mut overrides = Vec::new();
    let mut links = Vec::new();
    for (n, (kind, chart)) in charts.iter().enumerate() {
        let name = format!("{folder}/charts/chart{}.xml", n + 1);
        let content = match *kind {
            "chartEx" => "chartex+xml",
            _ => "drawingml.chart+xml",
        };
        package.add(&name, chart.clone());
        links.push((*kind, format!("/{name}")));
        overrides.push((name, content));
    }
    (overrides, rels(&links))
}

fn word(body: &str, charts: &[(&str, String)]) -> Package {
    let document = "word/document.xml";
    let body = format!("<w:document {NAMES}><w:body>{body}</w:body></w:document>");
    let mut package = Package::new(&[
        ("_rels/.rels", rels(&[("officeDocument", document)])),
        (document, body),
    ]);
    let (mut overrides, links) = add_charts(&mut package, "word", charts);
    overrides.push((document.into(), "wordprocessingml.document.main+xml"));
    package.add("[Content_Types].xml", types(&overrides));
    package.add("word/_rels/document.xml.rels", links);
    package
}

/// A frame on a slide, for a chart that every slide can refer to.
fn frame(uri: &str, id: usize) -> String {
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Chart\"/></p:nvGraphicFramePr>{}</p:graphicFrame>",
        graphic(uri, id)
    )
}

/// A presentation from the shapes and the attributes of its slides.
fn deck(slides: &[(String, &str)], charts: &[(&str, String)]) -> Package {
    let main = "ppt/presentation.xml";
    let mut package = Package::new(&[("_rels/.rels", rels(&[("officeDocument", main)]))]);
    let (mut overrides, links) = add_charts(&mut package, "ppt", charts);
    overrides.push((main.into(), "presentationml.presentation.main+xml"));
    let mut list = String::new();
    let mut targets = Vec::new();
    for (n, (shapes, state)) in slides.iter().enumerate() {
        let name = format!("ppt/slides/slide{}.xml", n + 1);
        let tree = format!("<p:cSld><p:spTree>{shapes}</p:spTree></p:cSld>");
        package.add(&name, format!("<p:sld {NAMES} {state}>{tree}</p:sld>"));
        package.add(
            &format!("ppt/slides/_rels/slide{}.xml.rels", n + 1),
            links.clone(),
        );
        list += &format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 256 + n, n + 1);
        targets.push(("slide", format!("/{name}")));
        overrides.push((name, "presentationml.slide+xml"));
    }
    let list = format!("<p:presentation {NAMES}><p:sldIdLst>{list}</p:sldIdLst></p:presentation>");
    package.add(main, list);
    package.add("ppt/_rels/presentation.xml.rels", rels(&targets));
    package.add("[Content_Types].xml", types(&overrides));
    package
}

#[test]
fn word_charts_stand_where_they_are_drawn() {
    let run = |text: &str| format!("<w:r><w:t>{text}</w:t></w:r>");
    let paragraph = |inner: &str| format!("<w:p>{inner}</w:p>");
    let item = |inner: &str| {
        format!(
            "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>{inner}</w:p>"
        )
    };
    let compatible = format!(
        "<w:r><mc:AlternateContent><mc:Choice Requires=\"cx1\">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent></w:r>",
        drawing(EXTENDED, 4),
        drawing(CHART, 4)
    );
    let body = [
        paragraph(
            &(run("Before") + &format!("<w:r><w:rPr><w:b/></w:rPr>{}</w:r>", drawing(CHART, 1))),
        ),
        paragraph(&run("Between")),
        item(&run("point one")),
        item(&format!("<w:r>{}</w:r>", drawing(CHART, 2))),
        paragraph(&run("After the list")),
        format!(
            "<w:tbl><w:tr><w:tc>{}</w:tc><w:tc>{}</w:tc></w:tr></w:tbl>",
            paragraph(&run("left")),
            paragraph(&run("above"))
                + &paragraph(&format!("<w:r>{}</w:r>", drawing(CHART, 3)))
                + &paragraph(&run("below"))
        ),
        paragraph(&compatible),
        paragraph(&run("The end")),
    ]
    .concat();
    let charts = [
        ("chart", simple("In a paragraph")),
        ("chart", simple("In a list")),
        ("chart", simple("In a cell")),
        ("chartEx", sunburst()),
    ];
    let doc = word(&body, &charts).load("report.docx");
    let table = "| Category | Output |\n| --- | --- |\n| North | 12.5 |\n| South | 7 |";
    let expected = format!(
        "Before\n\nColumn chart: In a paragraph\n\n{table}\n\nBetween\n\n- point one\n-\n\n\
         Column chart: In a list\n\n{table}\n\nAfter the list\n\n\
         | left | above<br>below |\n| --- | --- |\n\nColumn chart: In a cell\n\n{table}\n\n\
         Sunburst chart: Tree\n\n{TREE}\n\nThe end"
    );
    assert_eq!(doc.content, expected);
    assert_eq!(
        text_of(&doc, Kind::Caption),
        [
            "Column chart: In a paragraph",
            "Column chart: In a list",
            "Column chart: In a cell",
            "Sunburst chart: Tree"
        ]
    );
    let parents: Vec<_> = doc.tables.iter().map(|t| t.parent_cell.as_ref()).collect();
    let parent = parents[3].unwrap();
    assert_eq!((parent.table_index, parent.row, parent.column), (2, 1, 2));
    assert_eq!(parents.iter().flatten().count(), 1);
    assert_eq!(doc.metadata.fields["charts"].as_array().unwrap().len(), 4);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn a_word_chart_leaves_no_trace_in_the_text_around_it() {
    let bold = "<w:rPr><w:b/></w:rPr>";
    let run = |text: &str| format!("<w:r>{bold}<w:t>{text}</w:t></w:r>");
    let draws = |properties: &str, id| format!("<w:r>{properties}{}</w:r>", drawing(CHART, id));
    let item = "<w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>";
    let body: String = [
        run("left") + &draws(bold, 1) + &run("right"),
        format!(
            "<w:hyperlink w:anchor=\"top\">{}</w:hyperlink>",
            draws("", 2)
        ),
        run("hidden") + &draws("<w:rPr><w:vanish/></w:rPr>", 3),
        item.to_owned() + &draws(bold, 4),
    ]
    .map(|inner| format!("<w:p>{inner}</w:p>"))
    .concat();
    let charts = ["One", "Two", "Secret", "Four"].map(|name| ("chart", simple(name)));
    let doc = word(&body, &charts).load("trace.docx");
    let chart = |name: &str| {
        format!(
            "Column chart: {name}\n\n| Category | Output |\n| --- | --- |\n| North | 12.5 |\n| South | 7 |"
        )
    };
    let expected = [
        "**left** **right**".into(),
        chart("One"),
        chart("Two"),
        "**hidden**".into(),
        chart("Four"),
    ];
    assert_eq!(doc.content, expected.join("\n\n"));
}

/// The titles of the tables stand above them or below, all in the same way. That of a chart stands
/// below, and the chart keeps its own line where the author wrote no title.
#[test]
fn tables_and_charts_in_word_have_their_own_titles() {
    let line = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let cell = |text: &str| format!("<w:tc>{}</w:tc>", line(text));
    let table = |town: &str| {
        let row = |cells: [&str; 2]| format!("<w:tr>{}</w:tr>", cells.map(cell).concat());
        format!(
            "<w:tbl>{}{}</w:tbl>",
            row(["Town", "Boats"]),
            row([town, "5"])
        )
    };
    let chart = |id| format!("<w:p><w:r>{}</w:r></w:p>", drawing(CHART, id));
    let text = line("The boats were counted in spring, when all lay in the harbour.");
    let charts = [("chart", simple("Output")), ("chart", simple("Input"))];
    let room = Room {
        size: 1000,
        measure: &str::len,
        bytes: true,
    };
    for above in [true, false] {
        let titled = |title: &str, table: String| match above {
            true => line(title) + &table,
            false => table + &line(title),
        };
        let body = [
            text.clone(),
            titled("Table 1: Boats in the north", table("Alba")),
            titled("Table 2: Boats in the south", table("Brest")),
            text.clone(),
            chart(1),
            line("Figure 1: Fish by region"),
            text.clone(),
            chart(2),
            text.clone(),
        ];
        let doc = word(&body.concat(), &charts).load("titles.docx");
        let own = [
            "Table 1: Boats in the north",
            "Table 2: Boats in the south",
            "Figure 1: Fish by region",
            "Column chart: Input",
        ];
        assert_eq!(doc.tables.len(), own.len());
        for (at, title) in own.iter().enumerate() {
            let pieces = table_pieces(&doc, at, &room, Style::default()).unwrap();
            assert!(pieces[0].text.starts_with(title), "{}", pieces[0].text);
        }
        let all = passages(&doc, 160, 160, 0).unwrap();
        for (town, title) in [("Alba", own[0]), ("Brest", own[1])] {
            let shown = all.iter().find(|p| p.text.contains(town)).unwrap();
            assert!(shown.text.contains(title), "{}", shown.text);
        }
    }
}

/// "Table 1" can stand alone, with its words in the next paragraph. The table shows both above its
/// rows, in this order, and no passage has them after it. The same holds for a title below its table.
#[test]
fn a_table_shows_all_of_its_title_above_its_rows() {
    let line = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let row = |cells: [&str; 2]| {
        let cells = cells.map(|text| format!("<w:tc>{}</w:tc>", line(text)));
        format!("<w:tr>{}</w:tr>", cells.concat())
    };
    let table = format!(
        "<w:tbl>{}{}</w:tbl>",
        row(["Town", "Boats"]),
        row(["Alba", "5"])
    );
    let text = line("The boats were counted in spring, when all lay in the harbour.");
    let two = [line("Table 1"), line("Boats in the north"), table.clone()].concat();
    let below = [table, line("Table 1: Boats in the north")].concat();
    for (body, title) in [
        (two, "Table 1 Boats in the north"),
        (below, "Table 1: Boats in the north"),
    ] {
        let doc = word(&[text.clone(), body, text.clone()].concat(), &[]).load("lines.docx");
        let all = passages(&doc, 160, 160, 0).unwrap();
        let texts: Vec<_> = all.iter().map(|p| p.text.as_str()).collect();
        let at = texts.iter().position(|text| text.contains("Alba")).unwrap();
        assert!(texts[at].starts_with(title), "{texts:?}");
        let later = texts[at + 1..].concat();
        assert!(!later.contains("Boats in the north"), "{texts:?}");
        let counted = texts.iter().filter(|text| text.contains("The boats were"));
        assert_eq!(counted.count(), 2);
    }
}

/// The frame of a picture is a table without text. It has no passage, so its title stays in the text.
#[test]
fn a_table_without_text_divides_nothing() {
    let line = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let frame = "<w:tbl><w:tr><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl>".to_owned();
    let title = line("Figure 1: The harbour");
    for part in [[frame.clone(), title.clone()], [title, frame]] {
        let body = [line("All boats lay there."), part.concat(), line("In May.")].concat();
        let doc = word(&body, &[]).load("frame.docx");
        assert_eq!((doc.tables.len(), Titles::read(&doc).pairs.len()), (1, 1));
        let all = passages(&doc, 160, 160, 0).unwrap();
        let texts: Vec<_> = all.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            ["All boats lay there.\nFigure 1: The harbour\nIn May."]
        );
        let room = Room {
            size: 1000,
            measure: &str::len,
            bytes: true,
        };
        let pieces = table_pieces(&doc, 0, &room, Style::default()).unwrap();
        assert!(pieces.is_empty());
    }
}

/// One chart without values that a document shows many times, each with a title.
#[test]
fn many_charts_without_values_and_their_titles_take_bounded_time() {
    const MANY: usize = 20_000;
    let plot = "<c:plotArea><c:barChart><c:barDir val=\"col\"/></c:barChart></c:plotArea>";
    let chart = space(&format!("{}{plot}", title("Boats")));
    let drawn = drawing(CHART, 1);
    let shown = |n| {
        format!("<w:p><w:r>{drawn}</w:r></w:p><w:p><w:r><w:t>Figure {n}: Boats</w:t></w:r></w:p>")
    };
    let body: String = (1..=MANY).map(shown).collect();
    let doc = word(&body, &[("chart", chart)]).load("many.docx");
    assert!(doc.tables.is_empty());
    assert_eq!(text_of(&doc, Kind::Caption).len(), 2 * MANY);
    // On a busy machine one slow reading says nothing.
    let quick = |_| {
        let start = Instant::now();
        let titles = Titles::read(&doc);
        let quick = start.elapsed().as_millis() < 1500;
        // Each title stands right below its chart.
        assert_eq!(titles.pairs.len(), MANY);
        assert!(titles.pairs.iter().all(|pair| pair.title == pair.shown + 1));
        quick
    };
    assert!((0..5).any(quick));
}

#[test]
fn an_unreadable_word_chart_is_reported_and_the_text_stays() {
    let body = format!(
        "<w:p><w:r><w:t>Title: 0; kept</w:t></w:r></w:p><w:p><w:r>{}</w:r></w:p><w:p><w:r>{}</w:r></w:p>",
        drawing(CHART, 1),
        drawing(CHART, 2)
    );
    let chart = simple("Broken");
    // Nothing but the last end tag is missing. Then the chart ends in the middle.
    let cases = [
        (chart.replace("</c:chartSpace>", ""), true),
        (chart[..chart.len() / 2].to_owned(), false),
    ];
    for (broken, told) in cases {
        let doc = word(&body, &[("chart", broken), ("chart", simple("Whole"))])
            .edit(
                "word/document.xml",
                "<w:document",
                "\u{feff}<?xml version=\"1.0\"?>\r\n<w:document",
            )
            .load("broken.docx");
        assert!(
            doc.content.starts_with("Title: 0; kept\n\n"),
            "{}",
            doc.content
        );
        let shows = |name: &str| {
            let chart = format!("Column chart: {name}\n\n| Category | Output |");
            doc.content.contains(&chart)
        };
        assert!(shows("Whole"));
        assert_eq!(shows("Broken"), told);
        assert!(
            doc.warnings
                .iter()
                .any(|w| w.contains("word/charts/chart1.xml")),
            "{:?}",
            doc.warnings
        );
        assert!(!doc.content.contains(&doc.metadata.sha256));
    }
    // A run that never ends cannot get a table, so the chart keeps its plain listing.
    let open = format!(
        "<w:p><w:r><w:t>kept</w:t></w:r></w:p><w:p><w:r>{}<w:document><w:body>",
        drawing(CHART, 1)
    );
    let doc = word(&open, &[("chart", simple("Open"))]).load("open.docx");
    assert!(
        doc.content.starts_with("kept\n\nTitle: Open\n\n"),
        "{}",
        doc.content
    );
    assert!(
        doc.warnings[0].starts_with("Chart tables skipped: "),
        "{:?}",
        doc.warnings
    );
}

#[test]
fn a_chart_part_drawn_twice_reads_twice() {
    let body = format!("<w:p><w:r>{}</w:r></w:p>", drawing(CHART, 1)).repeat(2);
    let doc = word(&body, &[("chart", simple("Twice"))]).load("twice.docx");
    assert_eq!(doc.content.matches("Column chart: Twice").count(), 2);
    assert_eq!(doc.tables.len(), 2);
    // Short references to one part cannot multiply the list of its series.
    let charts = doc.metadata.fields["charts"].as_array().unwrap();
    let series: Vec<_> = charts
        .iter()
        .map(|c| c["series"].as_array().unwrap().len())
        .collect();
    assert_eq!(series, [1, 0]);
}

#[test]
fn slide_charts_keep_their_gaps_and_hidden_slides_stay_out() {
    let modern = format!(
        "<mc:AlternateContent><mc:Choice Requires=\"cx1\">{}</mc:Choice><mc:Fallback><p:pic><p:nvPicPr>\
         <p:cNvPr id=\"9\" name=\"Picture\" descr=\"Old picture\"/></p:nvPicPr></p:pic></mc:Fallback></mc:AlternateContent>",
        frame(EXTENDED, 2)
    );
    // The second category is missing, so the third must not move up.
    let gap = simple("Gap")
        .replace(
            "<c:pt idx=\"1\"><c:v>South</c:v></c:pt>",
            "<c:pt idx=\"2\"><c:v>West</c:v></c:pt>",
        )
        .replace(
            "<c:pt idx=\"1\"><c:v>7</c:v></c:pt>",
            "<c:pt idx=\"1\"><c:v>7</c:v></c:pt><c:pt idx=\"2\"><c:v>9</c:v></c:pt>",
        );
    let slides = [
        (frame(CHART, 1) + &modern, ""),
        (frame(CHART, 3), "show=\"0\""),
    ];
    let charts = [
        ("chart", gap),
        ("chartEx", sunburst()),
        ("chart", simple("Secret")),
    ];
    let doc = deck(&slides, &charts).load("deck.pptx");
    let expected = format!(
        "Column chart: Gap\n\n| Category | Output |\n| --- | --- |\n| North | 12.5 |\n|  | 7 |\n| West | 9 |\n\n\
         Sunburst chart: Tree\n\n{TREE}"
    );
    assert_eq!(doc.content, expected);
    assert_eq!(doc.tables[0].source, Source::Slide { slide: 1 });
}

#[test]
fn charts_in_hidden_frames_stay_out() {
    let charts = ["Seen", "Secret", "Secret too"].map(|name| ("chart", simple(name)));
    let group = format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"8\" name=\"Group\" hidden=\"1\"/></p:nvGrpSpPr>{}</p:grpSp>",
        frame(CHART, 3)
    );
    let hide = |drawing: String| drawing.replacen("name=", "hidden=\"true\" name=", 1);
    let slide = frame(CHART, 1) + &hide(frame(CHART, 2)) + &group;
    let shape = format!(
        "<w:drawing><wp:inline><wp:docPr id=\"9\" name=\"Box\"/><a:graphic><a:graphicData><wps:wsp><wps:txbx>\
         <w:txbxContent><w:p><w:r>{}</w:r></w:p></w:txbxContent>\
         </wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing>",
        drawing(CHART, 3)
    );
    let body = format!(
        "<w:p><w:r>{}{}{}</w:r></w:p>",
        hide(drawing(CHART, 2)),
        hide(shape),
        drawing(CHART, 1)
    );
    for (package, name) in [
        (deck(&[(slide, "")], &charts), "hidden.pptx"),
        (word(&body, &charts), "hidden.docx"),
    ] {
        let doc = package.load(name);
        let start = "Column chart: Seen\n\n| Category |";
        assert!(doc.content.starts_with(start), "{}", doc.content);
        assert!(!doc.content.contains("Secret"), "{}", doc.content);
        assert_eq!(doc.tables.len(), 1);
    }
    // Copied slides can share a chart part, and one of them shows it.
    let slides = [(hide(frame(CHART, 1)), ""), (frame(CHART, 1), "")];
    let doc = deck(&slides, &charts).load("shared.pptx");
    assert!(
        doc.content.contains("Column chart: Seen"),
        "{}",
        doc.content
    );
}
