//! Optional OCR boundary. The parser owns routing and accounting.
#[path = "ahead.rs"]
mod ahead;
#[path = "doubts.rs"]
mod doubts;
#[path = "figures.rs"]
mod figures;
#[path = "reading.rs"]
pub(crate) mod reading;
#[path = "together.rs"]
pub(crate) mod together;
use crate::{
    digest::Digest,
    programs::ChildExt,
    workbook::{Count, Measure, XlsFormulas},
};
use bytes::Bytes;
use doctwill_core::{
    Builder, ChartValue, Document, Doubt, Error, Link, Options, ReadStatus, Reading, Result,
    Source, TickBox, callback, invalid, silent::clear_in,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug, Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Answer {
    pub text: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub refused: bool,
    /// From 0 to 100, where the recognizer gives one.
    pub confidence: Option<f64>,
    /// The answer stopped at the provider's limit on output.
    pub cut: bool,
    /// The model that answered, as the provider names it.
    pub model: Option<String>,
    /// The recognizer has looked and says that there is no text: an answer, not a failure.
    #[serde(deserialize_with = "lenient")]
    pub empty: bool,
    /// What it says about the picture beside its text, as [`doctwill_core::Found`] explains. An answer that
    /// calls itself `partly` or `poor` in `legibility` is asked for a second time, in another size.
    #[serde(deserialize_with = "lenient")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub legibility: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub unsure: Vec<Doubt>,
    #[serde(deserialize_with = "lenient")]
    pub values: Vec<ChartValue>,
    #[serde(deserialize_with = "lenient")]
    pub links: Vec<Link>,
    #[serde(deserialize_with = "lenient")]
    pub boxes: Vec<TickBox>,
}

/// A recognizer of a caller can use one of these names for something else. That is no reason to lose
/// the text.
fn lenient<'de, D: serde::Deserializer<'de>, T: DeserializeOwned + Default>(
    value: D,
) -> std::result::Result<T, D::Error> {
    let value = serde_json::Value::deserialize(value)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

pub trait Recognizer: Send + Sync {
    /// Stable, non-secret model and settings identity. None disables persistent caching.
    fn identity(&self) -> Option<String>;
    /// `picture` is PNG, or JPEG where the provider's limit on bytes forces it.
    fn recognize(&self, picture: &[u8], neighbors: &[Vec<u8>]) -> Result<Answer>;
    /// The limits its pictures keep: a name in [`crate::picture::PROFILES`].
    fn profile(&self) -> &str {
        "default"
    }
    /// The provider and model, as each reading names them.
    fn reader(&self) -> (String, String) {
        ("custom".into(), self.identity().unwrap_or_default())
    }
    /// Whether answers are Markdown, or plain lines that only look like it.
    fn markdown(&self) -> bool {
        true
    }
    /// How many pictures may be under way at the same time. With one, each picture is asked for when
    /// the reader comes to its place. With more, a file is first gone through for all of its pictures,
    /// and they are asked for together.
    fn at_once(&self) -> usize {
        1
    }
    /// Called with the path of a file before its pictures are asked for: once for all that go together, or for
    /// each one where they go one after the other. `again` says that pictures of this file were asked for before.
    /// An error ends the read, and nothing is sent.
    fn before_sending(
        &self,
        _file: &str,
        _pictures: &[PictureRequest],
        _again: bool,
    ) -> Result<()> {
        Ok(())
    }
    /// The answers for all pictures of a file, in their order. At most `at_once` are under way at the
    /// same time, and the next one starts as soon as one has its answer. A failure belongs to its
    /// picture. Only a wrong setting ends the rest: None for a picture that was not asked for.
    fn recognize_many(&self, pictures: &[PictureRequest]) -> Vec<Option<Result<Answer>>> {
        together::each(self, pictures)
    }
}
/// One picture for [`Recognizer::recognize_many`].
#[derive(Clone, Copy, Debug)]
pub struct PictureRequest<'a> {
    /// PNG, or JPEG where the provider's limit on bytes forces it.
    pub picture: &'a [u8],
    /// The pages beside a page, as context.
    pub neighbors: &'a [Vec<u8>],
}
pub struct Tesseract {
    /// Tesseract language codes joined with +. Defaults to eng.
    pub languages: String,
    /// Time allowed for a local recognition request including retries. Default 60 seconds.
    pub timeout: Duration,
}
impl Default for Tesseract {
    fn default() -> Self {
        Self {
            languages: "eng".into(),
            timeout: Duration::from_secs(60),
        }
    }
}
impl Recognizer for Tesseract {
    fn identity(&self) -> Option<String> {
        Some(format!("tesseract:confidence-v3:{}", self.languages))
    }
    fn profile(&self) -> &str {
        // The languages that are written in neither Latin, Greek nor Cyrillic letters, by the first
        // part of the name of their data. A model for a whole script says `script`.
        const CJK: [&str; 3] = ["chi", "jpn", "kor"];
        const OTHER: &str = "amh ara asm ben bod chr div dzo fas guj heb hin hye iku kan kat khm \
            lao mal mar mya nep ori pan pus san script sin snd syr tam tel tha tir uig urd yid";
        let any = |list: &[&str]| {
            let mut own = self.languages.split('+');
            own.any(|code| list.contains(&code.split(['_', '/']).next().unwrap_or_default()))
        };
        if any(&CJK) {
            "tesseract-cjk"
        } else if any(&OTHER.split_ascii_whitespace().collect::<Vec<_>>()) {
            "tesseract-other"
        } else {
            "tesseract"
        }
    }
    fn reader(&self) -> (String, String) {
        ("tesseract".into(), self.languages.clone())
    }
    fn markdown(&self) -> bool {
        false
    }
    fn recognize(&self, png: &[u8], _: &[Vec<u8>]) -> Result<Answer> {
        let tmp = tempfile::tempdir()?;
        let image = tmp.path().join("input.png");
        fs::write(&image, png)?;
        let start = Instant::now();
        let first = Self::pass(
            &image,
            &tmp.path().join("text"),
            &self.languages,
            self.timeout,
            false,
        )?;
        if first.confidence.is_none_or(|v| v >= MIN_CONFIDENCE) {
            return Ok(first);
        }
        // Latin recognition can turn Chinese glyphs into Latin fragments.
        // Retry only a result that would otherwise be withheld, under the
        // original deadline. Never replace a usable multilingual reading.
        if let Some((primary, _)) = self.languages.split_once('+')
            && matches!(primary, "chi_tra" | "chi_sim" | "jpn" | "kor")
            && let Some(remaining) = self.timeout.checked_sub(start.elapsed())
            && let Ok(retry) =
                Self::pass(&image, &tmp.path().join("retry"), primary, remaining, false)
            && retry.confidence.is_some_and(|v| v >= MIN_CONFIDENCE)
            && retry
                .text
                .chars()
                .filter(|c| matches!(c,'一'..='鿿'|'ぁ'..='ヿ'|'가'..='힣'))
                .take(8)
                .count()
                == 8
        {
            return Ok(retry);
        }
        // Automatic page segmentation with orientation and script
        // detection is an optional final local pass. Missing osd data or
        // a timeout leaves the original low-confidence result for review.
        if let Some(remaining) = self.timeout.checked_sub(start.elapsed())
            && let Ok(rotated) = Self::pass(
                &image,
                &tmp.path().join("oriented"),
                &self.languages,
                remaining,
                true,
            )
            && rotated
                .confidence
                .is_some_and(|score| score >= MIN_CONFIDENCE)
            && !rotated.text.is_empty()
        {
            return Ok(rotated);
        }
        Ok(first)
    }
}
const MIN_CONFIDENCE: f64 = 55.0;

/// The language Tesseract could not load, from its own message.
fn missing_language<'a>(message: &str, languages: &'a str) -> Option<&'a str> {
    let failed = message
        .lines()
        .find(|l| l.contains("Failed loading language"))?;
    languages
        .split('+')
        .find(|lang| failed.contains(&format!("'{lang}'")))
        .or_else(|| languages.split('+').next())
}
impl Tesseract {
    fn pass(
        image: &Path,
        base: &Path,
        languages: &str,
        timeout: Duration,
        orient: bool,
    ) -> Result<Answer> {
        let mut command = Command::new("tesseract");
        // Pages and files are read side by side, each by its own Tesseract: threads inside each
        // one would only fight over the same cores. One each, unless the caller sets the limit.
        if std::env::var_os("OMP_THREAD_LIMIT").is_none() {
            command.env("OMP_THREAD_LIMIT", "1");
        }
        command.arg(image).arg(base).arg("-l").arg(languages);
        if orient {
            command.args(["--psm", "1"]);
        }
        // A file, not a pipe: a full pipe would stop Tesseract until the timeout.
        let log = base.with_extension("log");
        let mut child = match command
            .args(["-c", "tessedit_create_txt=1", "-c", "tessedit_create_tsv=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(&log)?)
            .spawn()
        {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::Option(
                    "Tesseract is not installed: install it (apt install tesseract-ocr, \
                     brew install tesseract) or put the tesseract program on the PATH."
                        .into(),
                ));
            }
            Err(error) => return Err(error.into()),
        };
        let started = Instant::now();
        let status = loop {
            let left = timeout.saturating_sub(started.elapsed());
            let status = child.wait_timeout(left.min(Duration::from_millis(100)))?;
            if status.is_some()
                || started.elapsed() >= timeout
                || doctwill_core::cancel::check().is_err()
            {
                break status;
            }
        };
        // A language that fails to load is named even when the others read.
        if status.is_some() {
            let message = fs::read(&log).unwrap_or_default();
            let message = String::from_utf8_lossy(&message[..message.len().min(65_536)]);
            if let Some(missing) = missing_language(&message, languages) {
                return Err(Error::Option(format!(
                    "Tesseract has no language data for {missing}: install it (for example \
                     apt install tesseract-ocr-{}) or set TESSDATA_PREFIX to a folder that \
                     holds {missing}.traineddata.",
                    missing.replace('_', "-")
                )));
            }
        }
        match status {
            Some(status) if status.success() => Ok(Answer {
                confidence: word_confidence(&fs::read_to_string(base.with_extension("tsv"))?),
                text: fs::read_to_string(base.with_extension("txt"))?
                    .trim()
                    .to_owned(),
                ..Answer::default()
            }),
            Some(_) => Err(invalid(
                "Tesseract could not read the image or language data",
            )),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                Err(invalid("Tesseract timeout"))
            }
        }
    }
}

