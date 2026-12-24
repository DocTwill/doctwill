//! DocTwill for a web page. The page gives the bytes of a file and gets its Markdown, its passages with
//! their places in the file, its JSON, and the short reading of `--explain`. Nothing here opens a file or a connection.
//!
//! `doctwill.js` calls the functions of [`door`]. [`read`] is the same for Rust.
mod cite;
mod door;
mod macros;

pub use cite::cite;
use doctwill::{Document, Error, Format, Loader, Output, Result, is_workbook};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

/// What the page asks for, and what it has room for. A limit that is not named is that of the library.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Settings {
    pub markdown: bool,
    pub passages: bool,
    /// The whole document as `doctwill FILE --to json` writes it, with the cells of its tables, its
    /// formulas and its workflows. These are read for this alone.
    pub json: bool,
    /// The text of `doctwill FILE --explain`: each passage once, with its place on the line above it, and
    /// what the formulas and macros of a workbook do.
    pub explain: bool,
    /// The most characters of a passage. `explain` has a size of its own.
    pub max_chars: usize,
    /// The encoding of a text file, where its own signs mislead.
    pub encoding: Option<String>,
    pub max_input_bytes: Option<usize>,
    pub max_archive_bytes: Option<usize>,
    pub max_output_bytes: Option<usize>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            markdown: true,
            passages: true,
            json: false,
            explain: false,
            max_chars: 1200,
            encoding: None,
            max_input_bytes: None,
            max_archive_bytes: None,
            max_output_bytes: None,
        }
    }
}

/// What comes of a file. Passages and JSON are JSON text.
#[derive(Debug, Default)]
pub struct Answer {
    pub markdown: String,
    pub passages: String,
    pub json: String,
    pub explain: String,
    /// The format, the hash of the file and the warnings of its reader, as JSON.
    pub facts: String,
}

/// A passage as the page gets it. `text` is what to show and to cite, `index_text` what to embed.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    /// Where it stands, in words: `report.pdf, pages 3-4`.
    cite: String,
    /// What it is, for a workbook: `data`, `program` or `prose`.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    headings: Vec<String>,
    text: String,
    index_text: String,
    /// The same place as data: one entry for each part of the passage.
    evidence: Vec<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Facts<'a> {
    format: Format,
    sha256: &'a str,
    warnings: &'a [String],
}

