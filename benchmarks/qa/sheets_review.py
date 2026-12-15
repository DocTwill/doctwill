"""Individually authored and checked questions from the original spreadsheet bytes.

Each source is identified by its SHA-256 and exact worksheet name. The first
field on each line is the answer locator. An equals sign selects formula text.
A hash sign selects a package item in source order with its exact locator.
Re-reading the checked values must reproduce the ordered answer digest.
Neither spreadsheets nor extracted tables are included.
"""

import hashlib

CHECKED = {
    ("0068bf9d6295ea856eb5261887c2e7fdf33310d60b3150d2e4be5ed4b47f29c5.xls", "工作表1"): (
        "712cdecb2f986bed405ae40f6069d46a077f1415aed19fa9ec77ddc3e0dfa38b",
        """
A2 period 新竹市勞工育樂中心2樓的統計年月代碼是什麼？
E2 duration 勞工育樂中心2樓熱點累計使用幾分鐘？
C3 visits 長青學苑旁公園熱點記錄了多少使用人次？
D3 users 長青學苑旁公園的「使用人數」欄為何？
E3 duration 長青學苑旁公園的總分鐘數是多少？
C4 visits 東區區公所圖書館的使用人次是多少？
E4 duration 東區區公所圖書館總共使用幾分鐘？
D5 users 農產運銷公司1F承銷人休息區有幾人使用？
E5 duration 農產運銷公司1F承銷人休息區的總使用時間有幾分鐘？
C6 visits 殯葬管理所新館禮廳左側的使用人次為何？
D6 users 殯葬管理所新館禮廳左側有多少使用人數？
E7 duration 新館禮廳右側熱點累計使用幾分鐘？
C7 visits 新竹市殯葬管理所新館禮廳右側的使用人次是多少？
C8 visits 香山圖書館閱讀室的使用人次是多少？
D8 users 香山圖書館閱讀室有多少使用人數？
E8 duration 香山圖書館閱讀室熱點的總分鐘數是多少？
D9 users 東區金山圖書館櫃台熱點有多少人使用？
E9 duration 東區金山圖書館櫃台熱點的總分鐘數為何？
C10 visits 香山圖書館櫃台的使用人次是多少？
D10 users 香山圖書館櫃台熱點的使用人數為何？
E12 duration 文化局荷花池廣場熱點累計使用幾分鐘？
B13 site 第13列記錄的完整熱點名稱是什麼？
D13 users 遠東巨城購物中心前廣場右側熱點的使用人數是多少？
E14 duration 警察局第二分局的總分鐘數是多少？
C15 visits 稅務局3樓熱點的使用人次為何？
D15 users 稅務局3樓熱點記錄的使用人數是多少？
E15 duration 稅務局3樓熱點累計使用多少分鐘？
C16 visits 赤土崎公園馬階醫院站有多少使用人次？
D16 users 赤土崎公園馬階醫院站的使用人數是多少？
E17 duration 護城河岸大同橋右側的總使用分鐘數是多少？
C18 visits 稅務局1樓熱點記錄了多少使用人次？
D18 users 稅務局1樓熱點使用人數是多少？
E18 duration 稅務局1樓熱點的總使用分鐘數為何？
D19 users 十八尖山佛光岩熱點有多少人使用？
E19 duration 十八尖山佛光岩熱點的總分鐘數為何？
""",
    ),
    ("0586ade778de5d2682016e8ae41183d8cdefacd9b90f2552e923a785616008e1.csv", ""): (
        "114cf2d480796662dc586e92e295cc6d8e449d13b41dd08dc67f32989b93ded7",
        """
B2 monthly_total 113年第4季來源別統計中，10月的合計金額是多少？
D2 monthly_total 來源別統計中，11月全部來源的金額合計為何？
F2 monthly_total 全部來源12月的金額合計為何？
H2 quarter_total 113年第4季所有來源的本季合計金額是多少？
J2 cumulative 合計列的本季累計金額是多少？
B3 sale 10月出售印花稅票的金額是多少？
D3 sale 11月出售印花稅票的金額是多少？
E3 share 出售印花稅票在11月的占比數值為何？
F3 sale 12月的印花稅票出售金額為何？
H3 sale 印花稅票出售金額本季合計多少？
I3 share 出售印花稅票在本季合計中占百分之幾？
J3 cumulative 出售印花稅票項目的本季累計金額是多少？
K3 share 出售印花稅票的本季累計百分比是多少？
D4 subtotal 11月彙總自繳稅額的小計是多少？
F4 subtotal 12月彙總自繳稅額的小計是多少？
H4 subtotal 彙總自繳稅額小計這一列的本季合計金額為何？
I4 share 彙總自繳稅額小計在本季合計中占百分之幾？
J4 cumulative 彙總自繳稅額小計的本季累計金額是多少？
D5 sector 金融業的彙總自繳稅額在11月為多少？
J5 cumulative 金融業的彙總自繳稅額本季累計多少？
H6 sector 銀行一列的本季合計金額是多少？
I6 share 銀行在本季合計中占百分之幾？
J6 cumulative 銀行本季累計金額為何？
D10 sector 農漁會在11月的彙總自繳稅額為何？
J10 cumulative 農漁會的本季累計金額是多少？
H11 sector 合作社的彙總自繳稅額本季合計多少？
J11 cumulative 合作社本季累計金額是多少？
I12 share 保險業在本季合計中占百分之幾？
J12 cumulative 保險業的本季累計金額為何？
H14 sector 教育業的彙總自繳稅額本季合計多少？
E14 share 教育業在11月的占比數值是多少？
D15 sector 補習班在11月的彙總自繳稅額為何？
H15 sector 補習班的本季合計金額為何？
J15 cumulative 補習班的本季累計金額是多少？
J16 cumulative 幼稚園托兒所的本季累計金額為何？
""",
    ),
    ("016d051eb10825a38d157544f01bb0ba816072bc9f79672f6dcc2d9cd7718d51.ods", "Sheet1"): (
        "957b24626cd251f68f61e7b19b1979c400b3d849dd9364c8ba8af140c1a5b22c",
        """
B3 households 鋼骨混凝土造應稅房屋中，私有自住或公益出租用有幾戶？
C3 area 私有鋼骨混凝土造應稅住家在「自住或公益出租用」類別的面積是多少？
D3 valuation 私有鋼骨混凝土造應稅住家在「自住或公益出租用」類別的現值為何？
C4 area 公有鋼骨混凝土造、非自住用的應稅住家面積為何？
D4 valuation 公有鋼骨混凝土造應稅住家中，非自住用的現值為多少？
B5 households 私有鋼骨混凝土造的非自住應稅住家共有多少戶？
D5 valuation 私有鋼骨混凝土造的非自住應稅住家現值為何？
C6 area 鋼骨混凝土造公有營業用應稅房屋，未減半那一列的面積為何？
D6 valuation 鋼骨混凝土造公有營業用應稅房屋，未減半那一列的現值為何？
C7 area 鋼骨混凝土造私有營業用應稅房屋，未減半那一列的面積是多少？
D7 valuation 鋼骨混凝土造私有營業用應稅房屋，未減半的現值是多少？
C9 area 第9列私有鋼骨混凝土造醫院、診所或自由職業事務所用房屋的面積為何？
D9 valuation 第9列私有鋼骨混凝土造醫院、診所或自由職業事務所用房屋的現值為何？
C10 area 第10列公有鋼骨混凝土造「非住家非營業用」的面積是多少？
D11 valuation 第11列私有鋼骨混凝土造「非住家非營業用」的現值為何？
B16 households 鋼骨混凝土造公有營業用減半的應稅房屋有幾戶？
C16 area 鋼骨混凝土造公有營業用減半的面積是多少？
D16 valuation 鋼骨混凝土造公有營業用減半的現值是多少？
C17 area 鋼骨混凝土造私有營業用減半的面積是多少？
D17 valuation 鋼骨混凝土造私有營業用減半的現值是多少？
C23 area 私有鋼骨混凝土造免稅住家的面積是多少？
D23 valuation 私有鋼骨混凝土造免稅住家的現值是多少？
C24 area 公有鋼骨混凝土造非住家用免稅房屋的面積為何？
D24 valuation 公有鋼骨混凝土造非住家用免稅房屋的現值為何？
C25 area 私有鋼骨混凝土造非住家用免稅房屋的面積為何？
D25 valuation 私有鋼骨混凝土造非住家用免稅房屋的現值為何？
B27 households 私有鋼骨造應稅住家中，自住或公益出租用共有幾戶？
C27 area 私有鋼骨造應稅住家中，自住或公益出租用的面積是多少？
D27 valuation 私有鋼骨造應稅住家中，自住或公益出租用的現值為何？
B29 households 私有鋼骨造非自住用應稅住家共有幾戶？
D29 valuation 私有鋼骨造非自住用應稅住家的現值是多少？
C30 area 公有鋼骨造營業用應稅房屋，未減半的面積是多少？
B31 households 私有鋼骨造營業用應稅房屋，未減半的戶數是多少？
C31 area 私有鋼骨造營業用應稅房屋，未減半的面積是多少？
D31 valuation 私有鋼骨造營業用應稅房屋，未減半的現值是多少？
""",
    ),
    ("82f0ce11cd3cd6d71f535d0333c41969e074a2bd7e5a4cb8eaff5ddc2e78ba40.tsv", ""): (
        "18497ff887bb963522967fb45aac4c33ab3debfe9a4a0a7888e7693ac7df138b",
        """
B2 product Which product is listed under SKU KREUZ-001?
E2 unit_price What unit price does the inventory give for the Document Extraction SDK?
F2 stock How many units of the Document Extraction SDK are in stock?
G2 reorder What reorder level is configured for KREUZ-001?
H2 restock When was the Document Extraction SDK last restocked?
B3 product Which product has inventory code KREUZ-002?
E3 unit_price How much does one unit of the PDF Processing Engine cost?
F3 stock What stock quantity is reported for the PDF Processing Engine?
G3 reorder What is the PDF Processing Engine's reorder level?
B4 product What product name accompanies SKU KREUZ-003?
F4 stock How many units of the advanced OCR module are in stock?
G4 reorder What is the reorder threshold for OCR Module Advanced?
H4 restock On what date was OCR Module Advanced last restocked?
B5 product Which product belongs to SKU KREUZ-004?
E5 unit_price What price per unit is recorded for Text Analytics Suite?
H5 restock What is the last restock date for Text Analytics Suite?
C6 category Which product category is assigned to KREUZ-005?
E6 unit_price What is the listed unit price of the Enterprise License Pack?
F6 stock What is the stock quantity for the Enterprise License Pack?
J6 warranty How many months of warranty does the Enterprise License Pack include?
A7 sku Which SKU identifies the Developer License?
H7 restock When was the Developer License last restocked?
E8 unit_price What is the per-unit price of the API Gateway Module?
F8 stock How much stock is available for the API Gateway Module?
H9 restock When was the Cloud Integration Kit last restocked?
G9 reorder What is the reorder level for the Cloud Integration Kit?
E10 unit_price What is the listed unit price of the Machine Learning Plugin?
J10 warranty How many months of warranty are recorded for the Machine Learning Plugin?
H11 restock When was Document Classification AI most recently restocked?
G11 reorder What reorder level is set for Document Classification AI?
A12 sku Which SKU corresponds to the Batch Processing Service?
E12 unit_price What is the unit price of the Batch Processing Service?
G13 reorder At what inventory level should Real-time Analytics be reordered?
B14 product What product does KREUZ-013 refer to?
F14 stock What quantity of the Data Pipeline Connector is in stock?
""",
    ),
    (
        "00dc93b3aef318c8c22091ce948cc056843272b2e450d17cef0c35b01ee90082.xlsx",
        "Q4 DAF Contracts (April - June)",
    ): (
        "927f1ffe5d06c8e897a9434f84064635a3dae64b7ffc4fa08406c5c89eff2c9a",
        """
E2 contract In the April–June DAF list, what GST-inclusive value is recorded for the Drought Declaration Process Review?
F2 supplier Who was the successful supplier for the Drought Declaration Process Review in row 2?
F3 supplier Which firm won the contract for technical design of alluvial gully remediation?
C4 procurement What description appears for the procurement awarded to Australasian Plant Genetics in row 4?
H4 method What procurement method did DAF use for the market assessment of apple varieties in row 4?
E5 contract What GST-inclusive value does the DAF table give for Secure Email Gateway Technology in row 5?
F5 supplier Which supplier provided the Secure Email Gateway Technology listed in row 5?
H5 method Which procurement method was used for the Secure Email Gateway Technology contract?
E6 contract What was the value including GST of the Leadership Purpose, Vision and Priorities Workshop facilitation?
F6 supplier Who won the contract to facilitate the leadership workshop in row 6?
F7 supplier Which supplier was awarded the independent boat appraisals for all large vessels?
E7 contract How much including GST was the contract for independent appraisals of large vessels?
E8 contract What GST-inclusive amount was recorded for the Aquaculture and Fisheries Technician in row 8?
H8 method Which procurement method was used to source the Aquaculture and Fisheries Technician?
F9 supplier Who supplied the 4 Row Strip Tillage Implement?
F10 supplier Which firm was the successful supplier of the Self Bundled Diesel Tank?
E10 contract What was the value including GST of the diesel tank contract on row 10?
F11 supplier Who supplied the Casual Administration Officer in row 11?
E11 contract What GST-inclusive amount was listed for the Casual Administration Officer in row 11?
F12 supplier Who won the contract for Water Monitoring Equipment Setup?
E12 contract What is the contract value including GST for Water Monitoring Equipment Setup?
E13 contract What was the GST-inclusive value of the Client Liaison Officer contract with AWX in row 13?
F14 supplier Which supplier is associated with the Client Liaison Officer contract valued at 231799.05?
E15 contract What amount including GST was listed in row 15 for the Engagement Officer in Communication & Media?
F16 supplier Which firm is listed for the Client Liaison Officer contract in row 16?
F17 supplier Which supplier filled the Senior CRM Developer requirement in row 17?
E17 contract What is the GST-inclusive contract amount for the Senior CRM Developer in row 17?
F18 supplier Who was the successful supplier for the SharePoint Administrator in row 18?
E18 contract What is the GST-inclusive value of the SharePoint Administrator contract in row 18?
F19 supplier Which company supplied the videoconferencing equipment listed in row 19?
E21 contract What was the value including GST of the Fisheries Biologist contract in row 21?
F21 supplier Who was the successful supplier for the Fisheries Biologist requirement in row 21?
E22 contract How much including GST was the freshwater pump replacement contract?
F22 supplier Who was contracted to replace the freshwater pump in row 22?
E23 contract What was the GST-inclusive value of the flatbed truck procurement in row 23?
""",
    ),
    ("005ade42851831711ec5c9bc675a571e0717135acf62eedae0bdf4525c16603b.xlsm", "Profile Summary Page"): (
        "2694f1f6d4a07692b5088dc3807fc8b5fcca6479b3d9636da0683bf2f354c880",
        """
B2 facilities How many hospital locations are counted by the saved Profile Summary Page?
I12 filter What response status is displayed in the saved hospital profile filters?
I14 filter How is the State-Owned Facilities filter set on the Profile Summary Page?
B20 licensed_beds How many licensed beds including suspended beds are listed for Medical/Surgical Acute care?
C20 patient_days How many patient days does the hospital profile attribute to Medical/Surgical Acute care including GYN/DOU?
D20 discharges How many hospital discharges are shown for Medical/Surgical Acute care?
B21 licensed_beds How many licensed beds does the Perinatal line include, counting LDRP and excluding nursery?
C21 patient_days How many patient days are recorded for Perinatal care in the inpatient utilization section?
D21 discharges What is the saved number of hospital discharges in the Perinatal classification?
C22 patient_days What patient-day count appears for Pediatric Acute care on the hospital summary?
H22 bed_days How many licensed bed days appear in the Pediatric Acute row?
B23 licensed_beds How many licensed beds does the Intensive Care row list?
E23 transfers How many intra-hospital transfers from critical care are recorded on the Intensive Care line?
E24 transfers What is the Coronary Care entry under intra-hospital transfers from critical care?
B25 licensed_beds How many licensed beds appear under Acute Respiratory Care?
D25 discharges How many discharges does the hospital profile report for Acute Respiratory Care?
C26 patient_days What patient-day total is listed for the Burn Center classification?
E26 transfers What transfer count is reported from critical care on the Burn Center line?
B27 licensed_beds How many licensed beds appear for the Intensive Care Newborn Nursery?
H27 bed_days How many licensed bed days does the Intensive Care Newborn Nursery account for?
D28 discharges What is the number of discharges on the Rehabilitation Center line?
C29 patient_days What patient-day subtotal appears for General Acute Care?
B29 licensed_beds What is the General Acute Care subtotal for licensed beds including suspended beds?
C30 patient_days How many patient days are assigned to Acute Psychiatric care?
D31 discharges How many discharges appear for the Chemical Dependency Recovery Hospital category?
B34 licensed_beds What licensed-bed count is associated with Skilled Nursing?
E34 transfers How many intra-hospital transfers from critical care does the Skilled Nursing row show?
B35 licensed_beds Across the Hospital Total row, how many licensed beds are reported?
C35 patient_days What is the patient-day count in the Hospital Total row of the profile?
D35 discharges What is the Hospital Total for discharges in the inpatient utilization section?
B39 births How many live births are attributed to an outpatient Alternate Birthing Center?
B40 births How many inpatient C-section live births are recorded?
B42 births What is the total live birth count under Birthing Data and Services?
G42 birth_weight How many births are recorded below the weight threshold of 5 pounds 8 ounces?
G43 birth_weight How many births are recorded below the weight threshold of 3 pounds 5 ounces?
""",
    ),
    ("edd8b440237af31294b799e850824b1295ffa54aad14c982ffd23c0057123f5c.xlsm", "Workbook"): (
        "af52a08b4b99c8c12a6189b182bb33362c5f5593c783dc032a5587fd8c7181bd",
        """
#0 named_range What cell does the workbook-level Avg_Balances name point to?
#1 named_range Which source cell is assigned to Basic_Shares in the Walmart valuation workbook?
#2 named_range Where does the Company_Name definition read the company's name from?
#3 named_range Which assumption cell is linked by the name Cost_of_Debt?
#4 named_range Which source reference is stored for the Cost_of_Preferred name?
#5 named_range Which DCF input does the workbook-level name Discount_Rate refer to?
#6 named_range Where does the model define Equity_Risk_Premium?
#7 named_range Which model reference supplies the named Forward_Year_1 input?
""",
    ),
    ("edd8b440237af31294b799e850824b1295ffa54aad14c982ffd23c0057123f5c.xlsm", "VBA"): (
        "018f8f3c90c70a3383ea27267c24d0876b305c2cfbddf2c2a76c9d31d0b170d6",
        """
#0 vba_declaration Which Sub is declared at line 2 of the Inputs VBA module?
#1 vba_declaration What is the name of the close-event procedure declared in ThisWorkbook?
#2 vba_declaration Which opening-event Sub appears in the ThisWorkbook module at line 15?
#3 vba_declaration Which procedure is declared in Color_Formats.bas at line 2?
#4 vba_declaration How is the first Sub in Print_Macro.bas named?
#5 vba_declaration What is the identifier of the first Sub in Number_Formats.bas?
#8 vba_declaration What is the third Sub declared in the Decimals module?
#9 vba_declaration Which procedure is declared at the start of the Signs.bas module?
""",
    ),
    ("edd8b440237af31294b799e850824b1295ffa54aad14c982ffd23c0057123f5c.xlsm", "Summary"): (
        "18f914a97edc2810b914483206ea586508a985365636664df92a70276930a0b5",
        """
=E5 cross_sheet_formula What source expression populates the historical heading in Summary cell E5?
=I5 cross_sheet_formula What is the formula reference feeding the projected heading in Summary cell I5?
=D6 cross_sheet_formula What source formula supplies the Summary units header in D6?
E8 net_sales What segment-level net sales figure in millions is saved under the first historical column of Summary?
F8 net_sales What segment-level net sales figure in millions appears in Summary column F?
G8 net_sales What amount in millions does the Summary show for segment-level net sales in column G?
E14 operating_income What operating income in millions appears in Summary column E?
F14 operating_income What is the saved operating income in millions for column F of Summary?
G17 capex What is the segment-level capital expenditure figure in millions under Summary column G?
""",
    ),
    ("edd8b440237af31294b799e850824b1295ffa54aad14c982ffd23c0057123f5c.xlsm", "Graphs"): (
        "92a0023c0bda71d417f89eeae9d0988a7613c6091fc190278695bc360cbafb68",
        """
#0 chart_source Which range supplies the first series of values for the chart anchored at B3 on Graphs?
#1 chart_source Which range provides the category labels for the first series of the chart beginning at Graphs B3?
#2 chart_point What is the first cached value of series 1 in the chart starting at Graphs B3?
#5 chart_point What is the fourth cached value of series 1 in the chart at B3 on Graphs?
#6 chart_source What source range provides the second series of values in the chart anchored at Graphs B3?
#8 chart_point What is the first cached value of the second series in the chart starting at Graphs B3?
#214 chart_title Which title appears on the price-volume chart at B110 on Graphs?
#235 chart_title What is the title of the chart anchored at B135 on Graphs?
""",
    ),
    ("edd8b440237af31294b799e850824b1295ffa54aad14c982ffd23c0057123f5c.xlsm", "WACC"): (
        "e508ba087496a41c2979e011d8b22256b150396cfc89ad94267b993a0164bdaa",
        """
D15 levered_beta What levered beta is listed for Costco Wholesale Corporation in the WACC comparables table?
E15 debt How much debt in millions is shown for Costco in the WACC comparables table?
D16 levered_beta What levered beta is shown for Walgreens Boots Alliance on WACC?
E16 debt How much debt in millions does WACC list for Walgreens Boots Alliance?
D17 levered_beta What is the levered beta of The Kroger Co. in WACC's comparable companies?
E17 debt What debt in millions does the WACC table report for The Kroger Co.?
E18 debt What debt figure in millions does WACC show for Target Corporation?
""",
    ),
}


def reviews(file, sheet):
    key = (file, sheet.name)
    if key not in CHECKED:
        return []
    digest, prompts = CHECKED[key]
    records = []
    for line in prompts.strip().splitlines():
        ref, kind, question = line.split(" ", 2)
        if ref.startswith("#"):
            source_kind, _, value, locator = sheet.extras[int(ref[1:])]
            if source_kind != kind:
                raise ValueError(f"Reviewed source mismatch for {file} {ref}")
        elif ref.startswith("="):
            value, locator = sheet.formulas[ref[1:]], sheet.loc(ref[1:])
        else:
            value, locator = sheet.value(ref), sheet.loc(ref)
        records.append((kind, question, value, locator))
    actual = hashlib.sha256("\n".join(r[2] for r in records).encode()).hexdigest()
    if actual != digest:
        raise ValueError(f"Reviewed answer mismatch for {file} {sheet.name}")
    return records
