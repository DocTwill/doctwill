//! Picture descriptions that somebody wrote for a reader.
//!
//! Office describes a picture by itself when the author does not, and signs
//! its guess with a sentence. Word used to fill in where the author kept the
//! file. Neither is content of the document.
use office_oxide::ir::Element;
use std::collections::HashSet;

/// True when the picture's only alpha effect sets every sample to zero.
/// Inspect the image itself. A transparent outline or a background in its
/// shape properties says nothing about the picture.
pub(crate) fn transparent(xml: &str) -> bool {
    use quick_xml::events::Event;
    if !xml.contains("alphaModFix") {
        return false;
    }
    let mut tags = super::xml::Tags::new(xml, true);
    let (mut depth, mut blip, mut seen, mut zero) = (0usize, None, false, false);
    while let Ok(event) = tags.read_event() {
        let (tag, open) = match event {
            Event::Start(tag) => (tag, true),
            Event::Empty(tag) => (tag, false),
            Event::End(_) => {
                if blip == Some(depth) {
                    blip = None;
                }
                depth = depth.saturating_sub(1);
                continue;
            }
            Event::Eof => return zero && depth == 0,
            _ => continue,
        };
        let name = tag.local_name();
        if name.as_ref() == "blip" {
            if seen || !open {
                return false;
            }
            seen = true;
            blip = Some(depth + 1);
        } else if blip == Some(depth) {
            match name.as_ref() {
                "alphaModFix" if !zero => {
                    let mut attrs = tag.attributes().flatten();
                    let value = attrs.find(|a| a.key.local_name().as_ref() == "amt");
                    zero = value.is_some_and(|v| matches!(v.value.trim(), "0" | "0%"));
                    if !zero {
                        return false;
                    }
                }
                "extLst" => {}
                _ => return false,
            }
        }
        depth += usize::from(open);
    }
    false
}

/// The signatures in the language files of Office 16, one language per line.
/// Those behind the first two of a line are forms of Office 2016 or of single versions, from public files.
const SIGNATURES: &str = "\
Description automatically generated|AI-generated content may be incorrect|Description generated with
自動產生的描述|AI 產生的內容可能不正確|可信度自動產生
描述已自动生成|AI 生成的内容可能不正确
自動的に生成された説明|AI 生成コンテンツは誤りを含む可能性があります
자동 생성된 설명|AI 생성 콘텐츠는 정확하지 않을 수 있습니다
Automatisch generierte Beschreibung|KI-generierte Inhalte können fehlerhaft sein|Beschreibung automatisch generiert|Zuverlässigkeit generierte Beschreibung
Description générée automatiquement|Le contenu généré par l’IA peut être incorrect
Descripción generada automáticamente|El contenido generado por IA puede ser incorrecto|Descripción generada con confianza
Descripción generada de forma automática|El contenido generado por IA puede ser incorrecto
Descrizione generata automaticamente|Il contenuto generato dall'IA potrebbe non essere corretto
Descrição gerada automaticamente|O conteúdo gerado por IA pode estar incorreto|Descrição gerada com alta confiança|Descrição gerada com muito alta confiança
Descrição gerada automaticamente|Os conteúdos gerados por IA podem estar incorretos
Automatisch gegenereerde beschrijving|Door AI gegenereerde inhoud is mogelijk onjuist|Beschrijving automatisch gegenereerd
Automatisk genereret beskrivelse|AI-genereret indhold kan være ukorrekt|Beskrivelsen er genereret automatisk
Automatisk generert beskrivelse|KI-generert innhold kan være feil
Automatiskt genererad beskrivning|AI-genererat innehåll kan vara felaktigt
Kuvaus luotu automaattisesti|Tekoälyllä luotu sisältö voi olla virheellistä
Opis wygenerowany automatycznie|Zawartość wygenerowana przez AI może być niepoprawna
Popis byl vytvořen automaticky|Obsah generovaný pomocí AI může být nesprávný|Popis vygenerován s vysokou mírou spolehlivosti
Automaticky generovaný popis|Obsah vygenerovaný pomocou AI môže byť nesprávny
Automatikusan generált leírás|Előfordulhat, hogy az AI által létrehozott tartalom helytelen|Automatikusan létrehozott leírás
Açıklama otomatik olarak oluşturuldu|Yapay zeka tarafından oluşturulmuş içerik yanlış olabilir|güvenilirlik düzeyiyle oluşturuldu
Автоматически созданное описание|Содержимое, созданное искусственным интеллектом, может быть неверным
Описанието е генерирано автоматично
Περιγραφή που δημιουργήθηκε αυτόματα|Το περιεχόμενο που δημιουργείται από AI ενδέχεται να είναι εσφαλμένο
Deskripsi dibuat secara otomatis|Konten yang dihasilkan AI mungkin salah
คำอธิบายที่สร้างโดยอัตโนมัติ|เนื้อหาที่สร้างโดย AI อาจไม่ถูกต้อง
تم إنشاء الوصف تلقائياً|قد يكون المحتوى الذي تم إنشاؤه بواسطة الذكاء الاصطناعي غير صحيح
התיאור נוצר באופן אוטומטי|תוכן בינה מלאכותית גנרטיבית עשוי להיות שגוי";

