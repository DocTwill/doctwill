"""Grade the answers of a panel built by panel.py. The rules are fixed before the first real answer and tested on
invented answers in test_answers.py.

  python -I benchmarks/answers/grade.py OUT [--receipts OUT/receipts.jsonl] [--focus doctwill doctwill-ingest]

A reply is `answer, n` with the numbers of the passages it rests on, or 無法判定. Each request gets one outcome:

- correct: the question has an answer and the reply gives it (see `matches`), or it has none and the reply is 無法判定;
- wrong: any other reply that is not 無法判定;
- refused: 無法判定 to a question that has an answer, or no passage to send (the arm found nothing);
- invalid: the server gave no usable reply (error, cut off).

`correct and cited` also asks that one cited passage comes from the question's file and holds the answer; a file that
the lane's second reader names as giving the same answer (`same_answer_in`) is a right file too. A question
without an answer needs no citation. Intervals are 95 percent percentile intervals of 2,000 bootstrap samples drawn
over files, because the questions of one file are not independent. Pairs compare two arms on the same questions with
an exact McNemar test and a paired bootstrap over files.

Makers. Where one maker made more than a fifth of a group's files, the main number of that group is the mean over
makers: each maker counts once, its questions averaged first. The plain share stands beside it. Its interval resamples
makers, and pairs add the mean difference over makers with an exact sign-flip test. A maker comes from the question's
`maker` key or from `--makers` tables of `file` and `maker` (a source folder's sources.jsonl, or a table made by reading
the questions). A group with a file of unknown maker gets no mean over makers, and the report says so.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import math
import random
import re
import sys
import unicodedata
from collections import Counter, defaultdict
from functools import cache
from pathlib import Path
from typing import NamedTuple

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "chunking/rag"))
from prepare import norm

REFUSAL = ("無法判定", "无法判定")
DRAWINGS = {"dwg", "dxf", "dxfb"}


def jsonl(path):
    """Records of a JSON-lines file. Only a newline ends a record: str.splitlines() would also cut at U+2028 and the
    other separators that JSON leaves raw inside strings."""
    return [json.loads(s) for s in Path(path).read_text(encoding="utf-8").split("\n") if s.strip()]


# ------------------------------------------------------------------------------------------------ reading a reply

_NUMBERS = r"[123](?:\s*(?:[,，、/&]|和|及|與|与|and)\s*[123])*"
_CITE = re.compile(
    r"(?:"
    rf"\s*[,，;；、|。\n]\s*(?:片段|段落|passages?|excerpts?)?\s*(?:編號|编号|no\.?|#)?\s*[:：]?\s*[\[【(（]?\s*({_NUMBERS})\s*[\]】)）]?"
    rf"|\s*[\[【(（]\s*(?:片段|段落|passages?|excerpts?)?\s*(?:編號|编号|no\.?|#)?\s*[:：]?\s*({_NUMBERS})\s*[\]】)）]"
    rf"|\s+(?:片段|段落|passages?|excerpts?)\s*(?:編號|编号|no\.?|#)?\s*[:：]?\s*({_NUMBERS})"
    r")\s*[。.]?\s*$",
    re.IGNORECASE,
)
_LEAD = re.compile(r"^\s*(?:答案|答|最短答案|answer)\s*[:：]\s*", re.IGNORECASE)


# A sentence that says the document does not tell is a refusal, also when it is none of the fixed texts (coordinator,
# 16 December 2026). Each pattern says that the source does not give the answer or that it cannot be determined, in the
# languages of the questions. A verb of saying (say, mention, 提及) needs no subject; a verb of giving (give, list,
# 提供) counts only with the source named before it, since "the table does not list Ward 3" may be an answer.
_SOURCE = (
    r"(?:document|passage|excerpt|text|source|file|table|context|information|data|record|report|sheet|page|slide"
    r"|material)s?"
)
_SAY = (
    r"(?:say|says|said|state|states|stated|mention|mentions|mentioned|specify|specifies|specified|indicate|indicates"
    r"|indicated|tell|tells|disclose|discloses|disclosed|clarify|clarifies|detail|details|detailed|note|notes)"
)
_GIVE = (
    r"(?:give|gives|given|provide|provides|provided|contain|contains|include|includes|included|show|shows|shown|list"
    r"|lists|listed|identify|identifies|identified|report|reports|reported|name|names|named|describe|describes"
    r"|described|define|defines|defined|offer|offers|have|has|present|presents)"
)
_NOT = r"(?:does|do|did|is|are|was|were|has|have|had|can|could|will|would)\s*(?:n['’]?t|not)"
_SOURCE_ZH = (
    r"(?:文件|文中|文本|原文|片段|段落|資料|资料|內容|内容|表格|表中|報告|报告|來源|来源|上述|所提供|提供的)"
)
_SOURCE_DE = r"(?:dokument|text|abschnitt|auszug|auszüge|passage|quelle|tabelle|unterlagen|angaben|informationen|daten)\w*"
_SOURCE_FR = r"(?:document|texte|passage|extrait|source|tableau|information|donnée|donnee)s?"
_SOURCE_ES = r"(?:documento|texto|pasaje|fragmento|fuente|tabla|información|informacion|dato)s?"
_SOURCE_PT = r"(?:documento|texto|trecho|passagem|passagens|excerto|fonte|tabela|informação|informacao|informações|informacoes|dados?)s?"
_SOURCE_IT = r"(?:documento|documenti|testo|testi|brano|brani|passaggio|passaggi|estratto|estratti|fonte|fonti|tabella|tabelle|informazione|informazioni|dati)"
_SOURCE_NL = r"(?:document|tekst|passage|fragment|bron|tabel|gegevens|informatie)\w*"
_NOT_GIVEN = re.compile(
    "|".join(
        [
            rf"\b{_NOT}\s+(?:\w+ly\s+)?{_SAY}\b",
            rf"\b{_SOURCE}\b[^.;!?]{{0,60}}?\b{_NOT}\s+(?:\w+ly\s+)?(?:{_GIVE}|{_SAY})\b",
            (
                rf"\bnot\s+(?:\w+ly\s+)?(?:{_SAY}|{_GIVE}|available|found|present)\b[^.;!?]{{0,40}}?"
                rf"\b(?:in|by|within|from|on|among)\s+(?:the\s+|these\s+|this\s+|any\s+|those\s+)?"
                rf"(?:provided\s+|given\s+|available\s+|above\s+)?{_SOURCE}\b"
            ),
            (
                r"^(?:(?:it|this|that)\s+is\s+)?not\s+(?:\w+ly\s+)?(?:stated|mentioned|specified|given|provided|indicated"
                r"|disclosed)$"
            ),
            (
                r"\b(?:cannot|can\s*not|can['’]t|could\s*not|couldn['’]t|unable\s+to|impossible\s+to|not\s+possible\s+to"
                r"|no\s+way\s+to)\s+(?:be\s+)?(?:determined?|tell|told|known|ascertain(?:ed)?|identif(?:y|ied)"
                r"|infer(?:red)?|found|find|answered|answer|deduced?|confirm(?:ed)?|establish(?:ed)?)\b"
            ),
            r"\b(?:do|does)\s*(?:n['’]?t|not)\s+know\b",
            r"\b(?:no|insufficient|not\s+enough)\s+(?:information|data|details?|mention|indication)\b",
            (
                r"(?:無法|无法|不能|無從|无从|難以|难以)(?:從[^，。；,;]{0,12}?|从[^，。；,;]{0,12}?)?"
                r"(?:判定|確定|确定|判斷|判断|得知|知道|回答|確認|确认|推斷|推断|看出|找到|查到)"
            ),
            (
                r"(?:未|沒有|没有|並未|并未|不曾|未曾)(?:明確|明确|具體|具体|直接|清楚|詳細|详细)?"
                r"(?:提及|提到|說明|说明|指出|載明|载明|註明|注明|標明|标明|寫明|写明|交代|指明|透露|揭露|記載|记载)"
            ),
            (
                rf"{_SOURCE_ZH}[^，。；,;]{{0,20}}?(?:未|沒有|没有|並未|并未|不)(?:明確|明确|具體|具体|直接)?"
                r"(?:提供|列出|顯示|显示|包含|給出|给出|涉及|包括|列明)"
            ),
            (
                r"(?:沒有|没有|無|无|缺乏|缺少)(?:相關|相关|具體|具体|足夠|足够|明確|明确)(?:的)?"
                r"(?:資訊|资讯|信息|資料|资料|數據|数据|說明|说明|記載|记载)"
            ),
            (
                rf"\b{_SOURCE_DE}\b[^.;!?]{{0,60}}?\b(?:nennt|nennen|enthält|enthalten|erwähnt|erwähnen|gibt|geben|zeigt"
                r"|zeigen|liefert|liefern|macht|machen|führt|führen|beschreibt|beschreiben|sagt|sagen)\b[^.;!?]{0,40}?"
                r"\b(?:nicht|kein\w*)\b"
            ),
            (
                r"\bnicht\s+(?:\w+\s+)?(?:angegeben|genannt|erwähnt|ersichtlich|bestimmbar|feststellbar|enthalten"
                r"|aufgeführt|beschrieben|spezifiziert|dokumentiert|zu\s+entnehmen)\b"
            ),
            r"\bkeine\s+(?:angaben?|informationen?|daten|hinweise?)\b",
            r"\b(?:lässt|laesst)\s+sich\s+nicht\s+(?:\w+\s+)?(?:bestimmen|feststellen|ermitteln|sagen|entnehmen)\b",
            r"\bkann\s+nicht\s+(?:\w+\s+)?(?:bestimmt|festgestellt|ermittelt|entnommen|beantwortet)\s+werden\b",
            (
                r"\b(?:ne|n['’])\s*(?:\w+\s+)?(?:précise|precise|précisent|precisent|mentionne|mentionnent|indique"
                r"|indiquent|spécifie|specifie|dit|disent|signale|renseigne|cite)\s+(?:pas|aucun|aucune|nulle|rien)\b"
            ),
            (
                rf"\b{_SOURCE_FR}\b[^.;!?]{{0,60}}?\b(?:ne|n['’])\s*(?:\w+\s+)?(?:donne|donnent|fournit|fournissent"
                r"|contient|contiennent|comporte|comportent|permet|permettent)\s+(?:pas|aucun|aucune|rien)\b"
            ),
            (
                r"\bnon\s+(?:précisée?s?|precisee?s?|indiquée?s?|indiquee?s?|mentionnée?s?|mentionnee?s?|spécifiée?s?"
                r"|specifiee?s?|renseignée?s?|renseignee?s?|communiquée?s?|déterminable|determinable)\b"
            ),
            r"\baucune?\s+(?:information|indication|mention|donnée|donnee|précision|precision)s?\b",
            (
                r"\b(?:impossible|pas\s+possible)\s+de\s+(?:déterminer|determiner|savoir|dire|préciser|preciser|répondre"
                r"|repondre|trouver|établir|etablir)\b"
            ),
            r"\bne\s+peut\s+(?:pas\s+)?être\s+(?:déterminée?s?|determinee?s?|établie?s?|etablie?s?)\b",
            (
                r"\bno\s+(?:se\s+)?(?:indica|indican|menciona|mencionan|especifica|especifican|precisa|precisan|dice|dicen"
                r"|señala|señalan|aclara|aclaran|detalla|detallan)\b"
            ),
            (
                rf"\b{_SOURCE_ES}\b[^.;!?]{{0,60}}?\bno\s+(?:se\s+)?(?:proporciona|proporcionan|incluye|incluyen|muestra"
                r"|muestran|contiene|contienen|da|dan|aporta|aportan|ofrece|ofrecen|recoge|recogen)\b"
            ),
            (
                r"\bno\s+(?:está|están|esta|estan|es|son|aparece|aparecen|consta|figura)\s+(?:\w+\s+)?"
                r"(?:especificad[oa]s?|indicad[oa]s?|mencionad[oa]s?|detallad[oa]s?|disponibles?|clar[oa]s?)\b"
            ),
            (
                r"\b(?:sin|ninguna|no\s+hay|no\s+existe)\s+(?:información|informacion|datos|indicación|indicacion"
                r"|mención|mencion)\b"
            ),
            (
                r"\b(?:no\s+es\s+posible|imposible|no\s+se\s+puede|no\s+puede)\s+(?:\w+\s+)?(?:determinar|saber|precisar"
                r"|establecer|identificar|responder)(?:se)?\b"
            ),
            # Japanese (ja)
            r"(?:判断|判定|特定|確認|回答)(?:でき(?:ません|ない|かねます)|不能|不可)",
            r"(?:分から|わから)(?:ない|ません)",
            (
                r"(?:情報|証拠|記載|データ)(?:が|は)?(?:不足|あり(?:ません|ない)|見当たり(?:ません|ない)"
                r"|含まれてい(?:ません|ない)|記載されてい(?:ません|ない))"
            ),
            (
                r"(?:記載|記述|言及|明記|明示|示さ|書か)(?:されてい(?:ません|ない)|られてい(?:ません|ない)|なし|がなく|がない)"
                r"|(?:載ってい|含まれてい|見つかり)(?:ません|ない)"
            ),
            # Korean (ko)
            r"(?:판단|판정|확인|특정|파악|알|답변)(?:할\s*수\s*없|하기\s*어렵|불가|불가능)",
            r"(?:정보|근거|내용|자료|데이터)(?:가|는)?\s*(?:부족|없(?:습니다|음|다)|충분하지\s*않)",
            r"(?:언급|명시|기재|표시|제공|포함|나와|적혀|서술)(?:되어\s*있지\s*않|되지\s*않|돼\s*있지\s*않|없(?:습니다|음|다))",
            # Portuguese (pt)
            (
                r"\bn[ãa]o\s+(?:se\s+)?(?:indica|indicam|menciona|mencionam|especifica|especificam|informa|informam"
                r"|diz|dizem|declara|declaram|esclarece|esclarecem|detalha|detalham|consta|constam)\b"
            ),
            (
                rf"\b{_SOURCE_PT}\b[^.;!?]{{0,60}}?\bn[ãa]o\s+(?:fornece|fornecem|cont[ée]m|cont[êe]m|inclui|incluem"
                r"|mostra|mostram|apresenta|apresentam|d[áa]|d[ãa]o|traz|trazem)\b"
            ),
            (
                r"\bn[ãa]o\s+(?:est[áa]|est[ãa]o|foi|foram|[ée]|s[ãa]o|aparece|aparecem|consta|figura)\s+(?:\w+\s+)?"
                r"(?:especificad[oa]s?|indicad[oa]s?|mencionad[oa]s?|informad[oa]s?|fornecid[oa]s?|dispon[íi]ve(?:l|is)"
                r"|clar[oa]s?|presentes?)\b"
            ),
            (
                r"\b(?:n[ãa]o\s+[ée]\s+poss[íi]vel|imposs[íi]vel|n[ãa]o\s+se\s+pode|n[ãa]o\s+pode|incapaz\s+de)\s+"
                r"(?:\w+\s+)?(?:determinar|saber|responder|identificar|estabelecer|confirmar|precisar)\b"
            ),
            (
                r"\b(?:sem|nenhuma|n[ãa]o\s+h[áa]|insuficientes?)\s+(?:informa[çc][ãa]o|informa[çc][õo]es|dados"
                r"|evid[êe]ncias?|indica[çc][ãa]o)\b|\b(?:informa[çc][õo]es|dados|evid[êe]ncias?)\s+insuficientes\b"
            ),
            # Italian (it)
            (
                r"\bnon\s+(?:indica|indicano|menziona|menzionano|specifica|specificano|riporta|riportano|dice|dicono"
                r"|precisa|precisano|chiarisce|chiariscono)\b"
            ),
            (
                rf"\b{_SOURCE_IT}\b[^.;!?]{{0,60}}?\bnon\s+(?:fornisce|forniscono|contiene|contengono|include|includono"
                r"|mostra|mostrano|presenta|presentano|d[àa]|danno)\b"
            ),
            (
                r"\bnon\s+(?:[èe]|sono|risulta|risultano|viene|vengono)\s+(?:\w+\s+)?(?:specificat[oaie]|indicat[oaie]"
                r"|menzionat[oaie]|riportat[oaie]|fornit[oaie]|disponibil[ei]|present[ei]|determinabil[ei])\b"
            ),
            (
                r"\b(?:non\s+[èe]\s+possibile|impossibile|non\s+si\s+pu[òo])\s+(?:\w+\s+)?(?:determinare|sapere"
                r"|stabilire|identificare|rispondere|confermare)\b"
            ),
            (
                r"\b(?:nessuna|senza|non\s+ci\s+sono|mancano|insufficient[ei])\s+(?:informazion[ei]|dati|indicazion[ei]"
                r"|menzion[ei]|prove)\b|\b(?:informazioni|dati|prove)\s+insufficienti\b"
            ),
            # Dutch (nl)
            (
                rf"\b{_SOURCE_NL}\b[^.;!?]{{0,60}}?\b(?:vermeldt|vermelden|noemt|noemen|bevat|bevatten|geeft|geven"
                r"|toont|tonen|specificeert|zegt|zeggen)\b[^.;!?]{0,40}?\b(?:niet|geen)\b"
            ),
            (
                r"\bniet\s+(?:\w+\s+)?(?:vermeld|genoemd|aangegeven|gespecificeerd|opgenomen|beschikbaar|bepaalbaar"
                r"|vast\s+te\s+stellen|te\s+bepalen|te\s+achterhalen)\b"
            ),
            (
                r"\b(?:kan|is)\s+(?:\w+\s+)?niet\s+(?:\w+\s+)?(?:worden\s+)?(?:bepaald|vastgesteld|beantwoord"
                r"|bepalen|vaststellen)\b|\bonmogelijk\s+(?:om\s+)?(?:te\s+)?(?:bepalen|vast\s+te\s+stellen|beantwoorden)\b"
            ),
            r"\b(?:geen|onvoldoende)\s+(?:informatie|gegevens|bewijs|aanwijzingen|vermelding)\b",
            # Arabic (ar)
            r"(?:لا\s+يمكن|يتعذر|يستحيل|غير\s+ممكن)\s+(?:تحديد|معرفة|الجزم|الإجابة|الاجابة|التأكد|التاكد|الاستنتاج|التحقق)",
            (
                r"(?:لا\s+(?:يذكر|تذكر|يوضح|توضح|يحتوي|تحتوي|يتضمن|تتضمن|يشير|تشير|يبين|تبين|يوجد|توجد)"
                r"|لم\s+(?:يذكر|تذكر|يرد|ترد|يتم\s+ذكر|يوضح|توضح))"
            ),
            (
                r"(?:غير\s+(?:مذكور|محدد|موضح|متوفر|متاح|وارد|معروف|كاف(?:ية|ٍ)?)|لا\s+توجد\s+معلومات"
                r"|معلومات\s+غير\s+كافية|أدلة\s+غير\s+كافية|ادلة\s+غير\s+كافية)"
            ),
            # Hebrew (he)
            r"(?:לא\s+ניתן|אי\s+אפשר|בלתי\s+אפשרי)\s+(?:לקבוע|לדעת|לענות|לזהות|לאשר|להסיק)",
            (
                r"(?:לא\s+(?:מצוין|מצוינת|מצוינים|מוזכר|מוזכרת|מפורט|מופיע|מופיעה)"
                r"|(?:המסמך|מסמך|הטקסט|טקסט|הקטע|הקטעים|קטע|קטעים|המקור|מקור|הטבלה|טבלה)[^.;!?]{0,40}?"
                r"(?:לא|אינו|אינה|אינם)\s+(?:כולל|כוללת|כוללים|מספק|מספקת|מספקים)"
                r"|אין\s+(?:מידע|נתונים|אזכור|ראיות|פרטים)|מידע\s+לא\s+מספיק)"
            ),
            # Persian (fa)
            (
                r"(?:نمی[‌\s]?توان|امکان\s+(?:تعیین|پاسخ|تشخیص)\s+وجود\s+ندارد|قابل\s+(?:تعیین|تشخیص|قضاوت)\s+نیست"
                r"|ذکر\s+نشده|بیان\s+نشده|مشخص\s+نشده|اشاره(?:ای)?\s+نشده"
                r"|اطلاعات\s+کافی\s+(?:[^.;!?،]{0,30})?(?:نیست|وجود\s+ندارد)|اطلاعاتی\s+(?:وجود\s+ندارد|موجود\s+نیست))"
            ),
            # Russian (ru), Ukrainian (uk), Bulgarian (bg), Serbian Cyrillic (sr), Kazakh (kk), Mongolian (mn)
            (
                r"\b(?:невозможно|нельзя|не\s+уда[её]тся|не\s+может\s+быть)\s+(?:определить|установить|узнать"
                r"|ответить|подтвердить|выяснить)\b"
            ),
            (
                r"\bне\s+(?:указан[оаы]?|упомянут[оаы]?|упоминает(?:ся)?|содержит(?:ся)?|приведен[оаы]?|привед[её]н[оаы]?"
                r"|представлен[оаы]?|уточняет(?:ся)?|сообщает(?:ся)?|назван[оаы]?|определен[оаы]?|известн[оаы]?)\b"
            ),
            r"\b(?:нет|недостаточно|отсутству(?:ет|ют))\s+(?:информации|данных|сведений|доказательств|упоминани[яй])\b",
            (
                r"\b(?:неможливо|не\s+можна)\s+(?:визначити|встановити|дізнатися|відповісти|підтвердити)\b"
                r"|\bне\s+(?:вказан[оаі]?|зазначен[оаі]?|згаду[єе]ться|згадан[оаі]?|містить(?:ся)?|наведен[оаі]?|повідомля[єе]ться)\b"
                r"|\b(?:немає|недостатньо|відсутн[яі])\s+(?:інформації|даних|відомостей|доказів)\b"
            ),
            (
                r"\b(?:не\s+може\s+да\s+се|невъзможно\s+е\s+да\s+се)\s+(?:определи|установи|каже|отговори)\b"
                r"|\bне\s+(?:е\s+)?(?:посочен[оаи]?|споменат[оаи]?|указан[оаи]?|предоставен[оаи]?)\b"
                r"|\b(?:документ|текст|откъс|пасаж|източник|таблиц)\w*\b[^.;!?]{0,40}?\bне\s+съдържа(?:т)?\b"
                r"|\b(?:няма|недостатъчн[оаи])\s+(?:информация|данни|сведения)\b"
            ),
            (
                r"\b(?:није\s+могуће|не\s+може\s+се)\s+(?:утврдити|одредити|знати|одговорити)\b"
                r"|\bније\s+(?:наведен[оаи]?|поменут[оаи]?|назначен[оаи]?)\b"
                r"|\b(?:нема|недовољно)\s+(?:информација|података)\b"
            ),
            (
                r"анықтау\s+мүмкін\s+емес|ақпарат\s+(?:жоқ|жеткіліксіз)|көрсетілмеген"
                r"|тодорхойлох\s+боломжгүй|мэдээлэл\s+(?:байхгүй|хангалтгүй)|дурдаагүй"
            ),
            # Polish (pl), Czech (cs), Slovak (sk), Croatian/Serbian Latin (hr/sr), Slovenian (sl)
            (
                r"\b(?:nie\s+mo[żz]na|nie\s+da\s+si[ęe]|niemo[żz]liwe)\s+(?:jest\s+)?(?:okre[śs]li[ćc]|ustali[ćc]"
                r"|stwierdzi[ćc]|odpowiedzie[ćc]|wywnioskowa[ćc])\b"
                r"|\bnie\s+(?:podano|wskazano|wspomniano|okre[śs]lono|zawiera|podaje|wskazuje|wspomina|okre[śs]la"
                r"|jest\s+(?:podan[eay]|wskazan[eay]|okre[śs]lon[eay]|wspomnian[eay]|dost[ęe]pn[eay]))\b"
                r"|\b(?:brak|niewystarczaj[ąa]c[ey])\s+(?:informacji|danych|dowod[óo]w|wzmianki)\b"
            ),
            (
                r"\b(?:nelze|nen[íi]\s+mo[žz]n[ée]|nie\s+je\s+mo[žz]n[ée]|ned[áa]\s+sa)\s+(?:ur[čc]i[tť]|stanovi[tť]"
                r"|zjistit|zisti[tť]|odpov[ěe]d[ěe]t|odpoveda[tť]|rozhodnout|rozhodn[úu][tť])\b"
                r"|\b(?:nen[íi]|nejsou|nie\s+je|nie\s+s[úu])\s+(?:\w+\s+)?(?:uveden[oayáéí]?|zm[íi]n[ěe]n[oay]?|zmienen[oéá]?"
                r"|specifikov[áa]n[oay]?|[šs]pecifikovan[oéá]?|k\s+dispozic[ii]|k\s+dispoz[íi]cii)\b"
                r"|\b(?:neuv[áa]d[íi]|neuv[áa]dza|neobsahuje|nezmi[ňn]uje|nespom[íi]na)\b"
                r"|\b(?:[žz][áa]dn[ée]|[žz]iadne|nedostatek|nedostatok|nedostate[čc]n[ée]|nedostato[čc]n[ée]|chyb[íi]|ch[ýy]ba)"
                r"\s+(?:informac[eíi]|inform[áa]ci[eí]|inform[áa]ci[íi]|[úu]daj[eůov]*|data|d[áa]ta|d[ůu]kazy|d[ôo]kazy)\b"
            ),
            (
                r"\b(?:nije\s+mogu[ćc]e|ne\s+mo[žz]e\s+se|ni\s+mogo[čc]e|ne\s+moremo)\s+(?:utvrditi|odrediti|znati"
                r"|odgovoriti|zaklju[čc]iti|ugotoviti|dolo[čc]iti)\b"
                r"|\b(?:nije|ni)\s+(?:\w+\s+)?(?:naveden[oa]?|spomenut[oa]?|pomenut[oa]?|nazna[čc]en[oa]?|preciziran[oa]?"
                r"|dostupn[oa]?|omenjen[oa]?|dolo[čc]en[oa]?)\b"
                r"|\b(?:ne\s+navodi|ne\s+sadr[žz]i|ne\s+spominje|ne\s+navaja|ne\s+vsebuje|ne\s+omenja)\b"
                r"|\b(?:nema|nedovoljno|ni|nezadostn[eio])\s+(?:informacija|podataka|dokaza|informacij|podatkov)\b"
            ),
            # Danish (da), Norwegian (no/nn), Swedish (sv), Finnish (fi), Estonian (et)
            (
                r"\b(?:kan\s+(?:\w+\s+)?ikke|ikke\s+mulig(?:t)?\s+(?:at|å)|umulig(?:t)?\s+(?:at|å))\s+(?:afg[øo]res?"
                r"|bestemmes?|fastsl[åa]s?|avgj[øo]res?|svares?|vite|vide|identifiseres?)\b"
                r"|\b(?:ikke|ej)\s+(?:\w+\s+)?(?:angivet|oplyst|n[æa]vnt|oppgitt|nevnt|spesifisert|specificeret"
                r"|tilg[æa]ngelig|tilgjengelig|indeholdt)\b"
                r"|\b(?:ingen|utilstr[æa]kkelig\w*|manglende)\s+(?:oplysninger|information\w*|data|bevis\w*)\b"
            ),
            (
                r"\b(?:kan\s+(?:\w+\s+)?inte|g[åa]r\s+(?:\w+\s+)?inte\s+att|om[öo]jligt\s+att)\s+(?:avg[öo]ras?"
                r"|best[äa]mmas?|fastst[äa]llas?|veta|svaras?|identifieras?)\b"
                r"|\b(?:inte|ej)\s+(?:\w+\s+)?(?:angiven|angivet|angivna|n[äa]mnd|n[äa]mnt|specificerad|specificerat"
                r"|tillg[äa]nglig\w*|redovisad\w*)\b"
                r"|\b(?:ingen|inga|otillr[äa]cklig\w*)\s+(?:information|uppgifter|data|bevis)\b"
            ),
            (
                r"\bei\s+(?:voida|ole\s+mahdollista)\s+(?:m[äa][äa]ritt[äa][äa]|p[äa][äa]tell[äa]|tiet[äa][äa]|vastata|vahvistaa)\b"
                r"|\bei\s+(?:mainita|ilmoiteta|kerrota|sis[äa]ll[äa]|ole\s+(?:\w+\s+)?(?:mainittu|ilmoitettu|saatavilla|m[äa][äa]ritelty))\b"
                r"|\b(?:ei\s+(?:riitt[äa]v[äa]sti\s+)?tietoa|puutteelliset\s+tiedot)\b"
            ),
            (
                r"\bei\s+saa\s+(?:m[äa][äa]rata|otsustada|kindlaks\s+teha|vastata)\b"
                r"|\bei\s+(?:ole\s+(?:\w+\s+)?(?:m[äa]rgitud|mainitud|esitatud|saadaval)|sisalda|maini|nimeta)\b"
                r"|\b(?:puudub\s+teave|ebapiisav\s+(?:teave|info))\b"
            ),
            # Greek (el), Turkish (tr), Romanian (ro), Hungarian (hu), Latvian (lv), Lithuanian (lt), Catalan (ca)
            (
                r"(?:δεν\s+μπορεί\s+να|αδύνατον?\s+να|δεν\s+είναι\s+δυνατόν?\s+να)\s+"
                r"(?:προσδιοριστεί|καθοριστεί|κριθεί|απαντηθεί|επιβεβαιωθεί)"
                r"|δεν\s+(?:αναφέρεται|αναφέρονται|διευκρινίζεται|προσδιορίζεται|παρέχεται|παρέχονται"
                r"|υπάρχουν\s+(?:πληροφορίες|στοιχεία|δεδομένα))"
                r"|(?:έγγραφ|εγγραφ|κείμεν|κειμεν|απόσπασμ|αποσπασμ|πηγ|πίνακ|πινακ)\w*[^.;!?]{0,40}?δεν\s+"
                r"(?:περιέχει|περιέχουν|περιλαμβάνει|περιλαμβάνουν)"
                r"|(?:ανεπαρκή|καμία|δεν\s+υπάρχει)\s+(?:πληροφορί(?:α|ες)|στοιχεία|δεδομένα)"
            ),
            (
                r"\b(?:belirlenemez|tespit\s+edilemez|bilinemez|yan[ıi]tlanamaz|cevaplanamaz|karar\s+verilemez"
                r"|[çc][ıi]kar[ıi]lamaz|anla[şs][ıi]lamaz)\b"
                r"|\b(?:belirtilmemi[şs](?:tir)?|bahsedilmemi[şs](?:tir)?|yer\s+almamakta(?:d[ıi]r)?|yer\s+alm[ıi]yor"
                r"|verilmemi[şs](?:tir)?|bulunmamakta(?:d[ıi]r)?|bulunmuyor|i[çc]ermiyor|i[çc]ermemektedir)\b"
                r"|\b(?:yetersiz|eksik)\s+(?:bilgi|veri|kan[ıi]t)\b"
                r"|\bbilgi\s+(?:yok(?:tur)?|bulunmamakta(?:d[ıi]r)?|verilmemi[şs](?:tir)?|yetersiz(?:dir)?)\b"
            ),
            (
                r"\b(?:nu\s+se\s+poate|imposibil\s+de|nu\s+este\s+posibil\s+s[ăa])\s+(?:determina|stabili|r[ăa]spunde"
                r"|identifica|preciza|confirma)\b"
                r"|\bnu\s+(?:este|sunt|se)\s+(?:\w+\s+)?(?:men[țt]ionat[ăae]?|specificat[ăae]?|indicat[ăae]?|precizat[ăae]?"
                r"|furnizat[ăae]?|disponibil[ăae]?|men[țt]ioneaz[ăa]|specific[ăa]|indic[ăa]|precizeaz[ăa]|con[țt]ine)\b"
                r"|\b(?:f[ăa]r[ăa]|nicio|nu\s+exist[ăa]|insuficiente)\s+(?:informa[țt]ii|date|dovezi)\b"
            ),
            (
                r"\b(?:nem\s+(?:[áa]llap[íi]that[óo]|hat[áa]rozhat[óo]|d[öo]nthet[őo])\s+meg"
                r"|nem\s+lehet\s+(?:meg[áa]llap[íi]tani|meghat[áa]rozni|eld[öo]nteni|megv[áa]laszolni))\b"
                r"|\b(?:nem\s+(?:szerepel|eml[íi]ti|tartalmazza|adja\s+meg|der[üu]l\s+ki)"
                r"|nincs\s+(?:megadva|felt[üu]ntetve|eml[íi]tve|inform[áa]ci[óo]|adat|el[ée]g\s+inform[áa]ci[óo])"
                r"|el[ée]gtelen\s+(?:inform[áa]ci[óo]|adat))\b"
            ),
            (
                r"\b(?:nevar|nav\s+iesp[ēe]jams)\s+(?:noteikt|noskaidrot|atbild[ēe]t|secin[āa]t)\b"
                r"|\bnav\s+(?:nor[āa]d[īi]ts|min[ēe]ts|sniegts|pieejams|ietverts|inform[āa]cijas|datu)\b"
                r"|\bnepietiekam\w*\s+(?:inform[āa]cij\w*|dat\w*|pier[āa]d[īi]jum\w*)\b"
            ),
            (
                r"\b(?:ne[įi]manoma|negali(?:ma)?)\s+(?:nustatyti|atsakyti|pasakyti)\b"
                r"|\bn[ėe]ra\s+(?:nurodyta|pamin[ėe]ta|informacijos|duomen[ųu])\b"
                r"|\b(?:nenurodyta|nepamin[ėe]ta|nepakanka\s+(?:informacijos|duomen[ųu]))\b"
            ),
            (
                r"\bno\s+(?:es\s+pot|[ée]s\s+possible)\s+(?:determinar|saber|establir|respondre)\b"
                r"|\bno\s+(?:s['’])?(?:indica|esmenta|especifica|proporciona|cont[ée]|consta)\b"
                r"|\b(?:sense|cap|insuficient)\s+(?:informaci[óo]|dades)\b"
            ),
            # Indonesian (id), Vietnamese (vi), Thai (th), Welsh (cy), Scottish Gaelic (gd), Khmer (km), Marathi (mr), Georgian (ka)
            (
                r"\b(?:tidak\s+dapat|tak\s+dapat|tidak\s+bisa|mustahil)\s+(?:ditentukan|dipastikan|diketahui|dijawab"
                r"|diidentifikasi|disimpulkan)\b"
                r"|\b(?:tidak|tak)\s+(?:disebutkan|dicantumkan|dinyatakan|dijelaskan|tersedia|terdapat|menyatakan"
                r"|menyebutkan|mencantumkan|memberikan\s+informasi)\b"
                r"|\b(?:informasi|data|bukti)\s+(?:tidak\s+cukup|tidak\s+tersedia|kurang)\b"
            ),
            (
                r"\b(?:kh[ôo]ng\s+th[ểe])\s+(?:x[áa]c\s+[đd][ịi]nh|k[ếe]t\s+lu[ậa]n|tr[ảa]\s+l[ờo]i|bi[ếe]t)\b"
                r"|\b(?:kh[ôo]ng)\s+(?:[đd][ềe]\s+c[ậa]p|n[êe]u|ghi|cung\s+c[ấa]p|ch[ứu]a"
                r"|c[óo]\s+(?:[đd][ủu]\s+)?(?:th[ôo]ng\s+tin|d[ữz]\s+li[ệe]u|b[ằa]ng\s+ch[ứu]ng))\b"
                r"|\b(?:thi[ếe]u|kh[ôo]ng\s+[đd][ủu])\s+(?:th[ôo]ng\s+tin|d[ữz]\s+li[ệe]u|b[ằa]ng\s+ch[ứu]ng)\b"
            ),
            r"ไม่สามารถ(?:ระบุ|ตัดสิน|สรุป|ตอบ|ยืนยัน|ทราบ)ได้|ไม่(?:ได้)?(?:ระบุ|กล่าวถึง|ปรากฏ|มีข้อมูล|เพียงพอ)|ข้อมูลไม่เพียงพอ",
            r"\b(?:ni\s+ellir|yn\s+amhosibl)\s+(?:penderfynu|dweud|gwybod|ateb)\b|\b(?:dim\s+gwybodaeth|heb\s+ei\s+nodi|ddim\s+yn\s+nodi)\b",
            r"\b(?:chan\s+urrainn|do-dh[èe]anta)\s+(?:a\s+dhearbhadh|innse|freagairt)\b|\b(?:gun\s+fhiosrachadh|gun\s+iomradh|chan\s+eil\s+fiosrachadh)\b",
            r"មិនអាច(?:កំណត់|បញ្ជាក់|ឆ្លើយ|ដឹង)បាន|មិន(?:បាន)?(?:បញ្ជាក់|លើកឡើង|មានព័ត៌មាន)|ព័ត៌មានមិនគ្រប់គ្រាន់",
            r"(?:निर्धारित|निश्चित|सांगता)\s+(?:करता\s+येत\s+नाही|येत\s+नाही)|(?:उल्लेख|नमूद|माहिती)\s+(?:नाही|केलेला\s+नाही|अपुरी\s+आहे)",
            r"(?:შეუძლებელია|ვერ\s+დადგინდება|არ\s+არის\s+(?:მითითებული|ნახსენები|მოცემული|საკმარისი\s+ინფორმაცია)|ინფორმაცია\s+(?:არ\s+არის|არასაკმარისია))",
            # E3 (22 December 2026): the languages of set E that the patterns above miss or know in one common form
            # only, each written from the language: Bengali, Icelandic, Macedonian and Afrikaans; and a second common
            # form of German, French, Italian, Romanian, Polish, Slovak, Croatian/Serbian, Bulgarian, Mongolian, Greek,
            # Turkish, Danish, Norwegian and Hebrew. As above, a verb of saying needs no subject; no verb of giving or
            # containing is added without its source ("the price does not include VAT" is an answer).
            (
                r"\b(?:lässt|laesst|lassen)\s+sich\b[^.;!?]{0,60}?\bnicht\s+(?:\w+\s+)?(?:bestimmen|feststellen|ermitteln"
                r"|sagen|entnehmen|beantworten|erkennen)\b"
                r"|\bkann\b[^.;!?]{0,60}?\bnicht\s+(?:\w+\s+)?(?:bestimmt|festgestellt|ermittelt|entnommen|beantwortet"
                r"|erkannt)\s+werden\b"
                r"|\bnicht\s+(?:möglich|moeglich)\b[^.;!?]{0,60}?\bzu\s+(?:bestimmen|ermitteln|feststellen|sagen|beantworten)\b"
            ),
            (
                r"\b(?:impossible|pas\s+possible)\s+(?:de|d['’])\s*(?:(?:le|la|les|l['’]|en|y)\s*)(?:déterminer|determiner"
                r"|savoir|dire|préciser|preciser|répondre|repondre|trouver|établir|etablir|connaître|connaitre)\b"
            ),
            (
                r"\b(?:non\s+(?:è|e['’]?)\s+possibile|impossibile|non\s+si\s+(?:può|puo['’]?))\s+(?:determinar|stabilir"
                r"|accertar|ricavar|desumer|dedurr|capir|risponder|identificar|saper)(?:lo|la|li|le|ne)\b"
            ),
            (
                r"\bnu\s+(?:se\s+)?(?:menționează|menţionează|mentioneaza|precizează|precizeaza|specifică|specifica"
                r"|indică|indica|menționat|menţionat|mentionat|precizat|specificat|indicat)\b"
            ),
            (
                r"\bnie\s+(?:można|mozna|da\s+się|da\s+sie)\s+(?:tego|to|jej|go|ich|tej)\s+(?:\w+\s+)?(?:ustalić|ustalic"
                r"|określić|okreslic|stwierdzić|stwierdzic|wywnioskować|wywnioskowac|odpowiedzieć|odpowiedziec)\b"
            ),
            r"\bnemožno\s+(?:\w+\s+)?(?:určiť|zistiť|stanoviť|odpovedať|povedať)\b",
            r"\bne\s+može\s+(?:se\s+)?(?:\w+\s+)?(?:utvrditi|odrediti|zaključiti|saznati|ustanoviti)\b",
            (
                r"\bне\s+(?:наводи|наводе|помиње|помињу|прецизира|прецизирају)\b"
                r"|\bне\s+може\s+(?:се\s+)?(?:утврдити|одредити|закључити|сазнати)\b"
            ),
            r"\bне\s+(?:посочва|посочват|споменава|споменават|уточнява|уточняват)\b",
            (
                r"\bне\s+(?:го\s+|ја\s+|ги\s+)?(?:наведува|наведуваат|споменува|споменуваат|прецизира|прецизираат)\b"
                r"|\bне\s+може\s+да\s+се\s+(?:утврди|одреди|заклучи|каже|дознае)\b"
                r"|\bне\s+е\s+(?:наведен|наведена|наведено|спомнат|спомната|спомнато)\b"
                r"|\bнема\s+(?:информации|податоци)\b"
            ),
            r"(?:заагаагүй|дурдаагүй|тусгаагүй|тэмдэглээгүй|тодорхойлоогүй)|\bмэдээлэл\s+(?:байхгүй|алга|хангалтгүй)\b",
            (
                r"\bδεν\s+(?:αναφέρ\w*|αναφερ\w*|προσδιορίζ\w*|προσδιοριζ\w*|διευκρινίζ\w*|διευκρινιζ\w*|καθορίζ\w*"
                r"|καθοριζ\w*|αναγράφ\w*|αναγραφ\w*|δηλώνει|δηλωνει)"
            ),
            (
                r"\b(?:belirlenemi(?:yor|yorum|yoruz)|belirlenemez|tespit\s+edilemi(?:yor|yorum)|tespit\s+edilemez"
                r"|anlaşılamı(?:yor)|anlaşılamaz|söylenemez|cevaplanamaz|yanıtlanamaz)\w*"
            ),
            (
                r"\b(?:angiver|nævner|naevner|oplyser|specificerer|anfører|anforer)\s+ikke\b"
                r"|\b(?:fremgår|fremgar|nævnes|naevnes|angives|oplyses)\s+ikke\b"
            ),
            (
                r"\b(?:oppgir|nevner|angir|opplyser|spesifiserer|sier)\s+ikke\b"
                r"|\b(?:fremgår|nevnes|oppgis|angis|opplyses)\s+ikke\b"
            ),
            r"(?:אינו|אינה|אינם|לא)\s+(?:מציין|מציינת|מציינים|מזכיר|מזכירה|מזכירים|מפרט|מפרטת|מפורט|מפורטת|מוזכר|מוזכרת|מצוין|מצוינת)",
            (
                r"\b(?:tilgreinir|nefnir|segir)\s+(?:\w+\s+)?ekki\b|\bkemur\s+ekki\s+fram\b"
                r"|\bekki\s+(?:er\s+)?(?:hægt|unnt|mögulegt)\s+að\s+(?:ákvarða|segja|finna|fullyrða|svara|greina|álykta"
                r"|staðfesta)\b"
                r"|\b(?:ekki|hvergi)\s+(?:tilgreint|tilgreindur|tilgreind|getið|nefnt|nefndur|nefnd)\b"
                r"|\b(?:engar|ófullnægjandi|ónógar)\s+upplýsingar\b"
            ),
            (
                r"\b(?:noem|vermeld|spesifiseer|sê)\s+(?:dit\s+)?nie\b"
                r"|\b(?:word|is)\s+(?:dit\s+)?nie\s+(?:\w+\s+){0,3}?(?:genoem|vermeld|gespesifiseer|aangedui)\s+nie\b"
                r"|\bnie\s+(?:genoem|vermeld|gespesifiseer|aangedui)\s+nie\b"
                r"|\bkan\s+nie\b[^.;!?]{0,60}?\b(?:bepaal|vasgestel|afgelei|gesê|beantwoord)\s+word\s+nie\b"
                r"|\bgeen\s+(?:inligting|gegewens|data)\b"
            ),
            # Bengali: the letter ya with a dot below is written as one code point or two (NFKC makes it two)
            (
                "(?:উল্লেখ|উল্লিখিত)\\s+(?:করা\\s+)?(?:নেই|নাই|হ(?:\u09df|\u09af\u09bc)\\s*নি)"
                "|বলা\\s+(?:নেই|হ(?:\u09df|\u09af\u09bc)\\s*নি)"
                "|(?:নির্ধারণ|নিশ্চিত|নির্ণ(?:\u09df|\u09af\u09bc))\\s+করা\\s+(?:সম্ভব\\s+ন(?:\u09df|\u09af\u09bc)|সম্ভব\\s+না|যা(?:\u09df|\u09af\u09bc)\\s+না)"
                "|(?:তথ্য|উত্তর)\\s+(?:নেই|পাও(?:\u09df|\u09af\u09bc)া\\s+যা(?:\u09df|\u09af\u09bc)\\s+না)"
            ),
            # E4 (23 December 2026): the languages of set F (34), each tried with six to eight made-up common forms, for
            # what the patterns above miss: Romansh, unknown until now, and further forms of 30 others. As above, a verb
            # of saying needs no subject. "Does not contain" counts with the word for information as its object, whoever
            # contains none, and a bare "not specified" only when the clause says nothing else.
            (
                r"^no\s+(?:especificad|indicad|mencionad|precisad)[oa]s?(?:\s+en\s+\w+\s+\w+)?$"
                r"|^n[ãa]o\s+(?:especificad|indicad|mencionad|informad)[oa]s?(?:\s+n[oa]s?\s+\w+)?$"
                r"|^non\s+(?:specificat|indicat|menzionat|precisat)[oaie](?:\s+ne[li]\w*\s+\w+)?$"
                r"|^no\s+(?:especificat|indicat|esmentat|precisat)s?(?:\s+\w+\s+\w+)?$"
            ),
            r"\bgeht\b[^.;!?]{0,60}?\bnicht\s+(?:\w+\s+)?hervor\b",
            r"触れ(?:られ)?てい(?:ません|ない)",
            (
                r"\b(?:n['’]est|ne\s+sont|n['’]a|n['’]ont)\s+pas\s+(?:été\s+)?(?:indiqué|précisé|mentionné|spécifié|renseigné"
                r"|communiqué)e?s?\b"
            ),
            (
                r"(?:未|沒有|没有)提供(?:任何|相關|相关|具體|具体|足夠|足够|有關|有关)?(?:的)?"
                r"(?:資訊|资讯|訊息|信息|資料|资料|數據|数据)"
            ),
            r"\bblijkt\s+(?:\w+\s+)?niet\s+uit\b",
            (
                r"\b(?:bahsedilmiyor|bahsetmiyor|bahsedilmemektedir|belirtilmiyor|belirtmiyor|belirtilmemektedir"
                r"|değinilmiyor)\b"
            ),
            (
                r"\bei(?:vät|vat)?\s+(?:kerro|mainitse|ilmoita|täsmennä)\b|\bei\s+(?:käy\s+ilmi|ilmene|selviä)\b"
                r"|^ei\s+(?:ilmoitettu|mainittu|kerrottu|määritelty)(?:\s+\w+)?$"
                r"|\bei(?:vät|vat)?\s+(?:sisällä|ole|anna)\s+(?:\w+\s+){0,2}?(?:tietoa|tietoja)\b"
            ),
            (
                r"\bnie\s+(?:został[aoy]?|zostały|są)\s+(?:podan|wskazan|określon|wspomnian)[aey]\b"
                r"|\bnie\s+zawieraj[ąa]\s+(?:\w+\s+){0,2}?(?:informacji|danych)\b"
            ),
            r"\bnu\s+(?:conțin|conţin|contin|oferă|ofera)e?\s+(?:\w+\s+){0,2}?(?:informații|informaţii|informatii|date)\b",
            r"\bne\s+sadr[žz](?:e|i)\s+(?:\w+\s+){0,2}?(?:informacij|podat)\w*",
            r"\bne\s+vsebuje(?:jo|ta)?\s+(?:\w+\s+){0,2}?(?:informacij|podatk)\w*",
            r"\bneobsahuj(?:e|í|ú|i|u)\s+(?:\w+\s+){0,2}?(?:informac|informác|údaj)\w*",
            (
                r"(?:اشاره(?:[‌\s]?ای)?\s+(?:نکرده|نمی[‌\s]?کن(?:د|ند))|(?:نیامده|درج\s+نشده|ارائه\s+نشده)(?:\s+است)?"
                r"|اطلاعات(?:ی)?\s+[^.;!?،]{0,40}?(?:ندارد|ندارند|موجود\s+نیست))"
            ),
            (
                r"\b(?:nämner|anger|uppger|redovisar|specificerar)\s+(?:\w+\s+)?inte\b"
                r"|\b(?:anges|nämns|uppges|redovisas|specificeras|framgår)\s+(?:\w+\s+)?inte\b"
            ),
            (
                r"\bне\s+указыва(?:ет|ют)(?:ся)?\b|\bне\s+содержат\s+(?:\w+\s+){0,2}?(?:информаци|данны|сведени)\w*"
                r"|\b(?:информация|данные|сведения)\b[^.;!?]{0,40}?\bотсутству(?:ет|ют)\b"
            ),
            (
                r"\bне\s+(?:повідомля|зазнача|згаду|вказу|уточню)(?:є|ють)\b"
                r"|\bне\s+містять\s+(?:\w+\s+){0,2}?(?:інформаці|дани|відомост)\w*"
                r"|\b(?:інформація|дані|відомості)\b[^.;!?]{0,40}?\bвідсутн(?:я|і)\b"
            ),
            r"(?:나와|적혀|쓰여)\s*있지\s*않",
            (
                r"\bno\s+(?:contenen|contenien|inclouen)\s+(?:\w+\s+){0,2}?(?:informaci[óo]|dades)\b"
                r"|\bno\s+hi\s+ha\s+(?:\w+\s+)?(?:informaci[óo]|dades|indicaci[óo]|menci[óo])\b"
            ),
            (
                r"\bnav\s+(?:norādīt|minēt|sniegt|pieejam|iekļaut)(?:s|a|i|as)\b|\b(?:nenorāda|nemin|neprecizē)\b"
                r"|\bnesatur\s+(?:\w+\s+){0,2}?(?:informāciju|datus|ziņas)\b"
            ),
            r"\bδεν\s+(?:περιέχ|περιεχ|περιλαμβάν|περιλαμβαν|παρέχ|παρεχ)\w+\s+(?:\w+\s+){0,2}?(?:πληροφορ|στοιχεί|στοιχει|δεδομέν|δεδομεν)\w*",
            (
                r"\bna\s+(?:menziunescha|inditgescha|specifitgescha|precisescha|numna)n?\s+betg\b"
                r"|\bbetg\s+(?:vegnir\s+)?(?:inditg|menziun|specifitg|precis|numn|determin|constat)(?:à|ada|ads|adas)\b"
                r"|\bn['’]è\s+betg\s+(?:pussaivel|pussibel)\b"
                r"|\bnaginas?\s+(?:infurmaziuns?|datas|indicaziuns?)\b"
            ),
            (
                r"\bei\s+saa\b[^.;!?]{0,60}?\b(?:määrata|otsustada|kindlaks\s+teha|vastata|tuvastada)\b"
                r"|\b(?:teave|info|andmed)\s+(?:\w+\s+)?puudu(?:b|vad)\b"
            ),
            r"ไม่มีการ(?:ระบุ|กล่าวถึง)",
            r"\bkh[ôo]ng\s+[đd][ưu][ợo]c\s+(?:[đd][ềe]\s+c[ậa]p|n[êe]u|ghi|x[áa]c\s+[đd][ịi]nh)\b",
            r"\bingen\s+informasjon\b",
            r"\bnem\s+tartalmaz(?:nak)?\s+(?:\w+\s+){0,2}?(?:inform[áa]ci|adat)\w*",
        ]
    ),
    re.IGNORECASE,
)
# A reply is cut into clauses at punctuation and at words such as "but"; a clause of these words alone says nothing.
_CLAUSES = re.compile(
    r"[.。!?！？;；؛\n,，、،:：()（）\[\]]|\b(?:but|however|although|though|whereas|aber|jedoch|mais|cependant|toutefois"
    r"|pero|aunque|por[ée]m|contudo|entretanto|tuttavia|per[òo]|maar|echter|но|однако|але|проте|обаче|jednak"
    r"|vendar|mutta|kuid|fakat|ancak|însă|viszont|tetapi|namun|nhưng|αλλά|όμως)\b"
    r"|sin\s+embargo|但是|但|不過|不过|然而|可是|しかし|ただし|ですが|けれど(?:も)?|하지만|그러나|다만|لكن|ولكن|אבל|אך|אולם",
    re.IGNORECASE,
)
_FILLER = frozenset(
    [
        "unfortunately",
        "sorry",
        "afraid",
        "based",
        "according",
        "provided",
        "given",
        "available",
        "above",
        "following",
        "therefore",
        "thus",
        "hence",
        "so",
        "also",
        "answer",
        "information",
        "passage",
        "passages",
        "excerpt",
        "excerpts",
        "document",
        "documents",
        "text",
        "texts",
        "context",
        "source",
        "sources",
        "data",
        "table",
        "tables",
        "file",
        "files",
        "here",
        "there",
        "i",
        "m",
        "s",
        "t",
        "am",
        "me",
        "we",
        "you",
        "only",
        "just",
        "specific",
        "specifically",
        "exact",
        "exactly",
        "question",
        "leider",
        "laut",
        "gemäß",
        "gemaess",
        "basierend",
        "auf",
        "den",
        "dem",
        "der",
        "die",
        "das",
        "des",
        "im",
        "aus",
        "daher",
        "somit",
        "also",
        "angaben",
        "informationen",
        "dokument",
        "abschnitt",
        "auszug",
        "auszügen",
        "malheureusement",
        "selon",
        "après",
        "d",
        "apres",
        "les",
        "le",
        "la",
        "des",
        "du",
        "de",
        "donc",
        "ainsi",
        "informations",
        "fournies",
        "fourni",
        "fournis",
        "extraits",
        "texte",
        "dans",
        "lamentablemente",
        "según",
        "segun",
        "con",
        "base",
        "en",
        "los",
        "las",
        "el",
        "información",
        "informacion",
        "proporcionada",
        "por",
        "lo",
        "tanto",
        "pasajes",
        "fragmentos",
        "documento",
        "documentos",
        "texto",
        "del",
        # Portuguese / Italian / Dutch / Slavic / Nordic / Arabic / Turkish / Korean filler words
        "infelizmente",
        "segundo",
        "com",
        "base",
        "nos",
        "nas",
        "trechos",
        "fornecidos",
        "purtroppo",
        "secondo",
        "nei",
        "nel",
        "testo",
        "brani",
        "forniti",
        "helaas",
        "volgens",
        "de",
        "het",
        "op",
        "basis",
        "van",
        "verstrekte",
        "fragmenten",
        "к",
        "сожалению",
        # E3 (22 December 2026): "unfortunately" in Icelandic (því miður), Macedonian (за жал, нажалост), Afrikaans
        # (ongelukkig, jammer), and Bengali (দুর্ভাগ্যবশত), which norm() keeps only as these pieces (it drops the signs)
        "því",
        "miður",
        "за",
        "жал",
        "нажалост",
        "ongelukkig",
        "jammer",
        "দ",
        "র",
        "ভ",
        "গ",
        "যবশত",
        "на",
        "основе",
        "предоставленных",
        "фрагментов",
        "на",
        "жаль",
        "niestety",
        "na",
        "podstawie",
        "podanych",
        "fragmentów",
        "bohužel",
        "bohuzel",
        "na",
        "základě",
        "nažalost",
        "nazalost",
        "prema",
        "dostavljenim",
        "ulomcima",
        "desværre",
        "desvaerre",
        "tyvärr",
        "tyvarr",
        "dessverre",
        "valitettavasti",
        "kahjuks",
        "δυστυχώς",
        "δυστυχως",
        "δυστυχώσ",
        "δυστυχωσ",
        "maalesef",
        "din",
        "păcate",
        "pacate",
        "sajnos",
        "diemžēl",
        "diemzel",
        "deja",
        "sayangnya",
        "rất",
        "rat",
        "tiếc",
        "tiec",
        "fragmentow",
        "zaklade",
        "للأسف",
        "للاسف",
        "بناء",
        "على",
        "المقتطفات",
        "למרבה",
        "הצער",
        "متأسفانه",
        "죄송하지만",
        "제공된",
        "발췌문에",
        "따르면",
        "문서에",
    ]
)
_FILLER_CJK = frozenset(
    "根據据依照按基於于所提供的上述以中片段落資资料文件內内容訊讯信息抱歉很遺遗憾對对不起因此故"
    "文書抜粋資料テキスト断片情報よれば基づく限り申し訳ありません残念ですががにのてをへはも"
)


def says_not_given(text):
    """Does a reply only say that the document does not tell? Some clause of it says so, and each other clause is made
    of filler words alone ("Unfortunately", "根據提供的片段"). A reply that also gives something ("Ward 5, but the count
    is not given") is an answer."""
    said = False
    for clause in _CLAUSES.split(unicodedata.normalize("NFKC", text or "")):
        clause = clause.strip()
        if not clause:
            continue
        if _NOT_GIVEN.search(clause):
            said = True
        elif not all(w in _STOP or w in _FILLER or w in _FILLER_CJK for w in words(clause)):
            return False
    return said


def read_reply(text):
    """(answer, cited passage numbers, refused). Only a citation at the end of the reply is taken off: numbers after a
    comma, semicolon, bar, full stop "。" or line break, in brackets, or after a word such as "passage". A number after a
    plain space or an ASCII full stop stays: it may belong to the answer, as in "Floor 3" or "No. 3". A reply is refused
    when it holds a fixed refusal text (then its answer is empty) or when it only says that the document does not tell
    (see says_not_given; then its answer is kept, for reply_of to weigh)."""
    value = unicodedata.normalize("NFKC", text or "").strip()
    if any(r in value for r in REFUSAL) or not value:
        return "", [], True
    cited = []
    while True:
        match = _CITE.search(value)
        if not match or not value[: match.start()].strip():
            break
        found = next(g for g in match.groups() if g)
        cited = [int(n) for n in re.findall(r"[123]", found)] + cited
        value = value[: match.start()].rstrip()
    value = _LEAD.sub("", value).strip().strip("。.;；,，").strip()
    return value, list(dict.fromkeys(cited)), says_not_given(value)


# ------------------------------------------------------------------------------------------------ quantities

_SCALE = {
    "thousand": 1e3,
    "k": 1e3,
    "million": 1e6,
    "mn": 1e6,
    "billion": 1e9,
    "bn": 1e9,
    "trillion": 1e12,
    "千": 1e3,
    "萬": 1e4,
    "万": 1e4,
    "百萬": 1e6,
    "百万": 1e6,
    "億": 1e8,
    "亿": 1e8,
}


def _units():
    """Units by name: (kind, factor to the kind's base unit), money (kind, factor, currency). Names match without regard
    to capitals, except those of the second table, whose capitals change the unit: M is no metre, ML no mL, Mb no MB.
    A name stands there in capitals too where no other unit is written so: MM is mm, and Mm is not."""
    table, cased = {}, {}

    def add(kind, factor, *names, to=table):
        for n in names:
            to[n] = (kind, factor)

    add("length", 0.001, "millimeter", "millimeters", "millimetre", "millimetres", "毫米", "公釐", "公厘")
    add("length", 0.001, "mm", "MM", to=cased)
    add("length", 0.01, "cm", "centimeter", "centimeters", "centimetre", "centimetres", "公分")
    add("length", 1.0, "meter", "meters", "metre", "metres", "公尺", "米")
    add("length", 1.0, "m", to=cased)
    add("length", 1000.0, "km", "kilometer", "kilometers", "kilometre", "kilometres", "公里")
    add("length", 0.0254, "in", "inch", "inches", '"', "″", "''", "吋", "英寸", "英吋")
    add("length", 0.3048, "ft", "foot", "feet", "'", "′", "呎", "英尺", "英呎")
    add("length", 0.9144, "yd", "yard", "yards")
    add("length", 1609.344, "mi", "mile", "miles", "英里", "哩")
    # Areas in square metres; m² and ㎡ read as m2 once normalised.
    add(
        "area",
        1.0,
        "sq m",
        "sq. m",
        "sqm",
        "square meter",
        "square meters",
        "square metre",
        "square metres",
        "平方公尺",
    )
    add("area", 1.0, "平方米")
    add("area", 1.0, "m2", to=cased)
    add("area", 1e6, "km2", "sq km", "sq. km", "square kilometer", "square kilometers", "square kilometre")
    add("area", 1e6, "square kilometres", "平方公里", "平方千米")
    add(
        "area",
        1e-4,
        "cm2",
        "square centimeter",
        "square centimeters",
        "square centimetre",
        "square centimetres",
    )
    add("area", 1e-4, "平方公分", "平方厘米")
    add(
        "area",
        1e-6,
        "mm2",
        "square millimeter",
        "square millimeters",
        "square millimetre",
        "square millimetres",
    )
    add("area", 1e-6, "平方毫米", "平方公釐")
    add("area", 0.09290304, "ft2", "sq ft", "sq. ft", "square foot", "square feet", "平方英尺", "平方呎")
    add("area", 0.00064516, "in2", "sq in", "sq. in", "square inch", "square inches", "平方英寸", "平方吋")
    add("area", 0.83612736, "yd2", "sq yd", "square yard", "square yards")
    add("area", 2589988.110336, "mi2", "sq mi", "square mile", "square miles", "平方英里")
    add("area", 1e4, "ha", "hectare", "hectares", "公頃", "公顷")
    add("area", 4046.8564224, "acre", "acres", "英畝", "英亩")
    add("area", 400 / 121, "坪")
    add("percent", 1.0, "%", "percent", "per cent", "pct", "％")
    add("percent", 0.1, "‰", "per mille", "permille", "千分比", "千分率")
    add("mass", 0.001, "gram", "grams", "公克", "克")
    add("mass", 0.001, "g", to=cased)
    add("mass", 1.0, "kg", "kilogram", "kilograms", "公斤")
    # A ton is read as the metric tonne.
    add(
        "mass",
        1000.0,
        "tonne",
        "tonnes",
        "metric ton",
        "metric tons",
        "ton",
        "tons",
        "公噸",
        "公吨",
        "噸",
        "吨",
    )
    add("mass", 1000.0, "t", to=cased)
    add("mass", 0.45359237, "lb", "lbs", "磅")
    add("time", 1.0, "s", "sec", "secs", "second", "seconds", "秒")
    add("time", 60.0, "min", "mins", "minute", "minutes", "分鐘", "分钟")
    add("time", 3600.0, "h", "hr", "hrs", "hour", "hours", "小時", "小时")
    add("time", 86400.0, "day", "days", "天", "日")
    add("time", 604800.0, "week", "weeks", "週", "周", "星期")
    add("month", 1.0, "month", "months", "個月", "个月")
    add("year", 1.0, "year", "years", "yr", "yrs")
    add("angle", 1.0, "°", "degree", "degrees", "deg")
    add("temperature_c", 1.0, "°c", "℃", "degc")
    add("temperature_f", 1.0, "°f", "℉", "degf")
    # Volumes in cubic metres.
    add("volume", 0.001, "l", "liter", "liters", "litre", "litres", "公升")
    add("volume", 1e-6, "milliliter", "milliliters", "millilitre", "millilitres", "毫升")
    add("volume", 1e-6, "ml", "mL", to=cased)
    add(
        "volume",
        1.0,
        "kl",
        "kiloliter",
        "kiloliters",
        "kilolitre",
        "kilolitres",
        "cubic meter",
        "cubic meters",
    )
    add("volume", 1.0, "cubic metre", "cubic metres", "立方公尺", "立方米", "公秉")
    add("volume", 1.0, "m3", to=cased)
    add(
        "volume",
        1e-9,
        "mm3",
        "cubic millimeter",
        "cubic millimeters",
        "cubic millimetre",
        "cubic millimetres",
    )
    add("volume", 1e-9, "立方毫米", "立方公釐")
    add(
        "volume",
        1e-6,
        "cm3",
        "cubic centimeter",
        "cubic centimeters",
        "cubic centimetre",
        "cubic centimetres",
    )
    add("volume", 1e-6, "立方公分", "立方厘米")
    add("volume", 1e9, "km3", "cubic kilometer", "cubic kilometers", "cubic kilometre", "cubic kilometres")
    add("volume", 1e9, "立方公里", "立方千米")
    add("volume", 1.6387064e-5, "in3", "cu in", "cu. in", "cubic inch", "cubic inches", "立方英寸", "立方吋")
    add("volume", 0.028316846592, "ft3", "cu ft", "cu. ft", "cubic foot", "cubic feet", "立方英尺", "立方呎")
    add("volume", 0.764554857984, "yd3", "cu yd", "cu. yd", "cubic yard", "cubic yards")
    add("volume", 1e3, "megaliter", "megaliters", "megalitre", "megalitres")
    add("volume", 1e3, "ML", "Ml", to=cased)
    add("volume", 1e6, "gigaliter", "gigaliters", "gigalitre", "gigalitres")
    add("volume", 1e6, "GL", to=cased)
    add("volume", 0.003785411784, "gal", "gallon", "gallons", "加侖", "加仑")
    add("energy", 1.0, "kwh")
    # Data in bytes, a kilobyte of 1,000; a capital B is a byte, a small b a bit.
    add("data", 1.0, "byte", "bytes")
    add("data", 1e3, "kilobyte", "kilobytes")
    add("data", 1e6, "megabyte", "megabytes")
    add("data", 1e9, "gigabyte", "gigabytes")
    add("data", 1e12, "terabyte", "terabytes")
    add("data", 0.125, "bit", "bits")
    add("data", 125.0, "kilobit", "kilobits")
    add("data", 1.25e5, "megabit", "megabits")
    add("data", 1.25e8, "gigabit", "gigabits")
    add("data", 1e3, "KB", "kB", to=cased)
    add("data", 1e6, "MB", to=cased)
    add("data", 1e9, "GB", to=cased)
    add("data", 1e12, "TB", to=cased)
    add("data", 1024.0, "KiB", to=cased)
    add("data", 1048576.0, "MiB", to=cased)
    add("data", 1073741824.0, "GiB", to=cased)
    add("data", 125.0, "Kb", to=cased)
    add("data", 1.25e5, "Mb", to=cased)
    add("data", 1.25e8, "Gb", to=cased)
    # Money: each currency is a unit of its own, (kind, factor, currency). A bare dollar sign, "dollars", ¥ and 元 name
    # a family of currencies and agree with each of its members: $5 is right for US$5 and for A$5, never for €5. A
    # currency's own Chinese name is that currency: 美元 is the US dollar, not 元.
    for currency, names in (
        ("$", ("$", "dollar", "dollars")),
        ("usd", ("us$", "usd", "us dollar", "us dollars", "美元", "美金")),
        ("aud", ("a$", "aud", "澳元", "澳幣", "澳币")),
        ("cad", ("c$", "cad", "加元", "加幣", "加币")),
        ("nzd", ("nz$", "nzd", "紐元", "纽元", "紐幣", "纽币")),
        ("hkd", ("hk$", "hkd", "港元", "港幣", "港币")),
        ("sgd", ("s$", "sgd", "新加坡元", "新加坡幣", "新加坡币")),
        ("twd", ("nt$", "twd", "新台幣", "新臺幣", "台幣", "臺幣", "新台币", "台币")),
        ("gbp", ("£", "gbp", "pound sterling", "英鎊", "英镑")),
        ("eur", ("€", "eur", "euro", "euros", "歐元", "欧元")),
        ("¥", ("¥",)),
        ("jpy", ("jpy", "yen", "日元", "日圓", "日圆", "日幣", "日币")),
        ("cny", ("cny", "rmb", "人民幣", "人民币")),
        ("thb", ("thb", "baht", "฿", "泰銖", "泰铢")),
        ("chf", ("chf",)),
        ("inr", ("inr", "₹")),
        ("krw", ("krw", "₩", "韓元", "韩元")),
        ("元", ("元",)),
    ):
        for name in names:
            table[name] = ("money", 1.0, currency)
    for name in ("pence", "penny"):
        table[name] = ("money", 0.01, "gbp")
    return table, cased


UNITS, CASED = _units()
_FAMILIES = {
    "$": {"usd", "aud", "cad", "nzd", "hkd", "sgd", "twd"},
    "¥": {"jpy", "cny"},
    "元": {"twd", "cny"},
}
# Before a number: a currency sign (A$5), a three-letter code (AUD 318,930) or a Chinese name (新台幣5,000).
_PREFIX = sorted(
    (
        u
        for u, unit in UNITS.items()
        if unit[0] == "money"
        and (u[-1] in "$£€¥" or not re.search("[a-z]", u) or re.fullmatch("[a-z]{3}", u))
    ),
    key=len,
    reverse=True,
)
_MONEY_NAMES = sorted((u for u, unit in UNITS.items() if unit[0] == "money"), key=len, reverse=True)
# (name, whether it matches only as written), the longest first.
_UNIT_WORDS = sorted(
    [(u, False) for u in UNITS] + [(u, True) for u in CASED], key=lambda w: len(w[0]), reverse=True
)
_UNIT_NAMES = frozenset(UNITS) | {u.casefold() for u in CASED}
_SCALES = sorted(_SCALE.items(), key=lambda kv: -len(kv[0]))
_CJK = "\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff"
_LETTER = rf"[^\W\d_{_CJK}]"
# Letters that only announce the number they are written to: a currency code (EUR5), the fiscal year (FY2033) and the v of
# a version with two points or more (v2.14.3).
_CURRENCY_CODES = "|".join(u.upper() for u in _PREFIX if re.fullmatch("[a-z]{3}", u))
_ANNOUNCE = re.compile(rf"(?<![A-Za-z])((?:FY|{_CURRENCY_CODES})(?=\d)|[vV](?=\d+\.\d+\.\d))")


# A power below zero: L⁻¹, which NFKC makes L−1 with a minus sign. Only behind these units: K−2 may be a code.
_PER_POWER = re.compile(r"[ ·⋅]*\b(m?[lL]|[kmμ]?g|[ckm]?m|s|min|h|d|a|yr|ha|mol)−([123])(?!\d)")


def _plain(text):
    """A text as its numbers, codes and dates are read: NFKC without marks for bold and code, the powers of units in one
    writing (m^2 is m2, L⁻¹ is /L), one hyphen (30–foot) and one minus sign, a space after the letters that only
    announce a number, and spaces around an x or × between two digits. So 600x400, 600×400 and 600 x 400 are the same,
    and so are M8x1.25 and M8 x 1.25."""
    value = re.sub(r"\*\*|`", "", unicodedata.normalize("NFKC", text or ""))
    value = re.sub(rf"‐|(?<=\d)[–—](?={_LETTER})", "-", value)
    value = _PER_POWER.sub(lambda m: f" /{m[1]}{m[2].strip('1')}", value).replace("−", "-")
    value = re.sub(rf"(?<={_LETTER})\^(?=[23](?!\d))", "", value)
    return re.sub(r"(?<=\d)\s*[xX×]\s*(?=\d)", " x ", _ANNOUNCE.sub(r"\1 ", value))


# A number starts after anything but a Latin letter, a digit or a point: CJK characters are \\w but separate numbers.
# An apostrophe (' or ’) between digits groups thousands in every language, only before exactly three digits: "1'234"
# is 1234, while 5'10" (feet and inches) and 12' 600 stay apart. With two points or more it is no number but a code, as
# the clause 17.204.36, a version or a date, and is read as a whole.
_NUMBER = re.compile(
    r"(?<![A-Za-z0-9_.])([-+−]?)("
    r"\d{1,3}(?:['’]\d{3})+(?:\.\d+)?"
    r"|\d+(?:\.\d+){2,}"
    r"|\d+(?:,\d{3})*(?:\.\d+)?"
    r"|\.\d+"
    r")(?![\d])"
)
# Languages that write a decimal comma: "-10,6 %", "3 355", "1.234,56".
COMMA_LANGUAGES = frozenset({"fr", "de", "es", "it", "pt", "nl"})
# There the comma is the decimal mark. A space (U+00A0 and U+202F become one under NFKC) or an apostrophe groups
# thousands only before exactly three digits. A point groups three digits when a decimal comma or another group follows
# ("1.234,56", "1.234.567"); "1.234" alone has two readings (see _read). Any other point stays a decimal point, as
# replies often write it.
_NUMBER_COMMA = re.compile(
    r"(?<![A-Za-z0-9_.])([-+−]?)("
    r"\d{1,3}(?:['’]\d{3})+(?:[,.]\d+)?"
    r"|\d{1,3}(?: \d{3})+(?:[,.]\d+)?"
    r"|[1-9]\d{0,2}(?:\.\d{3})+,\d+"
    r"|[1-9]\d{0,2}(?:\.\d{3}){2,}(?!\.\d)"
    r"|\d+(?:\.\d+){2,}"
    r"|[1-9]\d{0,2}\.\d{3}"
    r"|\d+,\d+"
    r"|\d+(?:\.\d+)?"
    r"|\.\d+"
    r")(?![\d])"
)
_TWO_READINGS = re.compile(r"[1-9]\d{0,2}\.\d{3}")
_THREE_ZEROS = re.compile(r"[1-9]\d{0,2}[.,]000")
_GROUPED = re.compile(r"[1-9]\d{0,2}(?:\.\d{3})+(?:,\d+)?")


class Quantity(NamedTuple):
    """A number of a text: its value after scale words, its unit or None, the step of its last digit shown after
    scale words (0.01 for 2,886.39, 100,000 for 33.2 million), the count of decimals shown, and the number as it is
    written, before scale words (33.2). `writing` is set only for a number of two readings that no form settles and for
    one with two points or more: it has no value then, and agrees only with the same writing."""

    value: float
    unit: tuple | None
    step: float
    decimals: int
    shown: float
    writing: str = ""


def _equal(a, b):
    """The same number, but for the last bits of a float: 2,718,281,828 is not 2,718,281,829."""
    return math.isclose(a, b, rel_tol=1e-12, abs_tol=1e-12)


def comma_language(q):
    """Does the question's language write a decimal comma? Decided by the question, never by the reply."""
    return bool(q) and (q.get("language") or "").split("-")[0].casefold() in COMMA_LANGUAGES


def _read(text, comma=False, settled=()):
    """(the normalised text, the match, its Quantity) for every number of a text.

    Where the language writes a decimal comma, "1.234" alone may be 1234 or 1.234. The reading that a form of the
    answer settles is taken: `settled` holds the values of the forms' other numbers ("1234" or "1 234" makes it 1234,
    "1,234" makes it 1.234). With neither, the number keeps only its writing, as one with two points or more does.
    Three zeros behind the decimal mark of the language ("12.000" in English, "12,000" in German) are decimals, unless a
    form settles that they are thousands."""
    value, nan = _plain(text), float("nan")
    for match in (_NUMBER_COMMA if comma else _NUMBER).finditer(value):
        sign, digits = match.groups()
        digits = re.sub(r"['’ ]", "", digits)
        if digits.count(".") > 1 and not (comma and _GROUPED.fullmatch(digits)):
            yield value, match, Quantity(nan, _around(value, match)[1], nan, 0, nan, digits)
            continue
        two = comma and bool(_TWO_READINGS.fullmatch(digits))
        if comma and ("," in digits or digits.count(".") > 1):
            whole, _, fraction = digits.replace(".", "").partition(",")
        elif comma:
            whole, _, fraction = digits.partition(".")
        else:
            whole, _, fraction = digits.replace(",", "").partition(".")
        number = float(f"{whole or '0'}.{fraction or '0'}")
        if sign == "-":
            number = -number
        scale, unit, _, _ = _around(value, match)
        quantity = Quantity(number * scale, unit, scale * 10.0 ** -len(fraction), len(fraction), number)
        if two or (_THREE_ZEROS.fullmatch(digits) and fraction):
            grouped = float(re.sub(r"[.,]", "", digits)) * (-1 if sign == "-" else 1)
            if any(_equal(grouped * scale, v) for v in settled):
                quantity = Quantity(grouped * scale, unit, scale, 0, grouped)
            elif two and not any(_equal(number * scale, v) for v in settled):
                quantity = Quantity(nan, unit, nan, 0, nan, f"{sign}{digits}x{scale:g}")
        yield value, match, quantity


# What follows "in" after a number where it means inches: the end, a sign (but no hyphen to a word: "30 in-patients"), a
# word that cannot follow the preposition ("5 in of rain", "5 in x 3 in"), or a word of measure that ends the phrase ("5 in
# wide", "5 in min."). Before anything else it is the preposition: "in 2033", "in total", "in der Klinik", "in high-risk
# patients".
_INCHES = re.compile(
    r"\s*(?:$|[^\w\s-]|-(?![^\W\d_]))"
    r"|\s+(?:of|by|x|per|and|or|to|from|on|at|for|with|above|below|than|in|is|are|was|were)\b(?!-)"
    r"|\s+(?:wide|long|high|deep|thick|tall|diameter|dia|square|each|apart|clear|nominal|min|max|minimum|maximum|typ"
    r"|typical)\b\s*(?:$|[^\w\s-]|(?:x|by|and|or)\b)",
    re.IGNORECASE,
)


# Letters that scale an amount of money whose currency stands before it: $5M, £5m, US$5MM, $5B.
_OF_MONEY = re.compile(r"\s?(MM?|mm?|[Bb])(?!\w)")


def _currency_before(value, start):
    """The currency sign, code or name that stands right before a place of a plain text, and where it starts."""
    before = value[max(0, start - 16) : start]
    near = before.rstrip()
    low = near.lower()
    for name in _PREFIX:
        if low.endswith(name) and not (
            name.isascii() and name[0].isalpha() and low[: -len(name)][-1:].isalpha()
        ):  # AUD of "FRAUD" is no code
            return UNITS[name], start - (len(before) - len(near)) - len(name)
    return None, start


def _around(value, match):
    """The scale and unit of the number `match` of the plain text `value`, and where the number starts and ends with
    them: a scale word and a unit after it (33.2 million, 5 公尺, 40 ML), else a currency sign, code or name before it
    (A$5, AUD 318,930, 新台幣5,000), also with a scale letter behind the number ($5M)."""
    rest, at, scale, unit = value[match.end() : match.end() + 32], 0, 1.0, None
    letters, (currency, first) = _OF_MONEY.match(rest), _currency_before(value, match.start())
    if letters and currency and not re.search(r"\d\s*$", value[:first][-4:]):  # not "20 € 5 m"
        return 1e9 if letters[1] in "Bb" else 1e6, currency, first, match.end() + letters.end()
    at = len(rest) - len(rest.lstrip())
    for word, factor in _SCALES:
        if rest[at : at + len(word)].lower() == word and (
            not word.isascii() or not rest[at + len(word) : at + len(word) + 1].isalpha()
        ):
            scale = factor
            at += len(word)
            at += len(rest[at:]) - len(rest[at:].lstrip())
            break
    end = match.end() + (at if scale != 1.0 else 0)
    for word, exact in _UNIT_WORDS:
        piece = rest[at : at + len(word)]
        if piece != word if exact else piece.lower() != word:
            continue
        tail = rest[at + len(word) : at + len(word) + 1]
        if word.isascii() and word[-1].isalpha() and (tail.isalpha() or tail.isdigit()):
            continue  # "in" of "inside", "m" of "more", "m2" of "m2K"
        if word == "in" and not _INCHES.match(value, match.end() + at + len(word)):
            continue  # the preposition
        if word in ("'", '"', "''") and (
            re.match(r"'s\b", rest[at:])
            or re.search(rf"(?:^|[^\w{word[0]}]){word}(?:\S[^{word[0]}]*)?$", value[: match.start()])
        ):
            continue  # "Form 12's", and a quotation mark that closes ("Form 12")
        unit = CASED[word] if exact else UNITS[word]
        end = match.end() + at + len(word)
        break
    start = match.start()
    if unit is None and currency:
        unit, start = currency, first
    return scale, unit, start, end


def _bare(text, comma=False):
    """The text without its numbers, each taken out with its scale and unit: what is left of a question names a unit
    only where it asks for one, not where another number carries it (the % of "more than 10%")."""
    value = _plain(text)
    spans, last = [], -1
    for match in (_NUMBER_COMMA if comma else _NUMBER).finditer(value):
        _, _, start, end = _around(value, match)
        if start >= last:
            spans.append((start, end))
            last = end
    for start, end in reversed(spans):
        value = value[:start] + " " + value[end:]
    return value


def _settled(forms, comma):
    """The values that settle a number of two readings: every number of the forms that has one reading. A number with
    three zeros behind a point or a comma has two, where the language does not group thousands with that mark; where the
    forms write the same digits with both marks, they are thousands. A number settles none of another unit: 5000 mm does
    not make 5.000 m five thousand metres."""
    plain, open_, marks = [], [], defaultdict(set)
    for form in forms:
        for _, match, x in _read(form, comma) if form else ():
            zeros = bool(_THREE_ZEROS.fullmatch(match[2])) and (comma or "." in match[2])
            if _THREE_ZEROS.fullmatch(match[2]):
                marks[match[2].replace(",", ".")].add(match[2][-4])
            if zeros:
                open_.append((float(re.sub(r"[.,]", "", match[2])), x.unit))
            elif not x.writing:
                plain.append((x.value, x.unit))
    thousands = [float(digits.replace(".", "")) for digits, both in marks.items() if len(both) > 1]
    return tuple(thousands) + tuple(
        v for v, u in plain if not any(_equal(v, w) and u and t and not _same_unit(u, t) for w, t in open_)
    )


def quantities(text, comma=False, settled=()):
    """Numbers in a text, each with its value after scale words, its unit or None, and the step of its last digit."""
    return [quantity for _, _, quantity in _read(text, comma, settled)]


def _currencies(currency):
    return _FAMILIES.get(currency, {currency})


def compatible(u, v):
    """May a unit of a reply and one of an answer stand for each other? Yes with one of them missing, else of the same
    kind; for money only currencies that can be the same: $ and US$ yes, $ and € no."""
    if u is None or v is None:
        return True
    if u[0] != v[0]:
        return False
    return u[0] != "money" or bool(_currencies(u[2]) & _currencies(v[2]))


def _same_unit(u, v):
    """Two units, both given, that are the same unit: the same one, or currencies that can be the same."""
    return u is not None and v is not None and (u == v or (u[0] == v[0] == "money" and compatible(u, v)))


def same_quantity(a, b):
    """Equal values, in the same unit or with one unit missing, or the same amount in another unit of the kind. A
    number without a value (see Quantity) agrees only with the same writing."""
    if getattr(a, "writing", "") or getattr(b, "writing", ""):
        return getattr(a, "writing", "") == getattr(b, "writing", "") and compatible(a[1], b[1])
    x, ux, y, uy = a[0], a[1], b[0], b[1]
    if ux is None or uy is None or ux == uy:
        return _equal(x, y)
    if _same_unit(ux, uy):  # currencies that can be the same, perhaps one in pence and one in pounds
        return _equal(x * ux[1], y * uy[1])
    if not compatible(ux, uy):
        return False
    # The same kind in other units: allow the rounding of a conversion.
    return math.isclose(x * ux[1], y * uy[1], rel_tol=5e-3)


_WORKING = re.compile(r"\d\s*[-−+×x*/÷]\s*\(?\s*[-+]?[\d.]")


def working(text, comma=False):
    """A reply that shows its sum before the result, "66175 - 7163 = 59012": (the working, the result). Only a last "="
    counts, with numbers joined by an operator before it and a single number after it; else ("", the text)."""
    value = unicodedata.normalize("NFKC", text or "")
    before, sign, after = value.rpartition("=")
    if sign and _WORKING.search(before) and len(quantities(after, comma)) == 1:
        return before, after
    return "", text


def _within(a, b, step):
    return abs(a - b) <= step / 2 * (1 + 1e-9) + 1e-12


def _counts(q):
    """Does the question's unit count things (patients, 件, points: no measure that a table knows, no scale, no capital
    letter) instead of measuring them? An unknown unit with a capital letter (GHG, FTE) is a measure."""
    unit, asked = (q.get("unit") or "").strip() if q else "", _asked(q)
    if not unit or unit_of(q)[1] != 1.0:
        return False
    if asked:
        return asked.scale == 1.0 and _counting(asked)
    return not re.search(r"[A-Z]", unit)


def _rounded(t, q):
    """May an expected number stand for a value rounded to the digits it shows? Only a measure that shows decimals:
    written with a unit of the table, or bare when the question's unit is a measure. Never a whole number, a count or
    a code (a number with no unit, for a question with none)."""
    return t.decimals > 0 and (t.unit is not None or (bool((q.get("unit") or "").strip()) and not _counts(q)))


def _one_quantity(a, b):
    """Two expected numbers for one quantity: units that can stand for each other, and each the other rounded."""
    return compatible(a.unit, b.unit) and _within(a.value, b.value, max(a.step, b.step))


def agree(m, t, q=None, need=None, refs=()):
    """Does the reply's number m give the expected number t?

    Equal values do, also in another unit of the same kind. Rounding counts only for a measure that shows decimals
    (see _rounded), in the same unit or with one of them bare: m may show more digits than t and round to it, or fewer,
    down to `need` (the step of the answer's own number for that quantity), when t rounds to m. A more precise
    expected number of the same quantity among `refs` must then agree with m at m's digits: 54.34 is no answer when a
    form says 54.35."""
    if same_quantity(m, t):
        return True
    if (
        q is None
        or not _rounded(t, q)
        or not (m.unit is None or t.unit is None or _same_unit(m.unit, t.unit))
    ):
        return False
    if m.step < t.step:
        close = _within(m.value, t.value, t.step)
    elif need is not None and t.step < m.step <= need * (1 + 1e-9):
        close = _within(m.value, t.value, m.step)
    else:
        return False
    return close and all(
        _within(m.value, r.value, m.step)
        for r in refs
        if r.step <= m.step * (1 + 1e-9) and _one_quantity(r, t)
    )


def _gives(forms, q, comma, settled=()):
    """gives(m, t): agree() with the steps of the answer's own numbers and every expected number as references."""
    refs = [t for f in forms if f for t in quantities(f, comma, settled)]
    main = quantities(forms[0], comma, settled) if forms and forms[0] else []

    def gives(m, t):
        steps = [n.step for n in main if _one_quantity(n, t)]
        return agree(m, t, q, min(steps) if steps else None, refs)

    return gives


# ------------------------------------------------------------------------------------------------ dates

_MONTHS = {
    m: i
    for i, names in enumerate(
        (
            ("january", "jan"),
            ("february", "feb"),
            ("march", "mar"),
            ("april", "apr"),
            ("may",),
            ("june", "jun"),
            ("july", "jul"),
            ("august", "aug"),
            ("september", "sep", "sept"),
            ("october", "oct"),
            ("november", "nov"),
            ("december", "dec"),
        ),
        1,
    )
    for m in names
}
_MONTH = "|".join(sorted(_MONTHS, key=len, reverse=True))
_DATE = re.compile(
    rf"\b(?P<d1>\d{{1,2}})(?:st|nd|rd|th)?\s+(?P<m1>{_MONTH})\.?,?\s+(?P<y1>\d{{4}})\b"
    rf"|\b(?P<m2>{_MONTH})\.?\s+(?P<d2>\d{{1,2}})(?:st|nd|rd|th)?,?\s+(?P<y2>\d{{4}})\b"
    r"|\b(?P<y3>\d{4})[-/.](?P<m3>\d{1,2})[-/.](?P<d3>\d{1,2})\b"
    r"|(?:(?:民國|民国|西元|公元)\s*)?(?P<y4>\d{2,4})\s*年\s*(?P<m4>\d{1,2})\s*月\s*(?P<d4>\d{1,2})\s*[日號号]"
    r"|(?<![\d.])(?P<d5>\d{1,2})\.(?P<m5>\d{1,2})\.(?P<y5>\d{4}|\d{2})(?!\d|\.\d)",
    re.IGNORECASE,
)
_DATE_PARTS = [[f"{part}{i}" for i in range(1, 6)] for part in "ymd"]
_WEEKDAY = re.compile(
    r"\b(?:mon|tues|wednes|thurs|fri|satur|sun)day\b|\b(?:mon|tues?|wed|thu(?:rs?)?|fri|sat|sun)\b"
    r"|(?:星期|週|周)[一二三四五六日天]",
    re.IGNORECASE,
)


def _dated(value):
    """(the day, where it starts, where it ends) for every calendar date of a plain text that is written with a month
    name, as ISO, with 年月日 (and 民國 or 西元 before them), or with points (16.04.2033, 16.4.33), where the day stands
    first."""
    for match in _DATE.finditer(value):
        y, m, d = (next(g for g in match.group(*names) if g) for names in _DATE_PARTS)
        year = int(y)
        if match["y5"] and len(y) == 2:
            year += 2000 if year < 50 else 1900
        day = (year, _MONTHS[m.lower()] if m.lower() in _MONTHS else int(m), int(d))
        if 1 <= day[1] <= 12 and 1 <= day[2] <= 31:
            yield day, *match.span()


def dates(text):
    """The calendar dates of a text (see _dated)."""
    return {day for day, _, _ in _dated(_plain(text))}


def _undated(text, days):
    """The plain text without these dates and without the days of the week, which a date already says."""
    value = _plain(text)
    for day, start, end in reversed(list(_dated(value))):
        if day in days:
            value = value[:start] + " " + value[end:]
    return _WEEKDAY.sub(" ", value)


# ------------------------------------------------------------------------------------------------ matching

_STOP = {
    "a",
    "an",
    "the",
    "of",
    "in",
    "on",
    "at",
    "to",
    "for",
    "and",
    "or",
    "by",
    "with",
    "from",
    "as",
    "is",
    "are",
    "was",
    "were",
    "be",
    "its",
    "it",
    "this",
    "that",
}


def words(text):
    return norm(_plain(text)).split()


def content(text, digits=False):
    """Words of a text that are neither numbers, units, scale words nor small words, nor the x between two numbers. With
    digits: also the digits that stand in no number, as the 3 of "Q3", once the numbers are taken out (see _without)."""
    found = words(text)
    return [
        w
        for i, w in enumerate(found)
        if (digits or not w.isdigit())
        and w not in _STOP
        and w not in _UNIT_NAMES
        and w not in _SCALE
        and not (w == "x" and 0 < i < len(found) - 1 and found[i - 1].isdigit() and found[i + 1].isdigit())
    ]


# A code: letters written to digits (Q3, T6, F20), or capitals and a hyphen before them (C-107), with all that is written
# to them or follows a hyphen as digits (F20-15D) or as one or two last capitals (C-107-B). A word after a hyphen ends
# it (the German "T6-Zustand"), as do a year ("Q3-2033"), a decimal number ("M8-1.25") and the next code ("Q1-Q3").
# Digits before the letters are a number of their own: 4410-V2 is 4410 and V2.
_CODE = re.compile(
    rf"(?<!{_LETTER})(?:{_LETTER}+|[A-Z]+-)\d+(?:\.\d+)*"
    rf"(?:{_LETTER}+|\d+(?:\.\d+)*|-(?=\d{{1,3}}(?!\d|\.\d)))*"
    rf"(?:-[A-Z]{{1,2}}(?!{_LETTER}|\d|-\d))?"
)
# Digits with one or two capitals at their end, as 4A, are a code only where an accepted form writes one. Elsewhere the
# letters are read as the unit of the number (16A, 5MW).
_LETTERED = re.compile(rf"(?<!{_LETTER})(?<![\d.,_-])\d+[A-Z]{{1,2}}(?!{_LETTER}|\d|-\d)")
_WORD = re.compile(rf"[0-9]+(?:,[0-9]{{3}}\b)*|[{_CJK}]|{_LETTER}+")


def _codes(value, lettered=False):
    """Where the codes of a plain text stand: [(start, end)]; with `lettered` also those that end in letters (4A). What is
    read as a unit or a scale word is none: the m2 of "5 m2" and of "kg/m2", the K of 5K. But M3 is one (a thread)."""
    units = []
    for match in _NUMBER.finditer(value):
        _, _, _, end = _around(value, match)
        if end > match.end():
            units.append((match.end(), end))
    found = []
    for match in _CODE.finditer(value):
        base = re.fullmatch(r"(\D+)[23]", match.group())
        power = base and (base[1] in CASED or (base[1] in UNITS and base[1].islower()))
        if not power and not any(start <= match.start() < end for start, end in units):
            found.append(match.span())
    if lettered:
        taken = found + units
        for match in _LETTERED.finditer(value):
            if not any(start < match.end() and match.start() < end for start, end in taken):
                found.append(match.span())
    return found


def _row(text):
    """The words of a text in a row, as " unit f~20~15~d 12 ". "~" joins the parts of a code, and a digit to the letter
    it is written to: no rule cuts there."""
    value = _plain(text)
    codes = _codes(value)
    row, end = "", -1
    for match in _WORD.finditer(value):
        start, word = match.start(), match.group().replace(",", "").casefold()
        glued = start == end and word[0].isdigit() and not re.match(rf"[\d{_CJK}]", value[start - 1])
        row += "~" if glued or any(s < start < e for s, e in codes) else " "
        row += word
        end = match.end()
    return row + " "


def contains(haystack, needle):
    """Do the words of `needle` stand together in `haystack`, without a cut through a code of it? F20-15D stands in "unit
    F20 15D", but neither F20 nor 15 in F20-15D, and 12 not in T12."""
    run = re.split("[ ~]", _row(needle).strip())
    pattern = "[ ~]".join(map(re.escape, run))
    return bool(run[0]) and bool(re.search(f"(?<= ){pattern}(?= )", _row(haystack)))


def _places(value, code):
    """Where a code stands in a plain text, also written with spaces: "F20 15D" is one place of F20-15D."""
    run = [m.group().replace(",", "") for m in _WORD.finditer(code)]
    pattern = "".join(
        (r"[\W_]+" if i and run[i - 1].isdigit() == word.isdigit() else r"[\W_]*" if i else "")
        + re.escape(word)
        for i, word in enumerate(run)
    )
    edges = rf"(?<!{_LETTER})(?<!\d){pattern}(?!{_LETTER}|\d)"
    return [match.span() for match in re.finditer(edges, value, re.IGNORECASE)]


def _without(text, drop, comma=False):
    """The text with its numbers at the places `drop` (counted as quantities() counts them) taken out."""
    value, cut = _plain(text), []
    for place, (_, match, _) in enumerate(_read(text, comma)):
        if place in drop:
            cut.append(match.span())
    for start, end in reversed(cut):
        value = value[:start] + " " + value[end:]
    return value


class Fit(NamedTuple):
    """How a reply fits one accepted form of the answer (see fit)."""

    numbers: bool  # every number and date of the reply is explained
    codes: bool  # every code of it too
    present: bool  # the numbers of the form are in the reply
    whole: bool  # its codes too, and the numbers it joins by x stand in their order
    open: bool  # may the reply be right, as far as code can tell? If not, the judge is not asked
    counts: bool  # the form has a number or a date
    dated: bool  # the reply has the dates of the form; both texts then go without them:
    reply: str
    form: str


def fit(reply, form, forms, question="", q=None):
    """How the numbers, dates and codes of a reply fit one accepted form (see Fit).

    Dates are compared as dates. When the reply has every date of the form, both go without them and the rest is compared;
    else their numbers are compared like any other. Any other date of the reply must be one the question names.

    numbers: every number of the reply gives one of the form's, or is one the question states. A form without numbers
    and dates explains none, so there every number must give one of any accepted form, or be the question's. A reply that
    shows its sum before the result ("66175 - 7163 = 59012") is read by its result alone. A number inside a code that
    nothing explains counts as a number that only the question can explain.

    codes: where a form of the answer has a code, every code of the reply stands in a form or in the question.

    present: every number of the form is in the reply. A number the question itself states may be left out when the form
    has words of its own and the reply has all of them, the 3 of "Q3" too ("Q3" for "Q3 2019" when the question names
    2019), and no number or code that only the question explains ("13" for "12" when the question asks "12 or 13"), and
    when the question names no alternative to it: "Ward" is no answer to "Ward 3 or Ward 5?" (see _alternative). A code
    may be missing here when no other number and no code of the question stands in its place: the reply may say it in
    words ("third quarter").

    open: numbers and present, where code cannot tell read in favour of the reply: letters written to the right number
    ("T12" for 12) or the right number without them ("stage 3" for S3), a number behind the right name ("ABC-7" for ABC),
    and an unexplained code ("Q1, see table A3"). But a code that is another guess for one of the answer's closes it: with
    the same first letters ("Q1 or Q2"), or with the same digits in a reply that has neither that code nor a whole form
    of the answer ("H1" for Q1).

    `forms` are all accepted forms, the answer first: they give the digits the answer needs and the references for
    rounding (see agree)."""
    comma = comma_language(q)
    settled = _settled(forms, comma)
    days, said, named = dates(form), dates(reply), dates(question)
    dated = bool(days) and days <= said
    if dated:
        reply, form = _undated(reply, days), _undated(form, days)
    asked = quantities(question, comma, settled)
    theirs = quantities(form, comma, settled)
    counts = bool(theirs or days)
    pool = theirs if counts else [t for f in forms if f for t in quantities(f, comma, settled)]
    gives = _gives(forms, q, comma, settled)

    def digits(code):
        """The numbers of a code as they stand without the letters before them."""
        return quantities(_HEAD.sub("", code), comma, settled)

    result = working(reply, comma)[1]
    value, plain = _plain(result), _plain(form)
    ours = [_plain(f) for f in forms if f]
    coded = [f[start:end] for f in ours for start, end in _codes(f, True)]
    given = [place for code in coded for place in _places(value, code)]
    missed = [] if any(contains(value, f) for f in ours) else [c for c in coded if not contains(value, c)]
    silent = [(start, end) for day, start, end in _dated(value) if day in named]
    strange, near, borrowed, rival = [], [], False, False
    for start, end in _codes(value, any(_LETTERED.fullmatch(code) for code in coded)):
        code = value[start:end]
        if any(s <= start and end <= e for s, e in given) or any(contains(f, code) for f in ours):
            continue
        if contains(question, code):
            borrowed = True
            continue
        head = (_HEAD.match(code) or [""])[0]
        rest = code[len(head) :] if counts else head.strip("-")
        guess = [
            c for c in coded if _first(c) == _first(code) or (c in missed and _digits(c) == _digits(code))
        ]
        if head and contains(form, rest) and all(words(c) == words(rest) for c in guess):
            silent.append((start, end))
            near += digits(code)
        else:
            strange.append((start, end))
            rival = rival or bool(guess)

    def inside(match, spans):
        return any(start <= match.start() < end for start, end in spans)

    def stated(x):
        if x.writing:
            return any(a.writing == x.writing for a in asked)
        return any(_equal(x.value, a.value) for a in asked)

    mine, extra = [], []
    for _, match, m in _read(result, comma, settled):
        if inside(match, strange):
            extra.append(m)
        elif not inside(match, silent):
            mine.append(m)
            if not inside(match, given) and not any(gives(m, t) for t in pool):
                extra.append(m)
    parts = [plain[start:end] for start, end in _codes(plain, True)]
    lacking = any(not contains(reply, code) for code in parts)

    def holds_all(found, extra):
        """Are the numbers of the form among those found, or left out as the question allows?"""
        missing = {i for i, t in enumerate(theirs) if not any(gives(m, t) for m in found)}
        more = bool(extra) or borrowed
        if more and (lacking or missing):
            return False
        return not missing or (
            bool(content(form))
            and all(stated(theirs[i]) for i in missing)
            and set(content(_without(form, range(len(theirs)), comma), digits=True)) <= set(words(reply))
            and not _alternative(form, missing, question, comma, settled)
        )

    dates_fit = not days or said <= days | named
    unread = [t for code in parts for t in digits(code)]
    left = [m for m in extra if not any(gives(m, t) for t in unread)]
    return Fit(
        numbers=dates_fit and all(map(stated, extra)),
        codes=not (strange and coded),
        present=holds_all(mine, extra),
        whole=not lacking and _in_order(form, mine, gives, comma, settled),
        open=dates_fit and all(map(stated, left)) and holds_all(mine + near, left) and not rival,
        counts=counts,
        dated=dated,
        reply=reply,
        form=form,
    )


_HEAD = re.compile(rf"{_LETTER}+-?")


def _first(code):
    """The first word of a code: Q1 and Q2 are two guesses for one thing."""
    return words(code)[0]


def _digits(code):
    """The digits of a code: so are Q1 and H1, in a reply that has one of them in the place of the other."""
    return [w for w in words(code) if w.isdigit()]


def _in_order(form, mine, gives, comma=False, settled=()):
    """Do the numbers that a form joins by x, as 600 x 400, stand in the reply in the same order, each once?"""
    chain, last = [], None
    for value, match, quantity in [*_read(form, comma, settled), (None, None, None)]:
        joined = (
            last and match and re.fullmatch(r"\s*(?:[^\W\d]{1,3}\s+)?x\s*", value[last.end() : match.start()])
        )
        if not joined:
            rest = iter(mine)
            if len(chain) > 1 and not all(any(gives(m, t) for m in rest) for t in chain):
                return False
            chain = []
        chain.append(quantity)
        last = match
    return True


def _beside(text, comma=False, settled=()):
    """(Quantity, the words right beside it) for every number of a text: the word just before it and the word just after
    it, small words left out."""
    found = []
    for value, match, quantity in _read(text, comma, settled):
        near = words(value[: match.start()])[-1:] + words(value[match.end() :])[:1]
        found.append((quantity, {w for w in near if w not in _STOP}))
    return found


def _alternative(form, missing, question, comma=False, settled=()):
    """Does the question name something else in the place of the numbers of the form that a reply leaves out, as Ward 3
    beside Ward 5? A reply must then hold what tells the answer from it. An alternative is a number of the question that
    is no number of the form. It takes the place of a left-out number when it stands beside a word that stands beside
    that number in the form ("Ward 3" for "Ward 5"); when no number of the question stands beside those words, any other
    number of the question may, since nothing tells them apart ("3 or 5"). Another number in another place is none: 65
    in "Of the 30 patients aged over 65" for "12 of 30 patients"."""
    theirs = _beside(form, comma, settled)
    asked = _beside(question, comma, settled)

    def same(a, b):
        if a.writing or b.writing:
            return a.writing == b.writing
        return _equal(a.value, b.value)

    def other(y):
        return not any(same(y, t) for t, _ in theirs)

    if not any(other(y) for y, _ in asked):
        return False
    for i in missing:
        near = theirs[i][1]
        placed = [y for y, beside in asked if beside & near]
        if not placed or any(other(y) for y in placed):
            return True
    return False


def _standing(text, comma, settled):
    """(Quantity, the next word before it, the next word after it) for every number of a text, small words left out."""
    found = []
    for value, match, quantity in _read(text, comma, settled):
        before, after = words(value[: match.start()]), words(value[match.end() :])
        before, after = ([w for w in side if w not in _STOP] for side in (before, after))
        found.append((quantity, before[-1:], after[:1]))
    return found


def _same_place(a, b):
    """Do two numbers of two texts (see _standing) tell the same thing? They have the same unit, or the same next word
    after them, or the same one before them and as many digits ("September 2033" and "September 2034", not "September
    12"), unless other words follow them."""
    (x, before, after), (y, before_y, after_y) = a, b
    if _same_unit(x.unit, y.unit) or (after and after == after_y):
        return True
    as_long = not x.writing and not y.writing and len(f"{abs(x.shown):.0f}") == len(f"{abs(y.shown):.0f}")
    return bool(before) and before == before_y and as_long and not (after and after_y)


def _contradicted(reply, forms, question, q):
    """Does a number of the reply stand where an accepted form has another one (see _same_place)? It gives no number of a
    form and is none of the question's, and the reply lacks the form's number: "the board (13 members)" where a form says
    "the board (12 members)". Any other number says something more."""
    comma = comma_language(q)
    settled = _settled(forms, comma)
    gives = _gives(forms, q, comma, settled)
    theirs = [t for f in forms if f for t in _standing(f, comma, settled)]
    mine = _standing(reply, comma, settled) if theirs else []
    asked = quantities(question, comma, settled)
    missing = [t for t in theirs if not any(gives(m[0], t[0]) for m in mine)]
    return any(
        _same_place(m, t)
        for m in mine
        if not any(gives(m[0], t[0]) for t in theirs) and not any(_equal(m[0].value, a.value) for a in asked)
        for t in missing
    )


def _respelled(found, forms, q):
    """The words of a form that name a unit which the reply writes in another way ("574 watts" for "574 W"); the unit
    check compares them."""
    comma = comma_language(q)
    settled = _settled(forms, comma)
    theirs = [n.named for n in _numbers(found.reply, comma, settled) if _measure(n.named)]
    ours = [n.named for n in _numbers(found.form, comma, settled) if _measure(n.named)]
    return {w for named in ours if any(_fits(t, named) for t in theirs) for w in words(named.word)}


def matches(reply, forms, question="", q=None):
    """Does the reply give one of the accepted forms? Returns the rule that matched, or ''.

    Every rule asks that the reply has no code that neither the answer nor the question explains, where the answer has
    one, and no such number or date, where the form has one, so a list of guesses never counts (see fit). A form without
    numbers does not count for a reply that contradicts the number of another form (see _contradicted). exact: the same
    words, with the same numbers (words drop separators and signs, so 1'234 and 1.234, or 4.5 and -4.5, have the same
    words). contained: the form's words stand together in the reply, and no code of the reply is cut for it (see
    contains). quantity: every number of the form with a compatible unit, its codes as a whole, numbers joined by x in
    their order, and its other words are in the reply. date: the same with the form's dates, each as the same calendar day
    in any writing. With the question `q`, numbers are read in its language and a measure may be rounded (see agree).
    """
    if not reply:
        return ""
    for form in forms:
        if form and words(reply) == words(form):
            found = fit(reply, form, forms, question, q)
            if found.numbers and found.codes and found.present:
                return "exact"
    for form in forms:
        if not form:
            continue
        found = fit(reply, form, forms, question, q)
        if not found.codes or (found.counts and not found.numbers):
            continue
        if not found.counts and _contradicted(reply, forms, question, q):
            continue
        if contains(found.reply, found.form):
            return "contained"
        missing = set(content(found.form)) - set(words(found.reply))
        if found.counts and found.present and found.whole and missing <= _respelled(found, forms, q):
            return "date" if found.dated else "quantity"
    return ""


# The names of a share in hundredths and in thousandths, as a question may hold them: "(%)", "what percentage".
_PERCENT_NAMES = {
    1.0: ("%", "percentage", "百分比", "百分率"),
    0.1: ("‰", "per mille", "permille", "千分比", "千分率"),
}
# Unit names that are also everyday words or letters: standing alone in a question they do not name a unit.
_AMBIGUOUS = frozenset({"in", "m", "s", "t", "h", "g", "l", "min", "mi", "yd", "lb", "day", "ha"})


# Names of units that only the unit check reads, beside UNITS and CASED: the names in the languages of the questions and
# the measures that no rule converts. Capitals and accents do not matter in them. A name behind "?" is an everyday word
# too (the French "an", MIN for the least value): it is another unit only beside a unit of its own family, so that 12 MIN
# is not wrong for 12 mm, but 12 min is for 12 hours.
_NAMED = (
    (("length", 1.0), "lfm, laufmeter"),
    (
        ("length", 0.0254),
        "zoll, pouce, pouces, pulgada, pulgadas, pollice, pollici, duim, polegada, polegadas, tum",
    ),
    (
        ("length", 0.3048),
        "fuss, pied, pieds, piede, piedi, voet, fot, ?pie, ?pies, ?pes, linear foot, linear feet, lf",
    ),
    (("length", 0.9144), "yarda, yardas, jarda, jardas, ?verge, ?verges"),
    (
        ("length", 1609.344),
        (
            "meile, meilen, milles, milla, millas, miglio, miglia, mijl, mijlen, milha, milhas, statute mile, "
            "statute miles, ?mille"
        ),
    ),
    (
        ("length", 1852.0),
        (
            "nautical mile, nautical miles, nmi, seemeile, seemeilen, mille marin, milles marins, mille nautique, "
            "milles nautiques, milla nautica, millas nauticas, miglio nautico, miglia nautiche, zeemijl, zeemijlen, "
            "milha nautica, milhas nauticas, 海里, 浬"
        ),
    ),
    (("length", 1e-6), "micron, microns, mikron, um, 微米"),
    (("length", 1e-9), "奈米, 纳米"),
    (("length", 2.54e-5), "mils, thou, ?mil"),
    (
        ("area", 1.0),
        (
            "quadratmeter, quadratmetern, qm, metre carre, metres carres, metro cuadrado, metros cuadrados, "
            "metro quadrato, metri quadrati, metro quadrado, metros quadrados, vierkante meter, kvadratmeter, sq meter, "
            "sq meters, sq metre, sq metres, 平米"
        ),
    ),
    (
        ("area", 1e6),
        (
            "quadratkilometer, quadratkilometern, qkm, kilometre carre, kilometres carres, kilometro cuadrado, "
            "kilometros cuadrados, chilometro quadrato, chilometri quadrati, quilometro quadrado, quilometros quadrados, "
            "vierkante kilometer, kvadratkilometer"
        ),
    ),
    (
        ("area", 1e-4),
        (
            "quadratzentimeter, quadratzentimetern, centimetre carre, centimetres carres, centimetro cuadrado, "
            "centimetros cuadrados, centimetri quadrati, centimetros quadrados, vierkante centimeter"
        ),
    ),
    (
        ("area", 1e-6),
        (
            "quadratmillimeter, quadratmillimetern, millimetre carre, millimetres carres, milimetro cuadrado, "
            "milimetros cuadrados, millimetri quadrati, milimetros quadrados, vierkante millimeter"
        ),
    ),
    (("area", 1e4), "hektar, hektaren, hectarea, hectareas, ettaro, ettari"),
    (("area", 0.09290304), "quadratfuss, pied carre, pieds carres, pie cuadrado, pies cuadrados, sqft, ?sf"),
    (
        ("volume", 1.0),
        (
            "kubikmeter, kubikmetern, cbm, metre cube, metres cubes, metro cubico, metros cubicos, metro cubo, "
            "metri cubi, kubieke meter"
        ),
    ),
    (
        ("volume", 1e-6),
        (
            "kubikzentimeter, kubikzentimetern, ccm, centimetre cube, centimetres cubes, centimetro cubico, "
            "centimetros cubicos, centimetri cubi, ?cc"
        ),
    ),
    (("volume", 0.158987294928), "barrel, barrels, bbl, baril, barils, barril, barriles, barile, barili"),
    (("volume", 0.003785411784), "gallone, gallonen, galon, galones"),
    (("volume", 4.73176473e-4), "pint, pints"),
    (("volume", 9.46352946e-4), "quart, quarts"),
    (("volume", 2.95735295625e-5), "fl oz, fluid ounce, fluid ounces"),
    (("mass", 1.0), "kilo, kilos, kgs, chilo, ?chili, quilo, quilos"),
    (("mass", 1e-6), "毫克"),
    (("mass", 1e-9), "mcg, ug, 微克"),
    (("mass", 1000.0), "tonnen, tonelada, toneladas, tonnellata, tonnellate, mt"),
    (("mass", 907.18474), "ton, tons, short ton, short tons"),
    (("mass", 1016.0469088), "ton, tons, long ton, long tons"),
    (("mass", 1e6), "kilotonne, kilotonnes, kilotonnen, kiloton, kilotons"),
    (("mass", 1e9), "megatonne, megatonnes, megatonnen, megaton, megatons"),
    (
        ("mass", 0.45359237),
        "pound, pounds, pfund, libra, libras, libbra, libbre, pund, ?pond, ?livre, ?livres",
    ),
    (("mass", 0.028349523125), "ounce, ounces, oz, unze, unzen, onza, onzas, oncia, ?once, ?onces, 盎司"),
    (
        ("time", 86400.0),
        "tag, tage, tagen, jour, jours, giorno, giorni, dag, dagen, dagar, dias, ?dia, ?d",
    ),
    (
        ("time", 604800.0),
        (
            "woche, wochen, semaine, semaines, semana, semanas, settimana, settimane, weken, vecka, veckor, wk, wks, "
            "禮拜, 礼拜"
        ),
    ),
    (
        ("time", 3600.0),
        (
            "stunde, stunden, ?std, heure, heures, hora, horas, uur, uren, timme, timmar, ?ora, ?ore, 鐘頭, 钟头, 個小時, "
            "个小时"
        ),
    ),
    (("time", 60.0), "minuten, minuto, minutos, minuti, minuut, minut, minuter"),
    (("time", 1.0), "sek, 秒鐘, 秒钟"),
    (("time", 1e-3), "msec, 毫秒"),
    (
        ("month", 1.0),
        "monat, monate, monaten, mois, meses, mese, mesi, maand, maanden, manad, manader, ?mes, ?mo, ?mos",
    ),
    (
        ("year", 1.0),
        "jahr, jahre, jahren, annee, annees, ans, ano, anos, anno, anni, jaar, jaren, år, ?an, 年, 歲, 岁",
    ),
    (
        ("percent", 1.0),
        (
            "prozent, procent, pour cent, por ciento, por cento, per cento, percentage, prozentsatz, pourcentage, "
            "porcentaje, percentuale, percentagem, 百分比, 百分率"
        ),
    ),
    (("percent", 0.1), "promille, pour mille, por mil"),
    (("percent", 1e-4), "ppm, parts per million"),
    (("percent", 1e-7), "ppb, parts per billion"),
    (("density", 1e-3), "ppm, parts per million"),
    (("density", 1e-6), "ppb, parts per billion"),
    (
        ("points", 1.0),
        (
            "?percentage point, ?percentage points, ?percent point, ?percent points, ?% point, ?% points, ?pp, "
            "?p p, ?ppt, ?ppts, ?point, ?points, ?prozentpunkt, ?prozentpunkte, ?prozentpunkten, ?point de pourcentage, ?points de pourcentage, ?punto porcentual, "
            "?puntos porcentuales, ?punto percentuale, ?punti percentuali, ?procentpunt, ?procentpunten, "
            "?procentenhet, ?procentenheter, ?ponto percentual, ?pontos percentuais, ?個百分點, ?个百分点, ?百分點, "
            "?百分点"
        ),
    ),
    (
        ("points", 0.01),
        "basis point, basis points, ?bps, basispunkt, basispunkte, points de base, puntos basicos",
    ),
    (("angle", 1.0), "?grad, degre, degres, grado, grados, gradi, graden, graus, grader, ?度"),
    (
        ("temperature_c", 1.0),
        (
            "°, deg, degree, degrees, ?grad, degre, degres, grado, grados, gradi, graden, graus, grader, ?度, oc, deg c, "
            "degree c, degrees c, celsius, centigrade, degree celsius, degrees celsius, degrees centigrade, grad celsius, "
            "degre celsius, degres celsius, grado celsius, grados celsius, grados centigrados, gradi celsius, "
            "gradi centigradi, graden celsius, graus celsius, grader celsius, 攝氏度, 摄氏度"
        ),
    ),
    (
        ("temperature_f", 1.0),
        (
            "°, deg, degree, degrees, ?grad, degre, degres, grado, grados, gradi, graden, graus, grader, ?度, deg f, "
            "degree f, degrees f, fahrenheit, degree fahrenheit, degrees fahrenheit, grad fahrenheit, degres fahrenheit, "
            "grados fahrenheit, gradi fahrenheit, graden fahrenheit, 華氏度, 华氏度"
        ),
    ),
    (("temperature_k", 1.0), "kelvin, kelvins"),
    (
        ("power", 745.7),
        (
            "hp, bhp, horsepower, pferdestarke, pferdestarken, caballos de vapor, paardenkracht, hastkrafter, ?ch, ?cv, "
            "?pk, ?ps, ?chevaux, ?caballos, ?cavalli, 馬力, 马力"
        ),
    ),
    (("power", 1.0), "瓦, 瓦特"),
    (("power", 1e3), "瓩"),
    (("power", 1e6), "兆瓦"),
    (("energy", 1e-3), "watt hour, watt hours, vatio hora, vatios hora, 瓦時, 瓦时, 瓦小時, 瓦小时"),
    (("energy", 1.0), "kilowatt hour, kilowatt hours, kilovatio hora, kilovatios hora, ?度"),
    (("energy", 1e3), "megawatt hour, megawatt hours, megavatio hora, megavatios hora"),
    (("energy", 1e6), "gigawatt hour, gigawatt hours, gigavatio hora, gigavatios hora"),
    (("energy", 1e9), "terawatt hour, terawatt hours"),
    (("energy", 1.163e-6), "cal, calorie, calories, kalorie, kalorien, caloria, calorias, ?卡, 卡路里"),
    (
        ("energy", 1.163e-3),
        (
            "kcal, calorie, calories, kalorie, kalorien, caloria, calorias, kilocalorie, kilocalories, kilokalorie, "
            "kilokalorien, kilocaloria, kilocalorias, 大卡"
        ),
    ),
    (("energy", 2.9307107e-4), "btu, btus"),
    (("energy", 293.07107), "mmbtu"),
    (("voltage", 1.0), "vac, vdc, 伏, 伏特"),
    (("current", 1.0), "安, 安培"),
    (("current", 1e-3), "毫安"),
    (("resistance", 1.0), "歐姆, 欧姆"),
    (("frequency", 1.0), "赫, 赫茲, 赫兹"),
    (("frequency", 1e6), "兆赫"),
    (
        ("rotation", 1.0),
        "revolution, revolutions, umdrehungen, revoluciones, ?rev, ?tr, ?r, ?u, ?tours, ?giri, 轉, 转",
    ),
    (("rotation rate", 1 / 60), "rpm, upm"),
    (("flow", 0.003785411784 / 60), "gpm"),
    (("flow", 0.003785411784 / 86400), "gpd"),
    (("flow", 3785.411784 / 86400), "mgd"),
    (("flow", 0.028316846592 / 60), "cfm"),
    (("flow", 0.028316846592), "cfs"),
    (("flow", 0.001 / 60), "lpm"),
    (("speed", 1000 / 3600), "kph, kmh, kmph"),
    (("speed", 1609.344 / 3600), "mph"),
    (
        ("speed", 1852 / 3600),
        "knot, knots, knoten, noeud, noeuds, nœud, nœuds, nudo, nudos, nodi, knopen, kn, kt, kts, ?節, ?节",
    ),
    (("data rate", 0.125), "?bps"),
    (("data rate", 125.0), "kbps"),
    (("data rate", 1.25e5), "mbps"),
    (("data rate", 1.25e8), "gbps"),
    (("pressure", 1e5), "bar, bars, barg, bara"),
    (("pressure", 1e2), "mbar, millibar, millibars"),
    (
        ("pressure", 6894.757),
        (
            "psi, psig, psia, pound per square inch, pounds per square inch, lbs per square inch, lb / in2, lbs / in2, "
            "lbf / in2, pfund pro quadratzoll, livres par pouce carre, libras por pulgada cuadrada"
        ),
    ),
    (("pressure", 6894757.0), "ksi"),
    (
        ("pressure", 47.880259),
        "psf, pounds per square foot, lbs per square foot, lb / ft2, lbs / ft2, lbf / ft2",
    ),
    (("pressure", 101325.0), "atm, atmosphere, atmospheres, atmosphare, atmospharen, atmosfera, atmosferas"),
    (("pressure", 133.322), "mmhg, mm hg, torr"),
    (("pressure", 3386.39), "inhg, in hg"),
    (("force", 4.4482216), "lbf"),
    (("force", 4448.2216), "kip, kips"),
    (("force", 9.80665), "kgf, kp"),
    (("force", 1.0), "牛頓, 牛顿"),
    (("torque", 1.0), "newton metre, newton metres, newton meter, newton meters, newtonmeter"),
    (("torque", 1.3558179), "ft lb, ft lbs, lb ft, lbf ft, ft lbf, foot pounds"),
    (("light", 1.0), "lumen, lumens, 流明"),
    (("illuminance", 1.0), "lux, 勒克斯"),
    (("sound", 1.0), "db, dba, decibel, decibels, dezibel, decibelio, decibelios, 分貝, 分贝"),
    (("pixels", 1.0), "px, pixel, pixels, pixeln, pixeles, 像素, 畫素"),
    (("resolution", 1.0), "dpi, ppi"),
    (
        ("persons", 1.0),
        "person, persons, people, personen, personne, personnes, persona, personas, persone, pessoa",
    ),
    (("persons", 1.0), "pessoas, persoon, mensen, menschen, leute, personer, individuals, 人, 名, 位"),
    (
        ("things", 1.0),
        "piece, pieces, pcs, stuck, stk, pieza, piezas, pezzo, pezzi, stuk, stuks, peca, pecas",
    ),
    (("things", 1.0), "styck, stycken, item, items, times, fois, veces, vezes, mal, volte, keer, ganger"),
    (("things", 1.0), "件, 次, 倍, 回, 人次"),
    (("money", 1.0, "$"), "dolar, dolares, dollaro, dollari"),
    (("money", 1.0, "usd"), "american dollar, american dollars, dollars americains, dolares estadounidenses"),
    (("money", 1.0, "cad"), "canadian dollar, canadian dollars, kanadische dollar, dollars canadiens"),
    (
        ("money", 1.0, "aud"),
        "australian dollar, australian dollars, australische dollar, dollars australiens",
    ),
    (("money", 1.0, "nzd"), "new zealand dollar, new zealand dollars"),
    (("money", 1.0, "hkd"), "hong kong dollar, hong kong dollars"),
    (("money", 1.0, "sgd"), "singapore dollar, singapore dollars"),
    (("money", 1.0, "twd"), "ntd, taiwan dollar, taiwan dollars, new taiwan dollar, new taiwan dollars"),
    (
        ("money", 1.0, "gbp"),
        (
            "pound, pounds, pounds sterling, pfund, pfund sterling, livre sterling, livres sterling, libra, libras, "
            "libra esterlina, libras esterlinas, sterlina, sterline, pund, ?pond, ?livre, ?livres"
        ),
    ),
    (("money", 1.0, "chf"), "franken, sfr, swiss franc, swiss francs, francs suisses"),
    (("money", 1.0, "xof xaf"), "francs cfa, cfa"),
    (("money", 1.0, "chf xof xaf frf"), "franc, francs, franchi, francos"),
    (("money", 1.0, "sek"), "krona, kronor"),
    (("money", 1.0, "nok dkk"), "krone, kroner"),
    (("money", 1.0, "sek nok dkk czk"), "kronen, couronnes, coronas, corone, ?crowns, ?kr"),
    (("money", 1.0, "czk"), "koruna, korun"),
    (("money", 1.0, "pln"), "zloty, zlotys"),
    (("money", 1.0, "huf"), "forint, forints"),
    (("money", 1.0, "rub"), "rouble, roubles, ruble, rubles, rubel, rublos"),
    (("money", 1.0, "try itl"), "lira, liras, lire"),
    (("money", 1.0, "dem"), "deutsche mark, dm, ?mark, ?marks"),
    (("money", 1.0, "brl"), "reais, reales, ?real"),
    (("money", 1.0, "mxn ars clp cop php uyu"), "peso, pesos"),
    (("money", 1.0, "inr pkr lkr npr"), "rupee, rupees, rupien, roupies, rupias"),
    (("money", 1.0, "krw"), "?won"),
    (("money", 1.0, "cny"), "yuan, yuans, renminbi"),
    (("money", 1.0, "jpy"), "yens"),
    (("money", 1.0, "thb"), "bahts"),
    (("money", 1.0, "zar"), "?rand"),
    (("money", 1.0, "ils"), "shekel, shekels"),
    (("money", 1.0, "元"), "圓, 圆, ?塊, ?块"),
    (("money", 0.01, "$ eur"), "?cent, cents, ¢, ?ct"),
    (("money", 0.01, "eur chf frf"), "centime, centimes, centimo, centimos, centesimi"),
    (("money", 0.01, "chf"), "rappen"),
    (("money", 0.01, "sek"), "öre"),
)
# What the prefixes of the SI make of the symbols (written with these capitals, where others make another unit) and of the
# names of units: kW and Kilowatt, mW and milliwatts.
_SYMBOLS = (
    (("length", 1.0), "m", "μ n d M"),
    (("mass", 0.001), "g", "m μ n M"),
    (("mass", 1000.0), "t", "k M G"),
    (("volume", 0.001), "l", "μ c d h"),
    (("volume", 0.001), "L", "μ c d h"),
    (("time", 1.0), "s", "m μ n"),
    (("power", 1.0), "W", "- k M G T m μ"),
    (("power", 1.0), "Wp", "k M G"),
    (("power", 1.0), "We", "k M G"),
    (("power", 1.0), "Wel", "k M"),
    (("power", 1.0), "Wth", "k M"),
    (("energy", 1e-3), "Wh", "- k M G T m"),
    (("energy", 1 / 3.6e6), "J", "- k M G T"),
    (("energy", 4.4504903e-26), "eV", "- k M G"),
    (("apparent power", 1.0), "VA", "- k M G"),
    (("voltage", 1.0), "V", "- k M m μ"),
    (("current", 1.0), "A", "- k m μ"),
    (("charge", 1.0), "Ah", "- k m"),
    (("resistance", 1.0), "Ω", "- k M m"),
    (("capacitance", 1.0), "F", "m μ n p"),
    (("inductance", 1.0), "H", "m μ n"),
    (("frequency", 1.0), "Hz", "- k M G T m"),
    (("pressure", 1.0), "Pa", "- h k M G m"),
    (("force", 1.0), "N", "- k M m"),
    (("torque", 1.0), "Nm", "- k M"),
    (("light", 1.0), "lm", "- k"),
    (("illuminance", 1.0), "lx", "- k"),
    (("amount", 1.0), "mol", "- k m μ n"),
    (("activity", 1.0), "Bq", "- k M G T"),
    (("dose", 1.0), "Sv", "- m μ"),
    (("absorbed dose", 1.0), "Gy", "- m"),
    (("temperature_c", 1.0), "C", "-"),
    (("temperature_f", 1.0), "F", "-"),
)


def _set(text):
    """The words of a list that is written as one text."""
    return frozenset(text.split())


_SI_WORDS = (
    (("length", 1.0), "meter meters metern metre metres metro metros metri"),
    (("mass", 0.001), "gram grams gramm gramme grammes gramo gramos grammo grammi grama gramas"),
    (("volume", 0.001), "liter liters litern litre litres litro litros litri"),
    (
        ("time", 1.0),
        "second seconds seconde secondes sekunde sekunden segundo segundos secondo secondi seconden",
    ),
    (("time", 1.0), "sekund sekunder"),
    (("power", 1.0), "watt watts vatio vatios"),
    (
        ("energy", 1e-3),
        "wattstunde wattstunden wattheure wattheures wattora wattore wattuur wattimme wattimmar",
    ),
    (("energy", 1 / 3.6e6), "joule joules julio julios"),
    (("voltage", 1.0), "volt volts voltio voltios"),
    (("current", 1.0), "ampere amperes amp amps amperio amperios"),
    (("resistance", 1.0), "ohm ohms ohmio ohmios"),
    (("frequency", 1.0), "hertz"),
    (("pressure", 1.0), "pascal pascals pascales"),
    (("force", 1.0), "newton newtons"),
    (("data", 1.0), "byte bytes octet octets"),
)
_SI = {"": 1.0, "-": 1.0, "k": 1e3, "M": 1e6, "G": 1e9, "T": 1e12, "h": 100.0, "d": 0.1, "c": 0.01}
_SI |= {"m": 1e-3, "μ": 1e-6, "n": 1e-9, "p": 1e-12, "kilo": 1e3, "chilo": 1e3, "quilo": 1e3, "mega": 1e6}
_SI |= {"giga": 1e9, "tera": 1e12, "hecto": 100.0, "hekto": 100.0, "deci": 0.1, "dezi": 0.1, "centi": 0.01}
_SI |= {"zenti": 0.01, "milli": 1e-3, "mili": 1e-3, "micro": 1e-6, "mikro": 1e-6, "nano": 1e-9}
# Symbols that other capitals make something else: EV is no electron volt, NM no nanometre.
_AS_WRITTEN = re.compile(r"Pa|VA|.?eV|.?Nm|nm|.?Ah|.?Sv|.?Gy|.?Bq|M[gt]|Gt")
# Three-letter codes of currencies that UNITS does not hold, only in capitals, also before the number.
_MORE_CODES = _set(
    "SEK NOK DKK ISK PLN CZK HUF RON BGN RUB UAH TRY ILS ZAR BRL MXN ARS CLP COP PEN PHP IDR MYR VND AED SAR EGP PKR "
    "LKR BDT NGN KES MAD TND DEM FRF ITL ESP ATS XOF XAF"
)
_BEFORE = {code: ("money", 1.0, code.lower()) for code in _MORE_CODES}
_BEFORE |= {"R$": ("money", 1.0, "brl"), "MX$": ("money", 1.0, "mxn")}
_BEFORE |= {"CA$": ("money", 1.0, "cad"), "AU$": ("money", 1.0, "aud")}
_PREFIXED = re.compile(rf"(?<![A-Za-z])({'|'.join(map(re.escape, _BEFORE))})\s*$")


def _fold(name):
    """A name without capitals and accents."""
    return "".join(c for c in unicodedata.normalize("NFKD", name.casefold()) if not unicodedata.combining(c))


def _all_names():
    """The units that a name may mean, for the unit check: (by the name as it is written, by the name without capitals).
    None among them marks a name that is an everyday word too."""
    exact, loose = defaultdict(set), defaultdict(set)
    for name, unit in UNITS.items():
        loose[name].add(unit)
    for name, unit in CASED.items():
        exact[name].add(unit)
        if len(name) > 1 and name not in ("MM", "mm", "m2", "m3"):
            loose[name.casefold()].add(unit)
    for unit, prefixes in ((u, (base, p)) for u, base, p in _SYMBOLS):
        for prefix in prefixes[1].split():
            name = prefix.strip("-") + prefixes[0]
            exact[name].add((unit[0], unit[1] * _SI[prefix]))
            if len(name) > 1 and not _AS_WRITTEN.fullmatch(name):
                loose[name.casefold()].add((unit[0], unit[1] * _SI[prefix]))
            elif name in "CFJNVW":  # 25 w; a small a is an article
                loose[name.casefold()] |= {unit, None}
    for (kind, factor), names in _SI_WORDS:
        for prefix in (p for p in _SI if not p or len(p) > 3):
            for name in names.split():
                loose[prefix + name].add((kind, factor * _SI[prefix]))
    for (kind, factor, *currencies), names in _NAMED:
        units = {(kind, factor, c) for c in currencies[0].split()} if currencies else {(kind, factor)}
        for name in names.split(", "):
            plain = name.lstrip("?")
            for key in {plain, _fold(plain)}:
                if key == plain or len(key) > 2:
                    loose[key] |= units | ({None} if name != plain else set())
    for code in _MORE_CODES:
        exact[code].add(_BEFORE[code])
    exact["MIN"] = {UNITS["min"], None}  # minutes, or the least value
    loose.pop("in")  # see _written_unit
    return dict(exact), dict(loose)


_EXACT_NAMES, _LOOSE_NAMES = _all_names()
# Scale words that no number is read with (see _SCALE).
_SCALE_WORDS = {
    **dict.fromkeys(("thousands", "tausend", "tsd", "duizend", "tusen", "milliers"), 1e3),
    **dict.fromkeys(
        ("millions", "mio", "millionen", "millon", "millones", "milione", "milioni", "miljoen"), 1e6
    ),
    **dict.fromkeys(("milhao", "milhoes", "miljon", "miljoner"), 1e6),
    **dict.fromkeys(("billions", "mrd", "milliarde", "milliarden", "milliard", "milliards", "miliardo"), 1e9),
    **dict.fromkeys(("miliardi", "miljard", "miljarder"), 1e9),
    **dict.fromkeys(("trillions", "billionen", "billones"), 1e12),
}
# These have other meanings too: they scale only a unit (M€, mil euros).
_SCALE_OF_A_UNIT = {"mil": 1e3, "mille": 1e3, "mila": 1e3, "t": 1e3, "m": 1e6, "md": 1e9}
_ABBREVIATED = _set("mio mrd md tsd std min sek sec sq cu ft in fr stk hr hrs mo yr yrs lb lbs oz fl")
# Small words of the languages of the questions: no unit, and no noun that a unit before them describes.
_SMALL = _set(
    "a an the of in on at to for and or by with from as is are was were be its it this that than per when while "
    "after before during over under within since until if but not no which who each every only more less above below "
    "between against versus vs long old ago later earlier total "
    "der die das den dem des ein eine einer einem einen von vom im am an auf für mit und oder bis pro je zu zum zur "
    "nach vor seit ab bei aus ist sind war waren als über unter insgesamt "
    "le la les l un une de du d en au aux à dans par pour et ou sur avec depuis sont est qui que "
    "el los las del al por para y o e con desde son di della del dello nel nella "
    "van het een op voor tot te met do da dos das em na com ao av i på och eller med för till från som"
)
_OF = _set("of de des di von van av do da")
_PER = _set("per pro par por je each every jede jeden jedes jeder chaque cada")
_PER_TIME = _set("a an al alla à am im la le el")  # 57 hours a week, 57 Stunden am Tag
_AFTER_A_UNIT = "的之內内以左後后前間间多餘余整起至到"
_ERA = re.compile(r"(?:民國|民国|西元|公元|明治|大正|昭和|平成|令和)\s*$")
_PIECE = re.compile(
    rf"\s*([{_CJK}]+|°\s?[CF](?!{_LETTER})|{_LETTER}*[$€£¥₩₹฿¢]|[%‰°/]|{_LETTER}+[23]?(?!\d))", re.IGNORECASE
)
_COUNTS = frozenset({"persons", "things"})
# Units of one family are compared even when the word is an everyday word too: 12 min is another unit than 12 hours.
_FAMILY = {
    **dict.fromkeys(("length", "area", "volume"), "space"),
    **dict.fromkeys(("time", "month", "year"), "time"),
    **dict.fromkeys(("temperature_c", "temperature_f", "temperature_k"), "temperature"),
    **dict.fromkeys(("power", "energy", "apparent power", "voltage", "current", "charge"), "electricity"),
    **dict.fromkeys(("mass", "force", "pressure", "torque"), "load"),
}
# One unit per another that has names of its own: km/h and mph, kN/m² and kPa, mg/kg and ppm.
_RATES = {
    ("length", "time"): ("speed", 1.0),
    ("force", "area"): ("pressure", 1.0),
    ("mass", "volume"): ("density", 1.0),
    ("volume", "time"): ("flow", 1.0),
    ("mass", "mass"): ("percent", 100.0),
    ("rotation", "time"): ("rotation rate", 1.0),
    ("data", "time"): ("data rate", 1.0),
}


_TERM = re.compile(rf"[{_CJK}]+|{_LETTER}+\d*|\d+")


def _terms(text):
    """The words of a text as a unit is written: a run of Chinese or Japanese characters is one word, so that 公尺 is
    not 公里 and 百萬美元 not 百萬元, and a digit stays with its letters, so that m3 is not m; other words as words()
    reads them, with their capitals."""
    return _TERM.findall(unicodedata.normalize("NFKC", text or ""))


# Words that only the preposition goes before: "23 in the survey" names no inches, "23 in steel pipe" may.
_DETERMINERS = frozenset(
    [
        "a",
        "an",
        "the",
        "this",
        "that",
        "these",
        "those",
        "its",
        "their",
        "our",
        "your",
        "my",
        "his",
        "her",
        "each",
    ]
    + [
        "every",
        "all",
        "any",
        "both",
        "some",
        "total",
        "which",
        "what",
        "der",
        "den",
        "dem",
        "die",
        "das",
        "einem",
    ]
    + ["einer", "diesem", "dieser", "de", "het", "een", "il", "lo", "la", "un", "una"]
)


class Named(NamedTuple):
    """The unit that a text names at its start (see _named)."""

    units: frozenset  # those it may be, and None when it may be no unit; empty for a scale word alone
    per: frozenset | str | None  # what it is counted per: units, or a word that no table knows
    scale: float  # of a scale word that no number is read with (Millionen)
    word: str
    before: bool  # a singular or capitals before a noun, as in "3 bar stools" and "3 MS patients"
    whole: bool  # nothing follows it
    top: frozenset = frozenset()  # the units before the "per" that the rate in `units` was made of


def _meaning(name):
    """The units that a name may mean, or None. A capital M is a million or a thread, no metre."""
    if name == "M":
        return None
    return _EXACT_NAMES.get(name) or _LOOSE_NAMES.get(name.casefold()) or _LOOSE_NAMES.get(_fold(name))


def _pieces(text):
    """The words and signs in a row at the start of a text, up to any other sign, and what follows them. A hyphen or a dot
    before a letter is a space (30-gallon, N·m), m-3 behind a unit is /m3, and the points of an abbreviation are dropped
    (Mio. €, U.S. dollars)."""
    value = re.sub(rf"(?<={_LETTER}) +({_LETTER}{{1,3}})-([123])(?!\d)", r" / \1\2", text).replace(
        "U.S.", "US"
    )
    value = re.sub(rf"\s*[-·⋅*](?={_LETTER})", " ", re.sub(rf"(?i)\bd['’]\s*(?={_LETTER})", "de ", value))
    found, at = [], 0
    while len(found) < 9 and (match := _PIECE.match(value, at)):
        found.append(re.sub(r"\s", "", match[1]))
        at = match.end()
        point = value[at : at + 1] == "."
        if point and (found[-1].casefold() in _ABBREVIATED or re.match(r"\.\s*[a-z€$£¥/]", value[at:])):
            at += 1
    return found, value[at:]


def _phrase(pieces, at):
    """The longest name of a unit at a place of the pieces: (units, the place after it, the name, what is left of a run of
    Chinese characters), or None."""
    if at >= len(pieces):
        return None
    run = pieces[at]
    if re.match(rf"[{_CJK}]", run):
        for end in range(min(len(run), 6), 0, -1):
            if units := _meaning(run[:end]):
                return units, at + 1, run[:end], run[end:]
        return None
    for end in range(min(len(pieces), at + 5), at, -1):
        name = " ".join(pieces[at:end])
        if units := _meaning(name) or (end == at + 2 and _product(name)):
            return units, end, name, ""
    return None


def _product(name):
    """The units of two symbols that make one together: kW h, N m. Others do not ("5 m N of the wall")."""
    units = _EXACT_NAMES.get(name.replace(" ", ""), frozenset())
    return units if {u[0] for u in units} & {"energy", "torque", "charge", "apparent power"} else None


def _scaled(pieces):
    """(the place after the scale words at the start, the scale of those that the number is not read with)."""
    at, scale, read = 0, 1.0, False
    for word, _ in _SCALES:
        first = pieces[0] if pieces else ""
        if first.lower().startswith(word) and not (word.isascii() and first[len(word) :][:1].isalpha()):
            pieces[0], read = first[len(word) :], True
            at = int(not pieces[0])
            break
    while at < len(pieces):
        word, sign = re.fullmatch(r"(.*?)([$€£¥]?)", pieces[at]).groups()
        name = _fold(word)
        factor = _SCALE_WORDS.get(name)
        if name in _SCALE_OF_A_UNIT:  # M€, mil euros, mil millones
            unit = _phrase(pieces, at + 1)
            money = bool(unit) and any(u and u[0] == "money" for u in unit[0])
            follows = unit or _fold(" ".join(pieces[at + 1 : at + 2])) in _SCALE_WORDS
            factor = _SCALE_OF_A_UNIT[name] if sign or money or (len(name) > 1 and follows) else None
        if factor is None:
            break
        scale *= factor
        pieces[at] = sign
        at += not sign
    while (scale != 1.0 or read) and at < len(pieces) and pieces[at].casefold() in _OF:
        at += 1  # millions of euros, millones de euros
    return at, scale


def _counted_per(pieces, at, left):
    """What a unit is counted per, from the place behind it: (units, or a word that no table knows, or None; the place
    after it). "a week" and "am Tag" count only with a name of time that no number follows (`left`, the text behind the
    pieces): "im Jahr 2033" is a date."""
    word = pieces[at].casefold() if at < len(pieces) else ""
    if word != "/" and word not in _PER and word not in _PER_TIME:
        return None, at
    start = at + 1
    while start < len(pieces) and pieces[start].casefold() in _SMALL and not _meaning(pieces[start]):
        start += 1
    under = _phrase(pieces, start)
    units = frozenset(u for u in under[0] if u) if under else frozenset()
    if word in _PER_TIME:
        time = len(under[2] if under else "") > 2 and any(
            _family(u) == "time" for u in units
        )  # no "m a.s.l."
        if not time or (under[1] == len(pieces) and re.match(r"\s*\d", left)):
            return None, at
    if units:
        return units, under[1]
    return _fold(" ".join(pieces[start : start + 1])) or "?", start + 1


def _first_unit(pieces, at, skip):
    """The unit at a place of the pieces (see _phrase): a measure behind a count goes before it (person hours), and with
    `skip` one word that no table knows may stand before it (working days)."""
    found = _phrase(pieces, at)
    if found and all(u is None or u[0] in _COUNTS for u in found[0]):
        later = _phrase(pieces, found[1])
        measure = later and None not in later[0] and not any(u[0] in _COUNTS for u in later[0])
        return later if measure else found
    if found or not skip or not re.fullmatch(rf"{_LETTER}{{2,}}", " ".join(pieces[at : at + 1])):
        return found
    later = _phrase(pieces, at + 1) if pieces[at].casefold() not in _SMALL else None
    return later if later and None not in later[0] and len(later[2]) > 1 else None


def _named(text, skip=True, units=None):
    """The unit that a text names at its start (Named), or None. Its scale words are left out, and with `skip` also one
    word that no table knows ("574 working days"). `units`: the units of a sign before the number, then only what
    follows them is read."""
    pieces, left = _pieces(text)
    at, scale = _scaled(pieces)
    word, rest = "", ""
    if units is None:
        found = _first_unit(pieces, at, skip)
        if not found:
            return Named(frozenset(), None, scale, "", False, False) if scale != 1.0 else None
        units, at, word, rest = found
    per, at = _counted_per(pieces, at, left) if not rest else (None, at)
    top = frozenset(units)
    if isinstance(per, frozenset):
        rates = set()
        for u in units - {None}:
            for p in per:
                if (u[0], p[0]) in _RATES:
                    kind, factor = _RATES[u[0], p[0]]
                    rates.add((kind, factor * u[1] / p[1]))
        if rates:
            units, per = frozenset(rates), None
    after = pieces[at] if at < len(pieces) else ""
    before = per is None and (
        bool(rest)
        and rest[0] not in _AFTER_A_UNIT
        or bool(re.fullmatch(rf"{_LETTER}+", after))
        and after.casefold() not in _SMALL
        and bool(word)
        and (
            word.casefold() in ("foot", "inch")
            or word.casefold() + "s" in _LOOSE_NAMES
            or (word.isupper() and len(word) > 1)
        )
    )
    return Named(frozenset(units), per, scale, word, before, not (after or rest or left.strip()), top)


def _written_unit(value, match, quantity):
    """The unit that the number `match` of the plain text `value` is written with (Named), or None: after it, also in
    brackets of its own, or a currency before it."""
    before, rest = value[: match.start()], value[match.end() : match.end() + 60]
    code = _PREFIXED.search(before)
    if code:
        return _named(rest, units=frozenset({_BEFORE[code[1]]}))
    unit = frozenset({quantity.unit})
    letters = _OF_MONEY.match(rest)
    if letters and quantity.value != quantity.shown:  # $5M: read with the number (see _around)
        rest = rest[letters.end() :]
    if rest.lstrip()[:1] in tuple("'\"′″"):  # feet and inches, or a quotation mark (see _around)
        return Named(unit, None, 1.0, "", False, False) if quantity.unit else None
    inner = re.match(r"\s*[(\[]\s*([^()\[\]]{1,30}?)\s*[)\]]", rest)
    named = _named(inner[1], skip=False) if inner else _named(rest)
    if inner and named and not named.whole:
        named = None
    other = not named or not any(u and u[0] == "money" for u in named.units)
    if other and quantity.unit and quantity.unit[0] == "money":  # €574 pieces
        return _named(rest, units=unit)
    if named and named.units:
        glued = rest[:1].casefold() == "s" and quantity.shown >= 10 and quantity.shown % 10 == 0
        if glued and named.word.casefold() == "s":  # the 1960s
            return named._replace(units=named.units | {None})
        year = quantity.decimals == 0 and 1000 <= quantity.shown < 3000
        if named.word == "年" and (year or _ERA.search(before)):  # 2033年, 民國92年: the name of a year
            return None
        return named
    thread = re.match(r"[\s-]*M([23])\b", rest)
    if thread:  # M2, M3: an area or a volume in capitals, or a thread
        return Named(frozenset({CASED["m" + thread[1]], None}), None, 1.0, thread[0], False, False)
    if re.match(r"[\s-]*in\b|\s*\(in\.?\)", rest, re.IGNORECASE):
        after = [w.casefold() for w in _terms(rest)[1:2]]
        noun = not after or not (
            re.search(r"\d", after[0]) or after[0] in _MONTHS or after[0] in _DETERMINERS
        )
        if quantity.unit or noun or rest[:1] in "-(":  # "23 in steel pipe": inches, or the preposition
            return Named(frozenset({UNITS["in"], quantity.unit}), None, 1.0, "in", False, False)
        return None
    return named or (Named(unit, None, 1.0, "", False, False) if quantity.unit else None)


_CLOCK = re.compile(r"(?<![\d:])\d{1,2}:\d{2}(?!\d)")


class Number(NamedTuple):
    """A number of a text as the unit check reads it."""

    quantity: Quantity
    after: tuple  # the two words after it without their capitals, a run of Chinese characters as one word
    word: bool  # a word that is no small one stands right after it
    named: Named | None  # its unit by every table
    dated: bool  # a part of a date or of a time of day


def _numbers(text, comma=False, settled=()):
    """Every number of a text as the unit check reads it (see Number)."""
    plain, found = _plain(text), []
    spans = [(start, end) for _, start, end in _dated(plain)] + [m.span() for m in _CLOCK.finditer(plain)]
    for value, match, quantity in _read(text, comma, settled):
        rest = value[match.end() : match.end() + 60]
        dated = any(start <= match.start() < end for start, end in spans)
        word = re.match(rf"[\s-]*([{_CJK}]+|{_LETTER}+)", rest)
        found.append(
            Number(
                quantity,
                tuple(w.casefold() for w in _terms(rest)[:2]),
                bool(word) and word[1].casefold() not in _SMALL and word[1].casefold() not in _SCALE,
                None if dated else _written_unit(value, match, quantity),
                dated,
            )
        )
    return found


def _family(unit):
    return _FAMILY.get(unit[0], unit[0])


def _alike(u, v, tolerance=1e-6):
    """The same unit, or two currencies that can be the same, in the same coin."""
    return (
        u[0] == v[0] and math.isclose(u[1], v[1], rel_tol=tolerance) and (u[0] != "money" or compatible(u, v))
    )


def _measure(named):
    """Does a unit measure, and is its name no everyday word?"""
    return bool(named and named.units) and None not in named.units and not _counting(named)


def _scale_left_out(theirs, wanted, x, y):
    """Is the unit of a reply the one that is wanted but for a scale word that it lacks ($574 for $574 million)?"""
    bare = theirs.scale == 1.0 and x.value == x.shown
    return bare and _fits(theirs, wanted._replace(scale=1.0), x=x, y=y._replace(value=y.shown))


def _counting(named):
    """Does a unit count things instead of measuring them (persons, pieces)?"""
    return bool(named.units - {None}) and all(u is None or u[0] in _COUNTS for u in named.units)


def _fits(theirs, wanted, said=frozenset(), x=None, y=None):
    """Is the unit of a reply the one that is wanted? By any name, in any language, with the scale in the unit or before
    it (574 Mt, 574 million tonnes), or another unit of the kind with the same amount: `x` is the number of the reply, `y`
    the one it gives. What the unit is counted per may be left out. Counted per more than the answer says, a unit is
    another one (kWh/m² for kWh), unless it is money, time, a share or a count, or the question names it (`said`)."""
    pairs = [(u, v) for u in theirs.units for v in wanted.units if u and v]
    read = [1.0 if n is None or n.writing or not n.shown else n.value / n.shown for n in (x, y)]
    a, b = theirs.scale * read[0], wanted.scale * read[1]

    def amount(u, scale, n):
        return (u[0], u[1] * scale * (n.shown if n and not n.writing else 1.0), *u[2:])

    if not (math.isclose(a, b) and any(_alike(u, v) for u, v in pairs)) and not any(
        _alike(amount(u, a, x), amount(v, b, y), 5e-3 if x and y and x.shown != y.shown else 1e-6)
        for u, v in pairs
    ):
        return False
    if not isinstance(theirs.per, frozenset) or isinstance(wanted.per, str):
        return True
    if wanted.per:
        return any(_alike(p, r) for p in theirs.per for r in wanted.per)
    often = all(_family(p) == "time" and p[1] > 3600 or p[0] in ("month", "year") for p in theirs.per)
    plain = all(
        u is None or _family(u) in ("money", "time", "percent", "points", *_COUNTS) for u in theirs.units
    )
    return often or plain or any(_alike(p, s) for p in theirs.per for s in said)


@cache
def _asked_unit(unit):
    """The unit of a question's `unit` field as the tables know it (Named), or None (patients)."""
    kind, scale = unit_of({"unit": unit})
    named = _named(re.sub(r"(?i)\s*CO2.*", "", _plain(unit)))
    if named and (not named.units or (kind and kind not in named.top) or named.word in ("point", "points")):
        named = None  # points alone count a score
    if not named:
        return Named(frozenset({kind}), None, scale, unit, False, True) if kind else None
    if named.before and not kind:
        return None  # bar stools
    units = {kind} if kind and kind[0] == "angle" else named.units - {None}
    return named._replace(units=frozenset(units), scale=scale * named.scale)


def _asked(q):
    """The unit a question asks for, as the tables know it (Named), or None."""
    unit = unicodedata.normalize("NFKC", (q.get("unit") or "") if q else "").strip()
    return _asked_unit(unit) if unit else None


@cache
def _units_in(text, everyday):
    """The units that a text names, but not those of its numbers (the % of "more than 10%"). With `everyday` also by
    names that are everyday words too, as the Spanish "mes"."""
    value, found = _plain(text), set()
    for match in re.finditer(rf"(?<!{_LETTER}){_LETTER}+|[{_CJK}]|[%‰€£$]", value):
        sign = match[0] in "€£$" and re.match(r"\s*\d", value[match.end() :])
        if sign or re.search(r"\d[\s-]*$", value[: match.start()][-4:]):
            continue
        named = _named(value[match.start() : match.start() + 60], skip=False)
        if not named or named.word.casefold() in _AMBIGUOUS or re.fullmatch("[A-Za-z]", named.word):
            continue
        if everyday or None not in named.units:
            found |= named.units - {None}
            found |= named.per if isinstance(named.per, frozenset) else set()
    return frozenset(found)


def unit_of(q):
    """The answer's unit from the question's `unit` field: ((kind, factor) or None, scale). A word that counts things
    (participants, 件) has no kind; "billion US dollars" has a scale."""
    unit = unicodedata.normalize("NFKC", q.get("unit") or "").strip()
    if not unit:
        return None, 1.0
    if unit.casefold() in UNITS:
        return UNITS[unit.casefold()], 1.0
    found = quantities("1 " + unit)
    if found:
        return found[0][1], found[0][0]
    return None, 1.0


def _money_in(text):
    """The currencies a text names, by sign or by word."""
    rest, found = unicodedata.normalize("NFKC", text or "").casefold(), set()
    for name in _MONEY_NAMES:
        alone = (
            rf"(?<![a-z]){re.escape(name)}(?![a-z])"
            if name.isascii() and name[-1].isalpha()
            else re.escape(name)
        )
        if re.search(alone, rest):
            found.add(UNITS[name][2])
            rest = re.sub(alone, " ", rest)  # "us$" is not also "$"
    return found


def _currency_named(q, kind, question=None):
    """Does the question name the answer's currency, by a sign or a word of a currency that can be it ($ for AUD)? A
    sign names none when the question's record (question, locator, evidence) shows two currencies it could be, as a
    table with CAD and USD columns. `question`: the question's words to search, by default all of them."""
    named = _money_in(q.get("question") or "" if question is None else question)
    record = " ".join(
        [q.get("question") or "", str(q.get("locator") or ""), *map(str, q.get("evidence") or [])]
    )
    specific = {c for c in _money_in(record) if c not in _FAMILIES}
    if any(len(_FAMILIES[c] & specific) > 1 for c in named if c in _FAMILIES):
        return False
    return any(compatible(("money", 1.0, c), kind) for c in named)


def _names(text, unit):
    """Does a text hold a unit's own words? A unit whose capitals change it (ML, MB) only as that unit is written."""
    written = unicodedata.normalize("NFKC", unit)
    if written in CASED:
        same = "|".join(re.escape(u) for u in CASED if CASED[u] == CASED[written])
        return bool(re.search(rf"(?<!\w)(?:{same})(?!\w)", unicodedata.normalize("NFKC", text)))
    return contains(text, unit)


def unit_named(q):
    """May the reply leave the unit out? Yes when the question's field `unit_in_question` says the question names it.
    Without that field: yes when the unit's own words, or another word for the same unit, stand in the question; for
    money, a sign or word of the currency, unless the sign could be two currencies of the question's record. Only the
    unit that the question asks for counts: the unit of another number of the question names nothing (the % of "more
    than 10%", the $ of "after the $2 discount"). And yes when the unit is no measure but counts things (see _counts),
    because a bare count is complete."""
    if "unit_in_question" in q:
        return bool(q["unit_in_question"])
    unit = (q.get("unit") or "").strip()
    if not unit:
        return False
    if _counts(q):
        return True
    kind, _ = unit_of(q)
    question = _bare(q.get("question") or "", comma_language(q))
    said = _units_in(q.get("question") or "", not (q.get("language") or "en").startswith("en"))
    if kind is not None and kind[0] == "money":
        more = [u for u in said if u[0] == "money" and u[2] not in _FAMILIES]  # pounds, Kronen
        return _currency_named(q, kind, question) or any(_alike(u, kind) for u in more)
    if unit.casefold() not in _AMBIGUOUS and _names(question, unit):
        return True
    asked = _asked(q)
    if asked and any(_alike(u, v) for u in said for v in asked.units):
        return True
    if kind is None:
        return False
    if kind[0] == "percent" and any(n in question.casefold() for n in _PERCENT_NAMES.get(kind[1], ())):
        return True
    tokens = [t for t in words(question) if t not in _AMBIGUOUS]
    pairs = [" ".join(tokens[i : i + 2]) for i in range(len(tokens) - 1)]
    return any(_same_unit(UNITS.get(t), kind) for t in tokens + pairs)


# What the unit check says of a number without a unit that the tables know: nothing stands in its place, or a word that no
# table knows. Both are the value alone; the second is listed, because the word may be a wrong unit.
BARE = ("value only", "unknown word")


def bare_allowed(q, forms):
    """May a reply give the value without its unit? When the question names the unit, or when the answer itself is
    written without it (then the source gives none: a reply equal to the answer is never wrong)."""
    return unit_named(q) or unit_check(q.get("answer") or "", q, forms) in BARE


def unit_check(reply, q, forms):
    """The unit of a reply whose value the first rules found right. In one sentence: where the answer has a unit and the
    reply has another one in its place that a table knows, the reply is wrong; a word that no table knows does not make it
    wrong. Returns "value and unit", "value only" (no unit given), "unknown word" (the value with a word that the tables
    cannot tell from the unit), "wrong unit", "added unit" (neither the answer nor the question has a unit, and the reply
    has one: code cannot tell, see judge.gate), or "" when nothing asks for a unit or no number of the reply carries one
    of the answer's values.

    The values that need the unit are the numbers of the answer and its forms written with it (the same unit, or the
    unit's own words after them), and a form's single number when it is one of those values, also without its scale
    ("5" beside "5 ft", "464" beside "$464 million"), or when none is written with the unit; all their numbers when there
    are none, or when the question has no unit. A form's single bare number of another value is another way to write the
    answer ("0.18" beside "18.00%"): a reply that gives it must give it bare.

    A number of the reply carries a value when it has its value, or gives it in the same unit or bare (see agree: a
    rounded measure; a sum shown before its result counts by its result). The same amount in another unit is left to the
    first rules. Its unit is read by every table (see _written_unit) and compared with the unit of the number it gives,
    else with the question's: 公里 is no 公尺, and A$ no US$ though the answer writes $. Each value needs one number of
    the reply without another unit: "57-74 weeks" is wrong for "57-74 days", and "574 A, 57 W" for "574 W, 57 A"."""
    text = unicodedata.normalize("NFKC", q.get("unit") or "").strip()
    if not reply:
        return ""
    comma, asked = comma_language(q), _asked(q)
    settled = _settled([q.get("answer") or "", *forms], comma)
    own = tuple(w.casefold() for w in _terms(text)[:2]) if text and not asked else ()
    said = _units_in(q.get("question") or "", not (q.get("language") or "en").startswith("en"))
    texts = [_numbers(t, comma, settled) for t in [q.get("answer") or "", *forms] if t]
    expected = [n for numbers in texts for n in numbers if not n.dated]

    def own_words(n):
        """Do the question's own words for a unit that no table knows follow the number?"""
        return bool(own) and n.after[: len(own)] == own

    with_unit = [e for e in expected if own_words(e) or (asked and e.named and _fits(e.named, asked, said))]

    def a_unit_value(n):
        """The value of a number written with the unit, or that number without its scale ("464", "$464 million")."""
        return any(
            _equal(n.value, w.quantity.value)
            or _equal(n.shown, w.quantity.shown)
            or (n.writing and n.writing == w.quantity.writing)
            for w in with_unit
        )

    singles = [numbers[0] for numbers in texts if len(numbers) == 1]
    needing = with_unit + [s for s in singles if not with_unit or a_unit_value(s.quantity)]
    if not needing or not text:
        needing = expected
    own_unit = [e for e in expected if e not in needing and _measure(e.named)]
    other_ways = [s for s in singles if with_unit and not s.named and not a_unit_value(s.quantity)]
    gives = _gives(forms, q, comma, settled)

    def carries(number, e):
        if _equal(number.value, e.value):
            return True
        if number.unit is not None and e.unit is not None and not _same_unit(number.unit, e.unit):
            return False  # the same amount in another unit (60 in for 5 ft): left to the first rules
        return gives(number, e)

    def wanted(e):
        """The unit that the number e of the answer asks for: its own, read as the question's where it can be that one
        ($ as US$), else the question's."""
        scale = 1.0 if e.quantity.value != e.quantity.shown else asked.scale if asked else 1.0
        if not e.named or not e.named.units:
            scale = e.named.scale if e.named else scale
            return asked._replace(scale=scale) if asked else e.named
        if not asked or not any(_alike(u, v) for u in e.named.units if u for v in asked.units):
            return e.named
        return asked._replace(per=asked.per or e.named.per, scale=e.named.scale)

    def state(number, same):
        """How the unit of a number stands to the numbers of the answer that it gives: "unit" the same one, "other",
        "added", "word" a word that is perhaps no unit, "none"."""
        theirs, units = number.named, [w for w in map(wanted, same) if w]
        if own_words(number):
            return "unit"
        if not theirs:
            follows = {e.after[0] for e in same if e.word and not e.named}
            return "none" if not number.word else "unit" if number.after[0] in follows else "word"
        if not theirs.units and any(theirs.scale == w.scale for w in units):
            return "none"
        pairs = [(wanted(e), number.quantity, e.quantity) for e in same if wanted(e)]
        if any(_fits(theirs, w, said, x, y) for w, x, y in pairs):
            return "unit"
        if any(_scale_left_out(theirs, w, x, y) for w, x, y in pairs):
            return "none"
        everyday = None in theirs.units
        measures = {_family(v) for w in units if not _counting(w) for v in w.units if v}
        if measures:
            return "word" if everyday and not measures & {_family(u) for u in theirs.units if u} else "other"
        # The answer's unit counts things, or no table knows it, or there is none.
        if everyday or theirs.before or re.fullmatch("[A-Z]", theirs.word):
            return "word"  # 3 bar stools, 12 MIN, room 12 A
        if _counting(theirs):
            return "other" if units else "word"
        if units or text:
            return "word" if theirs.word and _fold(theirs.word) in _fold(text) else "other"
        stated = [
            n
            for n in _numbers(q.get("question") or "", comma, settled)
            if carries(number.quantity, n.quantity)
        ]
        known = said.union(*(n.named.units for n in expected + stated if n.named)) - {None}
        return "unit" if any(_alike(u, v) for u in theirs.units for v in known) else "added"

    found, strange = defaultdict(set), False
    for number in _numbers(working(reply, comma)[1], comma, settled):
        same = [e for e in needing if carries(number.quantity, e.quantity)]
        theirs = [e for e in own_unit if carries(number.quantity, e.quantity)]
        if not same and not theirs:
            unit = number.named and None not in number.named.units
            strange |= bool(unit) and any(same_quantity(number.quantity, o.quantity) for o in other_ways)
        elif text or not number.dated:
            says = state(number, same + theirs)
            for e in same + (theirs if number.named else []):
                found[e].add(says)
    if not found:
        return "wrong unit" if strange else ""  # "0.18 %" for "18.00%"
    alone = [states for states in found.values() if states <= {"other", "added"}]
    if alone:
        return "wrong unit" if any("other" in states for states in alone) else "added unit"
    if not text:
        return ""
    every = set().union(*found.values())
    return "value and unit" if "unit" in every else BARE["word" in every]


def needles(q):
    """What a passage must hold to support the answer: answer forms of four or more letters and digits, the quoted
    pieces of the source that contain a shorter one, and failing both the forms themselves."""
    forms = [norm(f) for f in dict.fromkeys([q.get("answer") or "", *(q.get("accept") or [])]) if f]
    forms = [f for f in forms if f]
    long = [f for f in forms if len(f.replace(" ", "")) >= 4]
    for evidence in q.get("evidence") or []:
        piece = norm(evidence)
        if any(f" {f} " in f" {piece} " for f in forms):
            long.append(piece)
    return list(dict.fromkeys(long or forms))


def holds(passage, targets):
    body = " " + norm(passage) + " "
    return any(f" {t} " in body for t in targets)


def needs_of(q):
    """What a question needs that the sheet does not show (block_name, layer_name, attribute, object_data), or ''."""
    value = q.get("needs") or ""
    return "+".join(value) if isinstance(value, list) else str(value)


def rules_verdict(q, answer):
    """The rules' verdict on an answer to a question that has one: (the rule that found it right or '', the unit
    check, the rule of the accepted forms alone)."""
    forms = [q.get("answer") or "", *(q.get("accept") or [])]
    first = matches(answer, forms, q.get("question", ""), q)
    check = unit_check(answer, q, forms) if first else ""
    rule = first
    if check in ("wrong unit", "added unit") or (check in BARE and not bare_allowed(q, forms)):
        rule = ""
    return rule, check, first


def reply_of(q, text):
    """A reply read for one question: (answer, cited passages, refused). A reply that only says the document does not
    tell is a refusal unless the rules find that it gives the answer, as "Not reported in the document" does where a cell
    says "Not reported"."""
    answer, cited, refused = read_reply(text)
    if refused and answer and q.get("answerable", True) and rules_verdict(q, answer)[0]:
        refused = False
    return answer, cited, refused


def right_files(q):
    """The question's file and the other files that give the same answer, as the lane's second reader names them
    (`same_answer_in`): a passage from any of them is from a right file."""
    more = q.get("same_answer_in") or []
    return {q["file"], *([more] if isinstance(more, str) else more)}


def outcome(q, control, receipt):
    """One graded request."""
    right_file = right_files(q)
    row = {
        "id": control["id"],
        "arm": control["arm"],
        "scope": control["scope"],
        "question_id": q["id"],
        "file": q["file"],
        "format": q["format"],
        "lane": control.get("lane", ""),
        "type": q.get("type", ""),
        "answerable": int(bool(q.get("answerable", True))),
        "passages": len(control["passages"]),
        "needs": needs_of(q),
        "unit_check": "",
        "correct_before": None,
        "evidence_given": int(
            any(
                d in right_file and holds(p, needles(q))
                for d, p in zip(control["documents"], control["passages"])
            )
        )
        if q.get("answerable", True)
        else 0,
    }
    if not control["sent"]:
        # Nothing to read is a refusal: right for a question without an answer, a refusal for one with an answer.
        right = int(not q.get("answerable", True))
        row.update(outcome="correct" if right else "refused", rule="no passage", cited="", reply_sha256="")
        row.update(correct=right, correct_cited=right, correct_before=right)
        return row
    if receipt is None or receipt.get("finish") != "stop":
        row.update(
            outcome="invalid",
            rule=str(receipt and receipt.get("finish")),
            cited="",
            correct=0,
            correct_cited=0,
            correct_before=0,
        )
        row["reply_sha256"] = ""
        return row
    answer, cited, refused = reply_of(q, receipt.get("text", ""))
    row["reply_sha256"] = hashlib.sha256((receipt.get("text") or "").encode()).hexdigest()
    row["cited"] = " ".join(map(str, cited))
    if not q.get("answerable", True):
        row.update(outcome="correct" if refused else "wrong", rule="no answer", correct=int(refused))
        row["correct_cited"] = row["correct_before"] = row["correct"]
        return row
    if refused:
        row.update(outcome="refused", rule="", correct=0, correct_cited=0, correct_before=0)
        return row
    rule, check, first = rules_verdict(q, answer)
    row["unit_check"] = check
    row["correct_before"] = int(bool(first))
    good = [
        k
        for k in cited
        if 0 < k <= len(control["passages"])
        and control["documents"][k - 1] in right_file
        and holds(control["passages"][k - 1], needles(q))
    ]
    row.update(outcome="correct" if rule else "wrong", rule=rule or (f"unit: {check}" if check else ""))
    row["correct"] = int(bool(rule))
    row["correct_cited"] = int(bool(rule) and bool(good))
    row["cited_ok"] = int(bool(good))
    return row


def judge_fields(q, control, receipt, row, answers, public, threshold):
    """The judge's verdict on one graded request. Code decides refusals, questions without an answer and requests
    without a usable reply; a question whose file has no public address keeps the rules alone. Otherwise the reply is
    right when code's gate lets it through and p(same) reaches the threshold."""
    import judge

    alone = {
        "judge": "",
        "judge_p_same": "",
        "judge_choice": "",
        "judge_correct": row["correct"],
        "judge_cited": row["correct_cited"],
    }
    if row["outcome"] in ("invalid", "refused") or row["rule"] in ("no passage", "no answer"):
        return {**alone, "judge": "code decides"}
    if q["file"].split(".")[0] not in public:
        return {**alone, "judge": "rules alone: no public address"}
    answer, _, _ = read_reply(receipt.get("text", ""))
    state = judge.state_of(q, answer)
    if judge.not_sendable(state, q):
        return {**alone, "judge": "rules alone: not sendable"}
    key = judge.key_of(state)
    if key not in answers:
        raise SystemExit(f"The judge has not read request {control['id']}: run judge.py ask first")
    p = float(answers[key]["probabilities"][judge.SAME])
    right = int(judge.gate(q, answer) and p >= threshold)
    return {
        "judge": "judge",
        "judge_p_same": round(p, 4),
        "judge_choice": answers[key]["choice"],
        "judge_correct": right,
        "judge_cited": int(right and row.get("cited_ok", 0)),
    }


ANSWER_FIELDS = ("answer", "accept", "unit", "answerable", "evidence")
GRADING_FIELDS = ("unit_in_question", "needs", "maker")  # always taken from the files as they are now
FIFTH = 0.2  # a maker with more of a group's files than this makes the mean over makers the main number


def maker_table(paths):
    """file -> maker, from JSON lines that carry `file` and `maker`."""
    table = {}
    for path in paths:
        for r in jsonl(path):
            maker = str(r.get("maker") or "").strip()
            if maker and table.setdefault(r["file"], maker) != maker:
                raise SystemExit(f"{path}: two makers for {r['file']}: {table[r['file']]} and {maker}")
    return table


def current(snapshot, controls, paths, final=False):
    """Grade with the questions as they are now. A question that was removed or is now asked differently (another
    question text or file) leaves its requests out; the next build asks it again. A question whose answers changed is
    graded with the new ones. Returns the questions, the requests kept and the counts."""
    import panel

    now = {q["id"]: q for q in panel.natural(paths, ALL_FILES, final)}
    removed = {i for i in snapshot if i not in now}
    asked = {
        i
        for i in snapshot
        if i in now and (now[i]["question"], now[i]["file"]) != (snapshot[i]["question"], snapshot[i]["file"])
    }
    answers = {
        i
        for i in snapshot
        if i in now and i not in asked and any(now[i].get(k) != snapshot[i].get(k) for k in ANSWER_FIELDS)
    }
    added = {i for i in now if i not in snapshot}
    out = removed | asked
    kept = [c for c in controls if c["question_id"] not in out]
    merged = {
        i: (
            {**snapshot[i], **now[i]}
            if i in answers
            else {**snapshot[i], **{k: now[i][k] for k in GRADING_FIELDS if k in now[i]}}
        )
        for i in snapshot
        if i not in out
    }
    changes = {
        "questions_at_build": len(snapshot),
        "removed": len(removed),
        "asked_differently": len(asked),
        "answers_changed": len(answers),
        "added": len(added),
        "requests_left_out": len(controls) - len(kept),
        "requests_regraded": sum(c["question_id"] in answers for c in kept),
        "removed_ids": sorted(removed),
        "asked_differently_ids": sorted(asked),
        "answers_changed_ids": sorted(answers),
        "added_ids": sorted(added),
    }
    return merged, kept, changes


class _Everything(frozenset):
    """Every file name: the question files decide which questions exist."""

    def __contains__(self, item):
        return True


ALL_FILES = _Everything()


# ------------------------------------------------------------------------------------------------ statistics


def bootstrap(rows, key, samples=2000, seed=7):
    """Share of rows with `key`, and its 95 percent interval over files."""
    by_file = defaultdict(lambda: [0, 0])
    for r in rows:
        by_file[r["file"]][0] += r[key]
        by_file[r["file"]][1] += 1
    files = sorted(by_file)
    if not files:
        return None, None, None
    total = sum(v[1] for v in by_file.values())
    point = sum(v[0] for v in by_file.values()) / total
    rng = random.Random(seed)
    shares = []
    for _ in range(samples):
        hit = n = 0
        for f in rng.choices(files, k=len(files)):
            hit += by_file[f][0]
            n += by_file[f][1]
        shares.append(hit / n)
    shares.sort()
    return point, shares[int(0.025 * samples)], shares[int(0.975 * samples) - 1]


def concentration(rows):
    """(makers, the largest maker's share of the files, files of unknown maker) of a group."""
    files = {r["file"]: r.get("maker", "") for r in rows}
    unknown = sum(not m for m in files.values())
    counts = Counter(m for m in files.values() if m)
    if unknown or not counts:
        return len(counts), None, unknown
    return len(counts), max(counts.values()) / len(files), 0


def over_makers(rows, key, samples=2000, seed=13):
    """Mean over makers of each maker's share of rows with `key`, and its 95 percent interval over makers. None when
    a row has no maker."""
    if not rows or not all(r.get("maker") for r in rows):
        return None, None, None
    per = defaultdict(list)
    for r in rows:
        per[r["maker"]].append(r[key])
    values = [sum(v) / len(v) for _, v in sorted(per.items())]
    point = sum(values) / len(values)
    rng = random.Random(seed)
    draws = sorted(sum(rng.choices(values, k=len(values))) / len(values) for _ in range(samples))
    return point, draws[int(0.025 * samples)], draws[int(0.975 * samples) - 1]


def sign_flip(values, samples=20000, seed=19):
    """Two-sided p value of a mean of paired differences: exact over every sign pattern up to 16 values, else
    sampled."""
    n = len(values)
    observed = abs(sum(values)) - 1e-12
    if n <= 16:
        hits = sum(
            abs(sum(v if (mask >> i) & 1 else -v for i, v in enumerate(values))) >= observed
            for mask in range(2**n)
        )
        return hits / 2**n
    rng = random.Random(seed)
    hits = sum(abs(sum(v if rng.random() < 0.5 else -v for v in values)) >= observed for _ in range(samples))
    return (hits + 1) / (samples + 1)


def paired_makers(a, b, common, key, samples=2000, seed=17):
    """Mean over makers of the difference a - b on common questions, its interval over makers and a sign-flip p."""
    if not common or not all(a[q].get("maker") for q in common):
        return {}
    per = defaultdict(list)
    for q in common:
        per[a[q]["maker"]].append(a[q][key] - b[q][key])
    values = [sum(v) / len(v) for _, v in sorted(per.items())]
    rng = random.Random(seed)
    draws = sorted(sum(rng.choices(values, k=len(values))) / len(values) for _ in range(samples))
    return {
        "makers": len(values),
        "maker_difference": round(sum(values) / len(values), 4),
        "maker_low": round(draws[int(0.025 * samples)], 4),
        "maker_high": round(draws[int(0.975 * samples) - 1], 4),
        "sign_flip_p": round(sign_flip(values), 6),
    }


def mcnemar(b, c):
    """Exact two-sided McNemar p value for b and c discordant pairs."""
    n = b + c
    if n == 0:
        return 1.0
    tail = sum(math.comb(n, i) for i in range(min(b, c) + 1)) / 2**n
    return min(1.0, 2 * tail)


def paired(rows_a, rows_b, key, samples=2000, seed=11):
    """Difference of shares a - b on the questions both arms answered, with a paired bootstrap over files."""
    a = {r["question_id"]: r for r in rows_a}
    b = {r["question_id"]: r for r in rows_b}
    common = sorted(set(a) & set(b))
    if not common:
        return None
    win = sum(a[q][key] and not b[q][key] for q in common)
    loss = sum(b[q][key] and not a[q][key] for q in common)
    by_file = defaultdict(lambda: [0, 0])
    for q in common:
        by_file[a[q]["file"]][0] += a[q][key] - b[q][key]
        by_file[a[q]["file"]][1] += 1
    files = sorted(by_file)
    rng = random.Random(seed)
    diffs = []
    for _ in range(samples):
        d = n = 0
        for f in rng.choices(files, k=len(files)):
            d += by_file[f][0]
            n += by_file[f][1]
        diffs.append(d / n)
    diffs.sort()
    return {
        "questions": len(common),
        "a_only": win,
        "b_only": loss,
        "difference": round((win - loss) / len(common), 4),
        "low": round(diffs[int(0.025 * samples)], 4),
        "high": round(diffs[int(0.975 * samples) - 1], 4),
        "mcnemar_p": round(mcnemar(win, loss), 6),
        **{k: "" for k in ("makers", "maker_difference", "maker_low", "maker_high", "sign_flip_p")},
        **paired_makers(a, b, common, key),
    }


# ------------------------------------------------------------------------------------------------ report


def is_answerable(row):
    """Whether a graded row asks a question whose file holds an answer (`answerable` column of graded.csv)."""
    val = row.get("answerable")
    if val in (None, ""):
        return True
    return val in (1, True, "1", "True")


def unanswerable_declined(row):
    """Unanswerable question where the reader supplied passages and the model rightly declined."""
    return int(
        row.get("outcome") == "correct"
        and row.get("rule") != "no passage"
        and int(row.get("passages", 1)) > 0
    )


def unanswerable_no_passage(row):
    """Unanswerable question where the reader supplied no passage (unsupported format, failed or empty)."""
    return int(row.get("rule") == "no passage" or int(row.get("passages", 1)) == 0)


def groups(row):
    if row.get("needs"):
        # asks for something the sheet does not show: its own rows, out of the main numbers
        yield "needs", "not visible on the sheet"
        for kind in row["needs"].split("+"):
            yield "needs", f"needs {kind}"
        return
    if not is_answerable(row):
        # unanswerable questions stand apart from every main answerable group (E1, 21 December 2026)
        yield "answerable", "no"
        return
    yield "all", "all"
    yield "format", row["format"]
    yield "lane", row["lane"]
    yield "type", row["type"]
    yield "answerable", "yes"
    if row["lane"] == "fresh":
        # files from outside the frozen corpus get rows of their own: drawings, and macro workbooks for the rest
        yield "focus", "fresh drawings" if row["format"] in DRAWINGS else "fresh macro workbooks"
        return
    if row["format"] == "xlsm" or row["lane"] == "xlsm":
        yield "focus", "macro workbooks"
    if row["format"] in DRAWINGS:
        yield "focus", "drawings"


def summarise(graded):
    buckets = defaultdict(list)
    for r in graded:
        for kind, name in groups(r):
            buckets[r["arm"], r["scope"], kind, name].append(r)
    for (arm, scope, kind, name), rows in sorted(buckets.items()):
        unanswerable = kind == "answerable" and name == "no"
        # For unanswerable questions, graded rows stay untouched, but aggregation credits only rows where the
        # reader actually supplied passages and the model rightly declined (never silent/no-passage readers).
        agg = (
            [
                {
                    **r,
                    "correct": unanswerable_declined(r),
                    "correct_cited": unanswerable_declined(r),
                    **(
                        {
                            "judge_correct": unanswerable_declined(r),
                            "judge_cited": unanswerable_declined(r),
                        }
                        if "judge_correct" in r
                        else {}
                    ),
                }
                for r in rows
            ]
            if unanswerable
            else rows
        )
        counts = Counter(r["outcome"] for r in rows)
        point, low, high = bootstrap(agg, "correct")
        cpoint, clow, chigh = bootstrap(agg, "correct_cited")
        makers, top, unknown = concentration(agg)
        mpoint, mlow, mhigh = over_makers(agg, "correct")
        npoint, nlow, nhigh = over_makers(agg, "correct_cited")
        judged = {}
        if all("judge_correct" in r for r in agg):
            jpoint, jlow, jhigh = bootstrap(agg, "judge_correct")
            kpoint, klow, khigh = bootstrap(agg, "judge_cited")
            judged = {
                "judge_correct": sum(r["judge_correct"] for r in agg),
                "judge_cited": sum(r["judge_cited"] for r in agg),
                "judge_read": sum(r["judge"] == "judge" for r in rows),
                "judge_differs": sum(r["judge_correct"] != r["correct"] for r in agg),
                "judge_share": round(jpoint, 4),
                "judge_low": round(jlow, 4),
                "judge_high": round(jhigh, 4),
                "judge_cited_share": round(kpoint, 4),
                "judge_cited_low": round(klow, 4),
                "judge_cited_high": round(khigh, 4),
                **{
                    k: "" if v is None else round(v, 4)
                    for k, v in zip(
                        ("maker_judge", "maker_judge_low", "maker_judge_high"),
                        over_makers(agg, "judge_correct"),
                        strict=True,
                    )
                },
                **{
                    k: "" if v is None else round(v, 4)
                    for k, v in zip(
                        ("maker_judge_cited", "maker_judge_cited_low", "maker_judge_cited_high"),
                        over_makers(agg, "judge_cited"),
                        strict=True,
                    )
                },
            }
        yield {
            "arm": arm,
            "scope": scope,
            "group": kind,
            "name": name,
            "questions": len(rows),
            "files": len({r["file"] for r in rows}),
            "correct": sum(r["correct"] for r in agg) if unanswerable else counts["correct"],
            "correct_cited": sum(r["correct_cited"] for r in agg),
            "value_only": sum(r.get("unit_check") in BARE for r in rows),
            "value_only_counted": sum(r.get("unit_check") in BARE and r["correct"] for r in agg),
            "correct_before": sum(r.get("correct_before") or 0 for r in agg),
            "wrong": counts["wrong"],
            "refused": counts["refused"],
            # refusals split: by the model with the passage that holds the answer among those given, by the model
            # without it, and nothing sent because the search found no passage
            "refused_given": sum(
                r["outcome"] == "refused" and r["rule"] != "no passage" and bool(r["evidence_given"])
                for r in rows
            ),
            "refused_missing": sum(
                r["outcome"] == "refused" and r["rule"] != "no passage" and not r["evidence_given"]
                for r in rows
            ),
            "nothing_sent": sum(unanswerable_no_passage(r) for r in rows)
            if unanswerable
            else sum(r["outcome"] == "refused" and r["rule"] == "no passage" for r in rows),
            "invalid": counts["invalid"],
            "evidence_given": sum(r["evidence_given"] for r in rows),
            "correct_share": round(point, 4),
            "correct_low": round(low, 4),
            "correct_high": round(high, 4),
            "cited_share": round(cpoint, 4),
            "cited_low": round(clow, 4),
            "cited_high": round(chigh, 4),
            "makers": makers,
            "unknown_maker_files": unknown,
            "top_maker_share": "" if top is None else round(top, 4),
            "main": "makers" if top is not None and top > FIFTH else "questions",
            **{
                k: "" if v is None else round(v, 4)
                for k, v in (
                    ("maker_correct", mpoint),
                    ("maker_correct_low", mlow),
                    ("maker_correct_high", mhigh),
                    ("maker_cited", npoint),
                    ("maker_cited_low", nlow),
                    ("maker_cited_high", nhigh),
                )
            },
            **judged,
        }


def save(path, rows):
    rows = list(rows)
    if not rows:
        return
    with open(path, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--receipts", type=Path)
    p.add_argument("--focus", nargs="+", default=["doctwill", "doctwill-ingest"])
    p.add_argument(
        "--natural",
        nargs="*",
        type=Path,
        default=[],
        help="the question files as they are now: grade with their answers and count what changed since the build",
    )
    p.add_argument("--final", action="store_true", help="allow held-out question files (the final run only)")
    p.add_argument(
        "--makers",
        nargs="*",
        type=Path,
        default=[],
        help="JSON lines with `file` and `maker`; a question's own `maker` key comes first",
    )
    p.add_argument(
        "--judge",
        type=Path,
        help="the folder of judge.py, proven (proof.json): the judge's verdicts stand beside the rules'",
    )
    p.add_argument(
        "--proof",
        type=Path,
        help="the judge's proof (judge.py prove writes it beside its sample; default: JUDGE/proof.json)",
    )
    p.add_argument(
        "--lists", nargs="*", type=Path, help="lists that record public addresses (judge.py's by default)"
    )
    a = p.parse_args()
    receipts_path = a.receipts or a.out / "receipts.jsonl"
    questions = {q["id"]: q for q in jsonl(a.out / "questions.jsonl")}
    controls = jsonl(a.out / "control.jsonl")
    changes = None
    if a.natural:
        questions, controls, changes = current(questions, controls, a.natural, a.final)
        (a.out / "changes.json").write_text(json.dumps(changes, indent=1) + "\n")
    receipts = {}
    for r in jsonl(receipts_path):
        if r["id"] in receipts:
            raise SystemExit(f"Two receipts for {r['id']}")
        receipts[r["id"]] = r
    sent = {c["id"] for c in controls if c["sent"]}
    if changes is None and set(receipts) - sent:
        raise SystemExit("Receipts for requests that were never sent")
    receipts = {k: v for k, v in receipts.items() if k in sent}
    missing = sent - set(receipts)
    makers = maker_table(a.makers)
    graded = [
        {
            **outcome(questions[c["question_id"]], c, receipts.get(c["id"])),
            "maker": questions[c["question_id"]].get("maker") or makers.get(c["file"], ""),
        }
        for c in controls
    ]
    proof = None
    if a.judge:
        import judge

        proof_path = a.proof or a.judge / "proof.json"
        if not proof_path.exists():
            raise SystemExit(
                f"{proof_path} does not exist: prove the judge (judge.py prove) before its numbers"
            )
        proof = json.loads(proof_path.read_text())
        answers = judge.read_answers(a.judge / "answers.jsonl")
        public = judge.public_files(a.lists if a.lists else judge.LISTS)
        for row, c in zip(graded, controls, strict=True):
            q = questions[c["question_id"]]
            row.update(judge_fields(q, c, receipts.get(c["id"]), row, answers, public, proof["threshold"]))
        differ = []
        for row, c in zip(graded, controls, strict=True):
            if row["judge_correct"] != row["correct"]:
                q = questions[c["question_id"]]
                reply = read_reply(receipts[c["id"]].get("text", ""))[0]
                differ.append(
                    {
                        **{k: row[k] for k in ("question_id", "lane", "format", "arm", "scope", "rule")},
                        "rules": row["correct"],
                        "judge": row["judge_correct"],
                        "judge_choice": row["judge_choice"],
                        "judge_p_same": row["judge_p_same"],
                        "question": q["question"],
                        "expected_answer": q.get("answer") or "",
                        "unit": q.get("unit") or "",
                        "reply": reply,
                    }
                )
        save(a.out / "differ.csv", differ)
    save(a.out / "graded.csv", graded)
    summary = [{**s, "main_grader": proof["main"] if proof else "rules"} for s in summarise(graded)]
    save(a.out / "summary.csv", summary)
    pairs = []
    arms = sorted({r["arm"] for r in graded})
    index = defaultdict(list)
    for r in graded:
        for kind, name in set(groups(r)):
            index[r["arm"], r["scope"], kind, name].append(r)
    chosen = [("all", "all")]
    chosen += [("focus", f) for f in sorted({n for r in graded for k, n in groups(r) if k == "focus"})]
    chosen += [("format", f) for f in sorted({r["format"] for r in graded})]
    chosen += [("lane", f) for f in sorted({r["lane"] for r in graded})]
    for scope in sorted({r["scope"] for r in graded}):
        for focus in [f for f in a.focus if f in arms]:
            for other in arms:
                if other == focus:
                    continue
                keys = ("correct", "correct_cited") + (("judge_correct", "judge_cited") if proof else ())
                for key in keys:
                    for kind, name in chosen:
                        result = paired(index[focus, scope, kind, name], index[other, scope, kind, name], key)
                        if result:
                            pairs.append(
                                {
                                    "scope": scope,
                                    "arm": focus,
                                    "other": other,
                                    "measure": key,
                                    "group": name,
                                    **result,
                                }
                            )
    save(a.out / "pairs.csv", pairs)
    head = [
        s
        for s in summary
        if s["group"] in ("all", "focus", "lane", "needs")
        or (s["group"] == "answerable" and s["name"] == "no")
    ]
    whole = [s for s in summary if s["group"] == "all"]
    by_model = sum(s["refused_given"] + s["refused_missing"] for s in whole)
    lines = [
        f"# Answers of panel {a.out.name}",
        "",
        f"{len(questions)} questions, {len(controls)} requests, {len(sent)} sent, {len(missing)} without a receipt.",
        "",
        (
            f"Of {sum(s['questions'] for s in whole)} requests, {by_model} are refusals by the model (無法判定) to a "
            f"question that has an answer: in {sum(s['refused_given'] for s in whole)} of them the passage that holds "
            f"the answer was among those given, in {sum(s['refused_missing'] for s in whole)} it was not. "
            f"{sum(s['nothing_sent'] for s in whole)} more sent nothing, because the search found no passage. Code "
            "decides these; no grader has to judge them. The refused column splits them the same way: by the model "
            "with the passage given / by the model without it / nothing sent."
        ),
        "",
        *(
            [
                (
                    f"Questions changed since the build: {changes['removed']} removed, {changes['asked_differently']} asked "
                    f"differently, {changes['answers_changed']} with new answers, {changes['added']} new. Requests left out: "
                    f"{changes['requests_left_out']}; requests graded with new answers: {changes['requests_regraded']}."
                ),
                "",
            ]
            if changes
            else []
        ),
        (
            "Where one maker made more than a fifth of a group's files, the mean over makers (each maker counts once, "
            "its questions averaged first) is the group's main number, in bold; the plain share stands beside it. "
            "Makers: how many, and the largest one's share of the files."
        ),
        "",
        (
            "A number is judged by value and unit, not by the accepted forms: the right value with a right unit "
            "counts; the right value without a unit, or with a word in its place that no table knows (one column for "
            "both), counts only when the question names the unit or the answer has none; a wrong unit is wrong, and a "
            "unit for an answer that has none is not counted by the rules. The last column grades the same replies by "
            "the first rules, the accepted forms. Questions that need what the sheet does not show (`needs`) have rows "
            "of their own and stay out of every other row."
        ),
        "",
        *[
            f"- {name}: {unknown} of {files} files have no maker, so it has no mean over makers. No claim about the "
            "whole group may rest on its plain share alone."
            for name, (unknown, files) in sorted(
                {
                    s["name"]: (s["unknown_maker_files"], s["files"])
                    for s in head
                    if s["unknown_maker_files"]
                }.items()
            )
        ],
        "",
        (
            "| scope | arm | group | questions | makers | correct | correct and cited | right value, no unit | wrong | "
            "refused (passage given / not given / nothing sent) | invalid | correct share (95% interval) | "
            "correct, mean over makers (95% interval) | correct by the first rules |"
        ),
        "|---|---|---|---:|---|---:|---:|---:|---:|---:|---:|---|---|---:|",
    ]

    def shown(point, low, high, main):
        if point == "":
            return ""
        text = f"{point:.3f} ({low:.3f}–{high:.3f})"
        return f"**{text}**" if main else text

    order = {"all": 0, "answerable": 1, "focus": 2, "lane": 3, "needs": 4}
    for s in sorted(head, key=lambda s: (s["scope"], order[s["group"]], s["name"], -s["correct"])):
        makers = f"{s['makers']}, top {s['top_maker_share']:.0%}" if s["top_maker_share"] != "" else ""
        by_maker = s["main"] == "makers"
        label = (
            "refused when the file does not hold the answer"
            if s["group"] == "answerable" and s["name"] == "no"
            else s["name"]
        )
        lines.append(
            f"| {s['scope']} | {s['arm']} | {label} | {s['questions']} | {makers} | {s['correct']} | "
            f"{s['correct_cited']} | {s['value_only']} ({s['value_only_counted']} counted) | {s['wrong']} | "
            f"{s['refused']} ({s['refused_given']} / {s['refused_missing']} / {s['nothing_sent']}) | {s['invalid']} | "
            f"{shown(s['correct_share'], s['correct_low'], s['correct_high'], not by_maker)} | "
            f"{shown(s['maker_correct'], s['maker_correct_low'], s['maker_correct_high'], by_maker)} | "
            f"{s['correct_before']} |"
        )
    if proof:
        main_grader = "the judge" if proof["main"] == "judge" else "the rules"
        lines += [
            "",
            f"## Correct by the judge (TypeSafe {proof.get('model', 'jev-1.14.0')}, threshold {proof['threshold']})",
            "",
            (
                f"Main number: **{main_grader}** ({'; '.join(proof['why'])}). Code decides refusals, questions "
                "without an answer, numbers, units, dates and citations; the judge decides whether the reply says the "
                "same as the expected answer. Questions whose file has no public address keep the rules alone. The "
                "requests where the two differ are in differ.csv."
            ),
            "",
            (
                "| scope | arm | group | questions | read by the judge | correct | correct and cited | differs from "
                "the rules | correct share (95% interval) | correct, mean over makers (95% interval) |"
            ),
            "|---|---|---|---:|---:|---:|---:|---:|---|---|",
        ]
        for s in sorted(head, key=lambda s: (s["scope"], order[s["group"]], s["name"], -s["judge_correct"])):
            by_maker = s["main"] == "makers"
            label = (
                "refused when the file does not hold the answer"
                if s["group"] == "answerable" and s["name"] == "no"
                else s["name"]
            )
            lines.append(
                f"| {s['scope']} | {s['arm']} | {label} | {s['questions']} | {s['judge_read']} | "
                f"{s['judge_correct']} | {s['judge_cited']} | {s['judge_differs']} | "
                f"{shown(s['judge_share'], s['judge_low'], s['judge_high'], not by_maker)} | "
                f"{shown(s['maker_judge'], s['maker_judge_low'], s['maker_judge_high'], by_maker)} |"
            )
    (a.out / "answers.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))
    if missing:
        print(f"\n{len(missing)} sent requests have no receipt yet; they count as invalid.", file=sys.stderr)


if __name__ == "__main__":
    main()
