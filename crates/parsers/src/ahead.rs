//! Pictures made ready on several cores while a file is gone through for them.
//!
//! To decode a picture, to look whether it can have text, to scale it and to write it as PNG takes ten to a hundred
//! times as long as to find it in its file. The first pass over a file needs nothing of that at once: it only collects.
//! So threads beside it do this work, and it takes what is ready in the order in which it came to the pictures.
//! Whatever is unusual about a picture, such as a damaged file or several pages, gives nothing here. The second pass
//! then meets it as if nobody had looked at it before.
use super::reading::Ask;
use super::together::{Drawn, Known};
use crate::{
    media,
    picture::{self, Profile},
    pictures,
};
use doctwill_core::{Format, Limits, quietly};
use image::RgbImage;
use std::{
    collections::BTreeMap,
    io::Cursor,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

/// Per-file reservation for outstanding work, including out-of-order results.
pub(super) const ROOM: usize = 64 << 20;
/// More threads than this find no work on a usual file.
const THREADS: usize = 16;

/// A picture as the first pass meets it.
pub(super) enum Raw {
    /// The file of a picture, and its digest.
    File(Vec<u8>, String),
    /// A picture that is decoded already, with the digest of its pixels, the height of its smallest lines, where that is
    /// known, and its file, where that can go out as it is.
    Pixels(Box<RgbImage>, String, Option<f32>, Option<Vec<u8>>),
}

pub(super) struct Job {
    pub raw: Raw,
    /// Whether small pictures are sent as well.
    pub all: bool,
    pub neighbors: Vec<Vec<u8>>,
    pub profile: &'static Profile,
    pub limits: Limits,
    /// How much of the room it takes.
    pub size: usize,
}

/// A picture that is ready.
pub(super) struct Ready {
    /// The digest of its file.
    pub key: Option<String>,
    pub known: Known,
    /// What is sent for it. Empty where nothing is.
    pub pieces: Vec<Ask>,
    pub neighbors: Vec<Vec<u8>>,
}

type Done = (usize, usize, Option<Ready>);

/// The threads, and what they have made ready.
pub(super) struct Ahead {
    /// The file is not gone through any more, and nobody waits for the rest.
    over: Arc<AtomicBool>,
    jobs: Sender<(usize, Job)>,
    taken: Arc<Mutex<Receiver<(usize, Job)>>>,
    back: Sender<Done>,
    ready: Receiver<Done>,
    threads: usize,
    /// How many pictures were given in, and how many were taken out in their order.
    given: usize,
    next: usize,
    /// Those that are ready before one that was given in earlier.
    early: BTreeMap<usize, (usize, Option<Ready>)>,
    room: usize,
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

impl Default for Ahead {
    fn default() -> Self {
        let (jobs, taken) = channel();
        let (back, ready) = channel();
        Self {
            over: Arc::default(),
            jobs,
            taken: Arc::new(Mutex::new(taken)),
            back,
            ready,
            threads: 0,
            given: 0,
            next: 0,
            early: BTreeMap::new(),
            room: 0,
        }
    }
}

impl Ahead {
    /// Whether any picture was given in.
    pub fn used(&self) -> bool {
        self.given > 0
    }

    /// Gives in a picture. Where the system has no thread for it, it is made ready here.
    pub fn begin(&mut self, job: Job, concurrency: usize) {
        let most = thread::available_parallelism()
            .map_or(1, usize::from)
            .min(concurrency)
            .min(THREADS);
        if self.threads < most && self.threads <= self.given - self.next {
            let (taken, back, over) = (self.taken.clone(), self.back.clone(), self.over.clone());
            let thread = thread::Builder::new().name("doctwill-picture".into());
            let started = thread.stack_size(8 << 20).spawn(move || {
                loop {
                    let job = taken.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((number, job)) = job else {
                        break;
                    };
                    let size = job.size;
                    if over.load(Ordering::Relaxed) || back.send((number, size, made(job))).is_err()
                    {
                        break;
                    }
                }
            });
            self.threads += usize::from(started.is_ok());
        }
        let number = self.given;
        self.given += 1;
        self.room += job.size;
        if self.threads == 0 {
            self.early.insert(number, (job.size, made(job)));
            return;
        }
        self.jobs
            .send((number, job))
            .expect("the receiver is kept here, too");
    }

    /// Whether so much is in work that the first pass has to wait.
    pub fn full(&self) -> bool {
        self.room >= ROOM || self.given - self.next >= THREADS * 2
    }

    pub fn fits(&self, bytes: usize) -> bool {
        bytes <= ROOM.saturating_sub(self.room)
    }

    /// The next picture in the order of the file. With `wait` it waits until that one is ready. None when there is
    /// nothing more to take now.
    pub fn next(&mut self, wait: bool) -> Option<Option<Ready>> {
        loop {
            if let Some((size, ready)) = self.early.remove(&self.next) {
                self.room -= size;
                self.next += 1;
                return Some(ready);
            }
            if self.next == self.given {
                return None;
            }
            let done = match wait {
                true => self.ready.recv().ok(),
                false => self.ready.try_recv().ok(),
            };
            let (number, size, ready) = done?;
            self.early.insert(number, (size, ready));
        }
    }
}

/// The size of a picture as its file tells it, for the kinds that hold one picture alone.
pub(super) fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    use Format::{Bmp, Gif, Jpeg, Png, Webp};
    let usual = matches!(pictures::identify(bytes)?, Png | Jpeg | Gif | Bmp | Webp);
    let reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format();
    let size = usual.then_some(reader)?.ok()?.into_dimensions().ok()?;
    // Larger than any limit: the usual way says so.
    (u64::from(size.0) * u64::from(size.1) <= 1 << 28).then_some(size)
}

/// The picture of a job. A decoder that panics gives none, like one that finds the file damaged.
fn made(job: Job) -> Option<Ready> {
    quietly(|| ready(job)).ok().flatten()
}

fn ready(job: Job) -> Option<Ready> {
    let Job {
        raw,
        all,
        neighbors,
        profile,
        limits,
        ..
    } = job;
    let (image, sha256, warnings, line, png, key) = match raw {
        Raw::File(bytes, key) => {
            let mut pages = pictures::decode(&bytes, &limits).ok()?;
            if pages.len() != 1 || pages.more {
                return None;
            }
            let mut page = pages.next()?.ok()?;
            if doctwill_pdf::decoders::jpeg_ends_early(&bytes) {
                page.warnings.push(media::EARLY_JPEG.into());
            }
            let image = picture::standard(page.image, page.turn);
            let sha256 = picture::digest(&image);
            (
                Box::new(image),
                sha256,
                page.warnings,
                None,
                None,
                Some(key),
            )
        }
        Raw::Pixels(image, sha256, line, png) => (image, sha256, Vec::new(), line, png, None),
    };
    let skip = media::idle(&image, all || key.is_none());
    let pieces = match skip {
        Some(_) => Vec::new(),
        None => {
            let line = line.or_else(|| picture::wanted_line(&image, profile));
            let pieces = picture::prepared(&image, line, profile, &limits, png).ok()?;
            pieces
                .into_iter()
                .map(|piece| Ask::new(piece, &neighbors))
                .collect()
        }
    };
    let drawn = Drawn {
        width: image.width(),
        height: image.height(),
        sha256,
    };
    Some(Ready {
        key,
        known: Known {
            drawn,
            warnings,
            skip,
        },
        pieces,
        neighbors,
    })
}