/// Which pictures OCR reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// Pages without usable text, and pictures that may carry text.
    #[default]
    Auto,
    /// Only pages without usable text.
    Pages,
    /// Only pictures, never a page as a whole.
    Pictures,
    /// Every page as a whole and every picture.
    All,
}

impl std::str::FromStr for Scope {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "auto" => Ok(Scope::Auto),
            "pages" => Ok(Scope::Pages),
            "pictures" => Ok(Scope::Pictures),
            "all" => Ok(Scope::All),
            _ => Err(Error::Option(format!(
                "scope must be auto, pages, pictures or all, not {s}"
            ))),
        }
    }
}

/// Optional loader services. OCR, video readings and persistent caching default to off.
#[derive(Clone, Default)]
pub struct Services {
    /// Recognizer for selected pages and pictures. It receives the image bytes.
    pub ocr: Option<Arc<dyn Recognizer>>,
    /// What the caller has read in pictures, by their ids in [`Document::images`]. Each text stands
    /// where its picture does, like the answer of a recognizer, and nobody else is asked for it.
    pub readings: Option<Arc<HashMap<String, Answer>>>,
    /// Optional reader for embedded recordings. Credentials alone do not enable it.
    pub video: Option<Arc<dyn crate::VideoReader>>,
    /// Maximum duration sent per document. Defaults to ten minutes.
    pub max_video_seconds: Option<f64>,
    /// Per-document ceiling on model requests and reader starts. Defaults to 32.
    pub max_video_calls: Option<u64>,
    /// Which pictures to read with OCR. Defaults to [Scope::Auto].
    pub scope: Scope,
    /// Private directory for document and OCR cache files. Entries can contain text and images.
    pub cache_dir: Option<PathBuf>,
    /// Neighboring PDF pages to render on each side of a page sent to OCR, from 0 to 4.
    /// Defaults to zero. A recognizer can ignore this context.
    pub context_pages: usize,
    /// Maximum age of a cached result. No expiry by default.
    pub cache_ttl: Option<Duration>,
    /// Override the encoding of text input. Row and record streams require UTF-8.
    pub encoding: Option<String>,
    /// What the file is called before its pictures are sent, if not by the path that it is read under.
    #[doc(hidden)]
    pub shown: Option<Arc<str>>,
}
pub(crate) use doctwill_core::sha256 as digest;

