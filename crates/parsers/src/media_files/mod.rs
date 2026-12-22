//! The media a document actually places, in document order. A poster is a
//! picture in its own right. Neither an unused ZIP member nor a hyperlink to
//! a web page is a recording. Never resolve a target outside this archive.
pub mod client;
mod container;
mod convert;
mod reading;
pub use reading::{Clip, Statement, VideoAnswer, VideoReader};
pub(crate) use reading::{Playback, is_media};
mod drawing;
pub(crate) use drawing::{MEDIA, names};
mod odp;

use crate::services::Session;
use bytes::Bytes;
use container::Header;
use doctwill_core::{Builder, Limits, Source};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};
use zip::{CompressionMethod, ZipArchive};

type Package<'a> = ZipArchive<Cursor<&'a [u8]>>;

/// The package part is read at most once even for a logo-like repeated clip.
#[derive(Default)]
pub(crate) struct Inventory {
    files: HashMap<String, File>,
    items: Vec<(Value, Option<Job>)>,
    reading: bool,
    used: usize,
    over: usize,
    slides: Option<HashMap<String, usize>>,
}

struct Job {
    source: Source,
    kind: &'static str,
    linked: bool,
    file: File,
}

#[derive(Clone, Default)]
struct File {
    /// Offset and checksum of a member that is already in the document.
    stored: Option<(usize, u32)>,
    data: Bytes,
    header: Header,
    size: Option<u64>,
    reason: Option<String>,
}

enum Target<'a> {
    Part(&'a str),
    Inline(&'a str),
    Link,
    Missing,
}

struct Place<'a> {
    source: Source,
    shape: Option<&'a str>,
    kind: &'static str,
    hidden: bool,
}

impl Inventory {
    pub fn new(session: &Session<'_>) -> Self {
        Self {
            reading: session.services.video.is_some(),
            ..Self::default()
        }
    }

    fn add(
        &mut self,
        package: &mut Package<'_>,
        limits: &Limits,
        place: Place<'_>,
        target: Target<'_>,
    ) {
        if self.items.len() >= limits.max_entries {
            self.over += 1;
            return;
        }
        // Hidden items count, but even a name can reveal hidden words.
        if place.hidden {
            self.items.push((json!({"hidden": true}), None));
            return;
        }
        let linked = matches!(target, Target::Link);
        let file: &File = match target {
            Target::Part(name) => self.files.entry(name.to_owned()).or_insert_with(|| {
                let mut file = File::default();
                if let Err(reason) = file.open(package, name, limits, &mut self.used, self.reading)
                {
                    file.reason = Some(reason);
                }
                file
            }),
            Target::Inline(encoded) => &File::inline(encoded, limits, &mut self.used),
            Target::Link => &File::default(),
            Target::Missing => &File {
                reason: Some("The media part is missing.".into()),
                ..File::default()
            },
        };
        let h = &file.header;
        let kind = h.kind.unwrap_or(place.kind);
        let mut item = json!({
            "source":place.source,
            "shape":place.shape,
            "kind":kind,
            "linked":linked,
            "bytes":file.size,
            "format":h.format,
            "duration_seconds":h.duration_seconds,
            "width":h.width,
            "height":h.height,
        });
        if let Some(reason) = &file.reason {
            item["reason"] = json!(reason);
        }
        let job = self.reading.then(|| Job {
            source: place.source,
            kind,
            linked,
            file: file.clone(),
        });
        self.items.push((item, job));
    }

    pub fn report(mut self, out: &mut Builder, session: &mut Session<'_>, bytes: &Bytes) {
        self.items
            .sort_by_key(|(item, _)| item["source"]["slide"].as_u64().unwrap_or(u64::MAX));
        let mut items = Vec::with_capacity(self.items.len());
        for (index, (item, job)) in self.items.into_iter().enumerate() {
            if let Some(mut job) = job {
                if let Some((start, _)) = job.file.stored {
                    // This range was checked against this very package in open().
                    let size = job.file.size.unwrap_or_default() as usize;
                    job.file.data = bytes.slice(start..start + size);
                }
                session.video.push(index, job);
            }
            items.push(item);
        }
        if self.over > 0 {
            items.push(json!({"omitted":self.over,"reason":"More media than max_entries allows."}));
            if self.reading {
                session.incomplete = true;
                out.warn("Video readings omitted past max_entries.".into());
            }
        }
        if !items.is_empty() {
            out.field("media", items);
        }
    }
}

impl File {
    fn open(
        &mut self,
        package: &mut Package<'_>,
        name: &str,
        limits: &Limits,
        used: &mut usize,
        reading: bool,
    ) -> Result<(), String> {
        // A cloned archive shares its index, and the cursor borrows the
        // original buffer. Stored media can have a movie box after a very
        // large payload. Inspect it in place, even past the unpacking budget.
        let source = package.clone().into_inner().into_inner();
        let part = package
            .by_name(name)
            .map_err(|_| "The media part is missing.")?;
        let size = part.size();
        self.size = Some(size);
        if part.compression() == CompressionMethod::Stored
            && !part.encrypted()
            && part.compressed_size() == size
        {
            let start = part
                .data_start()
                .and_then(|at| usize::try_from(at).ok())
                .ok_or("Missing media offset.")?;
            let slice = source
                .get(start..)
                .and_then(|s| s.get(..usize::try_from(size).ok()?))
                .ok_or("The stored media part is truncated.")?;
            self.header = Header::inspect(slice);
            if reading {
                self.stored = Some((start, part.crc32()));
            }
            return Ok(());
        }
        let max = limits.max_media_bytes;
        if size > max.saturating_sub(*used) as u64 {
            return Err(format!("Embedded media exceed max_media_bytes ({max})."));
        }
        *used += size as usize;
        let mut bytes = Vec::new();
        part.take(size.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|_| "The media part cannot be read.")?;
        if bytes.len() as u64 != size {
            return Err("The media part has the wrong length.".into());
        }
        self.header = Header::inspect(&bytes);
        if reading {
            self.data = Bytes::from(bytes)
        }
        Ok(())
    }

    fn inline(encoded: &str, limits: &Limits, used: &mut usize) -> Self {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let max = limits.max_media_bytes;
        let left = max.saturating_sub(*used);
        let data: Vec<_> = encoded
            .bytes()
            .filter(|b| !b.is_ascii_whitespace())
            .take(left.saturating_add(2).saturating_mul(4) / 3 + 1)
            .collect();
        if data.len() > left.saturating_add(2).saturating_mul(4) / 3 {
            return Self {
                reason: Some(format!("Embedded media exceed max_media_bytes ({max}).")),
                ..Self::default()
            };
        }
        match STANDARD.decode(data) {
            Ok(bytes) if bytes.len() <= left => {
                *used += bytes.len();
                Self {
                    size: Some(bytes.len() as u64),
                    header: Header::inspect(&bytes),
                    data: Bytes::from(bytes),
                    ..Self::default()
                }
            }
            _ => Self {
                reason: Some("The inline media are invalid or too large.".into()),
                ..Self::default()
            },
        }
    }
}
