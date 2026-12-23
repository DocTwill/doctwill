//! A model's observations are separate, timed blocks. Nothing in a
//! transcript becomes Office markup, a hyperlink, a heading or a table.
use super::{Job, convert};
use crate::services::{Services, Session, digest};
use doctwill_core::{Builder, Error, Kind, ReadStatus, Reading, Result, Sent, Source, callback};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// No name, slide text or external address travels with a recording.
#[derive(Debug, Serialize)]
pub struct Clip {
    pub media_type: &'static str,
    pub duration_seconds: f64,
    pub width: u32,
    pub height: u32,
    pub has_audio: bool,
    pub fps: Option<f64>,
    pub max_pixels: u64,
    pub max_media_bytes: usize,
    pub remaining_seconds: f64,
    pub remaining_requests: u64,
}

/// One independently citable observation. Times are relative to the recording.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Statement {
    pub kind: String,
    pub start_seconds: f64,
    pub end_seconds: Option<f64>,
    pub text: String,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoAnswer {
    pub statements: Vec<Statement>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub model: Option<String>,
    pub refused: bool,
    pub cut: bool,
    pub failed: Option<String>,
    /// Non-fatal transport notice, e.g. the deletion could not be confirmed.
    pub warning: Option<String>,
    /// For stateless reads the same segment can be requested repeatedly.
    pub seconds: Option<f64>,
    pub requests: Option<u64>,
    /// The pieces actually submitted in client mode, without their payload.
    pub sent: Option<Vec<Sent>>,
    pub uploaded_bytes: Option<usize>,
}

pub trait VideoReader: Send + Sync {
    fn local_segments(&self) -> bool {
        false
    }
    fn check(&self) -> Result<()> {
        Ok(())
    }
    fn identity(&self) -> Option<String>;
    fn reader(&self) -> (String, String);
    fn recognize(&self, data: &[u8], clip: &Clip) -> Result<VideoAnswer>;
}

type PartKey = (usize, usize, Option<(usize, u32)>);

#[derive(Default)]
pub(crate) struct Playback {
    pending: HashMap<usize, Vec<(usize, Job)>>,
    seen: HashMap<String, usize>,
    /// Repeated placements of one ZIP part share the checksum and hash.
    parts: HashMap<PartKey, String>,
    bytes: usize,
    seconds: f64,
    calls: u64,
    requests: u64,
    limited: u64,
    cached: u64,
    stopped: Option<String>,
}

impl Playback {
    pub(super) fn push(&mut self, index: usize, job: Job) {
        let slide = match job.source {
            Source::Slide { slide } => slide,
            _ => 0,
        };
        self.pending.entry(slide).or_default().push((index, job));
    }

    pub(crate) fn report(&self, out: &mut Builder, provider: &dyn VideoReader) {
        let (name, model) = callback(|| provider.reader());
        let hidden = out
            .doc
            .metadata
            .fields
            .get("media")
            .and_then(Value::as_array)
            .map(|v| v.iter().filter(|m| m["hidden"] == true).count())
            .unwrap_or_default();
        let mut stats = json!({"provider":name,"model":model,"calls":self.calls,"requests":self.requests,
            "cached":self.cached,"seconds":self.seconds,"bytes":self.bytes,"hidden":hidden,
            "failed":0,"refused":0,"cut":0,"empty":0,"skipped":0,"repeats":0,"read":0});
        for r in out.doc.readings.iter().filter(|r| is_media(r)) {
            let key = match r.status {
                ReadStatus::Read => "read",
                ReadStatus::Repeat => "repeats",
                ReadStatus::Refused => "refused",
                ReadStatus::Cut => "cut",
                ReadStatus::Empty => "empty",
                ReadStatus::Skipped => "skipped",
                _ => "failed",
            };
            stats[key] = json!(stats[key].as_u64().unwrap_or_default() + 1);
        }
        stats["over_calls"] = json!(self.limited);
        if self.limited != 0 {
            let noun = if self.limited == 1 {
                "recording"
            } else {
                "recordings"
            };
            out.warn(format!(
                "Reached max_video_calls before completing {} {noun}.",
                self.limited
            ))
        }
        out.field("video", stats);
    }
}