/// A document in the cache, with the texts that its own JSON leaves out.
#[derive(Serialize, Deserialize)]
struct Kept<D> {
    doc: D,
    #[serde(default)]
    programs: doctwill_core::Programs,
    unescaped: std::collections::BTreeMap<usize, String>,
    #[serde(default)]
    pictures: Option<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    floating_tables: Vec<usize>,
}

impl Services {
    /// For a second reader that has already failed to open a workbook or deck.
    #[doc(hidden)]
    pub fn recover_package(
        input: &[u8],
        format: doctwill_core::Format,
        limits: doctwill_core::Limits,
    ) -> Result<Option<(Vec<u8>, String)>> {
        doctwill_core::reading("package recovery", || {
            // The typed reader has already failed on the original.
            if let Some(repair) = crate::xls_transfer::workbook(input, format, limits)? {
                return Ok(Some((repair.copy.into(), repair.notice.to_owned())));
            }
            Ok(crate::office::salvage::recover(input, format, limits)?
                .map(|(bytes, message)| (bytes.into(), message)))
        })
    }

    pub(crate) fn cache(&self, kind: &str, id: impl Serialize) -> Option<PathBuf> {
        let directory = self.cache_dir.as_ref()?;
        let ocr = match &self.ocr {
            Some(provider) => Some(callback(|| provider.identity())?),
            None => None,
        };
        let video = match &self.video {
            // A cap changes admission but never the content of a paid
            // answer. Earlier documents could contain readings of disabled
            // tracks. Clip cache keys already use the exact submitted bytes.
            Some(reader) => Some((
                if kind == "documents" {
                    "visible-media-v2"
                } else {
                    "visible-media-v1"
                },
                callback(|| reader.identity())?,
                self.max_video_seconds,
            )),
            None => None,
        };
        let key = serde_json::to_vec(&(
            env!("CARGO_PKG_VERSION"),
            "v7",
            kind,
            ocr,
            video,
            self.context_pages,
            id,
        ))
        .ok()?;
        let dir = if kind == "documents" {
            directory.clone()
        } else {
            directory.join(kind)
        };
        Some(dir.join(format!("{}.json", digest(&key))))
    }

    pub(crate) fn read<T: DeserializeOwned>(&self, path: &Option<PathBuf>) -> Option<T> {
        let file = fs::File::open(path.as_ref()?).ok()?;
        if let Some(ttl) = self.cache_ttl
            && file.metadata().ok()?.modified().ok()?.elapsed().ok()? >= ttl
        {
            return None;
        }
        serde_json::from_reader(BufReader::new(file)).ok()
    }
    pub(crate) fn write<T: Serialize>(path: Option<PathBuf>, data: &T) -> std::io::Result<()> {
        let Some(path) = path else { return Ok(()) };
        let parent = path.parent().expect("cache file in a directory");
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        {
            let mut buffer = std::io::BufWriter::new(&mut tmp);
            serde_json::to_writer(&mut buffer, data)?;
            buffer.flush()?;
        }
        tmp.persist(path)?;
        Ok(())
    }
    pub fn load(&self, path: &Path, bytes: Vec<u8>, options: Options) -> Result<Document> {
        self.load_with_package(path, bytes, options)
            .map(|(doc, _)| doc)
    }

    /// The document before its digest. Until then the metadata holds an empty one, and
    /// [`Digest::finish`] gives it.
    #[doc(hidden)]
    pub fn begin(
        &self,
        path: &Path,
        bytes: impl Into<Bytes>,
        options: Options,
        asks: bool,
    ) -> Result<(Document, Option<Digest>)> {
        let read = self.read_file(path, bytes.into(), options, asks)?;
        Ok((read.doc, read.digest))
    }

    /// A separate ingestion view, never stored under the full document's cache key.
    #[doc(hidden)]
    pub fn powerbi_passages(
        &self,
        path: &Path,
        bytes: &[u8],
        options: Options,
    ) -> Result<Document> {
        doctwill_core::reading("Power BI passages", || {
            let mut out = Builder::new(path, doctwill_core::Format::Pbix, bytes, options.limits)?;
            super::powerbi::parse(&mut out, bytes, options.location_markers, true)?;
            super::without_text::file(&mut out);
            clear(&mut out, &mut [], 0);
            Ok(out.doc)
        })
    }

    /// Return the recovered package as well when a layout reader needs a second pass.
    #[doc(hidden)]
    pub fn load_with_package(
        &self,
        path: &Path,
        bytes: Vec<u8>,
        options: Options,
    ) -> Result<(Document, Option<Vec<u8>>)> {
        let read = self.read_file(path, bytes.into(), options, true)?.settled();
        Ok((read.doc, read.package))
    }

    /// `asks` says whether the caller is going to ask for the digest.
    fn read_file(&self, path: &Path, bytes: Bytes, options: Options, asks: bool) -> Result<Read> {
        if bytes.len() > options.limits.max_input_bytes {
            return Err(Error::Limit(
                "max_input_bytes",
                options.limits.max_input_bytes,
            ));
        }
        if self.context_pages > 4 {
            return Err(Error::Option("context_pages cannot exceed 4".into()));
        }
        let (route, package) = crate::route::input(path, &bytes, options.limits)?;
        // Guard the whole read, outside Office's retry of a damaged ZIP.
        // A panic must unwind past that retry before becoming an error.
        doctwill_core::reading(crate::route::label(route.format), || {
            let how = ReadMode {
                asks,
                ..Default::default()
            };
            self.load_as(path, bytes, options, route, package, how)
        })
    }

    /// Reads a file for an index: what `load_with_package` gives, and the notes of a deck or an XLS
    /// workbook, as far as their slides and cells show. The notes never enter the document.
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn noted(
        &self,
        path: &Path,
        bytes: Bytes,
        options: Options,
        notes: bool,
    ) -> Result<(Document, Option<Vec<u8>>, Vec<(Beside, String)>)> {
        let (doc, package, notes, _) = self.indexed(path, bytes, options, notes, false)?;
        Ok((doc, package, notes))
    }

