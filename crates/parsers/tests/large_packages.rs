//! A package can be large for its pictures, and nobody asks for these. The file is not copied while its
//! text is read, however many of its parts change on the way.
use doctwill_core::Options;
use doctwill_parsers::Services;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    io::{Cursor, Write},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// Counts the pieces of memory that could hold a file of the test.
struct Counting;

const LARGE: usize = 6 << 20;
static PIECES: AtomicUsize = AtomicUsize::new(0);

fn count(size: usize) {
    PIECES.fetch_add(usize::from(size >= LARGE), Relaxed);
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(at, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

const OPEN: &str = "http://schemas.openxmlformats.org/";
const OFFICE: &str = "application/vnd.openxmlformats-officedocument.";

/// A picture of random bytes, as one that is packed already looks to the package.
fn picture() -> Vec<u8> {
    let mut seed = 7u64;
    let noise = (0..LARGE).map(|_| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u8
    });
    b"\x89PNG\r\n\x1a\n".iter().copied().chain(noise).collect()
}

/// A package with this main part. Its kind stands in the names, and `parts` come with their types.
fn package(main: &str, kind: &str, parts: &[(&str, &str, String)], links: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut add = |name: &str, body: &[u8], method| {
        let options = SimpleFileOptions::default().compression_method(method);
        zip.start_file(name, options).unwrap();
        zip.write_all(body).unwrap();
    };
    let packed = CompressionMethod::Deflated;
    let mut types = String::new();
    for (name, kind, body) in parts {
        types += &format!("<Override PartName='/{name}' ContentType='{OFFICE}{kind}+xml'/>");
        add(name, body.as_bytes(), packed);
    }
    let types = format!(
        "<Types xmlns='{OPEN}package/2006/content-types'>\
         <Default Extension='rels' ContentType='application/vnd.openxmlformats-package.relationships+xml'/>\
         <Default Extension='png' ContentType='image/png'/>{types}</Types>"
    );
    add("[Content_Types].xml", types.as_bytes(), packed);
    let relations = |links: &str| {
        format!("<Relationships xmlns='{OPEN}package/2006/relationships'>{links}</Relationships>")
    };
    let first = link("a", "officeDocument", main);
    add("_rels/.rels", relations(&first).as_bytes(), packed);
    let (folder, file) = main.rsplit_once('/').unwrap();
    let own = format!("{folder}/_rels/{file}.rels");
    add(&own, relations(links).as_bytes(), packed);
    let image = link("p", "image", "../media/image1.png");
    for (name, _, _) in parts.iter().filter(|(name, ..)| name.contains("/slides/")) {
        let (folder, file) = name.rsplit_once('/').unwrap();
        let own = format!("{folder}/_rels/{file}.rels");
        add(&own, relations(&image).as_bytes(), packed);
    }
    let media = format!("{kind}/media/image1.png");
    add(&media, &picture(), CompressionMethod::Stored);
    zip.finish().unwrap().into_inner()
}

fn link(id: &str, kind: &str, target: &str) -> String {
    format!(
        "<Relationship Id='{id}' Type='{OPEN}officeDocument/2006/relationships/{kind}' Target='{target}'/>"
    )
}

/// A picture, and a table whose cells stand for a part that has to be changed on the way.
fn drawn(namespaces: &str, picture: &str) -> String {
    format!(
        "xmlns:a='{OPEN}drawingml/2006/main' xmlns:r='{OPEN}officeDocument/2006/relationships' {namespaces}>{picture}"
    )
}

fn deck() -> Vec<u8> {
    let slide = |number: usize| {
        let shape = |id: usize, top: usize, words: &str| {
            format!(
                "<p:sp><p:nvSpPr><p:cNvPr id='{id}' name='s'/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>\
                 <a:off x='900' y='{top}'/><a:ext cx='9000' cy='900'/></a:xfrm></p:spPr>\
                 <p:txBody><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></p:txBody></p:sp>"
            )
        };
        // The lower shape comes first, so the part is written anew with the shapes in their order.
        let shapes = shape(5, 9000, "below") + &shape(6, 900, &format!("above {number}"));
        let head = drawn(
            &format!("xmlns:p='{OPEN}presentationml/2006/main'"),
            "<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id='1' name=''/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>",
        );
        let image = "<p:pic><p:nvPicPr><p:cNvPr id='4' name='p' descr='a view'/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>\
                     <p:blipFill><a:blip r:embed='p'/></p:blipFill><p:spPr/></p:pic>";
        format!("<p:sld {head}{shapes}{image}</p:spTree></p:cSld></p:sld>")
    };
    let main = format!(
        "<p:presentation xmlns:p='{OPEN}presentationml/2006/main' xmlns:r='{OPEN}officeDocument/2006/relationships'>\
         <p:sldIdLst><p:sldId id='256' r:id='s1'/><p:sldId id='257' r:id='s2'/></p:sldIdLst>\
         <p:sldSz cx='12192000' cy='6858000'/></p:presentation>"
    );
    let links =
        link("s1", "slide", "slides/slide1.xml") + &link("s2", "slide", "slides/slide2.xml");
    let slides = "presentationml.slide";
    package(
        "ppt/presentation.xml",
        "ppt",
        &[
            (
                "ppt/presentation.xml",
                "presentationml.presentation.main",
                main,
            ),
            ("ppt/slides/slide1.xml", slides, slide(1)),
            ("ppt/slides/slide2.xml", slides, slide(2)),
        ],
        &links,
    )
}

fn document() -> Vec<u8> {
    let namespaces = format!(
        "xmlns:w='{OPEN}wordprocessingml/2006/main' xmlns:wp='{OPEN}drawingml/2006/wordprocessingDrawing' \
         xmlns:pic='{OPEN}drawingml/2006/picture'"
    );
    let image = format!(
        "<w:body><w:p><w:r><w:t>First words</w:t></w:r></w:p><w:p><w:r><w:rPr><w:vanish/></w:rPr>\
         <w:t>nobody sees this</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:inline><wp:docPr id='1' name='p' descr='a view'/>\
         <a:graphic><a:graphicData uri='{OPEN}drawingml/2006/picture'><pic:pic><pic:blipFill><a:blip r:embed='p'/>\
         </pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"
    );
    let main = format!("<w:document {}", drawn(&namespaces, &image));
    let kind = "wordprocessingml.document.main";
    package(
        "word/document.xml",
        "word",
        &[("word/document.xml", kind, main)],
        &link("p", "image", "media/image1.png"),
    )
}

#[test]
fn the_file_is_not_copied_for_its_text() {
    for (name, mut file, words) in [
        ("a.pptx", deck(), ["above 1", "below", "above 2", "a view"]),
        ("a.docx", document(), ["First words", "a view", "", ""]),
    ] {
        assert!(file.len() > LARGE);
        // The file of a caller has no room behind it.
        file.shrink_to_fit();
        let before = PIECES.load(Relaxed);
        let load = Services::default().load(Path::new(name), file, Options::default());
        let copies = PIECES.load(Relaxed) - before;
        let document = load.unwrap();
        let mut rest = document.content.as_str();
        for word in words {
            let at = rest
                .find(word)
                .unwrap_or_else(|| panic!("{word} is not in {name}: {rest}"));
            rest = &rest[at + word.len()..];
        }
        assert!(!document.content.contains("nobody"));
        assert_eq!(document.warnings, Vec::<String>::new());
        assert_eq!(copies, 0, "{name}");
    }
}