/// What programs call a picture that has a number and no words.
const COUNTED: [&str; 8] = [
    "image",
    "picture",
    "graphic",
    "grafik",
    "imagen",
    "imagem",
    "immagine",
    "afbeelding",
];

/// What Office says about a piece of the screen, and search engines about what they find, in public files.
const STANDING: [&str; 8] = [
    "screen clipping",
    "bildschirmausschnitt",
    "related image",
    "see the source image",
    "quellbild anzeigen",
    "imagen relacionada",
    "imagem relacionada",
    "gambar terkait",
];

/// How a name of Google Slides begins, an address inside a browser or a help file, and the sentence of
/// PubMed Central about each of its pictures.
const PLACED: [&str; 4] = [
    "google shape;",
    "blob:",
    "mk:@",
    "an external file that holds a picture, illustration, etc.",
];

/// Take a picture out of a frame that holds nothing else.
pub(super) fn unframe(elements: &mut [Element]) {
    for element in elements {
        if let Element::TextBox(frame) = element
            && let [Element::Image(_)] = frame.content.as_slice()
            && let Some(picture) = frame.content.pop()
        {
            *element = picture;
        }
    }
}

/// Remove the descriptions that nobody wrote. With `once`, copies of a picture
/// on one slide are described one time.
pub(super) fn describe(elements: &mut [Element], once: bool) {
    let mut seen = HashSet::new();
    for element in elements {
        if let Element::Image(image) = element {
            // A linked picture can repeat the same local path in the link
            // itself, which the Markdown renderer would still print.
            if image.source_url.as_deref().is_some_and(local_path) {
                image.source_url = None;
            }
            if image.hyperlink.as_deref().is_some_and(local_path) {
                image.hyperlink = None;
            }
            let written = image.alt_text.take().filter(|text| written(text));
            image.alt_text = written.filter(|text| !once || seen.insert(text.clone()));
        }
    }
}

/// Whether an element is a picture, or a table or a box that holds one.
pub(super) fn holds(element: &Element) -> bool {
    let picture = |element: &Element| matches!(element, Element::Image(_));
    match element {
        Element::Table(table) => {
            let mut cells = table.rows.iter().flat_map(|row| &row.cells);
            cells.any(|cell| cell.content.iter().any(picture))
        }
        Element::TextBox(frame) => frame.content.iter().any(picture),
        _ => picture(element),
    }
}

/// Whether Office supplied a file name in place of alternative text. A caption can
/// mention an image by name, even as its last word. Keep that sentence intact.
fn image_name(text: &str) -> bool {
    let Some((stem, extension)) = text.rsplit_once('.') else {
        return false;
    };
    // Word uses the basename as-is, including spaces and punctuation.
    // A line break, path separator or sentence mark is evidence of prose.
    // Keep sentence case too: the reference in "Inspect gasket.png" is
    // just the last word, whereas initials, version numbers, bracketed
    // suffixes and names in scripts without case can belong to the stem.
    let mut words = stem.split_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    if stem.contains([
        ':', '?', '#', '"', '<', '>', '/', '\\', '\n', '\r', '!', '。', '！', '？',
    ]) || first.starts_with(char::is_uppercase)
        && words.any(|word| word.chars().all(char::is_lowercase))
        && !taken(stem)
    {
        return false;
    }
    picture_ending(extension)
}

/// Whether the name of a file with a picture or a drawing ends like this. `ai` is left out,
/// because names of firms end so.
fn picture_ending(end: &str) -> bool {
    matches!(
        end.to_ascii_lowercase().as_str(),
        "bmp"
            | "emf"
            | "gif"
            | "jfif"
            | "jpeg"
            | "jpg"
            | "png"
            | "svg"
            | "tif"
            | "tiff"
            | "wmf"
            | "webp"
            | "heic"
            | "heif"
            | "avif"
            | "pdf"
            | "eps"
    )
}