    /// Like noted, with the option to keep the formula inventory for the
    /// calculation reader alone. A recording still needs the public metadata.
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn indexed(
        &self,
        path: &Path,
        bytes: Bytes,
        options: Options,
        notes: bool,
        direct: bool,
    ) -> Result<(
        Document,
        Option<Vec<u8>>,
        Vec<(Beside, String)>,
        Option<Box<XlsFormulas>>,
    )> {
        if bytes.len() > options.limits.max_input_bytes {
            return Err(Error::Limit(
                "max_input_bytes",
                options.limits.max_input_bytes,
            ));
        }
        if self.context_pages > 4 {
            return Err(Error::Option("context_pages cannot exceed 4".into()));
        }
        let (route, package) = crate::route::input(path, &bytes, options.limits)?;
        let notes = notes && Beside::format(route.format);
        let read = doctwill_core::reading(crate::route::label(route.format), || {
            let xls = direct
                && options.include_formulas
                && route.format == doctwill_core::Format::Xls
                && self.video.is_none();
            let how = ReadMode {
                notes,
                asks: true,
                passages: true,
                xls,
            };
            self.load_as(path, bytes, options, route, package, how)
        });
        let read = read?.settled();
        Ok((read.doc, read.package, read.notes, read.xls))
    }

    fn load_as(
        &self,
        path: &Path,
        bytes: Bytes,
        options: Options,
        route: crate::Route,
        package: Option<Vec<u8>>,
        ReadMode {
            notes,
            asks,
            passages,
            xls,
        }: ReadMode,
    ) -> Result<Read> {
        // The cache finds a document by the digest of its file.
        let later = self.cache_dir.is_none().then_some(asks);
        // The original container is the source of the digest and size.
        let (mut out, bytes, digest) = begun(path, route.format, bytes, options, later)?;
        let bytes = workbook_input(&mut out, bytes, package);
        if let Some(notice) = route.notice {
            out.warn(notice);
        }
        out.table_style = options.table_style;
        out.include_table_cells = options.include_table_cells;
        out.plain_cells = passages;
        // The operator's external converter can change independently of DocTwill, and the cache
        // keeps no notes, and no text without the links of its cells.
        let key = if notes
            || self.readings.is_some()
            || passages
            || (out.doc.metadata.format == doctwill_core::Format::Dwg
                && super::legacy_cad::pre_r10(&bytes))
        {
            None
        } else {
            let space = match out.doc.metadata.format {
                doctwill_core::Format::Xls => "documents-with-xls-formulas",
                doctwill_core::Format::Xlsx
                | doctwill_core::Format::Xlsm
                | doctwill_core::Format::Gnumeric
                | doctwill_core::Format::Slk
                | doctwill_core::Format::Dif => "documents-with-counts",
                _ => "documents",
            };
            self.cache(space, (&out.doc.metadata, options, &self.encoding))
        };
        if let Some(Kept {
            mut doc,
            programs,
            unescaped,
            pictures,
            floating_tables,
        }) = self.read::<Kept<Document>>(&key)
            && doc.metadata.sha256 == out.doc.metadata.sha256
            && doc.metadata.filename == out.doc.metadata.filename
            && doc.content.len() <= options.limits.max_output_bytes
            && doc.blocks.len() <= options.limits.max_blocks
            && doc.blocks.iter().all(|b| doc.block_text(b).is_some())
        {
            let fields = &mut doc.metadata.fields;
            if let Some(usage) = fields.remove("token_usage") {
                fields.insert("token_usage_cached".into(), usage);
            }
            if let Some(stats) = fields.get_mut("video") {
                stats["seconds_cached"] = stats["seconds"].take();
                stats["bytes_cached"] = stats["bytes"].take();
                for k in ["calls", "requests", "seconds", "bytes"] {
                    stats[k] = json!(0);
                }
            }
            fields.insert("cache_hit".into(), json!(true));
            doc.programs = programs;
            doc.unescaped = unescaped;
            doc.pictures = pictures;
            doc.floating_tables = floating_tables;
            return Ok(Read {
                doc,
                package: None,
                notes: Vec::new(),
                xls: None,
                digest,
            });
        }
        let mut session = self.parsed(&mut out, bytes, path, |services| {
            let mut session = Session::new(services, options);
            session.notes = notes.then(Vec::new);
            session.xls = xls.then(Box::default);
            session
        })?;
        session.report(&mut out);
        let mut notes = session.notes.take().unwrap_or_default();
        let mut xls = session.xls.take();
        let removed = xls.as_deref_mut().map_or(0, XlsFormulas::clear);
        clear(&mut out, &mut notes, removed);
        let unescaped = std::mem::take(&mut out.doc.unescaped);
        let pictures = std::mem::take(&mut out.doc.pictures);
        let floating_tables = std::mem::take(&mut out.doc.floating_tables);
        let doc = &out.doc;
        let kept = Kept {
            programs: doc.programs,
            doc,
            unescaped,
            pictures,
            floating_tables,
        };
        let failed = !session.incomplete && Self::write(key, &kept).is_err();
        (out.doc.unescaped, out.doc.pictures, out.doc.floating_tables) =
            (kept.unescaped, kept.pictures, kept.floating_tables);
        if failed {
            out.warn("Document cache write failed".into());
        }
        Ok(Read {
            doc: out.doc,
            package: session.recovered.map(Into::into),
            notes,
            xls,
            digest,
        })
    }

    /// Reads an XLSX or XLSM file for an index. A passage has at most `size` units of `measure`,
    /// which counts no more units than bytes.
    pub fn workbook(
        &self,
        path: &Path,
        bytes: Vec<u8>,
        options: Options,
        size: usize,
        measure: &dyn Fn(&str) -> usize,
    ) -> Result<crate::workbook::Workbook> {
        doctwill_core::reading("workbook", || {
            self.read_workbook(path, bytes, options, size, true, Measure::Own(measure))
        })
    }