/// Read one file. Its content decides how, and its name where the content has no mark of its own.
pub fn read(name: &str, mut data: Vec<u8>, settings: &Settings) -> Result<Answer> {
    let mut loader = Loader::default();
    loader.services.encoding = settings.encoding.clone();
    let limits = &mut loader.options.limits;
    for (own, wanted) in [
        (&mut limits.max_input_bytes, settings.max_input_bytes),
        (&mut limits.max_archive_bytes, settings.max_archive_bytes),
        (&mut limits.max_output_bytes, settings.max_output_bytes),
    ] {
        *own = wanted.unwrap_or(*own);
    }
    let limits = *limits;
    if data.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    if settings.passages && settings.max_chars == 0 {
        return Err(Error::Option("maxChars must be positive".into()));
    }
    let mut answer = Answer::default();
    let mut warnings = Vec::new();
    if settings.explain {
        let more = settings.markdown || settings.passages || settings.json;
        let copy = if more { data.clone() } else { Vec::new() };
        let told = loader.explain_bytes(name, data)?;
        answer.explain = told.text;
        if !more {
            answer.facts = facts(&told.document, warnings)?;
            return Ok(answer);
        }
        warnings = told.document.warnings;
        data = copy;
    }
    // The passages of a workbook have a reader of their own, which explains formulas and macros.
    let own = settings.passages
        && doctwill::route(Path::new(name), &data).is_ok_and(|route| is_workbook(route.format));
    if own {
        let alone = !settings.markdown && !settings.json;
        let copy = if alone { Vec::new() } else { data.clone() };
        let mut reader = loader.clone();
        reader.options.include_formulas = true;
        reader.options.include_workflows = true;
        // No text has more characters than bytes.
        let measure = |text: &str| text.chars().count();
        let book = reader.workbook(name, data, settings.max_chars, &measure)?;
        let packets = book.packets.into_iter().map(|packet| Shown {
            cite: cite(name, &packet.evidence),
            kind: Some(packet.category),
            headings: packet.context,
            index_text: packet.index.unwrap_or_else(|| packet.text.clone()),
            text: packet.text,
            evidence: packet.evidence,
        });
        let macros = macros::passages(name, &book.document, settings.max_chars);
        answer.passages = text(&packets.chain(macros).collect::<Vec<_>>())?;
        for warning in book.lost {
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        if alone {
            answer.facts = facts(&book.document, warnings)?;
            return Ok(answer);
        }
        return whole(loader, name, copy, settings, answer, warnings);
    }
    whole(loader, name, data, settings, answer, warnings)
}

/// Everything that comes of the whole document.
fn whole(
    mut loader: Loader,
    name: &str,
    data: Vec<u8>,
    settings: &Settings,
    mut answer: Answer,
    warnings: Vec<String>,
) -> Result<Answer> {
    let options = &mut loader.options;
    options.include_table_cells = settings.json;
    options.include_formulas = settings.json;
    // The macros of an XLS file have passages, too.
    options.include_workflows = settings.json || settings.passages && answer.passages.is_empty();
    let most = options.limits.max_output_bytes;
    let doc = loader.load_bytes(name, data)?;
    if settings.passages && answer.passages.is_empty() {
        answer.passages = doctwill::reading("the passages", || {
            let size = settings.max_chars;
            let passages = doctwill::passages(&doc, size, size.saturating_mul(2), 0)?;
            let shown = passages.into_iter().map(|passage| {
                let evidence: Vec<_> = passage.sources.iter().map(|place| json!(place)).collect();
                Shown {
                    cite: cite(name, &evidence),
                    kind: None,
                    headings: passage
                        .headings
                        .iter()
                        .map(|&title| title.to_owned())
                        .collect(),
                    text: passage.text,
                    index_text: passage.index_text,
                    evidence,
                }
            });
            let macros = macros::passages(name, &doc, size);
            text(&shown.chain(macros).collect::<Vec<_>>())
        })?;
    }
    if settings.json {
        answer.json = doctwill::reading("the JSON", || doctwill::render(&doc, Output::Json, most))?;
    }
    answer.facts = facts(&doc, warnings)?;
    if settings.markdown {
        answer.markdown = doc.content;
    }
    Ok(answer)
}

/// The warnings are those of the reader, after what the passages of a workbook lack.
fn facts(doc: &Document, mut warnings: Vec<String>) -> Result<String> {
    for warning in &doc.warnings {
        if !warnings.contains(warning) {
            warnings.push(warning.clone());
        }
    }
    text(&Facts {
        format: doc.metadata.format,
        sha256: &doc.metadata.sha256,
        warnings: &warnings,
    })
}

fn text(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|error| Error::Invalid(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csv(settings: &Settings) -> Answer {
        read("parts.csv", b"Part,On hand\nP-100,12\n".to_vec(), settings).unwrap()
    }

    #[test]
    fn a_page_gets_what_it_asks_for() {
        let all = csv(&Settings {
            json: true,
            ..Settings::default()
        });
        assert!(all.markdown.contains("| P-100 | 12 |"), "{}", all.markdown);
        let passages: serde_json::Value = serde_json::from_str(&all.passages).unwrap();
        assert_eq!(passages[0]["cite"], "parts.csv, rows 1-2");
        assert!(passages[0]["text"].as_str().unwrap().contains("P-100"));
        let json: serde_json::Value = serde_json::from_str(&all.json).unwrap();
        assert_eq!(json["metadata"]["format"], "csv");
        let facts: serde_json::Value = serde_json::from_str(&all.facts).unwrap();
        assert_eq!(
            (&facts["format"], &facts["warnings"]),
            (&"csv".into(), &json!([]))
        );

        let words = csv(&Settings {
            passages: false,
            ..Settings::default()
        });
        assert_eq!(
            (&words.markdown, words.passages.as_str()),
            (&all.markdown, "")
        );
        assert_eq!((words.json.as_str(), words.explain.as_str()), ("", ""));
    }

    #[test]
    fn the_short_reading_is_that_of_the_command() {
        let file = include_bytes!("../tests/files/plant.xlsm").to_vec();
        let only = Settings {
            markdown: false,
            passages: false,
            explain: true,
            ..Settings::default()
        };
        let short = read("plant.xlsm", file.clone(), &only).unwrap();
        let command = Loader::default().explain_bytes("plant.xlsm", file.clone());
        assert_eq!(short.explain, command.unwrap().text);
        let line = "plant.xlsm, macro Purchasing.CreateOrder, lines 1-9";
        assert!(short.explain.contains(line), "{}", short.explain);
        assert_eq!((short.markdown, short.passages), Default::default());
        assert!(
            short.facts.contains("\"format\":\"xlsm\""),
            "{}",
            short.facts
        );

        let all = Settings {
            json: true,
            explain: true,
            ..Settings::default()
        };
        let beside = read("plant.xlsm", file.clone(), &all).unwrap();
        let without = Settings {
            explain: false,
            ..all
        };
        let without = read("plant.xlsm", file, &without).unwrap();
        assert_eq!(beside.explain, short.explain);
        assert_eq!(
            (beside.markdown, beside.passages, beside.json, beside.facts),
            (
                without.markdown,
                without.passages,
                without.json,
                without.facts
            )
        );
    }

    #[test]
    fn a_workbook_says_what_its_formulas_and_macros_do() {
        let file = include_bytes!("../tests/files/plant.xlsm");
        let answer = read("plant.xlsm", file.to_vec(), &Settings::default()).unwrap();
        let passages: Vec<serde_json::Value> = serde_json::from_str(&answer.passages).unwrap();
        let places: Vec<_> = passages
            .iter()
            .map(|p| p["cite"].as_str().unwrap())
            .collect();
        let wanted = [
            "plant.xlsm, sheets Stock, Order",
            "plant.xlsm, Stock, A4:F7",
            "plant.xlsm, Order, A3:B4",
            "plant.xlsm, Stock, F4:F7",
            "plant.xlsm, macro Purchasing.CreateOrder, lines 1-9",
            "plant.xlsm, macro Purchasing.AddLine, lines 11-16",
        ];
        assert_eq!(places, wanted);
        let button = passages[4]["text"].as_str().unwrap();
        assert!(
            button.contains("Starts when you click the button “Create order” at H3"),
            "{button}"
        );
        assert!(answer.markdown.contains("| P-100 | Shaft seal 40 mm |"));
    }

    #[test]
    fn passages_of_any_size_come_to_an_end_and_keep_to_it() {
        let file = include_bytes!("../tests/files/plant.xlsm");
        for (name, data) in [
            ("plant.xlsm", &file[..]),
            ("a.md", b"# Pumps\n\nTwo of them.\n"),
        ] {
            for max_chars in [0, 1, 3, 10, 40, 200] {
                let settings = Settings {
                    max_chars,
                    ..Settings::default()
                };
                let read = read(name, data.to_vec(), &settings);
                if max_chars == 0 {
                    assert!(matches!(read, Err(Error::Option(_))));
                    continue;
                }
                let passages: Vec<Value> = serde_json::from_str(&read.unwrap().passages).unwrap();
                assert!(!passages.is_empty(), "{name} {max_chars}");
                let long = |p: &Value| p["text"].as_str().unwrap().chars().count();
                assert!(
                    passages.iter().all(|p| long(p) <= max_chars),
                    "{name} {max_chars}"
                );
            }
        }
    }

    #[test]
    fn a_file_above_the_limit_is_refused() {
        let settings = Settings {
            max_input_bytes: Some(4),
            ..Settings::default()
        };
        let refused = read("a.txt", b"words".to_vec(), &settings);
        assert!(matches!(refused, Err(Error::Limit("max_input_bytes", 4))));
    }
}
