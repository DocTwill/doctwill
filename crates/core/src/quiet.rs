//! Quiet recovery from a panic in a library or a document reader.
use crate::{Error, Result};
use std::{
    any::Any,
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind, set_hook, take_hook},
    sync::Once,
    thread,
};

thread_local! {
    /// Calls of `quietly` that this thread has not left yet.
    static INSIDE: Cell<usize> = const { Cell::new(0) };
}

/// Run code of another library that can panic on an unusual file, and return
/// the panic without a message on the standard error output. A reader would take
/// the message for a crash, although the file is read in another way.
///
/// Every other panic goes to the hook that was there before the first call: one
/// of our own code or of the program, also on another thread at the same time.
pub fn quietly<T>(work: impl FnOnce() -> T) -> thread::Result<T> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let before = take_hook();
        set_hook(Box::new(move |panic| {
            // A program that ends with the first panic has to say why.
            if INSIDE.get() == 0 || cfg!(panic = "abort") {
                before(panic);
            }
        }));
    });
    INSIDE.set(INSIDE.get() + 1);
    let result = catch_unwind(AssertUnwindSafe(work));
    INSIDE.set(INSIDE.get() - 1);
    result
}

/// Report only the reader that failed. A panic payload can contain file data.
fn internal_error(part: &str) -> Error {
    Error::Invalid(format!("internal error while reading {part}"))
}

/// Convert an unwinding reader failure at the boundary of one independent
/// read. Ordinary errors, including Python interruptions, pass through.
#[inline]
pub fn reading<T>(part: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
    match quietly(work) {
        Ok(result) => result,
        Err(payload) => match payload.downcast::<CallbackPanic>() {
            Ok(caller) => resume_unwind(caller.0),
            Err(_) => Err(internal_error(part)),
        },
    }
}

struct CallbackPanic(Box<dyn Any + Send>);

/// A Rust callback belongs to the caller. Restore the hook behavior it
/// had outside this read, including any enclosing batch worker guard,
/// and carry its original panic through the nearest reader boundary.
#[inline]
pub fn callback<T>(work: impl FnOnce() -> T) -> T {
    let depth = INSIDE.get();
    if depth == 0 {
        return work();
    }
    INSIDE.set(depth - 1);
    let result = catch_unwind(AssertUnwindSafe(work));
    INSIDE.set(depth);
    result.unwrap_or_else(|payload| resume_unwind(Box::new(CallbackPanic(payload))))
}