pub(crate) fn is_media(r: &Reading) -> bool {
    matches!(r.object.as_str(), "audio" | "video" | "media")
}

impl Session<'_> {
    /// Slides call this before moving on, other documents after their native content.
    pub(crate) fn read_media(&mut self, out: &mut Builder, slide: usize) -> Result<()> {
        let Some(provider) = self.services.video.clone() else {
            return Ok(());
        };
        let Some(jobs) = self.video.pending.remove(&slide) else {
            return Ok(());
        };
        for (index, job) in jobs {
            doctwill_core::cancel::check()?;
            callback(|| provider.check())?;
            if out.doc.readings.len() >= out.limits.max_entries {
                self.incomplete = true;
                out.warn("Video readings omitted past max_entries.".into());
                break;
            }
            let (name, model) = callback(|| provider.reader());
            let mut r = Reading {
                source: job.source.clone(),
                object: job.kind.to_owned(),
                provider: name,
                model,
                status: ReadStatus::Failed,
                reason: None,
                same_as: None,
                frame: None,
                confidence: None,
                sha256: String::new(),
                width: job.file.header.width.unwrap_or_default(),
                height: job.file.header.height.unwrap_or_default(),
                start_block: out.doc.blocks.len(),
                end_block: out.doc.blocks.len(),
                sent: vec![],
                found: Default::default(),
            };
            let reading = out.doc.readings.len();
            let item = &mut out
                .doc
                .metadata
                .fields
                .get_mut("media")
                .expect("inventory precedes readings")[index];
            item["reading"] = json!(reading);
            if job.linked {
                r.status = ReadStatus::Skipped;
                r.reason = Some("Linked media are never opened.".into());
            } else if let Err(err) = self.recording(out, index, job, &mut r, provider.as_ref()) {
                match err {
                    Error::Option(reason) if self.video.calls > 1 || self.answered => {
                        self.video.stopped = Some(reason.clone());
                        r.reason = Some(reason);
                    }
                    Error::Invalid(reason) => r.reason = Some(reason),
                    other => return Err(other),
                }
            }
            r.end_block = out.doc.blocks.len();
            if !matches!(r.status, ReadStatus::Read | ReadStatus::Repeat)
                && !r
                    .reason
                    .as_deref()
                    .is_some_and(|s| s.starts_with("Reached max_video_calls"))
            {
                self.incomplete = true;
                let reason = r.reason.as_deref().unwrap_or(match r.status {
                    ReadStatus::Refused => "The provider refused to read it.",
                    ReadStatus::Cut => "The answer stopped at the output limit and was withheld.",
                    ReadStatus::Empty => "The provider returned no observations.",
                    _ => "The recording could not be read.",
                });
                out.warn(format!(
                    "Video reading incomplete at {}. {reason}",
                    r.source.place()
                ));
            }
            out.doc.readings.push(r);
        }
        Ok(())
    }

    fn recording(
        &mut self,
        out: &mut Builder,
        index: usize,
        job: Job,
        r: &mut Reading,
        provider: &dyn VideoReader,
    ) -> Result<()> {
        let file = job.file;
        if let Some(reason) = file.reason {
            return Err(Error::Invalid(reason));
        }
        if let Some(reason) = &self.video.stopped {
            return Err(Error::Invalid(reason.clone()));
        }
        let limit = out.limits.max_media_bytes;
        if file.data.len() > limit {
            return Err(Error::Invalid(format!(
                "Recording exceeds max_media_bytes ({limit})."
            )));
        }
        let key = (file.data.as_ptr() as usize, file.data.len(), file.stored);
        let id = if let Some(id) = self.video.parts.get(&key) {
            id.clone()
        } else {
            if file
                .stored
                .is_some_and(|(_, crc)| crc32fast::hash(&file.data) != crc)
            {
                return Err(Error::Invalid(
                    "The stored recording failed its checksum.".into(),
                ));
            }
            let id = digest(&file.data);
            self.video.parts.insert(key, id.clone());
            id
        };
        if let Some(&first) = self.video.seen.get(&id) {
            r.same_as = Some(first);
            r.status = ReadStatus::Repeat;
            let original = &out.doc.readings[first];
            r.sha256 = original.sha256.clone();
            r.width = original.width;
            r.height = original.height;
            r.model.clone_from(&original.model);
            return Ok(());
        }
        self.video.seen.insert(id, out.doc.readings.len());
        let max_calls = self.services.max_video_calls.unwrap_or(32);
        let remaining_requests =
            max_calls.saturating_sub(self.video.requests.max(self.video.calls));
        if remaining_requests == 0 && self.services.cache_dir.is_none() {
            self.video.limited += 1;
            self.incomplete = true;
            return Err(Error::Invalid(format!(
                "Reached max_video_calls ({max_calls})."
            )));
        }
        let result = convert::standard(&file.data, file.header, &out.limits);
        callback(|| provider.check())?;
        let (data, h) = result.map_err(convert::error)?;
        let length = h
            .duration_seconds
            .ok_or_else(|| Error::Invalid("The recording has no usable duration.".into()))?;
        let clip = Clip {
            media_type: if h.kind == Some("audio") {
                "audio/wav"
            } else {
                "video/mp4"
            },
            duration_seconds: length,
            width: h.width.unwrap_or_default(),
            height: h.height.unwrap_or_default(),
            has_audio: h.has_audio,
            fps: h.fps,
            max_media_bytes: limit.saturating_sub(self.video.bytes),
            remaining_requests,
            max_pixels: out.limits.max_pixels,
            remaining_seconds: (self
                .services
                .max_video_seconds
                .unwrap_or(convert::MAX_SECONDS)
                - self.video.seconds)
                .max(0.),
        };
        r.width = clip.width;
        r.height = clip.height;
        r.sha256 = digest(&data);
        // Keep the original inventory and the actual normalized duration
        // distinct when a conversion rounds the stream to whole samples.
        out.doc.metadata.fields.get_mut("media").expect("inventory")[index]["normalized_seconds"] =
            json!(length);
        let key = self.services.cache("video", &r.sha256);
        let mut answer = if let Some(answer) = self.services.read::<VideoAnswer>(&key) {
            self.video.cached += 1;
            answer
        } else {
            if clip.remaining_requests == 0 {
                self.video.limited += 1;
                self.incomplete = true;
                return Err(Error::Invalid(format!(
                    "Reached max_video_calls ({max_calls})."
                )));
            }
            if length > clip.remaining_seconds {
                return Err(Error::Invalid(format!(
                    "Recording exceeds the remaining max_video_seconds budget ({:.3} seconds).",
                    clip.remaining_seconds
                )));
            }
            let local = callback(|| provider.local_segments()) && clip.media_type == "video/mp4";
            if (!local && data.len() > clip.max_media_bytes) || clip.max_media_bytes == 0 {
                return Err(Error::Invalid(format!(
                    "Sent media would exceed max_media_bytes ({limit})."
                )));
            }
            self.video.calls += 1;
            r.sent.push(Sent {
                bytes: data.len(),
                media_type: clip.media_type.into(),
                width: r.width,
                height: r.height,
            });
            let result = callback(|| provider.recognize(&data, &clip));
            let seconds = result
                .as_ref()
                .ok()
                .and_then(|a| a.seconds)
                .filter(|s| s.is_finite() && *s >= 0.)
                .unwrap_or(length);
            let uploaded = result
                .as_ref()
                .ok()
                .and_then(|a| a.uploaded_bytes)
                .unwrap_or(if local {
                    clip.max_media_bytes
                } else {
                    data.len()
                });
            self.video.bytes = self.video.bytes.saturating_add(uploaded);
            let item = &mut out.doc.metadata.fields.get_mut("media").expect("inventory")[index];
            item["uploaded_bytes"] = json!(uploaded);
            item["seconds_sent"] = json!(seconds);
            self.video.seconds += seconds;
            self.video.requests = self
                .video
                .requests
                .saturating_add(result.as_ref().ok().and_then(|a| a.requests).unwrap_or(1));
            let mut answer = result?;
            if let Some(sent) = answer.sent.take() {
                r.sent = sent;
            }
            self.tokens(answer.input_tokens, answer.output_tokens);
            answer
        };
        if let Some(model) = answer.model.as_ref().filter(|m| !m.is_empty()) {
            r.model.clone_from(model)
        }
        if let Some(warning) = &answer.warning {
            self.incomplete = true;
            out.warn(warning.clone());
        }
        if let Some(reason) = answer.failed {
            if reason.starts_with("Reached max_video_calls") {
                self.video.limited += 1;
                self.incomplete = true;
            }
            return Err(Error::Invalid(reason));
        }
        if answer.refused {
            r.status = ReadStatus::Refused;
            return Ok(());
        }
        if answer.cut {
            r.status = ReadStatus::Cut;
            return Ok(());
        }
        answer.statements.retain(|s| !s.text.trim().is_empty());
        if answer.statements.is_empty() {
            r.status = ReadStatus::Empty;
            return Ok(());
        }
        if answer.statements.len() > out.limits.max_blocks.saturating_sub(out.doc.blocks.len())
            || answer
                .statements
                .iter()
                .any(|s| !valid(s, length, clip.media_type == "audio/wav"))
        {
            return Err(Error::Invalid(
                "The answer has invalid timestamps, kinds or too many statements.".into(),
            ));
        }
        answer
            .statements
            .sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
        let mut timings = Vec::new();
        let mut blocks = Vec::new();
        let mut available = out
            .limits
            .max_output_bytes
            .saturating_sub(out.doc.content.len());
        for statement in &answer.statements {
            let block = out.doc.blocks.len() + blocks.len();
            let line = statement.line();
            let Some(left) = available.checked_sub(line.len() + 2) else {
                return Err(Error::Invalid(
                    "The recording answer exceeds max_output_bytes.".into(),
                ));
            };
            available = left;
            timings.push(
                json!({"block":block,"kind":statement.kind,"start_seconds":statement.start_seconds,
                "end_seconds":statement.end_seconds}),
            );
            blocks.push(line);
        }
        if !r.sent.is_empty() && answer.warning.is_none() {
            answer.input_tokens = 0;
            answer.output_tokens = 0;
            answer.seconds = Some(0.);
            answer.requests = Some(0);
            answer.uploaded_bytes = Some(0);
            if Services::write(key, &answer).is_err() {
                out.warn("Video cache write failed.".into())
            }
        }
        out.doc.metadata.fields.get_mut("media").expect("inventory")[index]["statements"] =
            Value::Array(timings);
        for line in blocks {
            out.reading = Some(out.doc.readings.len());
            let result = out.block(&line, Kind::Text, r.source.clone(), None);
            out.reading = None;
            result?;
        }
        r.status = ReadStatus::Read;
        Ok(())
    }
}

fn valid(s: &Statement, length: f64, audio: bool) -> bool {
    (matches!(s.kind.as_str(), "speech" | "action") || (!audio && s.kind == "screen"))
        && (0.0..length).contains(&s.start_seconds)
        && s.end_seconds
            .is_none_or(|end| (s.start_seconds..=length).contains(&end))
}

impl Statement {
    fn line(&self) -> String {
        let label = match self.kind.as_str() {
            "speech" => "speech",
            "screen" => "on-screen text",
            _ => "action",
        };
        let time = match self.end_seconds {
            Some(end) => format!("{}–{} s", self.start_seconds, end),
            None => format!("{} s", self.start_seconds),
        };
        let mut line = format!("Model reading ({label}, {time}) — ");
        for c in self.text.trim().chars() {
            // Keep a single line and neutralize active Markdown in model text.
            if "\\[]!*_<>\x60|".contains(c) {
                line.push('\\')
            }
            line.push(if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            });
        }
        line
    }
}
