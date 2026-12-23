"""Text in fonts that are older than the Unicode letters of their script. The file says the Latin letters and signs at
whose codes such a font has its glyphs: `fgUnh` where the page shows `हिन्दी`."""

import unicodedata

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode, write

ENGLISH = "The kitchen of the lodge keeps these goods in store all year round"
HINDI = [
    ("Hkkjr", "भारत"),
    ("fgUnh", "हिन्दी"),
    ("fo|ky;", "विद्यालय"),
    ("dk;kZy;", "कार्यालय"),
    ("fuekZ.k", "निर्माण"),
    ("vkSj", "और"),
    ("Kku", "ज्ञान"),
    ("izfr", "प्रति"),
    ('Ñf"k', "कृषि"),
    ("eqæk", "मुद्रा"),
    ("Ldwy", "स्कूल"),
    ("fnYyh", "दिल्ली"),
    ("çns'k", "प्रदेश"),
    ("{ks=", "क्षेत्र"),
    ('o"kZ', "वर्ष"),
    ("xbaZ", "गईं"),
]
# The other font has the half of a letter at the code of "त्र", and a glyph for the right half of "क".
CHANAKYA = [
    ("Hkkjr", "भारत"),
    ("fgUnh", "हिन्दी"),
    ("{ks=k", "क्षेत्र"),
    ("oQ", "क"),
    ("dk;kZy;", "कार्यालय"),
]
# This one has more joined letters, and brackets at the codes of brackets.
RITU = [
    ("Hkkjr", "भारत"),
    ("fgUnh", "हिन्दी"),
    ("eÂy", "मङ्गल"),
    ("fuèkkZj.k", "निर्धारण"),
    ('Ï"k', "कृष"),
    ("fu£er", "निर्मित"),
    ("çfl¼", "प्रसिद्ध"),
    ("foày", "विह्वल"),
    ("fpÊ", "चिह्न"),
    ("vÚqr", "अद्भुत"),
    ('½f"k', "ऋषि"),
    ("'kÁj", "शङ्कर"),
    ("lgò", "सहस्र"),
    ("ßiÙk]Þ", "“पत्त,”"),
    ("(jke)", "(राम)"),
    ("Fk°A", "थीं।"),
]
BENGALI = [
    ("evsjv‡`k", "বাংলাদেশ"),
    ("wk¶v", "শিক্ষা"),
    ("Avwg", "আমি"),
    ("ag©", "ধর্ম"),
    ("cÖwZôvb", "প্রতিষ্ঠান"),
    ("miKvi", "সরকার"),
    ("‡KvW", "কোড"),
    ("Dbœqb", "উন্নয়ন"),
    ("¯^vaxb", "স্বাধীন"),
]
SERBIAN = [
    ("Op{tina", "Општина"),
    ("du`na", "дужна"),
    ("~lanovima", "члановима"),
    ("ku}a", "кућа"),
    ("me|u", "међу"),
    ("izve{taj", "извештај"),
    ("wihova", "њихова"),
]
GEORGIAN = [
    ("saqarTvelos", "საქართველოს"),
    ("kanoni", "კანონი"),
    ("saxelmwifo", "სახელმწიფო"),
    ("biujetis", "ბიუჯეტის"),
    ("Sesaxeb", "შესახებ"),
]
ARMENIAN = [
    ("Ñ³Ù³ñ", "համար"),
    ("Ï³Ù", "կամ"),
    ("»Ý", "են"),
    ("å³ÛÙ³Ý³·ñÇ", "պայմանագրի"),
    ("Í³é³ÛáõÃÛáõÝÝ»ñ", "ծառայություններ"),
    ("¨", "և"),
    ("ºñ¨³Ý", "Երևան"),
    ("§ìº´¦", "«ՎԵԲ»"),
    ("(ûñÇÝ³Ïª", "(օրինակ՝"),
    ("³Ýç³ïáõÙ£", "անջատում։"),
    ("÷³ëï³ÃÕÃ»ñÁ,", "փաստաթղթերը,"),
    ("2.1", "2.1"),
]
KINDS = {
    "KrutiDev010": HINDI,
    "ABCDEF+Kruti#20Dev#20021,Bold": HINDI,
    "WalkmanChanakya905": CHANAKYA,
    "ACEIDL+AARitu-Normal": RITU,
    "ABCDEF+SutonnyMJ": BENGALI,
    "CirTimes_New_Roman-BoldItalic": SERBIAN,
    "LitNusx": GEORGIAN,
    "BCDEEE+Arial#20Armenian,Bold": ARMENIAN,
}


def same(text):
    return " ".join(unicodedata.normalize("NFC", text).split())


