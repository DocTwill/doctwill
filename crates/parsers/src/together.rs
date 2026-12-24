//! All pictures of one file, asked for together.
//!
//! With a recognizer that takes several pictures at the same time, a file with pictures is gone
//! through twice. The first time only collects: each picture that comes to be read leaves what is to
//! be sent, and a stand-in takes the place of its text. Then all of them are asked for, many at the
//! same time. The second time the file is read as ever, and each picture finds its answer waiting. So
//! the document is the one that asking at each place would have given, in every format.
use super::ahead::Ahead;
use super::reading::{Ask, Verdict, verdict};
use super::{Answer, PictureRequest, Recognizer, Services, Session};
use crate::picture;
use bytes::Bytes;
use doctwill_core::{Builder, Error, ReadStatus, Reading, Result, callback, cancel, invalid};
use std::{
    collections::{HashMap, HashSet},
    io::ErrorKind,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{RecvTimeoutError, channel},
    },
    thread,
    time::Duration,
};

/// When the collected pictures reach this many bytes, they are sent, and the collecting goes on.
const HELD: usize = 256 << 20;

/// The text of every picture while a file is gone through only for its pictures. Nobody sees it.
pub(super) fn stand_in() -> Answer {
    Answer {
        text: "picture".into(),
        ..Answer::default()
    }
}

/// Whether an answer says itself that not every word is certain. Then a second reading shows where the
/// first one has guessed: of the words that were wrong without a word about it, every second one.
pub(super) fn doubtful(answer: &Answer) -> bool {
    matches!(answer.legibility.as_deref(), Some("partly" | "poor"))
        && matches!(verdict(answer), Verdict::Text(..))
}

/// A picture that waits to be sent.
struct Waiting {
    id: String,
    picture: Vec<u8>,
    neighbors: Vec<Vec<u8>>,
}

/// What came back for one piece.
pub(super) struct Reply {
    pub answer: Result<Answer>,
    /// False for a picture that was not asked for, because a wrong setting had ended the rest.
    pub asked: bool,
}

/// What came back, until the reader reaches the place of each picture.
#[derive(Default)]
pub(crate) struct Given {
    answers: HashMap<String, Reply>,
    /// Those of the second reading, by the same digest of the piece.
    seconds: HashMap<String, Reply>,
    /// The pieces of each picture, by the digest of its pixels and without their bytes.
    pieces: HashMap<String, Vec<Ask>>,
    /// The pages of a PDF that were drawn, by their index.
    drawn: HashMap<usize, Drawn>,
    /// The pictures that were decoded, by the digest of their files.
    known: HashMap<String, Known>,
}

/// What is known of a picture once it was decoded, so that nobody has to do it again.
#[derive(Clone)]
pub(crate) struct Known {
    pub drawn: Drawn,
    /// What its decoder had to say.
    pub warnings: Vec<String>,
    /// Why it is not sent.
    pub skip: Option<&'static str>,
}

/// A page or a picture that was asked for when the file was gone through.
#[derive(Clone)]
pub(crate) struct Drawn {
    pub width: u32,
    pub height: u32,
    pub sha256: String,
}

impl Drawn {
    fn of(reading: &Reading) -> Self {
        Self {
            width: reading.width,
            height: reading.height,
            sha256: reading.sha256.clone(),
        }
    }
}

impl Given {
    /// Whether the answers to all pieces of a picture are there.
    fn there(&self, picture: &str, memo: &HashMap<String, Answer>) -> bool {
        let there = |p: &Ask| self.answers.contains_key(&p.id) || memo.contains_key(&p.id);
        (self.pieces.get(picture)).is_some_and(|pieces| pieces.iter().all(there))
    }

    pub(super) fn asked(answer: Result<Answer>) -> Reply {
        Reply {
            answer,
            asked: true,
        }
    }

    pub(super) fn take(&mut self, id: &str) -> Option<Reply> {
        self.answers.remove(id)
    }

    pub(super) fn second(&mut self, id: &str) -> Option<Reply> {
        self.seconds.remove(id)
    }

