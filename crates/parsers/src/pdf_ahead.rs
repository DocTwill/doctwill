//! Read the pages of a document ahead of their use, on a few threads.
//!
//! The library reads each page for itself once it has looked through all pages
//! for running headers, which is one of these passes, so a page can be read
//! before it is needed. The pages are still handed on one after the other, and
//! what depends on the pages before is done in their order: by one thread at a
//! time, or by the caller.
use std::{
    collections::BTreeMap,
    num::NonZero,
    panic::resume_unwind,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    thread,
};

/// Threads that read one document, with the thread of the caller.
const THREADS: usize = 4;
/// Pages that are read or ready, from the one that is needed. A page that takes
/// long holds nobody up as long as the others find pages to read. The library
/// keeps what it found on the last sixteen pages, and the caller asks for more.
const AHEAD: usize = 12;
/// One page is read by the caller.
pub const MIN_PAGES: usize = 2;
/// Bytes of drawing instructions in a document from which on helpers save more
/// time on the clock than they cost of processor time, for the look for hidden
/// text and the one for running heads. To start them and to fill the caches of
/// their processors costs up to a millisecond for each pass over the pages. The
/// look for hidden text is the first pass and loads the fonts, so there each
/// font counts as some bytes more. The pass that reads the text is worth it in
/// every document.
pub const HIDDEN: usize = 192 << 10;
pub const FONT: usize = 8 << 10;
pub const HEADS: usize = 32 << 10;
/// As much as the threads of a batch have.
const STACK: usize = 8 << 20;

/// Threads that help now, for all documents of the process. Several documents
/// at once share them, as their own threads already use the machine.
static HELPING: AtomicUsize = AtomicUsize::new(0);

/// The processors that the process may use. Linux reads several small files to tell them, which takes
/// longer than the start of a thread, and a file with pictures asks for each of its helpers. A process
/// that is forked while another thread asks for the first time asks again: nobody waits here.
fn cores() -> usize {
    static CORES: AtomicUsize = AtomicUsize::new(0);
    match CORES.load(Relaxed) {
        0 => {
            let cores = thread::available_parallelism().map_or(1, NonZero::get);
            CORES.store(cores, Relaxed);
            cores
        }
        cores => cores,
    }
}

pub struct Helpers(pub usize);

impl Helpers {
    /// Whether another thread may help now.
    pub fn free() -> bool {
        HELPING.load(Relaxed) < cores().min(THREADS) - 1
    }

    pub fn claim(wanted: usize) -> Self {
        if wanted == 0 {
            return Self(0);
        }
        let most = wanted.min(cores().min(THREADS) - 1);
        let mut given = 0;
        let _ = HELPING.fetch_update(Relaxed, Relaxed, |busy| {
            given = most.min((THREADS - 1).saturating_sub(busy));
            Some(busy + given)
        });
        Self(given)
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        HELPING.fetch_sub(self.0, Relaxed);
    }
}

struct State<T> {
    /// The page that the caller needs, and the first that nobody reads yet.
    needed: usize,
    next: usize,
    /// Pages that were read, but not completed.
    read: BTreeMap<usize, thread::Result<T>>,
    /// The page that is completed next, and whether a thread is at it.
    turn: usize,
    completing: bool,
    ready: BTreeMap<usize, thread::Result<T>>,
    closed: bool,
}

struct Pages<T, F, G> {
    count: usize,
    read: F,
    then: Mutex<G>,
    state: Mutex<State<T>>,
    changed: Condvar,
}

