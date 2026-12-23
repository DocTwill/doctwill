//! The parts of one file on several threads.
//!
//! Whoever is free takes the next part. What comes of the parts is given back in their order, so the
//! result does not tell how many threads there were.
use crate::pdf_ahead::Helpers;
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, VecDeque},
    hash::Hash,
    mem::replace,
    panic::resume_unwind,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    thread::{self, Builder},
};

/// As much as the threads of a batch have.
const STACK: usize = 8 << 20;
/// So many pieces of a [`flow`] are taken at most before the caller has asked for the first of them.
const AHEAD: usize = 8;

/// How many of these threads would find room now beside the one of the caller.
pub(crate) fn free(wanted: usize) -> usize {
    Helpers::claim(wanted).0
}

/// Call `work` for each number below `count`, on the thread of the caller and on up to `wanted`
/// others. Each thread has a state of its own. As on one thread, the first error in the order of the
/// numbers is the answer.
pub(crate) fn each<S, T: Send, E: Send>(
    count: usize,
    wanted: usize,
    state: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> Result<T, E> + Sync,
) -> Result<Vec<T>, E> {
    let next = AtomicUsize::new(0);
    // A panic goes on in the thread of the caller, when its turn comes.
    let step = |state: &mut S, done: &mut Vec<_>| {
        let at = next.fetch_add(1, Relaxed);
        if at >= count {
            return false;
        }
        let value = doctwill_core::quietly(|| work(state, at));
        if !matches!(value, Ok(Ok(_))) {
            // Nobody asks for those behind it, and all before it are taken.
            next.store(count, Relaxed);
        }
        done.push((at, value));
        true
    };
    let help = || {
        let (mut state, mut done) = (state(), Vec::new());
        while step(&mut state, &mut done) {}
        done
    };
    let mut all = thread::scope(|scope| {
        let mut others = Vec::new();
        let (mut state, mut all) = (state(), Vec::new());
        loop {
            // Threads that did something else for this file become free meanwhile.
            while others.len() < wanted && next.load(Relaxed) + 1 < count {
                let helper = Helpers::claim(1);
                if helper.0 == 0 {
                    break;
                }
                let help = move || {
                    let _helper = helper;
                    help()
                };
                // Without a thread the others do its part.
                let Ok(other) = Builder::new().stack_size(STACK).spawn_scoped(scope, help) else {
                    break;
                };
                others.push(other);
            }
            if !step(&mut state, &mut all) {
                break;
            }
        }
        for other in others {
            all.extend(other.join().unwrap_or_else(|panic| resume_unwind(panic)));
        }
        all
    });
    all.sort_unstable_by_key(|(at, _)| *at);
    let values = all.into_iter().map(|(_, value)| value);
    values
        .map(|value| value.unwrap_or_else(|panic| resume_unwind(panic)))
        .collect()
}

/// Both at the same time. Nothing comes of the second if no thread is free for it, or if it fails:
/// whoever needs it does it then, and finds out what is wrong.
#[doc(hidden)]
pub fn beside<A, B: Send>(
    work: impl FnOnce() -> A,
    other: impl FnOnce() -> B + Send,
) -> (A, Option<B>) {
    let helper = Helpers::claim(1);
    if helper.0 == 0 {
        return (work(), None);
    }
    thread::scope(|scope| {
        let help = move || {
            let _helper = helper;
            doctwill_core::quietly(other).ok()
        };
        let other = Builder::new().stack_size(STACK).spawn_scoped(scope, help);
        let done = work();
        (done, other.ok().and_then(|other| other.join().ok()?))
    })
}

/// Something that can only be taken from its beginning on, such as a packed part, in pieces.
struct Flow<C, P> {
    /// The number of the next piece, and what gives it, unless there is no other.
    source: Mutex<(usize, Option<C>)>,
    state: Mutex<State<P>>,
    changed: Condvar,
}