    /// The pieces of a picture, if the answers to all of them are there.
    pub(super) fn pieces(
        &mut self,
        picture: &str,
        memo: &HashMap<String, Answer>,
    ) -> Option<Vec<Ask>> {
        let there = self.there(picture, memo);
        self.pieces.remove(picture).filter(|_| there)
    }
}

/// The pictures of a file that is gone through only for them.
#[derive(Default)]
pub(crate) struct Gathered {
    /// The path of the file, and whether pictures of it were asked for before.
    file: String,
    again: bool,
    /// The threads that make pictures ready beside this.
    pub(super) ahead: Ahead,
    waiting: Vec<Waiting>,
    /// The bytes that wait.
    held: usize,
    /// Every piece that was collected, sent or not.
    met: HashSet<String>,
    /// Whether any picture came to be read, also one that is not sent.
    pub(super) seen: bool,
    /// Answers of earlier reads, out of the cache.
    memo: HashMap<String, Answer>,
    given: Given,
}

impl Gathered {
    /// The pieces that one picture was cut into.
    pub(super) fn made(&mut self, picture: String, pieces: &[Ask]) {
        let pieces = pieces.iter().map(|piece| Ask {
            id: piece.id.clone(),
            sent: piece.sent.clone(),
            bytes: Vec::new(),
        });
        self.given.pieces.insert(picture, pieces.collect());
    }

    /// What there is to say of a picture, by the digest of its file.
    pub(super) fn know(&mut self, key: String, known: Known) {
        self.given.known.insert(key, known);
    }

    pub(super) fn kept(&mut self, id: String, answer: &Answer) {
        self.memo.insert(id, answer.clone());
    }

    /// One more piece to ask for. The same one twice is asked for once.
    pub(super) fn add(
        &mut self,
        id: String,
        picture: Vec<u8>,
        neighbors: &[Vec<u8>],
        recognizer: &dyn Recognizer,
    ) -> Result<()> {
        if !self.met.insert(id.clone()) {
            return Ok(());
        }
        self.held += picture.len() + neighbors.iter().map(Vec::len).sum::<usize>();
        self.waiting.push(Waiting {
            id,
            picture,
            neighbors: neighbors.to_vec(),
        });
        if self.held < HELD {
            return Ok(());
        }
        self.send(recognizer)
    }

    /// The pictures whose answers are not sure, all of them once more.
    fn send_again(&mut self, waiting: Vec<Waiting>, recognizer: &dyn Recognizer) -> Result<()> {
        let unsure = |w: &Waiting| {
            let first = self.given.answers.get(&w.id);
            first.is_some_and(|reply| reply.answer.as_ref().is_ok_and(doubtful))
        };
        let mut again: Vec<Waiting> = waiting.into_iter().filter(unsure).collect();
        let profile = picture::profile(callback(|| recognizer.profile()));
        let workers = thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8);
        let share = again.len().div_ceil(workers).max(1);
        thread::scope(|scope| {
            for some in again.chunks_mut(share) {
                scope.spawn(move || {
                    for w in some {
                        w.picture = picture::other_size(&w.picture, profile).unwrap_or_default();
                    }
                });
            }
        });
        again.retain(|w| !w.picture.is_empty());
        let replies = self.ask(&again, recognizer)?;
        for (Waiting { id, .. }, reply) in again.into_iter().zip(replies) {
            self.given.seconds.insert(id, reply);
        }
        Ok(())
    }

    fn answered(&self) -> bool {
        self.given.answers.values().any(|r| r.answer.is_ok())
    }

    fn ask(&mut self, waiting: &[Waiting], recognizer: &dyn Recognizer) -> Result<Vec<Reply>> {
        if waiting.is_empty() {
            return Ok(Vec::new());
        }
        let pictures: Vec<PictureRequest> = (waiting.iter())
            .map(|w| PictureRequest {
                picture: &w.picture,
                neighbors: &w.neighbors,
            })
            .collect();
        let again = std::mem::replace(&mut self.again, true);
        ask(&pictures, recognizer, &self.file, again)
    }

    fn send(&mut self, recognizer: &dyn Recognizer) -> Result<()> {
        self.held = 0;
        let waiting = std::mem::take(&mut self.waiting);
        let replies = self.ask(&waiting, recognizer)?;
        let sentence = replies.iter().find_map(|reply| match &reply.answer {
            Err(Error::Option(sentence)) => Some(sentence.clone()),
            _ => None,
        });
        for (Waiting { id, .. }, reply) in waiting.iter().zip(replies) {
            self.given.answers.insert(id.clone(), reply);
        }
        match sentence {
            // Nothing was answered, and nothing more will be.
            Some(sentence) if !self.answered() => Err(Error::Option(sentence)),
            Some(_) => Ok(()),
            None => self.send_again(waiting, recognizer),
        }
    }
}

