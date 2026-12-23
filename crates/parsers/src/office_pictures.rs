//! Picture descriptions that somebody wrote for a reader.
//!
//! Office describes a picture by itself when the author does not, and signs
//! its guess with a sentence. Word used to fill in where the author kept the
//! file. Neither is content of the document.
use office_oxide::ir::Element;
use std::collections::HashSet;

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
    // Office assigns image1, image2, ... to media in a package.
    if let Some(number) = text.strip_prefix("image")
        && !number.is_empty()
        && number.bytes().all(|c| c.is_ascii_digit())
    {
        return true;
    }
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
    {
        return false;
    }
    matches!(
        extension.to_ascii_lowercase().as_str(),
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
    )
}

/// A full local path can have spaces. A file URI's scheme ignores case.
fn local_path(description: &str) -> bool {
    let text = description.trim();
    text.starts_with(['/', '\\'])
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
        && !local_path(text)
        && !image_name(text)
        && !picture_itself(text)
        && !tags
        && !SIGNATURES.split(['\n', '|']).any(|s| text.contains(s))
}

#[cfg(test)]
mod tests {
    use super::written;

    #[test]
    fn descriptions_are_not_paths_or_media_names() {
        for text in [
            "",
            "  ",
            r"Z:\folder with spaces\img.png",
            r"\\host\share\logo",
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
        ] {
            assert!(!written(text), "{text}");
        }
        for text in [
            "Pump",
            "示意圖",
            "C: coolant",
            "image",
            "image2 shows the seals",
            "A picture containing liquid, taken at noon.",
            "View of pump.png",
            "Compare to drawing.v2.JPEG",
            "See Valve.PNG in inlet.gif",
            "Caption\nphoto.png",
            "See pump.jpeg for details",
            "Aufnahme (Garten.tiff)",
            "https://example.org/plant.jpg",
            "file formats",
            "data: sales of 2025",
            "4.5 °C",
        ] {
            assert!(written(text), "{text}");
        }
    }
}
