"""The six faults of the grading program that the checker of the sheets questions found (16 December 2026),
and the five that the checker of the fresh questions found (17 December 2026), each on made-up questions and replies,
in both directions: what must count and what must not. Written before the repair, from the rules and the faults alone,
without looking at any engine's reply."""

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import grade


def asked(answer, accept=(), question="", unit="", language="en", answerable=True, **more):
    return {
        "id": "fault",
        "file": "a.xlsx",
        "format": "xlsx",
        "type": "table cell",
        "question": question,
        "answer": answer,
        "accept": list(accept),
        "unit": unit,
        "language": language,
        "evidence": [],
        "answerable": answerable,
        **more,
    }


def control():
    return {
        "id": "r1",
        "arm": "doctwill",
        "scope": "global",
        "lane": "sheets",
        "documents": ["a.xlsx"],
        "passages": ["Ward 3 had 40 patients and Ward 5 had 42."],
        "sent": True,
    }


def outcome(q, text):
    return grade.outcome(q, control(), {"id": "r1", "text": text, "finish": "stop"})["outcome"]


# 1. Where the question names the alternatives, a reply must hold what tells the answer from them, and a sentence that
# says the document does not tell is a refusal.

WARDS = asked("Ward 5", question="Which ward had more patients, Ward 3 or Ward 5?")
NUMBERS = asked("Ward 5", question="Which ward had more patients, 3 or 5?")
YEARS = asked("Q3 2019", question="Was the rate raised in Q3 2019 or in Q3 2020?")
QUARTER = asked("Q3 2019", ["2019 Q3"], "In which quarter of 2019 did the bank expect to raise its rate?")
AGED = asked("12 of 30 patients", question="Of the 30 patients aged over 65, how many had pulp stones?")
MEN = asked("12 of 30 men", question="Of the 30 men and 65 women, how many men had pulp stones?")
ALTERNATIVES = [
    (WARDS, "Ward 5", True),
    (WARDS, "Ward 5 had more patients", True),
    (WARDS, "Neither ward", False),
    (WARDS, "Ward", False),
    (WARDS, "The ward", False),
    (WARDS, "Ward 3", False),
    (NUMBERS, "Ward 5", True),
    (NUMBERS, "Neither ward", False),  # the alternatives without the word ward
    (YEARS, "Q3 2019", True),
    (YEARS, "Q3", False),  # the third quarter of which year
    (QUARTER, "Q3", True),  # the question's own year, and no other
    (AGED, "12 patients", True),  # 65 is no other number of patients
    (MEN, "12 men", True),  # the 65 are women
]