/// Whether a name holds a day and a time to the second, which no sentence does:
/// `Screen Shot 2026-03-04 at 10.55.08 AM`.
fn taken(name: &str) -> bool {
    let has = |digits: [[usize; 2]; 3]| {
        let mut words = name.split(|c: char| c.is_whitespace() || c == '@');
        words.any(|word| {
            let parts: Vec<&str> = word.splitn(4, ['-', '.']).collect();
            parts.len() == 3
                && parts.iter().zip(digits).all(|(part, [least, most])| {
                    (least..=most).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_digit())
                })
        })
    };
    has([[4, 4], [2, 2], [2, 2]]) && has([[1, 2], [2, 2], [2, 2]])
}

/// Whether a program put this where it had no description. It says nothing about the picture.
fn placed(text: &str) -> bool {
    let text = text.to_lowercase();
    let counted = COUNTED.iter().any(|kind| {
        text.strip_prefix(kind).is_some_and(|rest| {
            let number = rest.trim_start_matches([' ', '_', '-']);
            !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit())
        })
    });
    // The picture of a mail: `cid:image001.png@01D2083B.876BD750`.
    let mail = text.starts_with("cid:") && text.contains('@') && !text.contains(' ');
    // Search results often give every image the same label followed by
    // a short query. Keep sentences that explain what the picture shows.
    let query = text.strip_prefix("image result for ").is_some_and(|words| {
        (1..=8).contains(&words.split_whitespace().count())
            && words
                .chars()
                .all(|c| c.is_alphanumeric() || " -'’".contains(c))
    });
    counted
        || query
        || mail
        || STANDING.contains(&text.as_str())
        || PLACED.iter().any(|start| text.starts_with(start))
}

/// Whether a text begins with a command of LaTeX: a backslash, a word and what stands in braces.
fn command(text: &str) -> bool {
    text.strip_prefix('\\').is_some_and(|text| {
        let rest = text.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let options = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'));
        rest.len() < text.len() && options.map_or(rest, |(_, rest)| rest).starts_with('{')
    })
}

/// Whether a description is nothing but the place where the picture was: an address on the web,
/// which comes along when somebody copies it, or a path on the computer of the author. Neither says
/// what the picture shows. A sentence that names an address stays.
fn kept_at(text: &str) -> bool {
    // Word can put a word of its own before the path, in the language of its menus.
    let label = text.split_once(':').is_some_and(|(label, rest)| {
        label.trim_end().chars().all(char::is_alphabetic)
            && rest.starts_with(char::is_whitespace)
            && crate::folders::local(rest.trim_start())
    });
    let whole = !text.contains(char::is_whitespace);
    let file = text
        .rsplit_once('.')
        .is_some_and(|(_, end)| picture_ending(end));
    let web = text.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.bytes().all(|c| c.is_ascii_alphabetic())
    });
    // Old programs of the Mac part the folders with colons: `Macintosh HD:Users:maria:plan.png`.
    let colons = !text.contains(": ") && text.bytes().filter(|&c| c == b':').count() > 1;
    local_path(text)
        || label
        || web && whole
        || text.starts_with("../")
        || text.starts_with("..\\")
        || file && (colons || whole && text.contains(['/', '\\']))
}