struct State<P> {
    /// The piece that the caller asks for next.
    needed: usize,
    done: BTreeMap<usize, thread::Result<P>>,
    /// Pieces that nobody needs. Their memory is used again.
    spare: Vec<P>,
    /// How many pieces there are, once this is known.
    count: Option<usize>,
    closed: bool,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<C: FnMut(&mut P) -> bool, P> Flow<C, P> {
    /// Waits for as long as this holds.
    fn wait(&self, holds: impl Fn(&mut State<P>) -> bool) -> MutexGuard<'_, State<P>> {
        let state = self.changed.wait_while(lock(&self.state), holds);
        state.unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the next piece and works on it. Whether there was one. No more than [`AHEAD`] of them
    /// may be on their way.
    fn step(&self, mut source: MutexGuard<'_, (usize, Option<C>)>, work: &impl Fn(&mut P)) -> bool {
        let at = source.0;
        let Some(cut) = &mut source.1 else {
            return false;
        };
        let Some(mut piece) = lock(&self.state).spare.pop() else {
            return false;
        };
        let value = match doctwill_core::quietly(|| cut(&mut piece)) {
            Ok(true) => {
                source.0 += 1;
                drop(source);
                doctwill_core::quietly(|| work(&mut piece)).map(|()| piece)
            }
            Ok(false) => {
                source.1 = None;
                lock(&self.state).count = Some(at);
                self.changed.notify_all();
                return false;
            }
            // The caller hears of it in its turn.
            Err(panic) => {
                source.1 = None;
                Err(panic)
            }
        };
        lock(&self.state).done.insert(at, value);
        self.changed.notify_all();
        true
    }

    /// Exchanges a piece for the one that is next for the caller, who does the work of a helper before
    /// it waits for one. Whether there was one.
    fn next(&self, piece: &mut P, work: &impl Fn(&mut P)) -> bool {
        loop {
            let mut state = lock(&self.state);
            let at = state.needed;
            if let Some(value) = state.done.remove(&at) {
                state.needed += 1;
                let failed = value.map(|next| state.spare.push(replace(piece, next)));
                drop(state);
                self.changed.notify_all();
                failed.unwrap_or_else(|panic| resume_unwind(panic));
                return true;
            }
            if state.count == Some(at) {
                return false;
            }
            drop(state);
            if let Ok(source) = self.source.try_lock()
                && source.0 < at + AHEAD
                && self.step(source, work)
            {
                continue;
            }
            // A helper has this piece, or finds out that there is none.
            drop(self.wait(|state| !state.done.contains_key(&at) && state.count != Some(at)));
        }
    }
}

/// Tells the helpers that nobody needs what is still to come, also if the caller fails.
struct Close<'a, C, P>(&'a Flow<C, P>);

impl<C, P> Drop for Close<'_, C, P> {
    fn drop(&mut self) {
        lock(&self.0.state).closed = true;
        self.0.changed.notify_all();
    }
}

/// Calls `work` for each piece that `cut` finds, on the thread of the caller and on up to `wanted`
/// others. `cut` says whether there was one, and is never asked again after that. `take` exchanges a
/// piece for the next one in their order, for as long as there is one, and need not ask for all.
///
/// The pieces go round: `cut` gets one of `new` or one that was used before. What the caller takes in
/// one thread and frees in another one would leave much more memory behind.
pub(crate) fn flow<P: Send, R>(
    wanted: usize,
    new: impl Fn() -> P,
    cut: impl FnMut(&mut P) -> bool + Send,
    work: impl Fn(&mut P) + Sync,
    take: impl FnOnce(&mut dyn FnMut(&mut P) -> bool) -> R,
) -> R {
    let flow = Flow {
        source: Mutex::new((0, Some(cut))),
        state: Mutex::new(State {
            needed: 0,
            done: BTreeMap::new(),
            spare: (0..AHEAD).map(|_| new()).collect(),
            count: None,
            closed: false,
        }),
        changed: Condvar::new(),
    };
    let help = || {
        loop {
            let source = lock(&flow.source);
            let far = |state: &mut State<P>| !state.closed && source.0 >= state.needed + AHEAD;
            if flow.wait(far).closed || !flow.step(source, &work) {
                break;
            }
        }
    };
    thread::scope(|scope| {
        let _close = Close(&flow);
        for _ in 0..wanted {
            let helper = Helpers::claim(1);
            if helper.0 == 0 {
                break;
            }
            let help = move || {
                let _helper = helper;
                help()
            };
            // Without a thread the others do its part.
            if Builder::new()
                .stack_size(STACK)
                .spawn_scoped(scope, help)
                .is_err()
            {
                break;
            }
        }
        take(&mut |piece| flow.next(piece, &work))
    })
}