impl<T, F: Fn(usize) -> T, G: FnMut(usize, &mut T)> Pages<T, F, G> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State<T>>) -> MutexGuard<'a, State<T>> {
        let state = self.changed.wait(state);
        state.unwrap_or_else(PoisonError::into_inner)
    }

    /// Read the next page that may be read, if there is one.
    fn step<'a>(
        &'a self,
        mut state: MutexGuard<'a, State<T>>,
    ) -> Result<MutexGuard<'a, State<T>>, MutexGuard<'a, State<T>>> {
        let page = state.next;
        if state.closed || page >= self.count.min(state.needed + AHEAD) {
            return Err(state);
        }
        state.next += 1;
        drop(state);
        // The document guard is on the consumer's thread. A helper
        // must suppress the hook here before handing its panic back.
        let value = doctwill_core::quietly(|| (self.read)(page));
        let mut state = self.lock();
        state.read.insert(page, value);
        Ok(self.complete(state))
    }

    /// Complete the pages whose turn it is. A thread that is at it already
    /// takes those as well that came meanwhile.
    fn complete<'a>(&'a self, mut state: MutexGuard<'a, State<T>>) -> MutexGuard<'a, State<T>> {
        if state.completing {
            return state;
        }
        state.completing = true;
        while !state.closed {
            let page = state.turn;
            let Some(value) = state.read.remove(&page) else {
                break;
            };
            drop(state);
            let value = value.and_then(|mut value| {
                let mut then = self.then.lock().unwrap_or_else(PoisonError::into_inner);
                doctwill_core::quietly(|| then(page, &mut value)).map(|()| value)
            });
            state = self.lock();
            state.turn += 1;
            state.ready.insert(page, value);
            self.changed.notify_all();
        }
        state.completing = false;
        state
    }

    fn help(&self) {
        let mut state = self.lock();
        while !state.closed && state.next < self.count {
            state = self.step(state).unwrap_or_else(|state| self.wait(state));
        }
    }

    /// The page that the caller needs. It waits only for one that a thread reads
    /// or will read. A damaged file can have more pages than were counted, and a
    /// page is handed on once: the caller reads any other itself, as without help.
    fn take(&self, page: usize) -> T {
        let mut state = self.lock();
        state.needed = page;
        self.changed.notify_all();
        loop {
            if let Some(value) = state.ready.remove(&page) {
                drop(state);
                return value.unwrap_or_else(|panic| resume_unwind(panic));
            }
            if page >= self.count || page < state.turn {
                drop(state);
                let mut value = (self.read)(page);
                let mut then = self.then.lock().unwrap_or_else(PoisonError::into_inner);
                then(page, &mut value);
                return value;
            }
            state = self.step(state).unwrap_or_else(|state| self.wait(state));
        }
    }
}

/// Ends the help, also when the caller gives up.
struct Close<'a, T, F: Fn(usize) -> T, G: FnMut(usize, &mut T)>(&'a Pages<T, F, G>);

impl<T, F: Fn(usize) -> T, G: FnMut(usize, &mut T)> Drop for Close<'_, T, F, G> {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.changed.notify_all();
    }
}

/// Let `work` ask for all pages from the first to the last, each once. What it
/// gets is the result of `read`, which other threads may have called before.
pub fn in_order<T: Send, R>(
    count: usize,
    threads: bool,
    read: impl Fn(usize) -> T + Sync,
    work: impl FnOnce(&mut dyn FnMut(usize) -> T) -> R,
) -> R {
    in_turn(count, threads, read, |_, _| (), work)
}

/// The same with a second step for each page. `then` completes what `read` has
/// made of it. Other threads may call it too, but only for one page after the
/// other in their order, so that it can keep something for the pages behind.
pub fn in_turn<T: Send, R>(
    count: usize,
    threads: bool,
    read: impl Fn(usize) -> T + Sync,
    mut then: impl FnMut(usize, &mut T) + Send,
    work: impl FnOnce(&mut dyn FnMut(usize) -> T) -> R,
) -> R {
    let wanted = if threads && count >= MIN_PAGES {
        #[cfg(test)]
        tests::HELPED.set(tests::HELPED.get() + 1);
        count - 1
    } else {
        0
    };
    let helpers = Helpers::claim(wanted);
    if helpers.0 == 0 {
        drop(helpers);
        return work(&mut |page| {
            let mut value = read(page);
            then(page, &mut value);
            value
        });
    }
    with(helpers.0, count, read, then, work)
}