/// One reply for each picture. An end of the read by the caller ends this, too.
fn ask(
    pictures: &[PictureRequest],
    recognizer: &dyn Recognizer,
    file: &str,
    again: bool,
) -> Result<Vec<Reply>> {
    callback(|| recognizer.before_sending(file, pictures, again))?;
    let answers = callback(|| recognizer.recognize_many(pictures));
    let sentence = answers.iter().flatten().find_map(|answer| match answer {
        Err(Error::Option(sentence)) => Some(sentence.clone()),
        _ => None,
    });
    let mut answers = answers.into_iter();
    let reply = |_| match (answers.next().flatten(), &sentence) {
        (Some(Err(Error::Io(error))), _) if error.kind() == ErrorKind::Interrupted => {
            Err(Error::Io(error))
        }
        (Some(answer), _) => Ok(Given::asked(answer)),
        (None, Some(sentence)) => Ok(Reply {
            answer: Err(Error::Option(sentence.clone())),
            asked: false,
        }),
        (None, None) => {
            let reason = "the OCR provider gave no answer for this picture";
            Ok(Given::asked(Err(invalid(reason))))
        }
    };
    pictures.iter().map(reply).collect()
}

impl Session<'_> {
    /// A picture that nobody reads, but that the caller can get when the file is read.
    pub(crate) fn passed(&mut self) {
        if let Some(gathered) = &mut self.gathered {
            gathered.seen = true;
        }
    }

    /// A page of a PDF that need not be drawn: its answer is there.
    pub(crate) fn drawn(&self, page: usize) -> Option<Drawn> {
        let drawn = self.given.drawn.get(&page)?;
        let known =
            self.seen.contains_key(&drawn.sha256) || self.given.there(&drawn.sha256, &self.memo);
        // A caller who wants the pictures themselves gets this one, too.
        (known && !self.options.extract_images).then(|| drawn.clone())
    }

    /// The page that was read last, while a file is gone through for its pictures.
    pub(crate) fn drew(&mut self, page: usize, out: &Builder) {
        if let Some(gathered) = &mut self.gathered
            && let Some(reading) = out.doc.readings.last()
        {
            gathered.given.drawn.insert(page, Drawn::of(reading));
        }
    }

    /// The picture that was read last, by the digest of its file, while a file is gone through for its pictures.
    pub(crate) fn decoded(&mut self, key: &str, warnings: Vec<String>, out: &Builder) {
        if let Some(gathered) = &mut self.gathered
            && let Some(reading) = out.doc.readings.last()
        {
            let known = Known {
                drawn: Drawn::of(reading),
                warnings,
                skip: self
                    .skipped
                    .filter(|_| reading.status == ReadStatus::NoText),
            };
            gathered.know(key.to_owned(), known);
        }
    }

    /// A picture that need not be decoded: what there is to say of it, and its answer, are there.
    pub(crate) fn known(&self, key: &str) -> Option<Known> {
        let known = self.given.known.get(key)?;
        let sha = &known.drawn.sha256;
        let there = known.skip.is_some()
            || self.seen.contains_key(sha)
            || self.given.there(sha, &self.memo);
        there.then(|| known.clone())
    }
}