    /// `workbook` for a caller that looks only at the passages, which show the formulas beside their
    /// cells: the metadata has no list of them. With `measure` each thread makes its own counter.
    #[doc(hidden)]
    pub fn passages(
        &self,
        path: &Path,
        bytes: Vec<u8>,
        options: Options,
        size: usize,
        measure: &(dyn Fn() -> Box<Count<'static>> + Sync),
    ) -> Result<crate::workbook::Workbook> {
        doctwill_core::reading("workbook", || {
            self.read_workbook(path, bytes, options, size, false, Measure::Each(measure))
        })
    }

    fn read_workbook(
        &self,
        path: &Path,
        bytes: Vec<u8>,
        options: Options,
        size: usize,
        listed: bool,
        measure: Measure<'_>,
    ) -> Result<crate::workbook::Workbook> {
        use doctwill_core::Format;
        // The name of a template, an add-in or a copy does not say what it is, but the content does.
        let format = match Format::detect(path) {
            Ok(format) => format,
            Err(_) => crate::route::input(path, &bytes, options.limits)?.0.format,
        };
        if !crate::route::is_workbook(format) {
            return Err(Error::Unsupported(format!("passages of {format:?}")));
        }
        let (mut out, bytes, digest) = begun(path, format, bytes.into(), options, Some(true))?;
        let bytes = if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
            let (_, package) = crate::route::input(path, &bytes, options.limits)?;
            workbook_input(&mut out, bytes, package)
        } else {
            bytes
        };
        let mut session = self.parsed(&mut out, bytes, path, |services| {
            let mut session = Session::new(services, options);
            session.unlisted = !listed;
            let limit = options.limits.max_output_bytes;
            session.book = Some(crate::workbook::Book::new(limit));
            session
        })?;
        let package = (session.recovered.take()).expect("the workbook reader keeps the package");
        session.report(&mut out);
        let book = session.book.take().expect("the reader keeps the book");
        let mut book = crate::workbook::describe(out.doc, book, &package, size, measure)?;
        settle(&mut book.document, digest);
        Ok(book)
    }
}

/// The last step of every reader: leaves out the signs that no viewer shows.
fn clear(out: &mut Builder, notes: &mut [(Beside, String)], removed: usize) {
    let mut count = out.doc.clear_after(removed);
    for (beside, text) in notes {
        count += clear_in(text);
        if let Beside::Cell(sheet, _) = beside {
            clear_in(sheet);
        }
    }
    if count > 0 {
        super::visibility::left_out(out, "characters", count);
        // They can have been all that the file has.
        super::without_text::file(out);
    }
}

/// Where a note stands that the text of a document leaves out and an index gets.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Beside {
    /// The speaker notes of a slide, by its number from one.
    Slide(usize),
    /// The note on a cell, by the names of its sheet and of itself.
    Cell(String, String),
}

impl Beside {
    /// Whether `Services::noted` gives notes of this format.
    pub fn format(format: doctwill_core::Format) -> bool {
        use doctwill_core::Format;
        matches!(
            format,
            Format::Pptx | Format::Ppt | Format::Pps | Format::Xls
        )
    }
}

#[derive(Default)]
struct ReadMode {
    notes: bool,
    /// The caller is sure to ask for the digest.
    asks: bool,
    passages: bool,
    /// The consumer of the formulas is the calculation reader.
    xls: bool,
}

/// A file as it was read, and what a second look at it may need.
struct Read {
    doc: Document,
    xls: Option<Box<XlsFormulas>>,
    package: Option<Vec<u8>>,
    notes: Vec<(Beside, String)>,
    /// Still to come.
    digest: Option<Digest>,
}

impl Read {
    fn settled(mut self) -> Self {
        settle(&mut self.doc, self.digest.take());
        self
    }
}

fn settle(doc: &mut Document, digest: Option<Digest>) {
    if let Some(digest) = digest {
        doc.metadata.sha256 = digest.finish();
    }
}

/// A document without text, and the bytes for its reader. The digest of the file may come `later`: when
/// somebody asks for it, or for a large file of a dear reader as soon as a thread beside it has made it.
/// `later` says whether somebody is sure to ask.
fn begun(
    path: &Path,
    format: doctwill_core::Format,
    bytes: Bytes,
    options: Options,
    later: Option<bool>,
) -> Result<(Builder, Bytes, Option<Digest>)> {
    let mut out = Builder::undigested(path, format, bytes.len(), options.limits)?;
    let beside = crate::office::reads(format) || format == doctwill_core::Format::Pdf;
    let digest = later.and_then(|asks| Digest::begin(&bytes, beside, asks));
    if digest.is_none() {
        out.doc.metadata.sha256 = self::digest(&bytes);
    }
    Ok((out, bytes, digest))
}

/// Charge the verified inner ZIP against the same budget as its parts.
fn workbook_input(out: &mut Builder, bytes: Bytes, package: Option<Vec<u8>>) -> Bytes {
    let Some(package) = package else { return bytes };
    out.limits.max_archive_bytes -= package.len().next_multiple_of(16);
    package.into()
}

#[derive(Default)]
struct Stats {
    calls: u64,
    hits: u64,
    input: u64,
    output: u64,
    refused: u64,
    failed: u64,
    empty: u64,
    needs_review: u64,
    cut: u64,
    no_text: u64,
    repeats: u64,
    /// Pieces that were asked for a second time, because the first answer was not sure.
    twice: u64,
    /// Pictures past `max_entries` readings, not read.
    over: u64,
    /// Pictures that are files of their own, which a document only links to.
    skipped: u64,
    /// Pictures a page shows from an address, which are never downloaded.
    linked: u64,
    /// Pictures whose text the caller gives.
    supplied: u64,
    images: usize,
    bytes: usize,
}

impl Stats {
    /// What the metadata of a document says of its pictures and who read them.
    fn told(&self, who: &str, model: &str) -> serde_json::Value {
        json!({"calls":self.calls,"cached":self.hits,"failed":self.failed,"refused":self.refused,
            "empty":self.empty,"cut":self.cut,"no_text":self.no_text,"repeats":self.repeats,
            "skipped":self.skipped,"linked":self.linked,"read_twice":self.twice,"provider":who,"model":model})
    }
}

/// Runs of text that metafile pictures left out, and the pictures that had such runs.
#[derive(Default)]
pub(crate) struct DrawnLeft {
    /// Runs that do not say which characters they draw.
    pub unread: usize,
    pub unread_in: usize,
    /// Runs that the picture does not surely show.
    pub hidden: usize,
    pub hidden_in: usize,
    /// Pictures whose records broke off.
    pub cut: usize,
}