fn with<T: Send, R>(
    helpers: usize,
    count: usize,
    read: impl Fn(usize) -> T + Sync,
    then: impl FnMut(usize, &mut T) + Send,
    work: impl FnOnce(&mut dyn FnMut(usize) -> T) -> R,
) -> R {
    let state = State {
        needed: 0,
        next: 0,
        read: BTreeMap::new(),
        turn: 0,
        completing: false,
        ready: BTreeMap::new(),
        closed: false,
    };
    let pages = Pages {
        count,
        read,
        then: Mutex::new(then),
        state: Mutex::new(state),
        changed: Condvar::new(),
    };
    thread::scope(|scope| {
        let _close = Close(&pages);
        for _ in 0..helpers {
            let helper = thread::Builder::new().stack_size(STACK);
            // Without a thread the caller reads all pages alone.
            let _ = helper.spawn_scoped(scope, || pages.help());
        }
        work(&mut |page| pages.take(page))
    })
}

#[cfg(test)]
mod tests {
    use super::super::pdf_update::sample::{file, pages, stream};
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::time::Duration;

    thread_local! {
        /// Passes over pages with helpers, for the test that counts them.
        pub static HELPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn short_passes_have_helpers_only_in_documents_with_much_to_read() {
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned();
        let services = crate::Services::default();
        let cases = [
            (1 << 10, 1, 1),
            (HEADS, 1, 2),
            (HIDDEN, 1, 3),
            (1 << 10, HIDDEN / FONT, 2),
        ];
        for (size, count, passes) in cases {
            let names: String = (0..count).map(|i| format!("/F{i} {} 0 R", 3 + i)).collect();
            let filled = " ".repeat(size / 2);
            let page = |text: &str| {
                let entries = format!("/Resources<</Font<<{names}>>>>");
                let show = format!("BT /F0 12 Tf 50 700 Td ({text}) Tj ET{filled}");
                (entries, show)
            };
            let fonts = vec![font.clone(); count];
            let bytes = file(&[page("Harbour"), page("Lantern")], &fonts);
            HELPED.set(0);
            let path = std::path::Path::new("two.pdf");
            let doc = services.load(path, bytes, Default::default()).unwrap();
            assert!(doc.content.contains("Harbour") && doc.content.contains("Lantern"));
            assert_eq!(HELPED.get(), passes, "{size} {count}");
        }
    }

    /// What the threads rely on. The pages have a font F each that makes a
    /// letter of its own. One form has another F, one has no resources, and one
    /// shows a G that only the pages have, with a form inside.
    #[test]
    fn the_library_reads_pages_in_any_order() {
        let font = |letter: &str| {
            format!(
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica\
                 /Encoding<</Type/Encoding/Differences[65/{letter}]>>>>"
            )
        };
        let show = |font: &str, y| format!("BT /{font} Tf 50 {y} Td (A) Tj ET ");
        let form = |resources: &str, data: &str| {
            stream(&format!("/Subtype/Form/BBox[0 0 600 800]{resources}"), data)
        };
        let letters = ["B", "C", "D", "E", "H", "I"];
        let mut objects = vec![
            form("/Resources<</Font<</F 6 0 R>>>>", &show("F 11", 600)),
            form("", &show("F 11", 500)),
            form(
                "/Resources<</XObject<</X 3 0 R>>>>",
                &(show("G 11", 400) + "1 0 0 1 100 0 cm /X Do"),
            ),
            font("Z"),
        ];
        objects.extend(letters.map(font));
        let page = |i: usize| {
            let (f, g) = (7 + i, 7 + (i + 1) % 6);
            let entries = format!(
                "/Resources<</Font<</F {f} 0 R/G {g} 0 R>>/XObject<</X 3 0 R/Y 4 0 R/Z 5 0 R>>>>"
            );
            let forms = if i.is_multiple_of(2) {
                "/X Do /Y Do /Z Do"
            } else {
                "/Z Do /Y Do /X Do"
            };
            (entries, show("F 12", 700) + forms)
        };
        let all: Vec<_> = (0..6).map(page).collect();
        let read = |order: [usize; 6]| {
            let pdf = pages(&all, &objects);
            let read = |page| {
                let spans = pdf.extract_spans(page).unwrap().into_iter();
                let spans = spans.map(|s| (s.text, s.bbox, s.sequence, s.char_x_offsets));
                let text = pdf.to_markdown(page, &Default::default()).unwrap();
                (page, (spans.collect::<Vec<_>>(), text))
            };
            order.into_iter().map(read).collect::<BTreeMap<_, _>>()
        };
        let expected = read([0, 1, 2, 3, 4, 5]);
        assert_eq!(read([0, 5, 4, 3, 2, 1]), expected);
        assert_eq!(read([3, 0, 1, 5, 2, 4]), expected);
        // The form omits its Font dictionary. Recovery must use the
        // current caller's G each time, even when the placement repeats.
        for (page, letter) in letters.into_iter().enumerate() {
            let mut texts: Vec<_> = expected[&page].0.iter().map(|span| &*span.0).collect();
            texts.sort_unstable();
            let mut known = [
                letter,
                letter,
                letters[(page + 1) % letters.len()],
                "Z",
                "Z",
            ];
            known.sort_unstable();
            assert_eq!(texts, known);
        }
    }

    fn nothing<T>(_: usize, _: &mut T) {}

    /// Pages of uneven size.
    fn slow(page: usize) -> usize {
        thread::sleep(Duration::from_micros((page * 7919 % 13) as u64 * 60));
        page * page
    }

    #[test]
    fn pages_come_in_order_and_each_is_read_once() {
        for count in [0, 1, 3, 4, 5, 40, 200] {
            let reads = AtomicUsize::new(0);
            let read = |page| {
                reads.fetch_add(1, Relaxed);
                slow(page)
            };
            let all = with(3, count, read, nothing, |next| {
                (0..count).map(&mut *next).collect::<Vec<_>>()
            });
            let expected: Vec<_> = (0..count).map(|page| page * page).collect();
            assert_eq!(all, expected);
            assert_eq!(reads.into_inner(), count);
        }
    }

    /// Each page waits for the others, for a while.
    #[test]
    fn the_first_page_is_read_together_with_the_next() {
        for count in [2, 4] {
            let (reading, all) = (Mutex::new(0), Condvar::new());
            let read = |_| {
                let mut reading = reading.lock().unwrap();
                *reading += 1;
                all.notify_all();
                let limit = Duration::from_secs(20);
                let waited = all.wait_timeout_while(reading, limit, |n| *n < count);
                !waited.unwrap().1.timed_out()
            };
            assert!(with(count - 1, count, read, nothing, |next| (0..count)
                .all(&mut *next)));
        }
    }

    /// The second step sees all pages before, and only those. It is done ahead
    /// of the caller too.
    #[test]
    fn pages_are_completed_one_after_the_other() {
        let caller = thread::current().id();
        for (helpers, count) in [(0, 40), (3, 1), (3, 200)] {
            let (mut before, mut elsewhere) = (Vec::new(), 0);
            let then = |page, value: &mut (usize, Vec<usize>)| {
                thread::sleep(Duration::from_micros((page * 31 % 7) as u64 * 40));
                before.push(page);
                elsewhere += usize::from(thread::current().id() != caller);
                value.1.clone_from(&before);
            };
            let read = |page| (slow(page), Vec::new());
            let work = |next: &mut dyn FnMut(usize) -> _| {
                for page in 0..count {
                    assert_eq!(next(page), (page * page, (0..=page).collect()));
                }
            };
            match helpers {
                0 => in_turn(count, false, read, then, work),
                _ => with(helpers, count, read, then, work),
            }
            // Whoever is first does the only page of a document.
            assert!(count == 1 || (elsewhere > 0) == (helpers > 0));
        }
    }

    #[test]
    fn a_panic_of_the_second_step_arrives_with_its_page() {
        let last = AtomicUsize::new(0);
        let then = |page, _: &mut usize| assert_ne!(page, 9);
        let failed = catch_unwind(AssertUnwindSafe(|| {
            with(3, 50, slow, then, |next| {
                for page in 0..50 {
                    next(page);
                    last.store(page, Relaxed);
                }
            });
        }));
        assert!(failed.is_err());
        assert_eq!(last.into_inner(), 8);
    }

    #[test]
    fn no_page_is_read_far_ahead() {
        let needed = AtomicUsize::new(0);
        let read = |page| assert!(page < needed.load(Relaxed) + AHEAD + 1, "{page}");
        with(3, 100, read, nothing, |next| {
            for page in 0..100 {
                needed.store(page, Relaxed);
                next(page);
                thread::sleep(Duration::from_micros(200));
            }
        });
    }

    /// The caller waits for the first page until ten others are read.
    #[test]
    fn a_long_page_holds_nobody_up() {
        let (read, more) = (Mutex::new(0), Condvar::new());
        let long = |page| {
            let mut read = read.lock().unwrap();
            if page > 0 {
                *read += 1;
                more.notify_all();
                return true;
            }
            let limit = Duration::from_secs(20);
            let waited = more.wait_timeout_while(read, limit, |n| *n < 10);
            !waited.unwrap().1.timed_out()
        };
        assert!(with(3, 100, long, nothing, |next| (0..100).all(&mut *next)));
    }

    /// A damaged file had five pages when they were counted, and more when the
    /// library went through them. The caller waited for the sixth for ever.
    #[test]
    fn nobody_waits_for_a_page_that_no_thread_reads() {
        for (helpers, count) in [(1, 2), (3, 3), (3, 40)] {
            let (sent, got) = std::sync::mpsc::channel();
            thread::spawn(move || {
                let asked: Vec<_> = (0..count + 2).chain([1, count + 1, 0]).collect();
                let then = |page: usize, value: &mut usize| *value += page;
                let all = with(helpers, count, slow, then, |next| {
                    asked.iter().map(|page| next(*page)).collect::<Vec<_>>()
                });
                let alone = asked.iter().map(|page| page * page + page);
                sent.send(alone.eq(all))
            });
            let ended = got.recv_timeout(Duration::from_secs(20));
            assert_eq!(ended, Ok(true), "{helpers} {count}");
        }
    }

    #[test]
    fn a_caller_can_stop_early() {
        let found = with(3, 1000, slow, nothing, |next| {
            (0..).map(&mut *next).find(|value| *value > 50)
        });
        assert_eq!(found, Some(64));
    }

    /// A page that fails does so when it is needed, like without threads.
    #[test]
    fn a_panic_arrives_with_its_page() {
        let last = AtomicUsize::new(0);
        let read = |page| {
            if page == 9 {
                panic!("page {page}")
            } else {
                page
            }
        };
        let failed = catch_unwind(AssertUnwindSafe(|| {
            with(3, 50, read, nothing, |next| {
                for page in 0..50 {
                    last.store(next(page), Relaxed);
                }
            });
        }));
        assert_eq!(
            failed.unwrap_err().downcast_ref::<String>().unwrap(),
            "page 9"
        );
        assert_eq!(last.into_inner(), 8);
    }

    #[test]
    fn short_or_order_dependent_documents_stay_on_the_calling_thread() {
        let caller = thread::current().id();
        for (count, steady) in [(9, false), (MIN_PAGES - 1, true)] {
            in_order(
                count,
                steady,
                |_| thread::current().id(),
                |next| {
                    for i in 0..count {
                        assert_eq!(next(i), caller);
                    }
                },
            );
        }
    }

    #[test]
    fn cold_form_lookups_do_not_interfere_with_reading_another_object() {
        use doctwill_pdf::object::ObjectRef;
        const COUNT: u32 = 256;
        let form = stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", "q Q");
        let objects: Vec<_> = (0..COUNT)
            .flat_map(|i| [form.clone(), stream("", &format!("content {i}"))])
            .collect();
        let doc = pages(&[], &objects);
        let together = std::sync::Barrier::new(2);
        thread::scope(|scope| {
            scope.spawn(|| {
                together.wait();
                for i in 0..COUNT {
                    assert!(doc.is_form_xobject(ObjectRef::new(3 + 2 * i, 0)));
                }
            });
            together.wait();
            for i in 0..COUNT {
                let object = doc.load_object(ObjectRef::new(4 + 2 * i, 0)).unwrap();
                assert_eq!(
                    object.decode_stream_data().unwrap(),
                    format!("content {i}").as_bytes()
                );
            }
        });
    }

    #[test]
    fn documents_share_the_helpers() {
        let first = Helpers::claim(1);
        let second = Helpers::claim(100);
        assert!(first.0 + second.0 < THREADS);
        assert!(Helpers::claim(0).0 == 0);
    }
}
