//! Optional OCR and judge boundaries. The parser owns routing and accounting.
use base64::{Engine, engine::general_purpose::STANDARD};
use doctwill_core::{Builder, Document, Error, Options, Picture, Result, Source, invalid};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

#[derive(Debug, Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Answer {
    pub text: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub refused: bool,
    pub confidence: Option<f64>,
}

pub trait Recognizer: Send + Sync {
    /// Stable, non-secret model and settings identity. None disables persistent caching.
    fn identity(&self) -> Option<String>;
    fn recognize(&self, png: &[u8], neighbors: &[Vec<u8>]) -> Result<Answer>;
}
pub trait Judge: Send + Sync {
    fn identity(&self) -> Option<String>;
    fn enabled(&self, hook: &str) -> bool;
    /// Return (probability, cache hit, newly billed input tokens).
    fn score(&self, hook: &str, text: &str) -> Option<(f64, bool, u64)>;
}

pub struct Tesseract {
    pub languages: String,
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
impl Tesseract {
    fn pass(
        image: &Path,
        base: &Path,
        languages: &str,
        timeout: Duration,
        orient: bool,
    ) -> Result<Answer> {
        let mut command = Command::new("tesseract");
        command.arg(image).arg(base).arg("-l").arg(languages);
        if orient {
            command.args(["--psm", "1"]);
        }
        let mut child = command
            .args(["-c", "tessedit_create_txt=1", "-c", "tessedit_create_tsv=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        match child.wait_timeout(timeout)? {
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

#[derive(Clone, Default)]
pub struct Services {
    pub ocr: Option<Arc<dyn Recognizer>>,
    pub judge: Option<Arc<dyn Judge>>,
    pub cache_dir: Option<PathBuf>,
    pub context_pages: usize,
    pub cache_ttl: Option<Duration>,
    pub encoding: Option<String>,
}
pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Services {
    fn cache(&self, kind: &str, id: impl Serialize) -> Option<PathBuf> {
        let directory = self.cache_dir.as_ref()?;
        let ocr = match &self.ocr {
            Some(provider) => Some(provider.identity()?),
            None => None,
        };
        let judge = match &self.judge {
            Some(judge) => Some(judge.identity()?),
            None => None,
        };
        let key = serde_json::to_vec(&(
            env!("CARGO_PKG_VERSION"),
            "v2",
            ocr,
            judge,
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

    fn read<T: DeserializeOwned>(&self, path: &Option<PathBuf>) -> Option<T> {
        let file = fs::File::open(path.as_ref()?).ok()?;
        if let Some(ttl) = self.cache_ttl
            && file.metadata().ok()?.modified().ok()?.elapsed().ok()? >= ttl
        {
            return None;
        }
        serde_json::from_reader(BufReader::new(file)).ok()
    }
    fn write<T: Serialize>(path: Option<PathBuf>, data: &T) -> std::io::Result<()> {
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
        if bytes.len() > options.limits.max_input_bytes {
            return Err(Error::Limit(
                "max_input_bytes",
                options.limits.max_input_bytes,
            ));
        }
        if self.context_pages > 4 {
            return Err(Error::Option("context_pages cannot exceed 4".into()));
        }
        let mut out = Builder::new(
            path,
            doctwill_core::Format::detect(path)?,
            &bytes,
            options.limits,
        )?;
        out.table_style = options.table_style;
        out.include_table_cells = options.include_table_cells;
        let key = if out.doc.metadata.format == doctwill_core::Format::Dwg
            && super::legacy_cad::pre_r10(&bytes)
        {
            // The operator's external converter can change independently of DocTwill.
            None
        } else {
            self.cache("documents", (&out.doc.metadata, options, &self.encoding))
        };
        if let Some(mut doc) = self.read::<Document>(&key)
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
            if let Some(stats) = fields.remove("judge") {
                fields.insert("judge_cached".into(), stats);
            }
            fields.insert("cache_hit".into(), json!(true));
            return Ok(doc);
        }
        let mut session = Session::new(self, options);
        super::parse(&mut out, bytes, &mut session)?;
        session.report(&mut out);
        if !session.incomplete && Self::write(key, &out.doc).is_err() {
            out.warn("Document cache write failed".into());
        }
        Ok(out.doc)
    }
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
    judged: u64,
    judge_cached: u64,
    judge_tokens: u64,
    unavailable: u64,
    needs_review: u64,
    images: usize,
    bytes: usize,
}

pub(crate) struct Session<'a> {
    pub services: &'a Services,
    pub options: Options,
    stats: Stats,
    memo: HashMap<String, String>,
    pub incomplete: bool,
}
impl<'a> Session<'a> {
    fn new(services: &'a Services, options: Options) -> Self {
        Self {
            services,
            options,
            stats: Stats::default(),
            memo: HashMap::new(),
            incomplete: false,
        }
    }
    pub fn ocr(&self) -> bool {
        self.services.ocr.is_some()
    }
    pub fn media(&self) -> bool {
        self.ocr() || self.options.extract_images
    }
    pub fn judge(&mut self, hook: &str, text: &str) -> Option<f64> {
        let judge = self.services.judge.as_ref()?;
        if !judge.enabled(hook) {
            return None;
        }
        self.stats.judged += 1;
        let score = judge
            .score(hook, text)
            .filter(|(p, _, _)| (0.0..=1.0).contains(p))
            .map(|(p, cached, tokens)| {
                if cached {
                    self.stats.judge_cached += 1;
                } else {
                    self.stats.judge_tokens = self.stats.judge_tokens.saturating_add(tokens);
                }
                p
            });
        if score.is_none() {
            self.stats.unavailable += 1;
            self.incomplete = true;
        }
        score
    }

    // An embedded figure is optional to the document. When a paid OCR
    // call already ran, a hard failure here would discard its usage.
    pub fn skipped_image(&mut self, out: &mut Builder, reason: impl std::fmt::Display) {
        self.incomplete = true;
        if self.ocr() {
            self.stats.failed += 1;
        }
        out.warn(format!("Embedded image skipped: {reason}"));
    }

    pub fn image(
        &mut self,
        out: &mut Builder,
        png: &[u8],
        dims: (u32, u32),
        source: Source,
        neighbors: &[Vec<u8>],
        recognize: bool,
    ) -> Result<Option<String>> {
        let bytes = self.stats.bytes.saturating_add(png.len());
        if bytes > out.limits.max_media_bytes {
            let error = Error::Limit("max_media_bytes", out.limits.max_media_bytes);
            if self.ocr() && self.stats.images > 0 {
                self.skipped_image(out, error);
                return Ok(None);
            }
            return Err(error);
        }
        let s = &mut self.stats;
        s.images += 1;
        s.bytes = bytes;
        let hash = digest(png);
        if self.options.extract_images {
            out.doc.images.push(Picture {
                source,
                media_type: "image/png".into(),
                data: STANDARD.encode(png),
                sha256: hash.clone(),
                width: dims.0,
                height: dims.1,
            });
        }
        let Some(provider) = self.services.ocr.as_ref().filter(|_| recognize) else {
            return Ok(None);
        };
        let mut id = hash;
        for page in neighbors {
            id.push_str(&digest(page));
        }
        let key = self.services.cache("ocr", &id);
        if let Some(text) = self
            .memo
            .get(&id)
            .cloned()
            .or_else(|| self.services.read::<String>(&key))
            .filter(|t| !t.trim().is_empty())
        {
            s.hits += 1;
            return Ok(Some(text));
        }
        s.calls += 1;
        let answer = match provider.recognize(png, neighbors) {
            Ok(a) => a,
            Err(err) => {
                self.incomplete = true;
                s.failed += 1;
                out.warn(format!("OCR failed: {err}"));
                return Ok(None);
            }
        };
        s.input = s.input.saturating_add(answer.input_tokens);
        s.output = s.output.saturating_add(answer.output_tokens);
        let text = answer.text.trim();
        // A nonempty transcript can be noise on an illustrated scan. Do
        // not index or persist it as a successful read. Keep native text
        // when available and identify the page for another OCR pass.
        if !text.is_empty()
            && answer
                .confidence
                .is_some_and(|score| score < MIN_CONFIDENCE)
        {
            self.incomplete = true;
            s.needs_review += 1;
            s.failed += 1;
            out.warn("Low-confidence OCR withheld. Review the image or choose another language or provider.".into());
            return Ok(None);
        }
        let lower = text.to_ascii_lowercase();
        let refused = answer.refused
            || (text.len() < 260
                && [
                    "i cannot transcribe",
                    "i'm sorry, i can't",
                    "i can’t assist",
                    "i can't assist",
                    "i cannot assist",
                    "i am unable to process",
                    "as an ai language model",
                ]
                .iter()
                .any(|x| lower.starts_with(x)));
        let empty = text.is_empty()
            || matches!(
                lower.trim_end_matches('.'),
                "no text" | "no readable text" | "no text detected" | "blank page"
            );
        let before = self.stats.unavailable;
        if refused
            || empty
            || (text.chars().count() <= 600
                && self.judge("non_content", text).is_some_and(|p| p >= 0.95))
        {
            self.incomplete = true;
            if empty && !refused {
                self.stats.empty += 1;
            } else {
                self.stats.refused += 1;
            }
            out.warn("OCR returned no usable transcription".into());
            return Ok(None);
        }
        if self.stats.unavailable == before {
            if Services::write(key, &text).is_err() {
                out.warn("OCR cache write failed".into());
            }
            self.memo.insert(id, text.to_owned());
        }
        Ok(Some(text.to_owned()))
    }
    fn report(&self, out: &mut Builder) {
        let s = &self.stats;
        if s.images > 0 {
            out.field("image_count", s.images);
        }
        if self.ocr() {
            if s.needs_review > 0 {
                out.field("ocr_review_count", s.needs_review);
            }
            out.field("ocr",json!({"calls":s.calls,"cached":s.hits,"failed":s.failed,"refused":s.refused,"empty":s.empty}));
            if s.input.saturating_add(s.output) > 0 {
                out.field("token_usage",json!({"input_tokens":s.input,"output_tokens":s.output,"total_tokens":s.input.saturating_add(s.output)}));
            }
        }
        if s.judged > 0 {
            out.field("judge", json!({"asked":s.judged,"failed":s.unavailable,"cached":s.judge_cached,"fresh":s.judged-s.unavailable-s.judge_cached,"input_tokens":s.judge_tokens}));
        }
        if s.unavailable > 0 {
            out.warn("Judge unavailable. Deterministic extraction rules used.".into());
        }
        if self.incomplete {
            out.field("incomplete", true);
        }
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
