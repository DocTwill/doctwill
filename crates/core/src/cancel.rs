//! Cooperative cancellation for readers inside a batch. Each reader thread
//! belongs to just one batch. Ordinary synchronous loads have no token.
use std::{
    cell::OnceCell,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

thread_local! {
    static CANCELLED: OnceCell<Arc<AtomicBool>> = const { OnceCell::new() };
}

/// At the start of a dedicated batch thread, before reading any input.
pub fn register(cancelled: Arc<AtomicBool>) {
    CANCELLED.with(|cell| cell.set(cancelled).expect("one batch per reader thread"));
}

pub fn check() -> io::Result<()> {
    if CANCELLED.with(|cell| cell.get().is_some_and(|flag| flag.load(Ordering::Relaxed))) {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}