def file(path, lines, fonts, more=None):
    """A page of lines, each with the letter of its font. The text is in the code of Windows for Western letters."""
    shows = [b"14 TL 72 720 Td"]
    for line in lines:
        for font, text in line if isinstance(line, list) else [line]:
            code = text if isinstance(text, bytes) else text.encode("cp1252")
            shows.append(b"/%s 11 Tf <%s> Tj" % (font.encode(), code.hex().encode()))
        shows.append(b"T*")
    names = b"".join(b"/%s %d 0 R" % (letter.encode(), 10 + n) for n, letter in enumerate(fonts))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<<%s>>>>>>"
        % names,
        4: stream(b"BT " + b" ".join(shows) + b" ET"),
    }
    for n, font in enumerate(fonts.values()):
        font = font if isinstance(font, tuple) else (font, b"")
        objects[10 + n] = (
            b"<</Type/Font/Subtype/TrueType/BaseFont/%s/Encoding/WinAnsiEncoding/FirstChar 32/LastChar 255/Widths[%s]%s>>"
            % (font[0].encode(), b"500 " * 224, font[1])
        )
    return write(path / "old.pdf", objects | (more or {}))


def read(path, lines, fonts, more=None):
    return same(doctwill.load(file(path, lines, fonts, more)).content)


@pytest.mark.parametrize("name", KINDS)
def test_the_letters_are_those_that_the_page_shows(tmp_path, name):
    codes, letters = (" ".join(words) for words in zip(*KINDS[name], strict=True))
    path = file(tmp_path, [("P", ENGLISH), ("O", codes), ("P", ENGLISH)], {"P": "Garamond", "O": name})
    found = same(doctwill.load(path).content)
    assert same(letters) in found
    assert found.count(ENGLISH) == 2
    passages = " ".join(chunk["text"] for doc in doctwill.ingest(path) for chunk in doc.chunks)
    assert same(letters) in same(passages)


@pytest.mark.parametrize("name", KINDS)
def test_a_name_alone_proves_nothing(tmp_path, name):
    assert read(tmp_path, [("O", ENGLISH)] * 3, {"O": name}).strip("*") == " ".join([ENGLISH] * 3)


@pytest.mark.parametrize(
    "name", ["Garamond", "KrutiDev", "Kruti#20Dev#20714", "SutonnyOMJ", "CircularStd-Book"]
)
def test_the_words_alone_prove_nothing(tmp_path, name):
    codes = " ".join(code for code, _ in HINDI)
    assert read(tmp_path, [("O", codes)], {"O": name}) == codes


@pytest.mark.parametrize("name", ["CirTimes", "HanyangMJ"])
def test_units_and_names_stay_in_a_font_that_is_called_alike(tmp_path, name):
    words = "25 kHz 10 mV iPhone 6 NaCl [sic] a@b Miller† ©Miller"
    assert read(tmp_path, [("O", words)], {"O": name}) == words


@pytest.mark.parametrize(
    ("name", "words"),
    [
        ("KrutiDev010", "बाग में नया फूल खिला"),
        ("HanyangMJ", "한국어 글꼴 iPhone 20°C ‡KvW 서울"),
        ("CirTimes", "Српски текст u{to ku}a наслов прозор"),
    ],
)
def test_a_file_that_names_the_letters_is_read_as_it_says(tmp_path, name, words):
    codes = {c: 65 + n for n, c in enumerate(dict.fromkeys(words.replace(" ", "")))} | {" ": 32}
    rows = b"".join(b"<%02x> <%04x>\n" % (code, ord(c)) for c, code in codes.items())
    named = to_unicode(b"%d beginbfchar\n%sendbfchar" % (len(codes), rows), width=1)
    fonts = {"O": (name, b"/ToUnicode 30 0 R")}
    text = bytes(codes[c] for c in words)
    assert read(tmp_path, [("O", text)] * 2, fonts, {30: stream(named)}) == same(f"{words} {words}")


def test_a_word_with_a_glyph_that_nobody_knows_stays(tmp_path):
    found = read(tmp_path, [("O", "Hkkjr fgU¢h fo|ky;")], {"O": "KrutiDev010"})
    assert found == same("भारत fgU¢h विद्यालय")


@pytest.mark.parametrize(
    ("codes", "letters"),
    [
        # The font has "ष्" and "श्" at the codes of the curved marks. Only one of them goes before "ट" or "च".
        ("fo‘k; d‘V fgUnh fu“p; ns“k", "विषय कष्ट हिन्दी निश्चय देश"),
        # Word has set them for the straight ones, which stand for the letters the other way round.
        ("fo”k; d”V fgUnh fu‘p; ns‘k", "विषय कष्ट हिन्दी निश्चय देश"),
        # At the begin of a word and behind a sound through the nose it is "श्".
        ("fgUnh ’kq: va’k izns’k", "हिन्दी शुरू अंश प्रदेश"),
        ("fgUnh “kq: va“k izns“k", "हिन्दी शुरू अंश प्रदेश"),
        # Nothing tells which one is meant.
        ("fgUnh fo‘k; ns“k", "हिन्दी fo‘k; ns“k"),
    ],
)
def test_curved_marks_are_letters(tmp_path, codes, letters):
    assert read(tmp_path, [("O", codes)], {"O": "KrutiDev010"}) == same(letters)