/// Something to do with what a thread has for itself.
type Job<'c, S> = Box<dyn FnOnce(&mut S) + Send + 'c>;

struct Jobs<'c, S> {
    /// Those that nobody has begun, and whether that is all for good.
    waiting: Mutex<(VecDeque<Job<'c, S>>, bool)>,
    given: Condvar,
    done: Condvar,
}

/// The caller and the threads that help it, each with a state of its own.
pub(crate) struct Crew<'r, 'c, S> {
    jobs: &'r Jobs<'c, S>,
    /// Asks for one more thread, or does nothing where nobody can help.
    hire: Option<&'r dyn Fn()>,
}

/// What comes of a job.
pub(crate) struct Ticket<T>(Arc<Mutex<Option<thread::Result<T>>>>);

impl<'c, S> Crew<'_, 'c, S> {
    /// Whether others can help the caller at all.
    pub fn helps(&self) -> bool {
        self.hire.is_some()
    }

    /// Leaves something to whoever is free first. Jobs are begun in the order in which they come.
    pub fn give<T: Send + 'c>(&self, job: impl FnOnce(&mut S) -> T + Send + 'c) -> Ticket<T> {
        let ticket = Arc::new(Mutex::new(None));
        let place = ticket.clone();
        let job = move |own: &mut S| {
            let value = doctwill_core::quietly(|| job(own));
            *lock(&place) = Some(value);
        };
        lock(&self.jobs.waiting).0.push_back(Box::new(job));
        self.jobs.given.notify_one();
        if let Some(hire) = self.hire {
            hire();
        }
        Ticket(ticket)
    }

    /// What came of a job, also of one that failed: its panic goes on here. The caller does what
    /// nobody has begun, whatever it is, before it waits for the others.
    pub fn take<T>(&self, own: &mut S, ticket: Ticket<T>) -> T {
        let mut waiting = lock(&self.jobs.waiting);
        let value = loop {
            if let Some(value) = lock(&ticket.0).take() {
                break value;
            }
            waiting = if let Some(job) = waiting.0.pop_front() {
                drop(waiting);
                job(own);
                lock(&self.jobs.waiting)
            } else {
                let waiting = self.jobs.done.wait(waiting);
                waiting.unwrap_or_else(PoisonError::into_inner)
            };
        };
        drop(waiting);
        value.unwrap_or_else(|panic| resume_unwind(panic))
    }
}

/// Sends the helpers home, also if the caller fails.
struct Over<'a, 'c, S>(&'a Jobs<'c, S>);

impl<S> Drop for Over<'_, '_, S> {
    fn drop(&mut self) {
        lock(&self.0.waiting).1 = true;
        self.0.given.notify_all();
    }
}