pub(crate) struct Session<'a> {
    pub recovered: Option<bytes::Bytes>,
    /// An Office package as it came, while its first pass may still ask for a second attempt.
    pub(crate) file: Option<bytes::Bytes>,
    pub services: &'a Services,
    /// The path of the file, for a recognizer that wants to tell what it sends. Empty without one.
    path: String,
    /// Why the picture that was read last is not sent.
    skipped: Option<&'static str>,
    /// Which pictures OCR reads just now: those of the services, but for a picture that says what the
    /// file has told already.
    pub scope: Scope,
    pub options: Options,
    stats: Stats,
    memo: HashMap<String, Answer>,
    /// While a file is gone through only for its pictures: what was found.
    pub(crate) gathered: Option<together::Gathered>,
    /// What came back for all of them, before the file is read.
    given: together::Given,
    /// Pictures given to OCR, by the digest of their standard form.
    seen: HashMap<String, usize>,
    /// First reading of a single embedded image, keyed by the file bytes.
    /// Only indices are retained, never decoded pixels.
    pub(crate) originals: HashMap<String, usize>,
    /// The digests of all pictures that came to be read, also of those that cannot be.
    pub(crate) met: HashSet<String>,
    cache_failed: bool,
    media_full: bool,
    /// Pictures that are not extracted because each is larger than a limit allows: how many, and where
    /// the first of them stand.
    too_large: BTreeMap<(&'static str, usize), (usize, Vec<String>)>,
    /// The place of the first picture that `max_media_bytes` had no room for, and how many there are.
    full: Option<(String, usize)>,
    /// Whether the recognizer has answered a call in this read.
    pub(crate) answered: bool,
    pub(crate) video: crate::media_files::Playback,
    /// A wrong setting met after answers were paid for: every later picture
    /// fails with its sentence, and no further call is made.
    stopped: Option<String>,
    pub incomplete: bool,
    /// Charts of a DOCX or PPTX, until their drawings are reached.
    pub charts: crate::charts::StandIns,
    /// Takes the cells of a workbook that is read for passages instead of Markdown.
    pub book: Option<crate::workbook::Book>,
    /// Whether the metadata of a workbook goes without the list of its formulas.
    pub(crate) unlisted: bool,
    /// Takes the notes of a deck or an XLS workbook that is read for passages.
    pub notes: Option<Vec<(Beside, String)>>,
    pub(crate) xls: Option<Box<XlsFormulas>>,
    /// The text that metafile pictures say themselves: the first reading of each, by the
    /// number of its bytes, their digest and whether it stands on a dark ground, which can show other
    /// words. None for one whose words are not told there.
    pub(crate) drawn: HashMap<usize, HashMap<(String, bool), Option<usize>>>,
    /// What those pictures left out of their text: told once for the document.
    pub(crate) drawn_left: DrawnLeft,
    /// The metafiles that the file crops or draws at no size. `None`
    /// until a picture first has words; then `Some(None)` when the file cannot say, and no
    /// metafile gives its text.
    pub(crate) cut: Option<Option<crate::office_cut::Cut>>,
    /// Opaque boxes covering part of a slide drawing.
    pub(crate) covers: crate::office_cut::Covers,
    /// The package that `cut` is looked up in, until then.
    pub(crate) package: Option<crate::office::joined::Joined<bytes::Bytes>>,
    /// The metafiles whose words are read ahead.
    pub(crate) drawings: Option<crate::office::held::Drawings>,
    /// The metafiles whose text is not read because parts of it may be hidden.
    pub(crate) drawn_hidden: std::collections::HashSet<String>,
    /// Whether the picture in hand surely stands on a dark ground.
    pub(crate) dark: bool,
    /// The pictures that the caller gets, until all of the text is written.
    pub(crate) handed: crate::handed::Handed,
    /// The file has none of the pictures whose texts the caller gives, so nobody looks for them.
    pub(crate) plain: bool,
    /// Repairs of a package are behind this pass. It reads what there is.
    pub settled: bool,
}
impl<'a> Session<'a> {
    pub(crate) fn new(services: &'a Services, options: Options) -> Self {
        Self {
            recovered: None,
            file: None,
            services,
            path: String::new(),
            skipped: None,
            scope: services.scope,
            options,
            stats: Stats::default(),
            memo: HashMap::new(),
            gathered: None,
            given: Default::default(),
            seen: HashMap::new(),
            originals: HashMap::new(),
            met: HashSet::new(),
            cache_failed: false,
            media_full: false,
            too_large: BTreeMap::new(),
            full: None,
            answered: false,
            video: Default::default(),
            stopped: None,
            incomplete: false,
            charts: Default::default(),
            book: None,
            unlisted: false,
            notes: None,
            xls: None,
            drawn: HashMap::new(),
            drawn_left: DrawnLeft::default(),
            cut: None,
            covers: Default::default(),
            package: None,
            drawings: None,
            drawn_hidden: Default::default(),
            dark: false,
            handed: Default::default(),
            plain: false,
            settled: false,
        }
    }
    pub fn ocr(&self) -> bool {
        self.services.ocr.is_some()
    }
    pub fn media(&self) -> bool {
        self.ocr() || self.options.extract_images || self.told()
    }
    /// Whether the caller gives texts for pictures.
    fn told(&self) -> bool {
        self.services.readings.is_some() && !self.plain
    }
    /// Whether the pictures are looked at only for the texts that the caller gives. What is wrong with
    /// them, and how many there are, is nothing that the caller has asked for.
    pub(crate) fn only_told(&self) -> bool {
        self.told() && !self.ocr() && !self.options.extract_images
    }
    /// A picture that could not be decoded. With OCR it is a failed reading
    /// at its place, which the report names, up to `max_entries` readings;
    /// without, a warning as before. A picture is optional to its document,
    /// so this never ends the read: that would discard the usage of OCR
    /// calls already paid for.
    pub fn skipped_image(
        &mut self,
        out: &mut Builder,
        source: &Source,
        reason: impl std::fmt::Display,
    ) {
        if self.only_told() {
            return;
        }
        self.incomplete = true;
        let Some(provider) = &self.services.ocr else {
            out.warn(format!("Embedded image skipped: {reason}"));
            return;
        };
        if out.doc.readings.len() >= out.limits.max_entries {
            self.stats.over += 1;
            return;
        }
        let (who, model) = callback(|| provider.reader());
        self.stats.failed += 1;
        self.stats.images += 1;
        out.doc.readings.push(doctwill_core::Reading {
            source: source.clone(),
            object: "picture".into(),
            start_block: out.doc.blocks.len(),
            end_block: out.doc.blocks.len(),
            status: doctwill_core::ReadStatus::Failed,
            provider: who,
            model,
            confidence: None,
            width: 0,
            height: 0,
            sha256: String::new(),
            sent: Vec::new(),
            frame: None,
            same_as: None,
            reason: Some(reason.to_string()),
            found: Default::default(),
        });
    }

