//! A single producer reserves bytes before reading a member. Workers replace the
//! reservation with the bytes they keep. Only the consumer waits for input order.
use super::{BatchItem, BatchOptions, Input};
use crate::{Error, Loader, Result, reading};
use std::{
    cell::OnceCell,
    collections::VecDeque,
    io,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

struct Job {
    index: usize,
    path: String,
    input: Input,
    reservation: usize,
}

struct Ready<T> {
    item: BatchItem<T>,
    bytes: usize,
}

struct State<T> {
    jobs: VecDeque<Job>,
    // A slot is assigned in input order and removed only from the front.
    first: usize,
    slots: VecDeque<Option<Box<Ready<T>>>>,
    active: usize,
    bytes: usize,
    done: bool,
    error: Option<Error>,
    waiting: usize,
    outside: bool,
    signal: Signal,
}

// Python runs signal handlers only on the main thread. One worker at a
// time may enter Python after a check. As soon as it has the GIL the next
// check can start, so concurrent requests can still overlap during I/O.
#[derive(PartialEq)]
enum Signal {
    Idle,
    Checking,
    Checked,
    Attaching,
}

trait Control: Send + Sync {
    fn stop(&self, error: Error);
    fn before_ocr(&self) -> Result<()>;
    fn start_ocr(&self) -> Result<()>;
}

thread_local! {
    static CURRENT: OnceCell<Arc<dyn Control>> = const { OnceCell::new() };
}

/// A Python callback can run on the caller or on a dedicated batch thread.
/// In a batch deliver the first interruption ahead of any outstanding file.
#[doc(hidden)]
pub fn stop_batch(error: Error) -> Error {
    CURRENT.with(|cell| {
        let Some(batch) = cell.get() else {
            return error;
        };
        batch.stop(error);
        io::Error::from(io::ErrorKind::Interrupted).into()
    })
}

#[doc(hidden)]
pub fn before_ocr() -> Result<()> {
    CURRENT.with(|cell| cell.get().map_or(Ok(()), |batch| batch.before_ocr()))
}

/// After before_ocr(), holding the interpreter lock.
#[doc(hidden)]
pub fn start_ocr() -> Result<()> {
    CURRENT.with(|cell| cell.get().map_or(Ok(()), |batch| batch.start_ocr()))
}

impl<T: Send> Control for Window<T> {
    fn stop(&self, error: Error) {
        let mut state = self.lock();
        if self.check().is_ok() {
            state.error = Some(error);
            self.cancel_locked();
        }
    }

    fn before_ocr(&self) -> Result<()> {
        let mut state = self.lock();
        state.waiting += 1;
        self.ready.notify_one();
        while !(state.signal == Signal::Checked || (state.outside && state.signal == Signal::Idle))
        {
            self.check()?;
            state = self
                .checked
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.waiting -= 1;
        state.signal = Signal::Attaching;
        self.check()
    }

    fn start_ocr(&self) -> Result<()> {
        let mut state = self.lock();
        state.signal = Signal::Idle;
        if state.waiting > 0 {
            if state.outside {
                self.checked.notify_one();
            } else {
                self.ready.notify_one();
            }
        }
        self.check()
    }
}

impl<T> State<T> {
    fn fits(&self, bytes: usize, limit: usize, workers: usize) -> bool {
        self.active < workers
            && (self.slots.is_empty() || bytes <= limit.saturating_sub(self.bytes))
    }
}

pub(super) struct Window<T> {
    options: BatchOptions,
    ocr: bool,
    state: Mutex<State<T>>,
    room: Condvar,
    work: Condvar,
    ready: Condvar,
    checked: Condvar,
    cancelled: Arc<AtomicBool>,
}

impl<T> Window<T> {
    pub(super) fn new(options: BatchOptions, ocr: bool) -> Self {
        Self {
            options,
            ocr,
            state: Mutex::new(State {
                jobs: VecDeque::new(),
                first: 0,
                slots: VecDeque::new(),
                active: 0,
                bytes: 0,
                done: false,
                error: None,
                waiting: 0,
                outside: false,
                signal: Signal::Idle,
            }),
            room: Condvar::new(),
            work: Condvar::new(),
            ready: Condvar::new(),
            checked: Condvar::new(),
            cancelled: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn cancel(&self) {
        // Change the predicate under the same lock as the waits.
        let _state = self.lock();
        self.cancel_locked();
    }

    fn cancel_locked(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.room.notify_all();
        self.work.notify_all();
        self.ready.notify_all();
        self.checked.notify_all();
    }

    pub(super) fn register(self: &Arc<Self>)
    where
        T: Send + 'static,
    {
        doctwill_core::cancel::register(self.cancelled.clone());
        CURRENT.with(|cell| assert!(cell.set(self.clone()).is_ok()));
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::Interrupted).into());
        }
        Ok(())
    }

    pub(super) fn submit(
        &self,
        path: String,
        bytes: usize,
        archive_bytes: usize,
        read: impl FnOnce() -> Input,
    ) -> Result<()> {
        let reservation = bytes.saturating_add(path.capacity() + size_of::<Job>());
        let limit = self.options.max_batch_bytes.saturating_sub(archive_bytes);
        let mut state = self.lock();
        // Even an input larger than the window can run alone. Per-file limits
        // apply independently. Never reserve worst-case output for small inputs.
        // An OCR request can cost money even if its result is never read.
        // Allow one group of workers to get ahead of the active group.
        while !state.fits(reservation, limit, self.options.workers)
            || (self.ocr && state.slots.len() >= 2 * self.options.workers)
        {
            self.check()?;
            state = self
                .room
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        self.check()?;
        state.bytes += reservation;
        state.active += 1;
        drop(state);

        // Archive decoders borrow the producer's stream. Do not lock out other
        // workers or the reader while reading a member from that stream.
        let input = read();
        let mut state = self.lock();
        self.check()?;
        let index = state.first + state.slots.len();
        state.slots.push_back(None);
        state.jobs.push_back(Job {
            index,
            path,
            input,
            reservation,
        });
        self.work.notify_one();
        Ok(())
    }

    pub(super) fn finish(&self, result: Result<()>) {
        let mut state = self.lock();
        state.done = true;
        if self.check().is_ok() {
            state.error = result.err();
        }
        self.work.notify_all();
        self.ready.notify_one();
    }

    fn job(&self) -> Option<Job> {
        let mut state = self.lock();
        while !self.cancelled.load(Ordering::Relaxed) {
            if let Some(job) = state.jobs.pop_front() {
                return Some(job);
            }
            if state.done {
                break;
            }
            state = self
                .work
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        None
    }

    pub(super) fn worker(
        &self,
        loader: &Loader,
        parse: impl Fn(&Loader, &str, Vec<u8>) -> Result<T>,
        size: fn(&T) -> usize,
    ) {
        while let Some(Job {
            index,
            path,
            input,
            mut reservation,
        }) = self.job()
        {
            let started = Instant::now();
            let read = || -> Result<_> {
                let data = input.read(|old, new| {
                    let mut state = self.lock();
                    state.bytes = state.bytes - old + new;
                    reservation = reservation - old + new;
                    if new < old {
                        self.room.notify_one();
                    }
                })?;
                self.check()?;
                let value = parse(loader, &path, data)?;
                let bytes = size(&value);
                Ok((value, bytes))
            };
            let (result, bytes) = match reading("batch item", read) {
                Ok((value, bytes)) => (Ok(value), bytes),
                Err(error) => (Err(error), 0),
            };
            let bytes = bytes + path.capacity() + size_of::<Ready<T>>();
            let item = BatchItem {
                path,
                result,
                duration: started.elapsed(),
            };
            let ready = Box::new(Ready { item, bytes });
            let mut state = self.lock();
            // Output expansion is known only now. Charge it immediately. At
            // most the already admitted workers can grow past the budget.
            state.bytes = state.bytes - reservation + bytes;
            state.active -= 1;
            let slot = index - state.first;
            state.slots[slot] = Some(ready);
            self.room.notify_one();
            if slot == 0 {
                self.ready.notify_one();
            }
        }
    }

    // Only after returning an item and checking signals can we let new
    // callbacks start while the caller is busy. Serialize entry into
    // Python just as when the caller is waiting, so a cancellation wins.
    pub(super) fn outside(&self, outside: bool) {
        if self.ocr {
            let mut state = self.lock();
            state.outside = outside;
            if outside && state.waiting > 0 {
                self.checked.notify_one();
            }
        }
    }

    pub(super) fn next(
        &self,
        timeout: Option<Duration>,
    ) -> std::result::Result<Option<Result<BatchItem<T>>>, super::Timeout> {
        let mut state = self.lock();
        // Returning from a timed wait makes the consumer check signals.
        // Only re-entry means the check succeeded. Closing wakes everyone.
        if state.signal == Signal::Checking {
            state.signal = Signal::Checked;
            self.checked.notify_one();
        }
        loop {
            if self.check().is_err() {
                return Ok(state.error.take().map(Err));
            }
            if state.slots.front().is_some_and(Option::is_some) {
                let ready = state.slots.pop_front().flatten().unwrap();
                state.first += 1;
                state.bytes -= ready.bytes;
                self.room.notify_one();
                return Ok(Some(Ok(ready.item)));
            }
            if state.slots.is_empty() && state.done {
                return Ok(state.error.take().map(Err));
            }
            if state.waiting > 0 && state.signal == Signal::Idle {
                state.signal = Signal::Checking;
                return Err(super::Timeout);
            }
            state = if let Some(wait) = timeout {
                let (state, waited) = self
                    .ready
                    .wait_timeout(state, wait)
                    .unwrap_or_else(PoisonError::into_inner);
                if waited.timed_out() {
                    return Err(super::Timeout);
                }
                state
            } else {
                self.ready
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Batch, Document};
    use doctwill_core::{Picture, Source};

    #[test]
    fn without_ocr_small_files_keep_moving_past_a_slow_one() {
        use std::sync::mpsc;
        let dir = tempfile::tempdir().unwrap();
        let files = (0..48)
            .map(|n| {
                let path = dir.path().join(format!("{n}.txt"));
                std::fs::write(&path, [n]).unwrap();
                path
            })
            .collect();
        let (ready, last) = mpsc::channel();
        let last = Mutex::new(last);
        let batch = Batch::launch(
            Loader::default(),
            crate::batch::Inputs::List(files),
            2.into(),
            false,
            move |_, _, data| {
                if data == [0] {
                    // The watchdog only makes a broken scheduler fail cleanly.
                    let completed = last.lock().unwrap();
                    for _ in 1..48 {
                        completed.recv_timeout(Duration::from_secs(5)).unwrap();
                    }
                } else {
                    ready.send(data[0]).unwrap();
                }
                Ok(data)
            },
            Vec::capacity,
        )
        .unwrap();
        let results: Vec<_> = batch.map(|item| item.unwrap().result.unwrap()[0]).collect();
        assert_eq!(results, (0..48).collect::<Vec<_>>());
    }

    #[test]
    fn count_inputs_then_content_and_media_until_delivery() {
        let window = Window::new(BatchOptions::from(4), false);
        let budget = 64 << 10;
        let size = 40 << 10;
        let data = vec![b'a'; size];
        window
            .submit("a.txt".into(), size, 0, || Input::Member(Ok(data)))
            .unwrap();
        assert!(!window.lock().fits(size, budget, 4));
        assert!(window.lock().fits(size / 2, budget, 4));
        window.finish(Ok(()));
        window.worker(
            &Loader::default(),
            |loader, path, data| {
                let mut doc = loader.load_bytes(path, data)?;
                doc.images.push(Picture {
                    id: "img-000000000000".into(),
                    source: Source::Document,
                    media_type: "image/png".into(),
                    data: "b".repeat(size),
                    sha256: String::new(),
                    width: 1,
                    height: 1,
                    object: "picture".into(),
                    places: Vec::new(),
                    skip: None,
                });
                Ok(doc)
            },
            Document::buffered_bytes,
        );
        assert!(window.lock().bytes >= 2 * size);
        assert!(!window.lock().fits(1, budget, 4));
        let _ = window.next(None).unwrap().unwrap().unwrap();
        assert_eq!(window.lock().bytes, 0);
        assert!(window.lock().fits(2 * budget, budget, 4));
    }

    #[test]
    fn a_panic_and_a_limit_belong_to_their_files() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = ["a", "b", "c", "d"]
            .map(|letter| {
                let path = dir.path().join(format!("{letter}.txt"));
                std::fs::write(&path, letter).unwrap();
                path
            })
            .into();
        let batch = Batch::launch(
            Loader::default(),
            crate::batch::Inputs::List(paths),
            BatchOptions {
                workers: 3,
                max_batch_bytes: 1,
            },
            false,
            |_, _, data| match data.as_slice() {
                b"b" => panic!("broken reader"),
                b"c" => Err(Error::Limit("max_blocks", 2)),
                _ => Ok(data),
            },
            Vec::capacity,
        )
        .unwrap();
        let mut results = batch.map(|item| item.unwrap().result);
        assert_eq!(results.next().unwrap().unwrap(), b"a");
        assert!(matches!(
            results.next(), Some(Err(Error::Invalid(reason)))
                if reason == "internal error while reading batch item"
        ));
        assert!(matches!(
            results.next(),
            Some(Err(Error::Limit("max_blocks", 2)))
        ));
        assert_eq!(results.next().unwrap().unwrap(), b"d");
        assert!(results.next().is_none());
    }
}