impl Services {
    /// Reads a file into `out`. `session` makes a new session for these services.
    pub(super) fn parsed<'a>(
        &'a self,
        out: &mut Builder,
        bytes: Bytes,
        path: &Path,
        session: impl for<'s> Fn(&'s Services) -> Session<'s>,
    ) -> Result<Session<'a>> {
        let named = || match &self.shown {
            Some(shown) => shown.to_string(),
            None => path.to_string_lossy().into_owned(),
        };
        let several = |r: &std::sync::Arc<dyn Recognizer>| callback(|| r.at_once()) > 1;
        let Some(recognizer) = self.ocr.as_ref().filter(|r| several(r)) else {
            // Texts for pictures that the file does not have change nothing.
            let sought = self.readings.is_some() && self.ocr.is_none();
            let blank = sought.then(|| out.blank());
            let mut read = session(self);
            if self.ocr.is_some() {
                read.path = named();
            }
            let result = crate::parse(out, bytes.clone(), &mut read);
            if let Some(blank) = blank.filter(|_| read.only_told() && read.stats.supplied == 0) {
                *out = blank;
                read = session(self);
                read.plain = true;
                crate::parse(out, bytes, &mut read)?;
                return Ok(read);
            }
            return result.map(|()| read);
        };
        let blank = out.blank();
        let gather = |out: &mut Builder, session: &mut Session| {
            session.gathered = Some(Gathered {
                file: named(),
                ..Gathered::default()
            });
            crate::parse(out, bytes.clone(), session)?;
            session.settle(true)?;
            Ok::<_, Error>(session.gathered.take().unwrap_or_default())
        };
        let mut gathered = if self.video.is_some() {
            // A recording is asked for when the file is read, not when it is gone through.
            let services = Self {
                video: None,
                ..self.clone()
            };
            gather(out, &mut session(&services))?
        } else {
            let mut session = session(self);
            let gathered = gather(out, &mut session)?;
            // There was nothing to wait for: this is the document. What a caller gets of the
            // pictures themselves is kept when the file is read, not when it is gone through.
            let kept = session.options.extract_images && gathered.seen;
            if gathered.met.is_empty() && !kept && !gathered.ahead.used() {
                return Ok(session);
            }
            gathered
        };
        gathered.send(recognizer.as_ref())?;
        *out = blank;
        let mut session = session(self);
        session.answered = gathered.answered();
        session.memo = gathered.memo;
        session.given = gathered.given;
        crate::parse(out, bytes.clone(), &mut session)?;
        // The other pieces of a picture were under way when one of them was refused or cut short.
        // Nobody needs their answers, but they were asked for.
        let answers = std::mem::take(&mut session.given.answers);
        let seconds = std::mem::take(&mut session.given.seconds);
        for left in answers.into_values().chain(seconds.into_values()) {
            session.stats.calls += u64::from(left.asked);
            if let Ok(answer) = left.answer {
                session.tokens(answer.input_tokens, answer.output_tokens);
            }
        }
        Ok(session)
    }
}

/// Asks for each picture in a thread. As soon as one has its answer, the next one starts.
pub(super) fn each<R: Recognizer + ?Sized>(
    recognizer: &R,
    pictures: &[PictureRequest],
) -> Vec<Option<Result<Answer>>> {
    let next = AtomicUsize::new(0);
    // No further picture is asked for: a setting is wrong, or the caller has ended the read.
    let ended = AtomicBool::new(false);
    let mut answers: Vec<_> = pictures.iter().map(|_| None).collect();
    let mut stopped = None;
    thread::scope(|scope| {
        let (sender, receiver) = channel();
        for _ in 0..recognizer.at_once().clamp(1, pictures.len().max(1)) {
            let (sender, next, ended) = (sender.clone(), &next, &ended);
            scope.spawn(move || {
                while !ended.load(Ordering::Relaxed) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(shown) = pictures.get(index) else {
                        break;
                    };
                    let answer = recognizer.recognize(shown.picture, shown.neighbors);
                    if let Err(Error::Option(_)) = &answer {
                        ended.store(true, Ordering::Relaxed);
                    }
                    if sender.send((index, answer)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);
        loop {
            match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok((index, answer)) => answers[index] = Some(answer),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    if let Err(error) = cancel::check() {
                        ended.store(true, Ordering::Relaxed);
                        stopped = Some(error);
                    }
                }
            }
        }
    });
    if let Some(error) = stopped {
        return vec![Some(Err(error.into()))];
    }
    answers
}
