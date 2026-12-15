"""Directly inspected sparse workbook evidence. Keys are source SHA-256
filenames and native package locators. Short expected fields are verified again
against the raw XML, OLE directory or BIFF records during replay.
"""

CHECKED_LAYOUT = {
    "180dc8577e8dce6be329a402d695ca9e8d87eb9bf0845cd67a905fc8cf52b35b.xlsx": {
        "xl/drawings/drawing1.xml anchor 3/markers": (
            "B2:C4",
            "Which start-to-end cell span does Picture 4 occupy in the first drawing part?",
        ),
        "xl/drawings/drawing1.xml anchor 3/blip/@embed": (
            "xl/media/image2.jpeg",
            "Which embedded JPEG package part supplies Picture 4?",
        ),
        "xl/drawings/drawing1.xml anchor 8/markers": ("B8:C9", "What is the anchor range of Picture 9?"),
        "xl/drawings/drawing1.xml anchor 9/markers": (
            "C5:D7",
            "Which cells mark the beginning and end of Picture 10?",
        ),
        "xl/drawings/drawing1.xml anchor 10/markers": (
            "D9:F12",
            "Which start and end markers bound Picture 11?",
        ),
    },
    "219fdde6367603ad862d62cfdbc62893721b725847d35778e4d5f15eb6a1013c.xlsx": {
        "xl/worksheets/sheet1.xml dataValidation[1]/@sqref": (
            "G1:H1",
            "Which cells are subject to the workbook’s range validation?",
        ),
        "xl/worksheets/sheet1.xml dataValidation[1]/@operator": (
            "between",
            "Which comparison operator does the validation for G1:H1 declare?",
        ),
    },
    "2edc49d44b609d47e21a51276b6e7f8ca03a85e8a2a9dad0abb7275060034ba4.xlsx": {
        "xl/drawings/drawing1.xml anchor 1/markers": (
            "E1:G6",
            "Which anchor range belongs to the shape labelled BACK SHAPE?",
        ),
        "xl/drawings/drawing1.xml anchor 1/text": (
            "BACK SHAPE",
            "What caption does the rectangle at E1 carry?",
        ),
        "xl/drawings/drawing1.xml anchor 2/markers": (
            "B4",
            "Where is the one-cell picture named 図 4 anchored?",
        ),
        "xl/drawings/drawing1.xml anchor 2/blip/@embed": (
            "xl/media/image1.png",
            "Which embedded PNG package part supplies 図 4?",
        ),
        "xl/drawings/drawing1.xml anchor 3/markers": (
            "E13:G18",
            "Which range bounds the rectangle labelled FRONT SHAPE?",
        ),
        "xl/drawings/drawing1.xml anchor 3/text": (
            "FRONT SHAPE",
            "What is the text of the lower rectangle at E13?",
        ),
    },
    "45734b66da5ae8c5268129b4ec7272d1850ac649afe1330fcb15b1962877e56c.xlsm": {
        "xl/workbook.xml sheets": (
            "IT, Report, Shipment data, Inspection data, Points to check data",
            "How are the report and supporting inspection workbook tabs ordered?",
        ),
        "xl/workbook.xml Print_Area sheet 2": (
            "Report!$A$1",
            "What is the workbook-defined print area for the Report tab?",
        ),
        "xl/worksheets/sheet2.xml control 1025/@name": (
            "Button 1",
            "What control name is attached to shape 1025 on the Report tab?",
        ),
        "xl/worksheets/sheet2.xml control 1025/@r:id": (
            "xl/ctrlProps/ctrlProp1.xml",
            "Which package part supplies the properties of Button 1 on Report?",
        ),
        "xl/worksheets/sheet2.xml dimension/@ref": (
            "H1:BH1",
            "Which range is recorded as the dimension of the Report sheet?",
        ),
        "xl/worksheets/sheet3.xml dimension/@ref": (
            "A1:P7",
            "What is the declared worksheet extent of Shipment data?",
        ),
    },
    "47d234801235209e5c924f1c473dc4317388fc5a5d76f0a6ea710d59952d42e4.xls": {
        "Workbook BOUNDSHEET": (
            "rectangles, groups, pictures, text, comments, polygon, picture, embedded",
            "How does the legacy drawing workbook order its eight worksheet tabs?",
        ),
        "Workbook comments!B3 NOTE": (
            "evgeniy: poi test",
            "What full note is stored on the comments worksheet at B3?",
        ),
        "Workbook worksheet at 821033 OBJ type 8": (
            "pictures",
            "Which third tab contains a BIFF picture object?",
        ),
        "Workbook worksheet at 824341 OBJ type 25": (
            "comments",
            "Which worksheet contains the BIFF note at B3?",
        ),
        "Workbook worksheet at 829043 OBJ type 8": (
            "embedded",
            "Which final tab in the drawing workbook holds an object of BIFF type 8?",
        ),
    },
    "559bacb7ffef0c1fae0f919cfcdc9b43d8e8640b9d217f7ecb2601798102b4ba.xlsx": {
        "xl/worksheets/sheet1.xml mergeCell[1]": (
            "B2:C3",
            "Which four-cell area forms a single merge even though the template contains no cell values?",
        )
    },
    "5d661c1e7d68e2191878af84447a5c54ad837e152dc829b96087e5bad9a07122.xlsx": {
        "xl/worksheets/sheet1.xml dimension/@ref": (
            "B2:B4",
            "What cell extent is declared for the first worksheet containing a stored zero?",
        ),
        "xl/worksheets/sheet1.xml cell B4/v": (
            "B4",
            "Which location on the first tab has an explicit numeric zero rather than just a style?",
        ),
    },
    "70828c7e2e8b0068410009e7ab5054e475d1195ad6c6f4303e03732ab8f7ca9c.xlsx": {
        "xl/workbook.xml sheets": (
            "Sheet1, Sheet2, Sheet3",
            "Which worksheet tabs are present, in workbook order, in the blank grid with custom print headers?",
        ),
        "xl/worksheets/sheet1.xml pageSetup[1]/@orientation": (
            "portrait",
            "What page orientation is selected on the worksheet with the formatted header and footer?",
        ),
    },
    "8557a1f8bdee0a2d5f4e8bd7e7a10018f783bc55d23164e35222f5b92c868438.xlsx": {
        "xl/worksheets/sheet1.xml cell A1/v": (
            "A1",
            "Where is the only numeric entry stored on the single-tab worksheet?",
        )
    },
    "882c71f142549f67cfb1231352f0d87059054d9016582de6531142783f2353df.xlsx": {
        "xl/worksheets/sheet1.xml pane[1]/@topLeftCell": (
            "A2",
            "On Summary, which cell starts the lower pane below the frozen first row?",
        ),
        "xl/worksheets/sheet1.xml cfRule/formula[1]": (
            "ISEVEN(ROW())",
            "Which formula governs the alternating-row conditional formatting in Summary cell A1?",
        ),
        "xl/worksheets/sheet1.xml dimension/@ref": (
            "A1:AL2",
            "What is the declared extent of the Summary template that has conditional formatting but no cell values?",
        ),
    },
    "8d8fd08c2aa13384a7629047d308956c62c78b682d6fbae2cc79397140f947f8.xlsx": {
        "xl/drawings/drawing1.xml anchor 1/markers": (
            "A2:C5",
            "What cell range bounds CommandButton1 on the controls worksheet?",
        ),
        "xl/drawings/drawing1.xml anchor 2/markers": (
            "D2:E7",
            "Which start and end cells does ComboBox1 use?",
        ),
        "xl/drawings/drawing1.xml anchor 3/markers": (
            "G1:I8",
            "What are the bounding cell markers for CheckBox1?",
        ),
        "xl/drawings/drawing1.xml anchor 4/markers": ("I2:K6", "Which cell span belongs to ListBox1?"),
        "xl/drawings/drawing1.xml anchor 5/markers": ("M2:N8", "What is the anchor range for ScrollBar1?"),
        "xl/drawings/drawing1.xml anchor 6/markers": ("A9:C16", "Which cells bound SpinButton1?"),
        "xl/drawings/drawing1.xml anchor 7/markers": (
            "C10:F13",
            "How far does OptionButton1 extend, expressed as its anchor range?",
        ),
        "xl/drawings/drawing1.xml anchor 8/markers": (
            "G10:J14",
            "What range holds Label1 on the control layout?",
        ),
        "xl/drawings/drawing1.xml anchor 9/markers": (
            "J10:N18",
            "Which grid rectangle bounds the control named Image1?",
        ),
        "xl/drawings/drawing1.xml anchor 10/markers": ("N10:P16", "Which anchor cells define ToggleButton1?"),
        "xl/drawings/drawing1.xml anchor 11/markers": (
            "A21:E31",
            "What range corresponds to the PDF control AcroPDF1?",
        ),
        "xl/drawings/drawing1.xml anchor 12/markers": ("G21:K22", "What is the anchor span of ButtonBar1?"),
        "xl/drawings/drawing1.xml anchor 13/markers": ("M21:N23", "What is the grid range of Slider1?"),
        "xl/worksheets/sheet1.xml control 1037/@name": (
            "Slider1",
            "Which control is identified by worksheet shape 1037?",
        ),
        "xl/worksheets/sheet1.xml control 1037/@r:id": (
            "xl/activeX/activeX1.xml",
            "Which package part does the Slider1 relationship target?",
        ),
        "xl/worksheets/sheet1.xml control 1036/@name": (
            "ButtonBar1",
            "What control name accompanies shape ID 1036?",
        ),
        "xl/worksheets/sheet1.xml control 1036/@r:id": (
            "xl/activeX/activeX2.xml",
            "Which package part contains the control definition linked by ButtonBar1?",
        ),
        "xl/worksheets/sheet1.xml control 1035/@name": (
            "AcroPDF1",
            "What control name is declared for shape 1035?",
        ),
        "xl/worksheets/sheet1.xml control 1035/@r:id": (
            "xl/activeX/activeX3.xml",
            "What target is recorded for the relationship of AcroPDF1?",
        ),
        "xl/worksheets/sheet1.xml control 1034/@name": (
            "ToggleButton1",
            "What is the name of control shape 1034?",
        ),
        "xl/worksheets/sheet1.xml control 1034/@r:id": (
            "xl/activeX/activeX4.xml",
            "Where does the worksheet resolve the ToggleButton1 control definition?",
        ),
        "xl/worksheets/sheet1.xml control 1033/@name": (
            "Image1",
            "Which worksheet control bears shape ID 1033?",
        ),
        "xl/worksheets/sheet1.xml control 1033/@r:id": (
            "xl/activeX/activeX5.xml",
            "What control definition part is bound to Image1?",
        ),
        "xl/worksheets/sheet1.xml control 1032/@name": (
            "Label1",
            "What is the stored name of shape 1032 in the control collection?",
        ),
        "xl/worksheets/sheet1.xml control 1032/@r:id": (
            "xl/activeX/activeX6.xml",
            "Which package part supplies Label1 in the worksheet control collection?",
        ),
        "xl/worksheets/sheet1.xml control 1031/@name": (
            "OptionButton1",
            "Which control name is assigned to shape 1031?",
        ),
        "xl/worksheets/sheet1.xml control 1031/@r:id": (
            "xl/activeX/activeX7.xml",
            "Which control definition is linked from OptionButton1?",
        ),
        "xl/worksheets/sheet1.xml control 1030/@name": (
            "SpinButton1",
            "Which worksheet control has the shape ID 1030?",
        ),
        "xl/worksheets/sheet1.xml control 1030/@r:id": (
            "xl/activeX/activeX8.xml",
            "What package part is referenced by SpinButton1?",
        ),
        "xl/worksheets/sheet1.xml control 1029/@name": ("ScrollBar1", "Which control uses shape ID 1029?"),
    },
    "93b18af7cae0f8860b1deb6582b18eaa4d9bbed82683e11fe997a910e58b0e1b.xls": {
        "Workbook worksheet at 6853 OBJ type 8": (
            "Sheet1",
            "Which tab holds a picture object even though the BIFF grid has no cell values?",
        )
    },
    "943710c1903953a27e84e3a8a58c1a53d029d36278c2a94fdcdec6a8728167d9.xlsx": {
        "xl/worksheets/sheet1.xml column A/v": (
            "1, 2, 3",
            "Which values appear in order down the populated column from A1 through A3?",
        )
    },
    "98be3273c7b9e09a521aba736aac866688e5b06d954edfe73eaff2c1b9a25555.xls": {
        "Workbook BOUNDSHEET": (
            "Лист1, Лист2, Лист3",
            "What are the three original Cyrillic tab names in order?",
        ),
        "Workbook worksheet at 12856 OBJ type 9": (
            "Лист1",
            "Which worksheet contains the drawing object of BIFF type 9?",
        ),
    },
    "98c4e798079b68c34e658fff11aa74487a0150f19301ead04e2a7c49e5206ffc.xls": {
        "Workbook worksheet at 85452 OBJ type 8": (
            "Sheet1",
            "Which tab contains the five picture objects in this three-tab legacy workbook?",
        )
    },
    "9f25de4a5ee25afb0631eda0e320b065b6f1a6f9568a96c242df6000d8b46583.xlsx": {
        "xl/pivotTables/pivotTable.xml @name": (
            "Test",
            "What is the name of the pivot definition stored in the XLSX package?",
        ),
        "xl/pivotTables/pivotTable.xml location/@ref": (
            "A1",
            "Where is the pivot table named Test placed according to its location record?",
        ),
        "xl/worksheets/sheet1.xml dimension/@ref": (
            "A1:B2",
            "Which extent is declared for the source grid on the first worksheet?",
        ),
    },
    "ba0ec247ce91891bc120d42768403e17b8c9868b33944dc818bfb2b5e2087133.xlsx": {
        "xl/drawings/drawing1.xml anchor 1/markers": (
            "A1:F23",
            "Which cell markers bound the leftmost embedded picture?",
        ),
        "xl/drawings/drawing1.xml anchor 1/blip/@embed": (
            "xl/media/image1.jpg",
            "Which image part is shared by all three picture placements?",
        ),
        "xl/drawings/drawing1.xml anchor 2/markers": (
            "F1:K23",
            "What is the anchor span of the middle picture?",
        ),
        "xl/drawings/drawing1.xml anchor 3/markers": (
            "L1:Q23",
            "Which start and end markers define the rightmost picture?",
        ),
    },
    "c892b1fec46668287688cd73237f280957bfdffde28fb84a748657d67c5d617e.xlsx": {
        "xl/workbook.xml sheets": (
            "First, Second",
            "Which tab names are stored in workbook order despite their descending sheet IDs?",
        )
    },
    "cd64df04fb78a5d4fb0e27c3900259da9166911b229c066f0537e1f83f3e5817.xlsx": {
        "xl/comments1.xml comment A1": (
            "zeyadrajabi: one",
            "What complete note is attached to cell A1 of the comments worksheet?",
        ),
        "xl/comments1.xml comment B3": ("zeyadrajabi: three", "What full text is stored in the note on B3?"),
        "xl/comments1.xml comment D3": (
            "zeyadrajabi: two",
            "What is the full note on D3, including the author prefix?",
        ),
    },
    "d02337df9dac39d8dd46a43db683cef65ac8395e8851480ff05ea1c668197ba4.xlsx": {
        "xl/worksheets/sheet1.xml column A/v": (
            "1, 2, 3",
            "What is the ordered numeric sequence stored in cells A1 to A3?",
        )
    },
    "dd35970bf68df7bb609b681634602ead30001816009c791012d00b5563ab9314.xls": {
        "Workbook worksheet at 36566 OBJ type 8": (
            "Sheet1",
            "Which worksheet contains all four BIFF picture objects?",
        )
    },
    "e9ac8d566a43e3c3b6949e7de538705211b22af3fa1d147762d6ff1383df8092.xlsm": {
        "xl/workbook.xml sheets": (
            "Macro1, Sheet1, Sheet2",
            "In what order are the macro tab and the ordinary sheets listed?",
        ),
        "xl/workbook.xml sheet[1]/@r:id": (
            "Macro1",
            "Which named tab is backed by the legacy Excel macro-sheet part?",
        ),
    },
    "ea2967f29b4dee0fc1b95668d2a0419067e2ac0dd2a062c1e547ae5ea3db8e66.xls": {
        "Workbook BIFF offset 40 record 0x002F": (
            "FILEPASS",
            "Which BIFF record immediately follows the recognizable workbook globals header inside the damaged OLE stream?",
        )
    },
    "efb97eb9ce8f5636c43aeebe70a4230b64a3e8f9e1d631647d5b2d2ea1d204f6.xlsx": {
        "xl/worksheets/sheet1.xml dataValidation[1]/@sqref": (
            "A1:XFD1048576",
            "Which range is covered by the worksheet’s input prompt?",
        ),
        "xl/worksheets/sheet1.xml dataValidation[1]/@prompt": (
            "Foo message",
            "What input message is defined by the validation covering the entire sheet?",
        ),
    },
    "f14c176998cef919907078eeb32c1e93c945013655216f343607220545ec4a56.xlsx": {
        "xl/worksheets/sheet1.xml dimension/@ref": (
            "A1:G2",
            "What extent is declared for the grid with two value-metadata references?",
        ),
        "xl/worksheets/sheet1.xml cell D1/@vm": (
            "D1",
            "Which first-row cell refers to value metadata entry 1?",
        ),
        "xl/worksheets/sheet1.xml cell D2/@vm": (
            "D2",
            "Which second-row cell refers to value metadata entry 2?",
        ),
    },
    "f1b0cc07459a2e00f1e930ff54330e45b9d0626f45468b1ffa7eb3dc21d6f46b.xlsx": {
        "xl/worksheets/sheet1.xml mergeCells/mergeCell count": (
            "50000",
            "How many merged areas are explicitly listed in the large blank grid?",
        ),
        "xl/worksheets/sheet1.xml mergeCell row 9976": (
            "B9976:C9976",
            "Which horizontal range appears first in the worksheet’s stored list of merged areas?",
        ),
        "xl/worksheets/sheet1.xml mergeCell row 50000": (
            "B50000:C50000",
            "What range is merged on the last row of the blank grid?",
        ),
        "xl/worksheets/sheet1.xml dimension/@ref": (
            "A1:C50000",
            "What is the declared cell extent of the worksheet containing the large set of merges?",
        ),
    },
    "f589411f52ce8b42f6adec4c200810a0040b31a2115506e8db3c206dfd825017.xlsx": {
        "xl/drawings/drawing1.xml anchor 1/markers": (
            "A1:E9",
            "What anchor range belongs to the uppermost rectangle on the first tab?",
        ),
        "xl/drawings/drawing1.xml anchor 2/markers": (
            "A11:E19",
            "Where does the second rectangle start and end?",
        ),
        "xl/drawings/drawing1.xml anchor 3/markers": (
            "A21:E29",
            "Which cell range is covered by Rectangle 3?",
        ),
        "xl/drawings/drawing1.xml anchor 4/markers": (
            "A31:E39",
            "Which range bounds the fourth rectangle in the vertical stack?",
        ),
        "xl/drawings/drawing1.xml anchor 5/markers": ("A41:E49", "What is the anchor range for Rectangle 5?"),
        "xl/drawings/drawing1.xml anchor 6/markers": (
            "A51:E59",
            "What are the cell markers of the last rectangle in the stack?",
        ),
    },
    "f944e4f0eeeb68bd88dc544c014a9453260c4c2175b102030bb9a494665f9406.xlsm": {
        "xl/workbook.xml sheets": (
            "Grouping, Label, Message, Map, HouseShippingInstruction, Others, ChangeHistory",
            "How are the tabs of the shipping instruction workbook ordered?",
        ),
        "xl/workbook.xml Print_Area sheet 5": (
            "HouseShippingInstruction!$D$5:$T$111",
            "Which exact print area is defined for the shipping instruction form?",
        ),
        "xl/worksheets/sheet5.xml rowBreaks/brk[1]": (
            "111",
            "What row index is stored for the manual print break on HouseShippingInstruction?",
        ),
        "xl/worksheets/sheet5.xml colBreaks/brk[1]": (
            "46",
            "What column index is recorded for the manual print break on HouseShippingInstruction?",
        ),
        "xl/worksheets/sheet5.xml dimension/@ref": (
            "A2:A92",
            "What cell extent is declared by the HouseShippingInstruction worksheet itself?",
        ),
    },
    "fe25922e40e306c010e34d8e7088c75ee424530084a8fd46c9e8a6a434c2c852.xlsx": {
        "xl/worksheets/sheet1.xml dimension/@ref": (
            "A1:A2",
            "What declared cell range covers the two individually styled blank cells on the duplicateTest tab?",
        )
    },
}