def test_two_dots_are_a_sound_or_a_colon(tmp_path):
    found = read(tmp_path, [("O", "vr% fgUnh 10%30 cts")], {"O": "KrutiDev010"})
    assert found == same("अतः हिन्दी 10:30 बजे")


def test_a_word_goes_on_in_the_other_font_of_one_name(tmp_path):
    """Word gives the glyphs that its simple font cannot have a second font of the same name."""
    names = b"1 beginbfchar\n<0003> <2021>\nendbfchar"
    more = {
        30: stream(to_unicode(names, width=2)),
        31: b"<</Type/Font/Subtype/CIDFontType2/BaseFont/BCDEEE+SutonnyMJ/DW 500/CIDSystemInfo"
        b"<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>",
        # The dictionary of the second font takes the place of a simple one.
        11: b"<</Type/Font/Subtype/Type0/BaseFont/BCDEEE+SutonnyMJ/Encoding/Identity-H/ToUnicode 30 0 R"
        b"/DescendantFonts[31 0 R]>>",
    }
    line = [("O", "wk¶v evsjv"), ("T", b"\0\3"), ("O", "`k miKvi")]
    found = read(tmp_path, [line], {"O": "BCDEEE+SutonnyMJ", "T": "none"}, more)
    assert found == same("শিক্ষা বাংলাদেশ সরকার")


def test_other_words_of_the_page_do_not_change(tmp_path):
    """What the page has in its other fonts is as it was, also where the words look like a code."""
    lines = [("O", "Hkkjr fgUnh fo|ky;"), ("P", "fgUnh and iPhone cost $5"), ("O", "dk;kZy;")]
    found = read(tmp_path, lines, {"P": "Garamond", "O": "KrutiDev010"})
    assert found == same("भारत हिन्दी विद्यालय fgUnh and iPhone cost $5 कार्यालय")


def test_two_letters_of_an_old_font_are_no_sign_in_utf8(tmp_path):
    # The bytes of "Ù³Ý³" are two Arabic letters in UTF-8. The middle of the word is a text of its own.
    word = [("O", part) for part in ("å³Û", "Ù³Ý³", "·ñÇ")]
    assert read(tmp_path, [word, ("O", "Ñ³Ù³ñ")], {"O": "Arial#20Armenian"}) == "պայմանագրի համար"


def warnings(tmp_path, lines, fonts, more=None):
    found = doctwill.load(file(tmp_path, lines, fonts, more)).warnings
    return [text for text in found if "codes of the font" in text]


MARATHI = "Am{U H$m¶©H«$‘ _mÝ` Ho$br hmoVr Va n«ñVmd _§Oya"


@pytest.mark.parametrize("name", ["ABCDEF+SHREE-DEV-0714", "Kruti#20Dev#20714", ".VnTime", "ML-TTKarthika"])
def test_a_font_whose_codes_are_not_known_is_told_once(tmp_path, name):
    lines = [("P", ENGLISH), ("O", MARATHI), ("B", MARATHI)]
    plain = name.replace("#20", " ").removeprefix("ABCDEF+")
    told = f"The text in font(s) {plain} is given in the codes of the font, not in Unicode letters. OCR may be required."
    assert warnings(tmp_path, lines, {"P": "Garamond", "O": name, "B": name + ",Bold"}) == [told]


def test_a_page_with_many_such_fonts_names_a_few_of_them(tmp_path):
    names = [f"SHREE-DEV-{n:04}" for n in range(1, 41)]
    lines = [(f"O{n}", MARATHI) for n in range(len(names))]
    (told,) = warnings(tmp_path, lines, {f"O{n}": name for n, name in enumerate(names)})
    assert told.count("SHREE-DEV-") == 16


@pytest.mark.parametrize(
    "name, text",
    [
        # The words are those of a language.
        ("SHREE-DEV-0714", ENGLISH),
        (".VnTime", "iPhone 6 with 25 kHz and a note* costs $5 in the shop that sells it to them all"),
        # The name is that of any font.
        ("Garamond", MARATHI),
        # The letters are known, and given.
        ("KrutiDev010", " ".join(code for code, _ in HINDI)),
    ],
)
def test_other_fonts_get_no_word_about_codes(tmp_path, name, text):
    assert warnings(tmp_path, [("O", text)] * 2, {"O": name}) == []