/// Calls `run` with a crew of up to `wanted` threads beside the caller. They come when there is
/// something to do and stay to the end, each with a `state` that it makes for itself. Without a way
/// to make one the caller is alone.
pub(crate) fn crew<'c, S, R>(
    wanted: usize,
    state: Option<impl Fn() -> S + Sync>,
    run: impl FnOnce(&Crew<'_, 'c, S>) -> R,
) -> R {
    let jobs = Jobs {
        waiting: Mutex::default(),
        given: Condvar::new(),
        done: Condvar::new(),
    };
    let help = || {
        // Without a state the others do its part.
        let own = state.as_ref().map(doctwill_core::quietly);
        let Some(Ok(mut own)) = own else {
            return;
        };
        let mut waiting = lock(&jobs.waiting);
        while !waiting.1 {
            waiting = if let Some(job) = waiting.0.pop_front() {
                drop(waiting);
                job(&mut own);
                let waiting = lock(&jobs.waiting);
                jobs.done.notify_all();
                waiting
            } else {
                let waiting = jobs.given.wait(waiting);
                waiting.unwrap_or_else(PoisonError::into_inner)
            };
        }
    };
    thread::scope(|scope| {
        let _over = Over(&jobs);
        let helpers = Cell::new(0);
        // Threads that did something else become free meanwhile.
        let hire = || {
            if helpers.get() == wanted {
                return;
            }
            let helper = Helpers::claim(1);
            if helper.0 == 0 {
                return;
            }
            let help = move || {
                let _helper = helper;
                help();
            };
            if Builder::new()
                .stack_size(STACK)
                .spawn_scoped(scope, help)
                .is_ok()
            {
                helpers.set(helpers.get() + 1);
            }
        };
        run(&Crew {
            jobs: &jobs,
            hire: state.is_some().then_some(&hire),
        })
    })
}

/// What is worked out once for each key, whichever thread asks for it first. The others wait.
pub(crate) struct Table<K, V>(Mutex<HashMap<K, Arc<OnceLock<V>>>>);

impl<K, V> Default for Table<K, V> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + Hash, V: Clone> Table<K, V> {
    /// `make` may ask for other keys, but not for this one.
    pub fn get(&self, key: K, make: impl FnOnce() -> V) -> V {
        let mut table = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let place = table.entry(key).or_default().clone();
        drop(table);
        place.get_or_init(make).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        panic::catch_unwind,
        time::{Duration, Instant},
    };

    #[test]
    fn the_parts_come_in_order_and_the_first_failure_counts() {
        for wanted in [0, 1, 3] {
            // Each thread counts what it has done, and the first parts take longest.
            let slow = |done: &mut usize, at: usize| {
                *done += 1;
                thread::sleep(Duration::from_millis(20_u64.saturating_sub(at as u64) / 4));
                Ok::<_, usize>((at, *done))
            };
            let all = each(40, wanted, || 0, slow).unwrap();
            assert!(all.iter().map(|(at, _)| *at).eq(0..40));
            assert!(all.iter().all(|&(at, done)| (1..=at + 1).contains(&done)));
            assert_eq!(each(0, wanted, || 0, slow), Ok(Vec::new()));

            // A later part fails first.
            let fails = |(): &mut (), at: usize| {
                thread::sleep(Duration::from_millis(if at == 3 { 20 } else { 1 }));
                if matches!(at, 3 | 4) { Err(at) } else { Ok(at) }
            };
            assert_eq!(each(40, wanted, || (), fails), Err(3));
            let panics = |(): &mut (), at: usize| {
                thread::sleep(Duration::from_millis(if at == 3 { 20 } else { 1 }));
                assert_ne!(at, 3, "part three");
                if at == 4 { Err(at) } else { Ok(at) }
            };
            let panic = catch_unwind(|| each(40, wanted, || (), panics)).unwrap_err();
            let said = panic.downcast_ref::<String>().unwrap();
            assert!(said.contains("part three"), "{said}");
        }
    }