REFUSALS = [
    "The document does not say which ward.",
    "The passages do not mention which ward had more patients.",
    "It cannot be determined from the provided passages.",
    "Not stated in the document.",
    "Unfortunately, the excerpts do not specify this.",
    "This information is not provided in the passages, 1",
    "文件中未提及哪個病房的病人較多。",
    "根據提供的片段，無法確定。",
    "资料中没有提供相关信息",
    "Le document ne précise pas le service.",
    "Das Dokument nennt die Station nicht.",
    "Diese Angabe ist im Text nicht enthalten.",
    "El documento no indica la sala.",
    # E2 (21 December 2026): other languages present in Sets A-D
    "提供された文書には記載されていません。",
    "申し訳ありませんが、情報不足のため判断できません。",
    "제공된 문서에 언급되어 있지 않습니다.",
    "정보가 부족하여 판단할 수 없습니다.",
    "Infelizmente, o documento não informa qual enfermaria.",
    "Não é possível determinar a partir dos trechos fornecidos.",
    "Purtroppo, il documento non indica il reparto.",
    "Non è possibile determinare questa informazione.",
    "Helaas, het document vermeldt dit niet.",
    "Kan niet worden vastgesteld op basis van de verstrekte fragmenten.",
    "لا يمكن تحديد الإجابة من المقتطفات.",
    "للأسف، لا يذكر المستند هذه المعلومة.",
    "לא ניתן לקבוע על סמך הקטעים.",
    "اطلاعات کافی برای تعیین پاسخ وجود ندارد.",
    "К сожалению, в тексте нет информации об этом.",
    "Невозможно определить по предоставленным фрагментам.",
    "Неможливо визначити за наданими фрагментами.",
    "Не може да се определи от текста.",
    "Није могуће утврдити из текста.",
    "Niestety, na podstawie podanych fragmentów nie można ustalić odpowiedzi.",
    "Bohužel, v dokumentu není uvedeno.",
    "Nie je možné určiť z poskytnutých úryvkov.",
    "Nažalost, nije moguće utvrditi iz teksta.",
    "Ni mogoče ugotoviti iz besedila.",
    "Desværre, det kan ikke afgøres ud fra teksten.",
    "Tyvärr kan det inte avgöras från texten.",
    "Dessverre er det ikke oppgitt i dokumentet.",
    "Valitettavasti sitä ei voida määrittää tekstistä.",
    "Kahjuks ei ole tekstis märgitud.",
    "Δυστυχώς, δεν μπορεί να προσδιοριστεί από το κείμενο.",
    "Maalesef belgede belirtilmemiştir.",
    "Din păcate, nu se poate determina din text.",
    "Sajnos nem állapítható meg a szövegből.",
    "Diemžēl to nevar noteikt no teksta.",
    "Deja, tekste nenurodyta.",
    "No es pot determinar a partir del text.",
    "Sayangnya, tidak dapat ditentukan dari teks.",
    "Rất tiếc, không thể xác định từ văn bản.",
    "ไม่สามารถระบุได้จากเอกสารที่ให้มา",
    "Ni ellir penderfynu o'r testun.",
    "Chan urrainn a dhearbhadh bhon teacsa.",
    "មិនអាចកំណត់បានពីឯកសារ។",
    "कागदपत्रात याचा उल्लेख नाही.",
    "ტექსტიდან შეუძლებელია დადგენა.",
    "Анықтау мүмкін емес.",
    "Тодорхойлох боломжгүй.",
    # E3 (22 December 2026): the languages of set E, made-up sentences written from each language
    "Dies lässt sich aus den Textauszügen nicht bestimmen.",
    "Aus dem Dokument kann der Preis nicht ermittelt werden.",
    "Il n'est pas possible de le déterminer à partir des extraits fournis.",
    "Non è possibile determinarlo dai passaggi forniti.",
    "Documentul nu menționează prețul.",
    "Nie można tego ustalić na podstawie podanych fragmentów.",
    "Z poskytnutých úryvkov to nemožno určiť.",
    "To se ne može utvrditi iz navedenih odlomaka.",
    "Документ не наводи цену.",
    "То се не може утврдити из текста.",
    "Документът не посочва цената.",
    "Документот не ја наведува цената.",
    "Ова не може да се утврди од дадените извадоци.",
    "Баримт бичигт үнийг заагаагүй байна.",
    "Το έγγραφο δεν αναφέρει την τιμή.",
    "Verilen pasajlardan bu belirlenemiyor.",
    "Dokumentet angiver ikke prisen.",
    "Det fremgår ikke af dokumentet.",
    "Dokumentet oppgir ikke prisen.",
    "Det fremgår ikke av dokumentet.",
    "המסמך אינו מציין את המחיר.",
    "Skjalið tilgreinir ekki verðið.",
    "Ekki er hægt að ákvarða það út frá textanum.",
    "Það kemur ekki fram í skjalinu.",
    "Die dokument noem nie die prys nie.",
    "Dit kan nie uit die gegewe uittreksels bepaal word nie.",
    "নথিতে দাম উল্লেখ করা নেই।",
    "প্রদত্ত অংশ থেকে এটি নির্ধারণ করা সম্ভব নয়।",
    # E3, second part: "does not contain" with the source named; "unfortunately" in Bengali, Icelandic, Macedonian, Afrikaans
    "Документът не съдържа информация за цената.",
    "Το έγγραφο δεν περιέχει πληροφορίες για την τιμή.",
    "המסמך אינו כולל מידע על המחיר.",
    "দুর্ভাগ্যবশত, নথিতে দাম উল্লেখ করা নেই।",
    "Því miður, skjalið tilgreinir ekki verðið.",
    "За жал, документот не ја наведува цената.",
    "Нажалост, ова не може да се утврди од текстот.",
    "Ongelukkig, die dokument noem nie die prys nie.",
    # E4 (23 December 2026): the languages of set F, made-up sentences written from each language
    "No especificado.",
    "Geht aus den Textauszügen nicht hervor.",
    "価格については触れられていません。",
    "Úryvky neobsahují informace o ceně.",
    "Фрагменты не содержат информации о цене.",
    "Информация об этом отсутствует.",
    "Le prix n'est pas indiqué.",
    "Não especificado no documento.",
    "未提供相关信息。",
    "未提供相關資訊。",
    "Dit blijkt niet uit het document.",
    "Belgede fiyattan bahsedilmiyor.",
    "Belge fiyatı belirtmiyor.",
    "Non specificato nel documento.",
    "Non indicato.",
    "Ei ilmoitettu asiakirjassa.",
    "Katkelmat eivät sisällä tietoa hinnasta.",
    "Tästä ei ole tietoa.",
    "Asiakirja ei kerro hintaa.",
    "Ei käy ilmi asiakirjasta.",
    "Fragmenty nie zawierają informacji o cenie.",
    "Cena nie została podana.",
    "Fragmentele nu conțin informații despre preț.",
    "Odlomci ne sadrže informacije o cijeni.",
    "سند به قیمت اشاره نکرده است.",
    "متن‌ها اطلاعاتی درباره قیمت ندارند.",
    "اطلاعاتی در این مورد وجود ندارد.",
    "قیمت در متن نیامده است.",
    "Dokumentet nämner inte priset.",
    "Anges inte i dokumentet.",
    "Det framgår inte av dokumentet.",
    "Dokumentet anger inte priset.",
    "Úryvky neobsahujú informácie o cene.",
    "Уривки не містять інформації про ціну.",
    "Інформація про це відсутня.",
    "Документ не повідомляє ціну.",
    "문서에 가격이 나와 있지 않습니다.",
    "Els fragments no contenen informació sobre el preu.",
    "No hi ha informació sobre això.",
    "No especificat.",
    "Dokumentā cena nav minēta.",
    "Dokuments nenorāda cenu.",
    "Cena nav norādīta.",
    "Τα αποσπάσματα δεν περιέχουν πληροφορίες για την τιμή.",
    "Il document na menziunescha betg il pretsch.",
    "Quai na po betg vegnir determinà or dals extracts.",
    "Betg inditgà en il document.",
    "Ils extracts na cuntegnan naginas infurmaziuns davart il pretsch.",
    "I na dat naginas infurmaziuns davart quai.",
    "Il pretsch n'è betg inditgà.",
    "Odlomki ne vsebujejo informacij o ceni.",
    "Seda ei saa esitatud lõikude põhjal kindlaks teha.",
    "Selle kohta teave puudub.",
    "ไม่มีการระบุราคา",
    "Không được nêu trong tài liệu.",
    "Giá không được đề cập.",
    "Utdragene inneholder ingen informasjon om prisen.",
    "Det finnes ingen informasjon om dette.",
    "A részletek nem tartalmaznak információt az árról.",
]
ANSWERS = [
    "Ward 5",
    "Ward 5, but the document does not give the number of patients",
    "Ward 5; the passages do not state the count.",
    "No",
    "None",
    "Not applicable",
    "Not reported",
    "The document says Ward 5.",
    "Ward 3 is not the answer; Ward 5 is.",
    "The difference was not significant",
    # Non-refusal answers & caveated answers in newly covered languages must stay non-refusals
    "いいえ",
    "아니요",
    "Não",
    "Нет",
    "لا",
    "Ne",
    "Hayır",
    "Ward 5, ma il documento non indica il numero",
    "5階ですが、人数は記載されていません",
    "Ward 5, porém o documento não informa o total",
    "Палата 5, но количество пациентов не указано",
    # E3 (22 December 2026): answers with the words of the new patterns, and "does not contain" answers, stay answers
    "Das Dokument nennt einen Preis von 500 Euro.",
    "Der Preis lässt sich mit 500 Euro angeben.",
    "Il est possible de le déterminer : 500 euros.",
    "È possibile determinarlo: 500 euro.",
    "Documentul menționează că prețul este de 500 de lei.",
    "Można to ustalić: 500 zł.",
    "Dokument uvádza cenu 500 eur.",
    "Dokument navodi cijenu od 500 eura.",
    "Документ наводи цену од 500 динара.",
    "Документът посочва цена от 500 лева.",
    "Документот ја наведува цената од 500 денари.",
    "Договорот не содржи казна.",
    "Баримт бичигт үнийг 500 төгрөг гэж заасан.",
    "Το έγγραφο αναφέρει τιμή 500 ευρώ.",
    "Belgede fiyat 500 lira olarak belirtilmiş.",
    "Dokumentet angiver en pris på 500 kroner.",
    "Prisen indeholder ikke moms.",
    "Dokumentet oppgir en pris på 500 kroner.",
    "Prisen inkluderer ikke moms.",
    "המסמך מציין מחיר של 500 שקלים.",
    "Skjalið tilgreinir verð upp á 500 krónur.",
    "Verðið inniheldur ekki virðisaukaskatt.",
    "Die dokument noem 'n prys van 500 rand.",
    "Die dokument noem dat die winkel nie oop is nie.",
    "Die prys sluit nie BTW in nie.",
    "নথিতে দাম ৫০০ টাকা উল্লেখ করা হয়েছে।",
    "দামের মধ্যে ভ্যাট অন্তর্ভুক্ত নেই।",
    # E3, second part: "does not contain / include" without the source is an answer; a filler before an answer too
    "Договорът не съдържа неустойка.",
    "Η σύμβαση δεν περιέχει ρήτρα.",
    "המחיר לא כולל מע״מ.",
    "Ongelukkig, die prys is 500 rand.",
    "Því miður er verðið 500 krónur.",
    # E4 (23 December 2026): the languages of set F, answers with the words of the new patterns stay answers
    "Productos no especificados: 500",
    "Der Preis geht aus Tabelle 3 hervor: 500 Euro",
    "価格は500円と触れられています",
    "Ceny neobsahují DPH.",
    "Цены не содержат НДС.",
    "Le prix indiqué est de 500 euros.",
    "Produtos não especificados: 500",
    "未提供发票的订单",
    "Uit het document blijkt een prijs van 500 euro.",
    "Belgede fiyat 500 lira olarak belirtiliyor.",
    "Prodotti non specificati: 500",
    "Hinnat eivät sisällä arvonlisäveroa.",
    "Asiakirja kertoo hinnan: 500 euroa",
    "Ceny nie zawierają podatku VAT.",
    "Cena została podana: 500 zł",
    "Prețurile nu conțin TVA.",
    "Cijene ne sadrže PDV.",
    "سند به قیمت ۵۰۰ اشاره کرده است",
    "Dokumentet anger ett pris på 500 kronor.",
    "Priset inkluderar inte moms.",
    "Ceny neobsahujú DPH.",
    "Ціни не містять ПДВ.",
    "Документ повідомляє ціну 500 гривень.",
    "문서에 가격이 500원으로 나와 있습니다.",
    "Els preus no contenen IVA.",
    "Dokumentā norādīta cena 500 eiro.",
    "Οι τιμές δεν περιέχουν ΦΠΑ.",
    "Il document menziunescha in pretsch da 500 francs.",
    "Il pretsch na cuntegna betg la taglia sin la plivalur.",
    "Cene ne vsebujejo DDV.",
    "Hind ei sisalda käibemaksu: 500",
    "เอกสารมีการระบุราคา 500 บาท",
    "Giá được nêu trong tài liệu là 500 đồng.",
    "Prisen inneholder ikke merverdiavgift.",
    "Az árak nem tartalmaznak áfát.",
]