    /// A picture that is larger than a limit allows, where nobody reads it. The document stands
    /// without it.
    pub(crate) fn too_large(&mut self, source: &Source, limit: &'static str, most: usize) {
        if self.only_told() {
            return;
        }
        self.incomplete = true;
        let (count, places) = self.too_large.entry((limit, most)).or_default();
        *count += 1;
        if places.len() < PLACES {
            places.push(source.place());
        }
    }

    /// Whether earlier pictures have used up the room for extracted ones. The one at hand is counted,
    /// and nobody has to decode it.
    pub(crate) fn full(&mut self) -> bool {
        let full = self.full.as_mut().map(|(_, count)| *count += 1);
        full.is_some()
    }

    /// With OCR, a picture that is never read by rule, such as a separate
    /// file that a drawing links to, named by its place.
    pub fn not_read(&mut self, out: &mut Builder, source: &Source, reason: impl std::fmt::Display) {
        let Some(provider) = &self.services.ocr else {
            if self.hands() && self.options.extract_images {
                self.handed.left.0 += 1;
                if self.handed.left.1.len() < PLACES {
                    let place = format!("{} ({reason})", source.place());
                    self.handed.left.1.push(place);
                }
            }
            return;
        };
        if out.doc.readings.len() >= out.limits.max_entries {
            self.stats.over += 1;
            return;
        }
        let (who, model) = callback(|| provider.reader());
        self.stats.skipped += 1;
        out.doc.readings.push(doctwill_core::Reading {
            source: source.clone(),
            object: "picture".into(),
            start_block: out.doc.blocks.len(),
            end_block: out.doc.blocks.len(),
            status: doctwill_core::ReadStatus::Skipped,
            provider: who,
            model,
            confidence: None,
            width: 0,
            height: 0,
            sha256: String::new(),
            sent: Vec::new(),
            frame: None,
            same_as: None,
            reason: Some(reason.to_string()),
            found: Default::default(),
        });
    }

    /// With OCR, pictures a page shows from an address: counted, never fetched.
    pub fn linked(&mut self, count: usize) {
        if self.services.ocr.is_some() {
            self.stats.linked += count as u64;
        }
    }

    /// Whether the caller gets the pictures, or has read some of them. The pass that only gathers what OCR
    /// is asked for gives none.
    pub(crate) fn hands(&self) -> bool {
        (self.options.extract_images || self.told()) && self.gathered.is_none()
    }

    /// Whether small pictures are asked for too.
    pub(crate) fn wants_all(&self) -> bool {
        self.options.force_ocr || self.services.scope == Scope::All
    }

    /// Counts a picture that nobody reads or asks for.
    pub(crate) fn count(&mut self) {
        if self.services.ocr.is_none() && !self.only_told() {
            self.stats.images += 1;
        }
    }
    /// Counts the bytes of one more picture. False where the document goes on
    /// without keeping them.
    pub(crate) fn room(&mut self, out: &mut Builder, size: usize, source: &Source) -> bool {
        if self.full() {
            return false;
        }
        let most = out.limits.max_media_bytes;
        let bytes = self.stats.bytes.saturating_add(size);
        if bytes > most {
            if self.ocr() {
                // OCR still reads the picture; only its data is not kept.
                if !self.media_full {
                    self.media_full = true;
                    out.warn(format!(
                        "Picture data past max_media_bytes ({most}) is not kept in images."
                    ));
                }
            } else if size > most {
                self.too_large(source, "max_media_bytes", most);
            } else {
                self.incomplete = true;
                self.full = Some((source.place(), 1));
            }
            return false;
        }
        self.count();
        self.stats.bytes = bytes;
        true
    }
    pub(crate) fn tokens(&mut self, input: u64, output: u64) {
        self.answered = true;
        self.stats.input = self.stats.input.saturating_add(input);
        self.stats.output = self.stats.output.saturating_add(output);
    }