    /// Does two things beside each other as soon as a helper is free. Other tests, and other work of
    /// the machine, may keep all of them for a while.
    fn helped<A, B: Send>(work: impl Fn() -> A, other: impl Fn() -> B + Sync) -> (A, B) {
        let begin = Instant::now();
        loop {
            if let (done, Some(other)) = beside(&work, &other) {
                return (done, other);
            }
            let waited = begin.elapsed();
            assert!(waited < Duration::from_secs(60), "no helper in {waited:?}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn two_things_are_done_beside_each_other() {
        let (own, other) = helped(|| thread::current().id(), || thread::current().id());
        assert!(own == thread::current().id() && other != own);
        let (own, other) = beside(|| 7, || -> i32 { panic!("nobody hears of it") });
        assert_eq!((own, other), (7, None));
        let work = || beside(|| -> i32 { panic!("this one counts") }, || 7);
        assert!(doctwill_core::quietly(work).is_err());
        // A thread that failed does not keep its place.
        assert_eq!(helped(|| 7, || 8), (7, 8));
    }

    #[test]
    fn a_flow_gives_its_pieces_in_order() {
        for wanted in [0, 1, 3] {
            // A piece, and what comes of it.
            let slow = |piece: &mut (usize, usize)| {
                thread::sleep(Duration::from_millis(piece.0 as u64 * 7 % 5));
                piece.1 = piece.0 * 2;
            };
            for count in [0, 1, 7, 60] {
                let run = |most: usize| {
                    let (mut at, cuts, made) = (0, AtomicUsize::new(0), Cell::new(0));
                    let new = || {
                        made.set(made.get() + 1);
                        (0, 0)
                    };
                    let cut = |piece: &mut (usize, usize)| {
                        cuts.fetch_add(1, Relaxed);
                        piece.0 = at;
                        at += 1;
                        piece.0 < count
                    };
                    let all: Vec<_> = flow(wanted, new, cut, slow, |next| {
                        let mut piece = (0, 0);
                        let next = || next(&mut piece).then_some(piece.1);
                        std::iter::from_fn(next).take(most).collect()
                    });
                    assert_eq!(made.get(), AHEAD);
                    (all, cuts.into_inner())
                };
                let twice = (0..count).map(|at| at * 2);
                assert_eq!(run(usize::MAX), (twice.clone().collect(), count + 1));
                // Nobody has to ask for all, and not much more is done then.
                let (some, cuts) = run(3);
                assert!(some.into_iter().eq(twice.take(3)));
                assert!(cuts <= 3 + AHEAD, "{cuts}");
            }
            // After its end a flow gives nothing, and the last piece stays.
            let mut left = 2;
            let cut = |piece: &mut i32| {
                left -= 1;
                *piece = left;
                left >= 0
            };
            let mut piece = 9;
            let mut all = Vec::new();
            flow(
                wanted,
                || 7,
                cut,
                |piece| *piece += 10,
                |next| {
                    for _ in 0..4 {
                        all.push((next(&mut piece), piece));
                    }
                },
            );
            assert_eq!(all, [(true, 11), (true, 10), (false, 10), (false, 10)]);
        }
    }

    #[test]
    fn a_flow_that_fails_ends() {
        for wanted in [0, 1, 3] {
            let endless = || {
                let mut next = 0;
                move |piece: &mut usize| {
                    *piece = next;
                    next += 1;
                    assert_ne!(next, 40, "the cut");
                    true
                }
            };
            let fails = |at: usize| {
                move |piece: &mut usize| {
                    assert_ne!(*piece, at, "the work");
                }
            };
            for (at, said) in [(usize::MAX, "the cut"), (5, "the work")] {
                let mut seen = 0;
                let all = |next: &mut dyn FnMut(&mut usize) -> bool| {
                    while next(&mut 0) {
                        seen += 1;
                    }
                };
                let run = catch_unwind(std::panic::AssertUnwindSafe(|| {
                    flow(wanted, || 0, endless(), fails(at), all)
                }));
                let panic = run.unwrap_err();
                let text = panic.downcast_ref::<String>().unwrap();
                assert!(text.contains(said), "{text}");
                assert_eq!(seen, at.min(39));
            }
            // The helpers do not wait for a caller that has failed.
            let run = catch_unwind(|| {
                flow(
                    wanted,
                    || 0,
                    endless(),
                    fails(usize::MAX),
                    |next| {
                        next(&mut 0);
                        panic!("the caller")
                    },
                )
            });
            assert_eq!(run.unwrap_err().downcast_ref(), Some(&"the caller"));
        }
    }

    #[test]
    fn a_crew_does_what_it_is_given() {
        for wanted in [0, 1, 3] {
            let states = AtomicUsize::new(0);
            let state = || {
                states.fetch_add(1, Relaxed);
                0
            };
            let all: Vec<_> = crew(wanted, Some(state), |crew| {
                assert!(crew.helps());
                let slow = |at: usize| {
                    move |done: &mut usize| {
                        *done += 1;
                        thread::sleep(Duration::from_millis(20_u64.saturating_sub(at as u64) / 4));
                        at * 2
                    }
                };
                let mut own = 0;
                let tickets: Vec<_> = (0..40).map(|at| crew.give(slow(at))).collect();
                // Nobody has to ask for all, and not in this order.
                let mut tickets = tickets.into_iter().enumerate();
                let some = tickets.by_ref().filter(|(at, _)| at % 7 > 0);
                let mut some: Vec<_> = some
                    .map(|(at, job)| (at, crew.take(&mut own, job)))
                    .collect();
                some.reverse();
                assert!(wanted > 0 || own == 40);
                some
            });
            assert!(all.iter().all(|(at, twice)| at * 2 == *twice));
            assert_eq!(all.len(), 34);
            assert!(states.into_inner() <= wanted);
        }
        // Without a state of their own nobody helps, also where making one fails.
        let alone = crew(3, None::<fn() -> i32>, |crew| {
            assert!(!crew.helps());
            let job = crew.give(|own| (*own, thread::current().id()));
            crew.take(&mut 7, job)
        });
        assert_eq!(alone, (7, thread::current().id()));
        let fails = || -> i32 { panic!("no state") };
        let done = crew(3, Some(fails), |crew| {
            let jobs: Vec<_> = (0..9).map(|n| crew.give(move |own| *own + n)).collect();
            let done = jobs.into_iter().map(|job| crew.take(&mut 7, job));
            done.sum::<i32>()
        });
        assert_eq!(done, 7 * 9 + 36);
    }

    #[test]
    fn a_crew_that_fails_ends() {
        for wanted in [0, 1, 3] {
            // What a job says when it fails, the caller says when it asks for it, and not before.
            let mut seen = 0;
            let run = catch_unwind(std::panic::AssertUnwindSafe(|| {
                crew(wanted, Some(|| ()), |crew| {
                    let job = |at: usize| crew.give(move |()| assert_ne!(at, 5, "job five"));
                    let jobs: Vec<_> = (0..40).map(job).collect();
                    for job in jobs {
                        crew.take(&mut (), job);
                        seen += 1;
                    }
                })
            }));
            let panic = run.unwrap_err();
            let said = panic.downcast_ref::<String>().unwrap();
            assert!(said.contains("job five"), "{said}");
            assert_eq!(seen, 5);
            // The helpers do not wait for a caller that has failed.
            let run = catch_unwind(|| {
                crew(wanted, Some(|| ()), |crew| {
                    _ = crew.give(|()| ());
                    panic!("the caller")
                })
            });
            let panic: Box<dyn std::any::Any + Send> = run.map(|(): ()| ()).unwrap_err();
            assert_eq!(panic.downcast_ref(), Some(&"the caller"));
        }
    }

    #[test]
    fn a_table_works_out_each_value_once() {
        let (table, made) = (Table::default(), AtomicUsize::new(0));
        let ask = |(): &mut (), at: usize| {
            let make = || {
                thread::sleep(Duration::from_millis(5));
                made.fetch_add(1, Relaxed);
                at % 3 * 10
            };
            Ok::<_, ()>(table.get(at % 3, make))
        };
        let all = each(30, 3, || (), ask).unwrap();
        assert!(all.into_iter().eq((0..30).map(|at| at % 3 * 10)));
        assert_eq!(made.into_inner(), 3);
    }
}