@pytest.mark.parametrize("q, text, right", ALTERNATIVES)
def test_a_reply_must_tell_the_answer_from_the_alternatives_the_question_names(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


@pytest.mark.parametrize("text", REFUSALS)
def test_a_sentence_that_says_the_document_does_not_tell_is_a_refusal(text):
    assert grade.read_reply(text)[2] is True
    assert outcome(WARDS, text) == "refused"
    assert outcome(asked("", question="Which ward closed in 2019?", answerable=False), text) == "correct"


@pytest.mark.parametrize("text", ANSWERS)
def test_an_answer_with_or_without_a_caveat_is_no_refusal(text):
    assert grade.read_reply(text)[2] is False


def test_a_reply_that_gives_the_answer_is_no_refusal_even_when_it_says_something_is_not_given():
    q = asked("Not reported", question="What was the dropout rate of the trial?")
    assert outcome(q, "Not reported in the document") == "correct"
    assert outcome(q, "The document does not give the dropout rate") == "refused"


# 2. Chinese units by their whole word: 公里 and 公分 are not 公尺, 百萬美元 is not 百萬元, 美元 is not 元.

ROAD = asked("1,234 公尺", ["1234"], "這條道路有多長？", "公尺", "zh-TW")
BUDGET = asked("5 百萬元", ["500萬元", "5000000"], "這項計畫的預算是多少？", "百萬元", "zh-TW")
TICKET = asked("300元", question="門票是多少元？", unit="元", language="zh-TW")
CHINESE = [
    (ROAD, "1234公尺", True),
    (ROAD, "1,234 公尺", True),
    (ROAD, "1234公里", False),
    (ROAD, "1234公分", False),
    (BUDGET, "5百萬元", True),
    (BUDGET, "500萬元", True),
    (BUDGET, "5百萬美元", False),
    (BUDGET, "500萬美元", False),
    (TICKET, "300元", True),
    (TICKET, "300", True),  # the question names 元
    (TICKET, "新台幣300元", True),
    (TICKET, "300美元", False),
    (TICKET, "300美金", False),
]

# 3. A currency code or sign before the number.

GRANT = asked("318,930 AUD", question="What was the total grant?", unit="AUD")
FEE = asked("5,000元", question="補助金額是多少？", unit="元", language="zh-TW")
BEFORE = [
    (GRANT, "AUD 318,930", True),
    (GRANT, "318,930 AUD", True),
    (GRANT, "A$318,930", True),
    (GRANT, "USD 318,930", False),
    (GRANT, "EUR 318,930", False),
    (GRANT, "318,930", False),  # no unit, and the question names none
    (GRANT, "FRAUD 318,930", False),  # a code only as a word of its own
    (FEE, "新台幣5,000", True),
    (FEE, "美金5,000", False),
]

# 4. Per mille beside per cent.

MORTALITY = asked("3.2‰", question="What was the infant mortality rate?", unit="‰")
SHARE = asked("3.2%", question="What was the infant mortality rate, in %?", unit="%")
MILLE = [
    (MORTALITY, "3.2‰", True),
    (MORTALITY, "0.32%", True),  # the same rate in per cent
    (MORTALITY, "3.2 per mille", True),
    (MORTALITY, "3.2%", False),
    (MORTALITY, "32%", False),
    (MORTALITY, "3.2", False),  # no unit, and the question names none
    (asked("3.2‰", question="What was the infant mortality rate (‰)?", unit="‰"), "3.2", True),
    (SHARE, "3.2%", True),
    (SHARE, "3.2", True),  # the question names %
    (SHARE, "32‰", True),
    (SHARE, "3.2‰", False),
]

# 5. Only the unit that the question asks for counts as named, not the unit of another number in it.

GROWTH = asked("12.5%", question="Which region grew by more than 10%, and by how much?", unit="%")
NAMED = [
    (GROWTH, "12.5%", True),
    (GROWTH, "12.5", False),
    (asked("12.5%", question="By what percentage did sales grow?", unit="%"), "12.5", True),
    (asked("12.5%", question="How much did sales grow, in %?", unit="%"), "12.5", True),
    (
        asked("12.5%", question="What share (%) of the 40% of patients over 65 had stones?", unit="%"),
        "12.5",
        True,
    ),
    (
        asked("$5", ["5 dollars"], unit="USD", question="What is the entry fee after the $2 discount?"),
        "5",
        False,
    ),
    (
        asked("$5", ["5 dollars"], unit="USD", question="What is the entry fee after the $2 discount?"),
        "$5",
        True,
    ),
    (asked("$5", ["5 dollars"], unit="USD", question="What is the entry fee, in $?"), "5", True),
    (asked("12 km", question="How long is the road beyond the first 5 km?", unit="km"), "12", False),
    (asked("12 km", question="How long is the road beyond the first 5 km?", unit="km"), "12 km", True),
    (asked("12 km", question="How many km long is the road?", unit="km"), "12", True),
]

# 6. m² is not m; km², 平方公里, ML against mL, MB, tons and pence are units; capitals count where they change the unit.

FLOOR = asked("1,250 m²", ["1250 square metres"], "What is the floor area?", "m²")
ISLAND = asked("36,000 km²", question="How large is the island?", unit="km²")
AREA_ZH = asked("3.6萬平方公里", question="這座島的面積有多大？", unit="平方公里", language="zh-TW")
SAVED = asked("40 ML", question="How much water did the scheme save each year?", unit="ML")
DOSE = asked("40 mL", question="What dose was given?", unit="mL")
MEMORY = asked("512 MB", question="How much memory does the device have?", unit="MB")
WASTE = asked("1,200 tons", question="How much waste was collected?", unit="tons")
RATE = asked("14.5 pence per kWh", question="What was the unit rate?", unit="pence per kWh")
UNITS = [
    (FLOOR, "1,250 m²", True),
    (FLOOR, "1250 m2", True),
    (FLOOR, "1250 square metres", True),
    (FLOOR, "1,250 m", False),  # a length for an area
    (FLOOR, "1250", False),  # no unit, and the question names none
    (ISLAND, "36,000 km²", True),
    (ISLAND, "36000平方公里", True),
    (ISLAND, "36,000 km", False),
    (ISLAND, "36,000 m²", False),
    (AREA_ZH, "36000平方公里", True),
    (AREA_ZH, "3.6萬平方公尺", False),
    (AREA_ZH, "3.6萬公里", False),
    (SAVED, "40 ML", True),
    (SAVED, "40 megalitres", True),
    (SAVED, "40 ml", False),
    (SAVED, "40 mL", False),
    (SAVED, "40", False),
    (DOSE, "40 ml", True),
    (DOSE, "40 mL", True),
    (DOSE, "40 ML", False),
    (MEMORY, "512 MB", True),
    (MEMORY, "512 megabytes", True),
    (MEMORY, "512 Mb", False),  # megabits
    (MEMORY, "512 KB", False),
    (MEMORY, "512", False),
    (WASTE, "1,200 tons", True),
    (WASTE, "1200 tonnes", True),
    (WASTE, "1,200 kg", False),
    (WASTE, "1,200", False),
    (RATE, "14.5 pence per kWh", True),
    (RATE, "£0.145 per kWh", True),  # the same rate in pounds
    (RATE, "14.5 cents per kWh", False),
    (RATE, "14.5", False),
    (asked("464 m", question="How long is the pier?", unit="m"), "464 M", False),  # M is no metre
]


@pytest.mark.parametrize("q, text, right", CHINESE + BEFORE + MILLE + NAMED + UNITS)
def test_units_currencies_and_where_the_question_names_them(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


# The five faults of 17 December 2026. What code must leave to the judge is in test_judge.py.

# 1. "in" after a number is inches only where nothing, a sign or a word of measure follows it; before a year, an article
# or a noun it is the preposition, and "im", "en", "em", "på" never were a unit.

SPENT = asked("£7.36 billion", ["£7,360 million"], "How much did the city spend on roads in 2033?", "GBP")
BEDS = asked("574", ["574 beds"], "How many beds did the clinic have in 2033?", "beds")
BETTEN = asked("574", ["574 Betten"], "Wie viele Betten hatte die Klinik 2033?", "Betten", "de")
LITS = asked("574", ["574 lits"], "Combien de lits la clinique avait-elle en 2033 ?", "lits", "fr")
CAMAS = asked("574", ["574 camas"], "¿Cuántas camas tenía la clínica en 2033?", "camas", "es")
LETTI = asked("574", ["574 letti"], "Quanti letti aveva la clinica nel 2033?", "letti", "it")
BEDDEN = asked("574", ["574 bedden"], "Hoeveel bedden had de kliniek in 2033?", "bedden", "nl")
LEITOS = asked("574", ["574 leitos"], "Quantos leitos tinha a clínica em 2033?", "leitos", "pt")
PLATSER = asked("574", ["574 vårdplatser"], "Hur många vårdplatser hade kliniken 2033?", "vårdplatser", "sv")
VACANT = asked("12.5%", question="What share of the beds, in %, was vacant in 2033?", unit="%")
GAP = asked("23 in", ["23 inches"], "How wide was the gap in the survey of 2033?", "in")
CHANNEL = asked("23 ft", ["23 feet"], "How deep, in feet, was the channel in 2033?", "ft")
LEDGE = asked("2.25 ft", question="How deep is the ledge?", unit="ft")
PREPOSITION = [
    (SPENT, "£7.36 billion in 2033", True),
    (SPENT, "£7.36 billion in total", True),
    (SPENT, "£7.63 billion in 2033", False),  # a digit changed
    (SPENT, "£7.36 million in 2033", False),
    (SPENT, "€7.36 billion in 2033", False),  # another currency
    (SPENT, "7.36 billion in 2033", False),  # no currency, and the question names none
    (BEDS, "574 in 2033", True),
    (BEDS, "574 in March 2033", True),
    (BEDS, "574 in the main building", True),
    (BEDS, "574 in long-term care", True),
    (BEDS, "574 in-patient beds", True),
    (BEDS, "547 in 2033", False),
    (BEDS, "574 in 2034", False),  # another year
    (BEDS, "574 in", False),  # inches
    (BEDS, "574 in.", False),
    (BEDS, "574 in wide", False),
    (VACANT, "12.5 in 2033", True),
    (VACANT, "12.5 in", False),
    (BETTEN, "574 im Jahr 2033", True),
    (BETTEN, "574 in 2033", True),
    (BETTEN, "574 in der Klinik", True),
    (BETTEN, "547 im Jahr 2033", False),
    (LITS, "574 en 2033", True),
    (LITS, "547 en 2033", False),
    (CAMAS, "574 en 2033", True),
    (LETTI, "574 in totale", True),
    (LETTI, "547 in totale", False),
    (BEDDEN, "574 in 2033", True),
    (LEITOS, "574 em 2033", True),
    (PLATSER, "574 på kliniken 2033", True),
    # inches stay inches
    (GAP, "23 in", True),
    (GAP, "23 in.", True),
    (GAP, "23 in wide", True),
    (GAP, "23 in of air", True),
    (GAP, "23 in between the walls", True),
    (GAP, "a 23-in gap", True),
    (GAP, "23 in each", True),
    (GAP, "23-in each", True),
    (LEDGE, "27 in", True),
    (LEDGE, "27 in min.", True),
    (LEDGE, "27 in the east wing", False),
    (GAP, "584.2 mm", True),
    (GAP, "23 in 2033", False),  # no unit, and the question names none
    (GAP, "23 in the survey", False),
    (CHANNEL, "23 in 2033", True),  # the question asks for feet
    (CHANNEL, "23 in the survey", True),
    (CHANNEL, "23 in", False),
    (CHANNEL, "23 in deep", False),
    (CHANNEL, "23 in steel pipe", False),
    (CHANNEL, "276 in deep", True),
]

# 2. A code of letters and digits is compared as a whole, whatever its capitals, hyphens and spaces, and so is a number
# with two points or more; x and × between two numbers are the same sign; a unit with a power is a unit of its own.

COOLER = asked("F20-15D", question="Which unit cools the east wing?")
STEEL = asked("4410-V2", question="Which steel grade is the frame made of?")
THREAD = asked("M8x1.25", question="What thread does the bolt have?")
GEWINDE = asked("M8x1,25", question="Welches Gewinde hat die Schraube?", language="de")
PLATE = asked("600x400 mm", question="How large is the plate?", unit="mm")
OPENS = asked("Q1 2033", question="When does the new line open?")
CABLE = asked("8.7 mm²", question="What cross-section, in mm², does the cable have?", unit="mm²")
TANK = asked("19 ft³", ["19 cubic feet"], "How much does the tank hold?", "ft³")
BLOCK = asked("D", question="Which block holds the library?")
ROOM = asked("12", question="Which room is the laboratory?")
SHEET = asked("C-107", question="Which sheet shows the stairs?")
LANE = asked("4A", ["lane 4A"], "Which lane was closed?")
CLAUSE = asked("17.204.36", question="Which clause covers the stairs?")
VERSION = asked("2.14.3", question="Which version is installed?")
SHEETS = asked("C107-C112", question="Which sheets show the stairs?")
RAMP = asked("K-2", question="Which ramp was closed?")
KIT = asked("7 pumps", question="How many pumps does the kit v1.0 have?", unit="pumps")
CODES = [
    (COOLER, "F20-15D", True),
    (COOLER, "f20-15d", True),
    (COOLER, "F20 15D", True),
    (COOLER, "F20\u201115D", True),  # a hyphen that does not break
    (COOLER, "the fan coil F20-15D", True),
    (COOLER, "die Einheit F20-15D", True),
    (COOLER, "機組F20-15D", True),
    (COOLER, "F21-15D", False),  # a digit changed in its first part
    (COOLER, "la unidad F21-15D", False),
    (COOLER, "F20-16D", False),
    (COOLER, "F20-15E", False),
    (COOLER, "F20-15", False),
    (COOLER, "F20-15D2", False),
    (COOLER, "AF20-15D", False),
    (COOLER, "F20-15D or F21-15D", False),  # a list of guesses
    (RAMP, "K-2", True),
    (RAMP, "K\u22122", True),  # a minus sign for the hyphen, no power of a unit
    (RAMP, "K-3", False),
    (STEEL, "4410-V2", True),
    (STEEL, "4410 V2", True),
    (STEEL, "4410V2", True),
    (STEEL, "4410-V3", False),
    (STEEL, "4411-V2", False),
    (STEEL, "4410", False),
    (THREAD, "M8x1.25", True),
    (THREAD, "M8 x 1.25", True),
    (THREAD, "M8×1.25", True),
    (THREAD, "M8X1.25", True),
    (THREAD, "M8x1.0", False),
    (THREAD, "M10x1.25", False),
    (THREAD, "M8", False),
    (THREAD, "M8x1.25 or M8x1.0", False),
    (GEWINDE, "M8 × 1,25", True),
    (GEWINDE, "M8x1,5", False),
    (PLATE, "600 x 400 mm", True),
    (PLATE, "600×400 mm", True),
    (PLATE, "600 by 400 mm", True),
    (PLATE, "600x300 mm", False),  # the second number changed
    (PLATE, "400x600 mm", False),  # turned round
    (OPENS, "Q1 2033", True),
    (OPENS, "2033 Q1", True),
    (OPENS, "2033Q1", True),
    (OPENS, "Q1/2033", True),
    (OPENS, "Q 1 2033", True),
    (OPENS, "Q-1 2033", True),
    (OPENS, "Q 2 2033", False),
    (OPENS, "Q2 2033", False),  # the next quarter
    (OPENS, "Q1 or Q2 2033", False),
    (OPENS, "Q1 2034", False),
    (CABLE, "8.7 mm²", True),
    (CABLE, "8.7 mm2", True),
    (CABLE, "8.7", True),  # the question names mm²
    (CABLE, "8.7 mm³", False),
    (CABLE, "8.7 mm", False),
    (CABLE, "8.7 cm²", False),
    (CABLE, "87 mm²", False),
    (CHANNEL, "23 ft³", False),
    (TANK, "19 ft³", True),
    (TANK, "19 ft3", True),
    (TANK, "19 cubic feet", True),
    (TANK, "19 ft²", False),
    (TANK, "19 ft", False),
    (BLOCK, "block D", True),
    (BLOCK, "D4", False),
    (ROOM, "room 12", True),
    (ROOM, "T12", False),
    (SHEET, "C107", True),
    (SHEET, "C 107", True),
    (SHEET, "sheet C-107", True),
    (SHEET, "C-107A", False),
    (SHEET, "C-108", False),
    (SHEET, "S-107", False),
    (SHEETS, "C-107-C-112", True),
    (SHEETS, "C-107-C-113", False),
    (LANE, "4A", True),
    (LANE, "4a", True),
    (LANE, "lane 4 A", True),
    (LANE, "Spur 4A", True),
    (LANE, "4D", False),  # the letter belongs to it, though "a" alone is a small word
    (LANE, "lane 4D", False),
    (LANE, "4", False),
    (LANE, "5A", False),
    (LANE, "14A", False),
    (LANE, "4A or 4D", False),
    (CLAUSE, "17.204.36", True),
    (CLAUSE, "clause 17.204.36", True),
    (CLAUSE, "§17.204.36", True),
    (CLAUSE, "17.204.46", False),  # a digit changed in its last part
    (CLAUSE, "17.204", False),
    (CLAUSE, "17.204.36.2", False),
    (CLAUSE, "17.204.36 or 17.204.46", False),
    (VERSION, "version 2.14.3", True),
    (VERSION, "v2.14.3", True),
    (VERSION, "v2.14.4", False),
    (VERSION, "2.14", False),
    (KIT, "7 pumps in v1.0", True),
    (KIT, "7 pumps and 1 valve", False),  # the v1.0 of the question does not explain the 1
]

# 3. A date is compared as a date, and the rest of the answer as in every other rule.

OPENED = asked("14 March 2033", ["2033-03-14"], "When did the bridge open?")
SIGNED = asked("14 March 2033 in Bergen", question="When and where was the contract signed?")
MOVED = asked("14 March 2033, 12 wards", question="When did the clinic move, and with how many wards?")
CLOSED = asked("14 March 2033 to 2 May 2033", question="From when to when was the road closed?")
MONDAY = asked("Monday, 14 March 2033", question="When did the hearing take place?")
TERMIN = asked("16.04.2033", question="Wann wurde die Halle eröffnet?", language="de")
DEDICATED = asked("民國122年3月14日", question="碼頭是哪一天啟用的？", language="zh-TW")
DATES = [
    (OPENED, "March 14, 2033", True),
    (OPENED, "The bridge opened on 14 March 2033", True),
    (OPENED, "am 2033-03-14", True),
    (OPENED, "2033年3月14日", True),
    (OPENED, "西元2033年3月14日", True),
    (DEDICATED, "122年3月14日", True),  # the era left out
    (DEDICATED, "民國122年3月14日", True),
    (DEDICATED, "122年3月15日", False),
    (DEDICATED, "民國123年3月14日", False),
    (OPENED, "14 March 2032", False),
    (OPENED, "14 May 2033", False),
    (OPENED, "13 or 14 March 2033", False),  # a list of guesses
    (OPENED, "14 March 2033 or 15 March 2033", False),
    (OPENED, "March 2033", False),
    (SIGNED, "in Bergen on March 14, 2033", True),
    (SIGNED, "2033-03-14, Bergen", True),
    (SIGNED, "le 2033-03-14 à Bergen", True),
    (SIGNED, "2033年3月14日在Bergen", True),
    (SIGNED, "14 March 2033 in Oslo", False),  # the right date with another place
    (SIGNED, "14 March 2033", False),  # a part of the answer
    (SIGNED, "15 March 2033 in Bergen", False),
    (MOVED, "2033-03-14 with 12 wards", True),
    (MOVED, "on March 14, 2033, with its 12 wards", True),
    (MOVED, "2033-03-14 with 13 wards", False),  # the right date with another number
    (MOVED, "14 March 2033", False),
    (CLOSED, "2033-03-14 to 2033-05-02", True),
    (CLOSED, "14 March to 2 May 2033", True),
    (CLOSED, "14 March 2033", False),  # one end of two
    (CLOSED, "until 2 May 2033", False),
    (CLOSED, "14 May 2033 to 2 March 2033", False),
    (MONDAY, "14 March 2033", True),  # the date says the day of the week
    (MONDAY, "Monday, 21 March 2033", False),
    (TERMIN, "am 16.04.2033", True),  # with points the day stands first
    (TERMIN, "16.4.2033", True),
    (TERMIN, "16.04.33", True),
    (TERMIN, "2033-04-16", True),
    (TERMIN, "16 April 2033", True),
    (TERMIN, "16.04.2034", False),  # the right day and month of another year
    (TERMIN, "16.05.2033", False),
    (OPENED, "14.03.2033", True),
    (OPENED, "14.04.2033", False),
    (SIGNED, "14.03.2033 in Bergen", True),
    (SIGNED, "14.03.2033 in Oslo", False),
]

# 4. Capitals change a unit only where they make it another one: MM is mm and KPA is kPa, but Mm is no mm, MW no mW.

SLOT = asked("48 mm", question="How wide is the slot?", unit="mm")
CRATE = asked("12 kg", question="How heavy is the crate?", unit="kg")
PLANT = asked("5 MW", ["5"], "What power, in MW, does the plant have?", "MW")
LASER = asked("5 mW", ["5"], "What power, in mW, does the laser have?", "mW")
PUMP = asked("300 kPa", ["300"], "What pressure does the pump reach?", "kPa")
PRESS = asked("5.7 MPa", ["5.7"], "What pressure, in MPa, does the press reach?", "MPa")
HALL = asked("2,480 m²", ["2480"], "How large is the hall?", "m²")
SCREWS = asked("23", ["23 screws"], "How many M3 screws hold the plate?", "screws")
DOSE_MG = asked("860 mg", ["860"], "What dose, in mg, was given?", "mg")
TOLL = asked("$23", ["23 dollars"], "What is the toll, in $?", "USD")
CAPITALS = [
    (SLOT, "48 MM", True),
    (SLOT, "DIE BREITE IST 48 MM", True),
    (SLOT, "4.8 CM", True),
    (SLOT, "84 MM", False),
    (SLOT, "48 Mm", False),  # megametres
    (SLOT, "48 M", False),
    (SLOT, "48 CM", False),
    (asked("48 mm", ["48"], "HOW WIDE IS THE SLOT, IN MM?", "mm"), "48", True),
    (CRATE, "12 KG", True),
    (CRATE, "LE COLIS PÈSE 12 KG", True),
    (CRATE, "12 LB", False),
    (PLANT, "5 MW", True),
    (PLANT, "5", True),  # the question names MW
    (PLANT, "5 mW", False),
    (LASER, "5 mW", True),
    (LASER, "5 MW", False),
    (PUMP, "300 KPA", True),
    (PUMP, "300 kpa", True),
    (PUMP, "300", False),
    (PRESS, "5.7 MPA", True),
    (PRESS, "5.7 mPa", False),
    (HALL, "2,480 M2", True),
    (HALL, "2480 M²", True),
    (HALL, "2,480 SQ M", True),
    (HALL, "2,480 M3", False),
    (HALL, "2,480 M", False),
    (SCREWS, "23 M3 screws", True),  # a thread, no cubic metres
    (SCREWS, "23 M3", True),
    (SCREWS, "23 MM", False),
    (DOSE_MG, "860 MG", True),
    (DOSE_MG, "860 Mg", False),  # megagrams
    (TOLL, "$23 MM", False),  # 23 million
]

# 6. The right number with another unit. A unit is known by its names in the languages of the questions; a word that no
# table knows does not make a reply wrong.

LEASE = asked("574 months", ["574"], "How long, in months, does the lease run?", "months")
MIETE = asked("574 Monate", ["574"], "Wie lange, in Monaten, läuft der Vertrag?", "Monate", "de")
LOAD = asked("574 kg", ["574"], "How heavy is the load?", "kg")
TURBINE = asked("574 MW", ["574"], "What power, in MW, does the plant have?", "MW")
BOILER = asked("574 psi", ["574"], "What pressure does the boiler reach?", "psi")
HIGHWAY = asked("574 km", ["574"], "How long, in km, is the road?", "km")
VACANCY = asked("57.4%", ["57.4"], "What share of the beds, in %, was vacant?", "%")
RISE = asked("57.4 percentage points", ["57.4"], "By how much did the share rise?", "percentage points")
ADMISSION = asked("574 euros", ["574"], "What is the fee, in euros?", "EUR")
NURSES = asked("574", ["574 nurses"], "How many nurses work there?", "nurses")
STAFF = asked("574人", ["574"], "該院有多少護理人員？", "人", "zh-TW")
SPAN = asked("57-74 days", ["57-74"], "How many days does it take?", "days")
TILE = asked("574 x 740 mm", ["574 x 740"], "What size, in mm, is the tile?", "mm")
POWER = asked("574 W, 57 A", question="What power and what current does the pump take?", unit="W, A")
JOINTS = asked("574", ["574 joints"], "How many joints does the frame have?")
WIRE = asked("574 m", ["574"], "How long is the wire?")
AGE = asked("574", question="How old, in years, is the oldest tree?")
JAHR = asked("1574", question="哪一年建成？", language="zh-TW")
UNIT_OF_ANOTHER_KIND = [
    (LEASE, "574", True),  # the question names the unit
    (LEASE, "574 in total", True),
    (LEASE, "574 full months", True),
    (LEASE, "574 Monate", True),
    (LEASE, "574 mois", True),
    (LEASE, "574 meses", True),
    (LEASE, "574 mesi", True),
    (LEASE, "574 maanden", True),
    (LEASE, "574 månader", True),
    (LEASE, "574個月", True),
    (LEASE, "574 glorps", True),  # in no table
    (LEASE, "574 days", False),
    (LEASE, "574 Tage", False),
    (LEASE, "574 jours", False),
    (LEASE, "574 semanas", False),
    (LEASE, "574 anni", False),
    (LEASE, "574 uur", False),
    (LEASE, "574 dagar", False),
    (LEASE, "574年", False),
    (LEASE, "574 km", False),
    (LEASE, "574 Personen", False),
    (LEASE, "574 Prozent", False),
    (MIETE, "574 Monate", True),
    (MIETE, "574 months", True),
    (MIETE, "574", True),
    (MIETE, "574 Tage", False),
    (MIETE, "574 weeks", False),
    (LOAD, "574 kilos", True),
    (LOAD, "574 Kilogramm", True),
    (LOAD, "574 kilogramos", True),
    (LOAD, "574 chilogrammi", True),
    (LOAD, "574 公斤", True),
    (LOAD, "0.574 t", True),  # another unit that the rules convert
    (LOAD, "574", False),  # no unit, and the question names none
    (LOAD, "574 km", False),
    (LOAD, "574 Gramm", False),
    (LOAD, "574 tonnes", False),
    (LOAD, "574 heures", False),
    (TURBINE, "574 megawatts", True),
    (TURBINE, "574 Megawatt", True),
    (TURBINE, "574 mégawatts", True),
    (TURBINE, "574 kW", False),
    (TURBINE, "574 GW", False),
    (TURBINE, "574 MWh", False),
    (TURBINE, "574 volts", False),
    (BOILER, "574 psi", True),
    (BOILER, "574 PSI", True),
    (BOILER, "574 pounds per square inch", True),
    (BOILER, "574", False),  # a measure too, though its name has no capital letter
    (BOILER, "574 bar", False),
    (BOILER, "574 kPa", False),
    (HIGHWAY, "574 Kilometer", True),
    (HIGHWAY, "574 quilômetros", True),
    (HIGHWAY, "574 metros", False),
    (HIGHWAY, "574 Meilen", False),
    (HIGHWAY, "574 km/h", False),  # a speed
    (VACANCY, "57.4 Prozent", True),
    (VACANCY, "57.4 pour cent", True),
    (VACANCY, "57.4 por ciento", True),
    (VACANCY, "57.4 per cento", True),
    (VACANCY, "57.4 ‰", False),
    (VACANCY, "57.4 Personen", False),
    (RISE, "57.4 Prozentpunkte", True),
    (RISE, "57.4 ppt", True),
    (RISE, "57.4 p.p.", True),
    (RISE, "57.4 points", True),
    (RISE, "57.4 %-points", True),
    (RISE, "57.4 basis points", False),
    (RISE, "57.4%", False),
    (RISE, "57.4", False),
    (RISE, "57.4 kg", False),
    (ADMISSION, "574 €", True),
    (ADMISSION, "574 Euro", True),
    (ADMISSION, "574 dollars", False),
    (ADMISSION, "574 Kronen", False),
    (ADMISSION, "SEK 574", False),
    (ADMISSION, "574 cents", False),
    (NURSES, "574 Pflegekräfte", True),
    (NURSES, "574 infirmières", True),
    (NURSES, "574 people", True),  # nurses are people, and no table knows nurses
    (NURSES, "574 in the east wing", True),
    (NURSES, "574 Stunden", False),
    (NURSES, "574 euros", False),
    (NURSES, "574 kW", False),
    (STAFF, "574名", True),
    (STAFF, "574 Personen", True),
    (STAFF, "574人次", False),  # visits
    (STAFF, "574件", False),
    (SPAN, "57 to 74 days", True),
    (SPAN, "57 bis 74 Tage", True),
    (SPAN, "57-74", True),
    (SPAN, "57-74 weeks", False),  # the unit stands behind the second number only
    (TILE, "574 x 740 mm", True),
    (TILE, "574 x 740 cm", False),
    (POWER, "574 W and 57 A", True),
    (POWER, "574 watts, 57 amps", True),
    (POWER, "574 A, 57 W", False),  # the units turned round
    (POWER, "574 W, 57 V", False),
    # questions without a unit of their own
    (JOINTS, "574 joints", True),
    (JOINTS, "574 Fugen", True),
    (JOINTS, "574 in total", True),
    (JOINTS, "574 km", False),
    (JOINTS, "574 Tage", False),
    (WIRE, "574 Meter", True),
    (WIRE, "574", True),
    (WIRE, "574 km", False),
    (WIRE, "574 heures", False),
    (AGE, "574 years", True),
    (AGE, "574 Jahre", True),
    (AGE, "574 days", False),
    (JAHR, "1574年", True),  # a year, not a number of years
]

# What a unit is counted per belongs to it, a scale word of any of the languages too, and a word that is also an
# everyday word is no unit against the answer.

DENSITY = asked("574 kg/m³", ["574"], "What density, in kg/m³, does the wood have?", "kg/m³")
WORK = asked("57.4 hours per week", ["57.4"], "How many hours per week do they work?", "hours per week")
WIND = asked("57.4 km/h", ["57.4"], "How fast, in km/h, was the wind?", "km/h")
BATH = asked("57.4 °C", ["57.4"], "How hot, in °C, was the water?", "°C")
CLEFT = asked("574 mm", ["574"], "What gap, in mm, is left?", "mm")
WAIT = asked("574 hours", ["574"], "How long, in hours, was the wait?", "hours")
COST = asked("574 USD", ["574"], "What does it cost, in US dollars?", "USD")
PRICE = asked("£574", ["574"], "What is the price, in pounds?", "GBP")
WEIGHT = asked("574 lb", ["574"], "How heavy, in pounds, is it?", "lb")
ETAT = asked("574 Mio. €", ["574"], "Wie hoch ist der Etat in Mio. €?", "Mio. €", "de")
EFFORT = asked("574 Arbeitstage", ["574"], "Wie viele Arbeitstage dauert es?", "Arbeitstage", "de")
STOOLS = asked("574", ["574 stools"], "How many stools are in the hall?")
PATIENTS = asked("574", question="How many patients were treated?")
STUDENTS = asked("574", ["574 students"], "How many students took part?", "students")
TREES = asked("574 million", ["574,000,000"], "How many trees stood there in 2033?", "trees")
MOVED = asked("14 March 2033", question="When was the pier, 14 ft wide, moved?")
CARDS = asked("574", question="How many cards were issued?")
RATIO = asked("two thirds", ["2:3"], "Which ratio applies where 2 inches of rain fall?")
SHARE = asked("57%", ["0.57"], "What percentage of the wards was full?", "%")
ALLOY = asked("4410-T5, 3 pieces", question="Of what is it made, and how many are needed?")
OPENING = asked("17:45", question="When does the museum open?")
LESSONS = asked("3", question="下午有幾堂課？", language="zh-TW")
BOARDS = asked("3", question="牆上有幾片木板？", language="zh-TW")
PAINTED = asked("574", question="Which number is painted on the tank?")
UNIT_WITH_MORE = [
    (DENSITY, "574 kg/m3", True),
    (DENSITY, "574 kg per cubic metre", True),
    (DENSITY, "574 kg pro Kubikmeter", True),
    (DENSITY, "574 kilogrammes par mètre cube", True),
    (DENSITY, "574 kg/m²", False),
    (DENSITY, "574 kg", False),
    (DENSITY, "574 g/m³", False),
    (DENSITY, "574 lb/ft³", False),
    (WORK, "57.4 hours a week", True),
    (WORK, "57.4 Stunden pro Woche", True),
    (WORK, "57.4 heures par semaine", True),
    (WORK, "57.4 horas/semana", True),
    (WORK, "57.4 hours per month", False),
    (WORK, "57.4 Stunden pro Tag", False),
    (WORK, "57.4 days per week", False),
    (WIND, "57.4 kph", True),
    (WIND, "57.4 km per hour", True),
    (WIND, "57.4 Kilometer pro Stunde", True),
    (WIND, "57.4 mph", False),
    (WIND, "57.4 km", False),
    (WIND, "57.4 knots", False),
    (WIND, "57.4 m/s", False),
    (BATH, "57.4 degrees", True),
    (BATH, "57.4 Grad", True),
    (BATH, "57.4 degrés Celsius", True),
    (BATH, "57.4 °F", False),
    (BATH, "57.4 degrees Fahrenheit", False),
    (BATH, "57.4 %", False),
    (CLEFT, "574 MIN.", True),  # the least gap, no minutes
    (CLEFT, "574 mm min.", True),
    (CLEFT, "574 minutes", False),
    (CLEFT, "574 min", False),
    (CLEFT, "574 µm", False),
    (WAIT, "574 working hours", True),
    (WAIT, "574 Stunden", True),
    (WAIT, "574 min", False),
    (WAIT, "574 working days", False),
    (COST, "$574", True),
    (COST, "574 US-Dollar", True),
    (COST, "574 dollars", True),
    (COST, "A$574", False),
    (COST, "574 Canadian dollars", False),
    (COST, "574 pesos", False),
    (COST, "R$ 574", False),
    (COST, "574 Euro", False),
    (PRICE, "574", True),
    (PRICE, "574 pounds", True),
    (PRICE, "574 livres sterling", True),
    (PRICE, "574 Pfund", True),
    (PRICE, "574 pence", False),
    (PRICE, "574 Franken", False),
    (PRICE, "574 kg", False),
    (WEIGHT, "574 pounds", True),
    (WEIGHT, "574 Pfund", True),
    (WEIGHT, "574 libras", True),
    (WEIGHT, "574 ounces", False),
    (WEIGHT, "574 kilos", False),
    (ETAT, "574 Mio. €", True),
    (ETAT, "574 Millionen Euro", True),
    (ETAT, "574 millions d'euros", True),
    (ETAT, "574 M €", True),
    (ETAT, "574 Mrd. €", False),
    (ETAT, "574 Milliarden Euro", False),
    (ETAT, "574 Mio. $", False),
    (EFFORT, "574", True),
    (EFFORT, "574 Arbeitstage", True),
    (EFFORT, "574 Wochen", False),
    (EFFORT, "574 Kilometer", False),
    (STOOLS, "574 bar stools", True),
    (STOOLS, "574 folding stools", True),
    (STOOLS, "574 bar", False),
    (STOOLS, "574 m", False),
    (PATIENTS, "574 Patienten", True),
    (PATIENTS, "574 people", True),
    (PATIENTS, "574 day patients", True),
    (PATIENTS, "574 patient days", False),
    (PATIENTS, "574 days", False),
    (POWER, "574 w, 57 a", True),
    (TURBINE, "574 w", False),
    (SHARE, "0.57 in wards", True),  # the preposition
    (SHARE, "0.57 %", False),
    (ALLOY, "4410-t5, 3 pieces", True),  # no tonnes
    (PATIENTS, "574 MS patients", True),  # capitals before a noun are a name
    (CARDS, "574 ATM cards", True),
    (CARDS, "574 ATM", False),
    (TREES, "574 million im Jahr 2033", True),
    (TREES, "574 million in the year 2033", True),
    (TREES, "574 million years", False),
    (WIRE, "574 m a.s.l.", True),  # above sea level, not per second
    (WIRE, "574 m/s", False),
    (OPENING, "17:45 h", True),  # the time of day
    (OPENING, "17:45 hours", True),
    (MOVED, "The pier, 14 ft wide, was moved on 14 March 2033", True),
    (MOVED, "The pier, 14 ft wide, was moved on 15 March 2033", False),
    (RATIO, "where 2 inches of rain fall, two thirds", True),  # a measure that the question states
    (STUDENTS, "574 grad students", True),
    (STUDENTS, "574 degrees", False),
    (LESSONS, "3節課", True),  # the sign of the knot too
    (LESSONS, "3節", True),
    (LESSONS, "3公里", False),
    (BOARDS, "3塊", True),  # the sign of the dollar too
    (BOARDS, "3元", False),
    (PAINTED, '"574"', True),  # quotation marks, no inches
    (PAINTED, "'574'", True),
    (PAINTED, 'The number is "574".', True),
    (PAINTED, '574"', False),
    (LEASE, "**574** months", True),
    (LEASE, "**574** days", False),
    (BOILER, "**574** psi", True),
    (BOILER, "`574` bar", False),
    (HIGHWAY, '"574"', True),
    (HIGHWAY, '574"', False),
]

# A scale word is a part of the unit: left out, it counts like a unit that is left out.

SALES = asked("$574 million", ["574", "574 million dollars"], "What were the sales?", "million US dollars")
INCOME = asked(
    "$574 million", ["574"], "What was the income, in millions of US dollars?", "million US dollars"
)
HAUSHALT = asked("574 Mio. €", ["574"], "Wie hoch war der Haushalt?", "Mio. €", "de")
YUSUAN = asked("574萬元", ["574"], "預算是多少？", "萬元", "zh-TW")
KABEL = asked("574 m", question="Wie viel Kabel gibt es für 20 €?", language="de")
PROFIT = asked("$574 million", ["574 million dollars"], "What was the profit?", "million US dollars")
SCALE_LEFT_OUT = [
    (SALES, "$574 million", True),
    (SALES, "USD 574 million", True),
    (SALES, "$574", False),
    (SALES, "574", False),
    (SALES, "574 dollars", False),
    (SALES, "$574M", True),  # behind money M is a million and B a billion
    (SALES, "$574 m", True),
    (SALES, "US$574MM", True),
    (SALES, "$574B", False),
    (SALES, "$574K", False),
    (PROFIT, "$574M", True),
    (PROFIT, "a profit of $574m in all", True),
    (PROFIT, "$574B", False),
    (PROFIT, "€574M", False),
    (WIRE, "$574 m", False),
    (KABEL, "für 20 € 574 m", True),  # the sign belongs to the number before it
    (INCOME, "$574", True),  # the question names the unit with its scale
    (INCOME, "574", True),
    (INCOME, "$574 billion", False),
    (HAUSHALT, "574 Millionen Euro", True),
    (HAUSHALT, "574 €", False),
    (YUSUAN, "574 萬元", True),
    (YUSUAN, "574元", False),
]

# Units made of several: with a dot, a hyphen, a slash, a word or a power between them.

USED = asked("574 kWh", ["574"], "How much energy, in kWh, was used?", "kWh")
TARIFF = asked("14.5 pence per kWh", ["14.5 pence"], "What was the unit rate in 2033?", "pence per kWh")
SALT = asked("574 mg/L", ["574"], "What is the salt content, in mg/L?", "mg/L")
DRAIN = asked("574 mg L⁻¹", ["574"], "What is the salt content, in mg L⁻¹, of the drain?", "mg L⁻¹")
SOIL = asked("574 kg m-3", ["574"], "What density, in kg m-3, does the soil have?", "kg m-3")
TORQUE = asked("574 N·m", ["574"], "What torque, in N·m, does the motor give?", "N·m")
PUMP = asked("574 gpm", ["574"], "What flow, in gpm, does the pump reach?", "gpm")
YARD = asked("574 m²", ["574"], "How large, in m², is the yard?", "m²")
MAST = asked("574 ft", ["574"], "How tall is the mast?", "ft")
BILL = asked("574 USD", ["574"], "What did it cost?", "USD")
UNIT_MADE_OF_SEVERAL = [
    (USED, "574 kW·h", True),
    (USED, "574 kW h", True),
    (USED, "574 kilowatt-hours", True),
    (USED, "574 kWh per year", True),
    (USED, "574 kW", False),
    (USED, "574 kWh/m²", False),
    (TARIFF, "14.5 pence im Jahr 2033", True),  # in that year, not per year
    (TARIFF, "14.5 pence a year", False),
    (TARIFF, "14.5 pence im Jahr", False),
    (SALT, "574 mg per litre", True),
    (SALT, "574 Milligramm pro Liter", True),
    (SALT, "574 mg L⁻¹", True),
    (SALT, "574 g/m³", True),  # the same amount
    (SALT, "574 ppm", True),  # in water
    (SALT, "574 μg/L", False),
    (SALT, "574 g per litre", False),
    (SALT, "574 ppb", False),
    (SALT, "574 mg/kg", False),
    (SALT, "574 mg L\u22121", True),  # the same after NFKC, as read_reply leaves it
    (SALT, "574 g L\u22121", False),
    (DRAIN, "574 mg/L", True),
    (DRAIN, "574 g L⁻¹", False),
    (SOIL, "574 kg/m³", True),
    (SOIL, "574 kg/m²", False),
    (TORQUE, "574 Nm", True),
    (TORQUE, "574 newton metres", True),
    (TORQUE, "574 N", False),
    (TORQUE, "574 kN·m", False),
    (PUMP, "574 gallons per minute", True),
    (PUMP, "574 US gallons per minute", True),
    (PUMP, "574 gal/min", True),
    (PUMP, "574 gallons per hour", False),
    (PUMP, "574 L/min", False),
    (PUMP, "574 cfm", False),
    (PUMP, "574 gallons", False),
    (YARD, "574 m^2", True),
    (YARD, "574 square metres", True),
    (YARD, "574 m^3", False),
    (YARD, "574 m", False),
    (MAST, "574 linear feet", True),
    (MAST, "574 LF", True),
    (MAST, "574 square feet", False),
    (MAST, "a 574\u2013foot mast", True),  # any dash for the hyphen
    (MAST, "a 574\u2011foot mast", True),
    (MAST, "a 574\u2013inch mast", False),
    (BILL, "574 U.S. dollars", True),
    (BILL, "574 Canadian dollars", False),
    (BILL, "$574M", False),
    (BATH, "57.4 kelvin", False),
    (VACANCY, "57.4 basis points", False),
]
CHECKS = [
    (LEASE, "574 months", "value and unit"),
    (LEASE, "574 Monate", "value and unit"),
    (LEASE, "574", "value only"),
    (LEASE, "574 in total", "value only"),
    (LEASE, "574 glorps", "unknown word"),
    (LEASE, "574 days", "wrong unit"),
    (NURSES, "574 people", "unknown word"),
    (BOILER, "574 glorps", "unknown word"),
    (JOINTS, "574 km", "added unit"),
    (WIRE, "574 km", "wrong unit"),
    (WIRE, "574", ""),  # nothing asks for the unit
]

# 7. A number of the reply that contradicts an accepted form, though another form without numbers stands in the reply.

BOARD = asked("the harbour board", ["harbour board (574 members)"], "Who paid for the pier?")
COUNCIL = asked("the town council", question="Who paid for the bridge?")
LARGE = asked("2,718,281,828", question="How many seeds does the bank hold?", unit="seeds")
ANOTHER_NUMBER = [
    (BOARD, "the harbour board", True),
    (BOARD, "the harbour board, with its 574 members", True),
    (BOARD, "the harbour board (575 members)", False),
    (COUNCIL, "the town council, with 574 members", True),  # no accepted form has a number
    (LARGE, "2718281828", True),
    (LARGE, "2,718,281,829", False),
]
LOWEST = asked("Halden", ["Halden (57%)"], "Which town has the lowest share?")
AUTUMN = asked("September", ["September 2033"], "By which month was the bridge closed?")
DUES = asked("Form 5741, Harbour Dues", ["Form 5741", "Harbour Dues"], "On which form are they reported?")
SIGNATURE = asked("the council", ["the council, on 14 March 2033"], "Who signed the lease?")
BUREAU = asked("港務局", ["港務局（574人）"], "誰支付了碼頭的費用？", language="zh-TW")
KEPT = asked("Yes", ["Yes, 57.4 with a ceiling of 74"], "Did the noise stay below its ceiling?")
ANOTHER_NUMBER += [
    (KEPT, "Yes", True),
    (KEPT, "Yes, 57.4 with a ceiling of 74", True),
    (KEPT, "Yes, on 5 days", True),
    (KEPT, "Yes, on 12 days", True),
    (KEPT, "Yes, 57.4 with a ceiling of 75", False),
    (KEPT, "Yes, 58.4 with a ceiling of 74", False),
    (LOWEST, "Halden", True),
    (LOWEST, "Halden (57%)", True),
    (LOWEST, "Halden, founded in 1574", True),  # a number of something else
    (LOWEST, "Halden (57%), ahead of Moss (58%)", True),
    (LOWEST, "Halden (58%)", False),
    (LOWEST, "Halden, with 58% of the votes", False),
    (AUTUMN, "September", True),
    (AUTUMN, "in September, for 57 days", True),
    (AUTUMN, "September 12", True),  # a day says more, another year something else
    (AUTUMN, "September 2034", False),
    (DUES, "Form 5741", True),
    (DUES, "Harbour Dues", True),
    (DUES, "Form 5742, Harbour Dues", False),
    (DUES, "Harbour Dues (Form 5742)", False),
    (SIGNATURE, "the council, on March 14, 2033", True),
    (SIGNATURE, "the council, on 15 March 2033", False),
    (BUREAU, "港務局", True),
    (BUREAU, "港務局（575人）", False),
]

# 8. Three zeros after a point or a comma: thousands, unless a form shows that they are decimals.

BOOKS = asked("574,000", ["574.000"], "How many books does the library hold?", "books")
BUECHER = asked("574.000", ["574,000"], "Wie viele Bücher hat die Bibliothek?", "Bücher", "de")
LIVRES = asked("574 000", ["574,000"], "Combien de livres la bibliothèque a-t-elle ?", "livres", "fr")
ROD = asked("57.000 mm", ["57 mm"], "How long is the rod?", "mm")
STANGE = asked("57,000 mm", ["57 mm"], "Wie lang ist die Stange?", "mm", "de")
THREE_ZEROS = [
    (BOOKS, "574,000", True),
    (BOOKS, "574000", True),
    (BOOKS, "574.000", True),
    (BOOKS, "574", False),
    (BUECHER, "574.000", True),
    (BUECHER, "574 000", True),
    (BUECHER, "574000", True),
    (BUECHER, "574,000", True),
    (BUECHER, "574", False),
    (LIVRES, "574.000", True),
    (LIVRES, "574", False),
    (ROD, "57 mm", True),
    (ROD, "57.000 mm", True),
    (ROD, "57,000 mm", False),
    (STANGE, "57 mm", True),
    (STANGE, "57,000 mm", True),
    (STANGE, "57000 mm", False),
]


@pytest.mark.parametrize("q, text, right", PREPOSITION)
def test_in_before_a_year_or_a_noun_is_no_inch(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


@pytest.mark.parametrize("q, text, right", CODES)
def test_a_code_is_compared_as_a_whole(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


@pytest.mark.parametrize("q, text, right", DATES)
def test_a_right_date_does_not_make_the_rest_right(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


@pytest.mark.parametrize("q, text, right", CAPITALS)
def test_capitals_change_a_unit_only_where_they_make_another_one(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


KINDS = UNIT_OF_ANOTHER_KIND + UNIT_WITH_MORE


@pytest.mark.parametrize("q, text, right", KINDS + SCALE_LEFT_OUT + UNIT_MADE_OF_SEVERAL)
def test_the_right_number_with_another_unit_is_wrong(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


@pytest.mark.parametrize("q, text, check", CHECKS)
def test_the_unit_check_names_what_it_found(q, text, check):
    assert grade.rules_verdict(q, text)[1] == check


def test_a_value_with_an_unknown_word_stands_among_the_values_without_their_unit():
    rows = [
        {**grade.outcome(q, control(), {"id": "r1", "text": text, "finish": "stop"}), "maker": "m"}
        for q, text in ((LEASE, "574"), (LEASE, "574 glorps"), (LEASE, "574 months"), (BOILER, "574 glorps"))
    ]
    (total,) = [s for s in grade.summarise(rows) if (s["group"], s["name"]) == ("all", "all")]
    assert (total["value_only"], total["value_only_counted"], total["correct"]) == (3, 2, 3)


@pytest.mark.parametrize("q, text, right", ANOTHER_NUMBER)
def test_a_number_that_contradicts_an_accepted_form_is_wrong(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


@pytest.mark.parametrize("q, text, right", THREE_ZEROS)
def test_three_zeros_group_thousands_unless_a_form_shows_decimals(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right
