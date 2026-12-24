//! How many requests of an agent are under way at the same time, over all files that it reads.
use std::{
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// A server that asks for a longer wait has no room today. The picture is then reported as unread.
pub(super) const LONGEST: Duration = Duration::from_secs(120);
/// So often is one picture asked for again when the server has too many calls.
pub(super) const TRIES: u32 = 8;
/// After so long without such an answer the agent tries more calls at the same time again.
const CALM: Duration = Duration::from_secs(60);
/// How long a wait goes on before it looks whether the read has ended.
const LOOK: Duration = Duration::from_millis(50);

/// So many calls of one agent at the same time.
///
/// An answer "too many" halves the number once for all calls that were under way together, and no
/// call starts before the time that the server names.
pub(super) struct Gate {
    most: usize,
    state: Mutex<State>,
    free: Condvar,
}

struct State {
    /// The process that counts. The child of a fork has none of the threads that held a place.
    process: u32,
    now: usize,
    under_way: usize,
    not_before: Option<Instant>,
    /// When the number was changed last.
    changed: Option<Instant>,
}

/// A place at the gate, from the start of a call to its end.
pub(super) struct Place<'a> {
    gate: &'a Gate,
    began: Instant,
}

impl Gate {
    pub fn new(most: usize) -> Self {
        let most = most.max(1);
        Self {
            most,
            state: Mutex::new(State {
                process: std::process::id(),
                now: most,
                under_way: 0,
                not_before: None,
                changed: None,
            }),
            free: Condvar::new(),
        }
    }

    pub fn most(&self) -> usize {
        self.most
    }

    fn state(&self) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.process != std::process::id() {
            state.process = std::process::id();
            state.under_way = 0;
        }
        state
    }

    /// Waits for a place. `look` is asked again and again whether the read has ended, which ends the wait.
    pub fn enter<E>(&self, look: &dyn Fn() -> Result<(), E>) -> Result<Place<'_>, E> {
        loop {
            // Without the lock: it can run code of the caller.
            look()?;
            let mut state = self.state();
            let now = Instant::now();
            state.grow(self.most, now);
            let closed = state
                .not_before
                .map_or(Duration::ZERO, |at| at.saturating_duration_since(now));
            if closed.is_zero() && state.under_way < state.now {
                state.under_way += 1;
                return Ok(Place {
                    gate: self,
                    began: now,
                });
            }
            let wait = if closed.is_zero() {
                LOOK
            } else {
                closed.min(LOOK)
            };
            drop(
                self.free
                    .wait_timeout(state, wait)
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
    }

    /// The calls that may be under way now.
    #[cfg(test)]
    fn now(&self) -> usize {
        self.state().now
    }
}

impl State {
    fn grow(&mut self, most: usize, now: Instant) {
        let last = self.changed.max(self.not_before);
        if self.now < most && last.is_none_or(|last| now.saturating_duration_since(last) > CALM) {
            self.now = most.min(2 * self.now);
            self.changed = Some(now);
        }
    }

    fn slower(&mut self, began: Instant, wait: Duration, now: Instant) {
        if self.changed.is_none_or(|changed| began > changed) {
            self.now = (self.now / 2).max(1);
            self.changed = Some(now);
        }
        self.not_before = self.not_before.max(Some(now + wait));
    }
}

impl Place<'_> {
    /// The server had too many calls when this one came.
    pub fn slower(&self, wait: Duration) {
        self.gate.state().slower(self.began, wait, Instant::now());
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut state = self.gate.state();
        state.under_way = state.under_way.saturating_sub(1);
        drop(state);
        self.gate.free.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn it_waits_as_long_as_the_server_says_and_grows_again() {
        let gate = Gate::new(16);
        let began = Instant::now();
        let later = |seconds| began + Duration::from_secs(seconds);
        let mut state = gate.state();
        // Both were under way together.
        state.slower(began, Duration::from_secs(5), later(1));
        state.slower(began, Duration::from_secs(5), later(1));
        assert_eq!((state.now, state.not_before), (8, Some(later(6))));
        state.slower(later(6), Duration::ZERO, later(6));
        assert_eq!(state.now, 4);
        state.grow(16, later(60));
        assert_eq!(state.now, 4);
        state.grow(16, later(100));
        assert_eq!(state.now, 8);
        state.grow(16, later(101));
        assert_eq!(state.now, 8);
        state.grow(16, later(200));
        state.grow(16, later(300));
        assert_eq!(state.now, 16);
    }

    #[test]
    fn a_wait_at_the_gate_ends_with_the_read() {
        let gate = Gate::new(1);
        let ended = AtomicBool::new(false);
        let look = || {
            if ended.load(Ordering::SeqCst) {
                Err("ended")
            } else {
                Ok(())
            }
        };
        let first = gate.enter(&look).unwrap();
        std::thread::scope(|scope| {
            let second = scope.spawn(|| gate.enter(&look).err());
            std::thread::sleep(Duration::from_millis(30));
            ended.store(true, Ordering::SeqCst);
            assert_eq!(second.join().unwrap(), Some("ended"));
        });
        drop(first);
        assert!(gate.enter::<()>(&|| Ok(())).is_ok());
        assert_eq!(gate.now(), 1);
    }
}