/// A full local path can have spaces. A file URI's scheme ignores case.
fn local_path(description: &str) -> bool {
    let text = description.trim();
    text.starts_with(['/', '\\']) && !command(text)
        || matches!(text.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
        || text
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
}

/// The picture itself in place of its description, as a web page that it was copied from held it.
fn picture_itself(text: &str) -> bool {
    let scheme = text.get(..5);
    scheme.is_some_and(|s| s.eq_ignore_ascii_case("data:")) && text.contains(";base64,")
}

/// Whether a description says what a reader would see, and is no guess of the program and no path.
pub(crate) fn written(description: &str) -> bool {
    let text = description.trim();
    // Office also writes unsigned lists of detected objects. Require the template
    // and a list, so the same opening words in a sentence can still be a caption.
    let tags = text
        .strip_prefix("A picture containing ")
        .is_some_and(|rest| {
            rest.contains(", ")
                && rest
                    .split(", ")
                    .all(|tag| !tag.is_empty() && tag.chars().all(char::is_alphabetic))
        });
    !text.is_empty()
        && !kept_at(text)
        && !image_name(text)
        && !picture_itself(text)
        && !placed(text)
        && !tags
        && !SIGNATURES.split(['\n', '|']).any(|s| text.contains(s))
}

#[cfg(test)]
mod tests {
    use super::written;

    #[test]
    fn a_description_is_not_the_place_where_the_picture_was() {
        for text in [
            "https://example.org/plant.jpg",
            "https://example.org/images?q=tbn:AN9Gc-x&w=200",
            "HTTP://example.org",
            r"Description: C:\Users\maria\Desktop\1.5.PNG",
            r"Описание: D:\фото\1.jpg",
            r"Description : \\host\share\logo.png",
            "Macintosh HD:Users:maria:Sync:symbol.png",
            "::Dropbox:results of May:3.pdf",
            ":10-5 specs:Assets:Overlay.png",
            r"..\..\My Documents\My Pictures\seal.bmp",
            "../../results/case study/stage 2.png",
            "img/cat.jpg",
            r"IMGs\football.jpg",
            "logo_white.eps",
            "Figure S1.pdf",
        ] {
            assert!(!written(text), "{text}");
        }
        for text in [
            "A QR code for https://example.org/wiki",
            "https://example.org shows the plant",
            "https://example.org the hall in may.png",
            "Description: Wave design",
            "Formula: x/y",
            r"Formula: \frac{a}{b}",
            "Ratio 1:2:3",
            "Closed at 17:02:11",
            "Key: a: seal, b: inlet.png",
            "Publish/Archive/Deliver",
            "either/or",
            "Character.ai",
            "Protocols.io",
            "The plan of the hall.pdf",
        ] {
            assert!(written(text), "{text}");
        }
    }

    #[test]
    fn descriptions_are_not_paths_or_media_names() {
        for text in [
            "",
            "  ",
            r"Z:\folder with spaces\img.png",
            r"\\host\share\logo",
            r"\folder with spaces\img",
            r"\folder[1]\img",
            "z:/folder/name",
            "/Users/one/photo.jpg",
            "File:///Documents/plan",
            "image12",
            "image003.png",
            "ホール.EMF",
            "Site Plan [3].JpG",
            "North Wing 1.25.PNG",
            "south wing.jpg",
            "Plant A. 5.BmP",
            "工房 設計図 [２].TIFF",
            "Линия Г. 2.Gif",
            "A picture containing diagram, black, text",
            "図表\n自動的に生成された説明",
            "Ein Bild, das Text enthält.\n\nBeschreibung automatisch generiert.",
            "Imagen que contiene texto\n\nDescripción generada con confianza alta",
            "data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==",
            "Screen Shot 2026-03-04 at 10.55.08\u{202f}AM.png",
            "Captura de Tela 2026-03-04 às 9.05.08.png",
            "CleanShot 2026-03-04 at 10.55.08@2x.png",
            "Screenshot from 2026-03-04 10-55-08.png",
            "Picture 16",
            "Grafik_7",
            "Screen Clipping",
            "Related image",
            "Google Shape;319;p56",
            "cid:image001.jpg@01D2083B.876BD750",
            r"mk:@MSITStore:C:\Program%20Files\Help.chm::/pump.png",
            "An external file that holds a picture, illustration, etc. Object name is nn1.jpg",
        ] {
            assert!(!written(text), "{text}");
        }
        for text in [
            "Pump",
            "示意圖",
            "C: coolant",
            "image",
            "image2 shows the seals",
            r"\documentclass[12pt]{article} $a$",
            r"\frac{a}{b}",
            "A picture containing liquid, taken at noon.",
            "View of pump.png",
            "Compare to drawing.v2.JPEG",
            "See Valve.PNG in inlet.gif",
            "Caption\nphoto.png",
            "See pump.jpeg for details",
            "Aufnahme (Garten.tiff)",
            "file formats",
            "data: sales of 2025",
            "4.5 °C",
            "Pump on 2026-03-04, see version 1.05.png",
            "Seen at 10.55.08 in gauge.png",
            "Screen clipping of the portal",
            "Related image of the pump",
            "CID: dissociation of ions @ 30 eV",
            "Figure 2",
            "Picture 16 shows the seals",
            "Image result for pump, with the gasket circled.",
        ] {
            assert!(written(text), "{text}");
        }
    }
}