    fn report(&mut self, out: &mut Builder) {
        let left = std::mem::take(&mut self.handed.left);
        self.hand_over(out);
        let s = &self.stats;
        if s.images > 0 {
            out.field("image_count", s.images);
        }
        if let Some(provider) = &self.services.ocr {
            if s.needs_review > 0 {
                out.field("ocr_review_count", s.needs_review);
            }
            let (who, model) = callback(|| provider.reader());
            let mut told = s.told(&who, &model);
            if self.services.readings.is_some() {
                told["supplied"] = s.supplied.into();
            }
            out.field("ocr", told);
            unread(out);
            unsure(out);
            if s.linked > 0 {
                out.warn(format!(
                    "{} pictures are shown from addresses outside of the file; they are never downloaded, so they were not read.",
                    s.linked
                ));
            }
            if s.over > 0 {
                out.warn(format!(
                    "{} more pictures were not read: a document reads at most {} (max_entries).",
                    s.over, out.limits.max_entries
                ));
            }
            if self.cache_failed {
                out.warn("OCR cache write failed".into());
            }
        }
        if self.services.ocr.is_none() && s.supplied > 0 {
            let mut told = s.told(reading::CALLER, "");
            told["supplied"] = s.supplied.into();
            out.field("ocr", told);
        }
        let pictures = |count| match count {
            1 => "1 picture".into(),
            _ => format!("{count} pictures"),
        };
        if left.0 > 0 {
            let more = match left.0 - left.1.len() {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            let (count, places) = (pictures(left.0), left.1.join(", "));
            out.warn(format!("Left out {count}: {places}{more}."));
        }
        for ((limit, most), (count, places)) in &self.too_large {
            let more = match count - places.len() {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            let reason = match *limit {
                "max_archive_bytes" => "for which {limit} ({most}) leaves no room",
                _ => "larger than {limit} ({most}) allows",
            };
            let reason = reason.replace("{limit}", limit);
            let reason = reason.replace("{most}", &most.to_string());
            let (pictures, places) = (pictures(*count), places.join(", "));
            out.warn(format!("Left out {pictures}, {reason}: {places}{more}."));
        }
        if let Some((first, count)) = &self.full {
            let most = out.limits.max_media_bytes;
            out.warn(format!(
                "Left out {} from {first} on: max_media_bytes ({most}) is reached.",
                pictures(*count)
            ));
        }
        if let Some(provider) = &self.services.video {
            self.video.report(out, provider.as_ref());
        }
        if s.input.saturating_add(s.output) > 0 {
            out.field("token_usage",json!({"input_tokens":s.input,"output_tokens":s.output,"total_tokens":s.input.saturating_add(s.output)}));
        }
        if self.incomplete {
            out.field("incomplete", true);
        }
    }
}

/// So many places does one warning name.
const PLACES: usize = 20;
/// So many words of one picture.
const WORDS: usize = 3;

/// One warning for the words that can be read in another way, and one for those that nobody can read.
fn unsure(out: &mut Builder) {
    let (mut places, mut count) = (Vec::new(), 0);
    let (mut gone, mut missing) = (Vec::new(), 0);
    for reading in (out.doc.readings.iter()).filter(|r| r.status == ReadStatus::Read) {
        let doubts = &reading.found.unsure;
        if !doubts.is_empty() {
            count += doubts.len();
            let mut words: Vec<String> = (doubts.iter().take(WORDS))
                .map(|d| {
                    // Half a word that nobody can read helps nobody.
                    let lost = d.instead.is_empty() || d.instead.contains(doubts::GAP);
                    match (d.read.is_empty(), lost) {
                        (true, _) => format!("perhaps also \"{}\"", d.instead),
                        (_, true) => format!("\"{}\"", d.read),
                        _ => format!("\"{}\", perhaps \"{}\"", d.read, d.instead),
                    }
                })
                .collect();
            if doubts.len() > WORDS {
                words.push(format!("{} more", doubts.len() - WORDS));
            }
            places.push(format!("{} ({})", place(reading), words.join("; ")));
        }
        let text = |block: &doctwill_core::Block| out.doc.block_text(block).unwrap_or_default();
        let blocks = out.doc.blocks.get(reading.start_block..reading.end_block);
        let gaps: usize = (blocks.into_iter().flatten())
            .map(|block| text(block).matches(doubts::GAP).count())
            .sum();
        if gaps > 0 {
            missing += gaps;
            gone.push(place(reading));
        }
    }
    let words = |n: usize| {
        if n == 1 {
            "1 word".into()
        } else {
            format!("{n} words")
        }
    };
    if count > 0 {
        let named = named(&places, "; ");
        out.warn(format!("OCR is not sure of {}: {named}.", words(count)));
    }
    if missing > 0 {
        let named = named(&gone, ", ");
        let words = words(missing);
        out.warn(format!(
            "OCR could not read {words}, marked {} in the text: {named}.",
            doubts::GAP
        ));
    }
}

/// The first places of a warning, and how many more there are.
fn named(places: &[String], between: &str) -> String {
    let mut named = places[..places.len().min(PLACES)].join(between);
    if places.len() > PLACES {
        named.push_str(&format!(" and {} more", places.len() - PLACES));
    }
    named
}

/// Where a picture stands, for a warning.
fn place(r: &Reading) -> String {
    match (r.frame, r.object.as_str()) {
        (Some(frame), _) => format!("page {frame}"),
        (None, "file") => "the picture".into(),
        // Nothing says where in the document it stands.
        (None, "picture") if r.source == Source::Document => "a picture".into(),
        (None, "picture")
            if r.status == ReadStatus::Skipped
                && matches!(
                    r.source,
                    Source::Slide { .. } | Source::Sheet { row: None, .. }
                ) =>
        {
            format!("a picture on {}", r.source.place())
        }
        _ => r.source.place(),
    }
}

/// One warning for each way pictures went unread, naming their places.
fn unread(out: &mut Builder) {
    use doctwill_core::ReadStatus::*;
    let kinds = [
        (Refused, "OCR refused to read"),
        (
            Cut,
            "OCR answers stopped at the output limit, so their text was left out, for",
        ),
        (Empty, "OCR found no text on"),
        (LowConfidence, "Low-confidence OCR withheld for"),
        (Failed, "OCR failed for"),
        (Skipped, "OCR did not read"),
    ];
    for (status, words) in kinds {
        let places: Vec<String> = out
            .doc
            .readings
            .iter()
            .filter(|r| r.status == status && !crate::media_files::is_media(r))
            // A photo in a document that the recognizer has looked at, and that has no text.
            .filter(|r| !(status == Empty && r.object == "picture" && r.reason.is_some()))
            .map(|r| match &r.reason {
                Some(reason) if matches!(status, Failed | Skipped) => {
                    format!("{} ({reason})", place(r))
                }
                _ => place(r),
            })
            .collect();
        if places.is_empty() {
            continue;
        }
        let named = named(&places, ", ");
        let advice = if status == LowConfidence {
            " Review the picture or choose another language or provider."
        } else {
            ""
        };
        out.warn(format!("{words} {named}.{advice}"));
    }
}

// Character-weighted confidence avoids giving a punctuation mark the same
// influence as an entire word. Score only recognized TSV word rows.
fn word_confidence(tsv: &str) -> Option<f64> {
    let mut sum = 0.0;
    let mut weight = 0;
    for line in tsv.lines() {
        let mut fields = line.splitn(12, '\t');
        if fields.next() != Some("5") {
            continue;
        }
        let Some(score) = fields.nth(9).and_then(|v| v.parse::<f64>().ok()) else {
            continue;
        };
        if !(0.0..=100.0).contains(&score) {
            continue;
        }
        let chars = fields.next().unwrap_or_default().trim().chars().count();
        weight += chars;
        sum += score * chars as f64;
    }
    (weight > 0).then(|| sum / weight as f64)
}
