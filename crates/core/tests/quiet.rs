//! Which panics a program gets to see while it reads documents.
use doctwill_core::{Error, callback, quietly, reading};
use std::{
    panic::{catch_unwind, set_hook, take_hook},
    sync::{Barrier, Mutex, Once, PoisonError},
    thread,
};

static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The hook of a program, set before the first document is read.
fn watch() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let print = take_hook();
        set_hook(Box::new(move |panic| {
            let text = panic.payload_as_str().unwrap_or_default().to_owned();
            let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
            seen.push(text);
            drop(seen);
            print(panic);
        }));
        // The first quiet call puts its own hook in front of this one, in two steps. A test that fails on
        // another thread between them would be seen by neither.
        assert!(quietly(|| ()).is_ok());
    });
}

fn seen(text: &str) -> usize {
    let seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    seen.iter().filter(|other| *other == text).count()
}

fn fail(text: &'static str) {
    std::panic::panic_any(text);
}

#[test]
fn a_reader_fault_names_the_part_and_only_the_part() {
    watch();
    let result = reading("pdf", || {
        fail("contents of a page");
        Ok(())
    });
    assert!(
        matches!(result, Err(Error::Invalid(reason)) if reason == "internal error while reading pdf")
    );
    assert_eq!(seen("contents of a page"), 0);
    assert_eq!(reading("text", || Ok(7)).unwrap(), 7);
}

#[test]
fn a_caller_keeps_its_hook_and_panic_payload_even_with_a_nested_read() {
    watch();
    let result = catch_unwind(|| {
        reading("image", || {
            callback(|| {
                assert!(
                    reading("nested", || {
                        fail("nested read");
                        Ok(())
                    })
                    .is_err()
                );
                fail("recognizer");
            });
            Ok(())
        })
    });
    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"recognizer")
    );
    assert_eq!((seen("recognizer"), seen("nested read")), (1, 0));
    assert!(quietly(|| fail("next library")).is_err());
    assert_eq!(seen("next library"), 0);
}

#[test]
fn a_library_panics_without_a_message() {
    watch();
    assert!(quietly(|| fail("library")).is_err());
    assert_eq!(quietly(|| 3).unwrap(), 3);
    assert_eq!(seen("library"), 0);
}

#[test]
fn a_panic_outside_is_seen_before_and_after_a_quiet_one() {
    watch();
    assert!(catch_unwind(|| fail("outside")).is_err());
    assert!(quietly(|| fail("between")).is_err());
    assert!(catch_unwind(|| fail("outside")).is_err());
    assert_eq!((seen("outside"), seen("between")), (2, 0));
}

#[test]
fn the_end_of_a_nested_call_is_not_the_end_of_the_outer_one() {
    watch();
    let nested = quietly(|| {
        assert!(quietly(|| fail("inner")).is_err());
        fail("rest of the outer one");
    });
    assert!(nested.is_err());
    assert_eq!((seen("inner"), seen("rest of the outer one")), (0, 0));
    // Our own code goes on after a library has failed, and fails as well.
    let own = catch_unwind(|| {
        assert!(quietly(|| fail("first reader")).is_err());
        fail("own code");
    });
    assert!(own.is_err());
    assert_eq!((seen("first reader"), seen("own code")), (0, 1));
}

#[test]
fn a_quiet_thread_does_not_silence_another() {
    watch();
    let (inside, done) = (Barrier::new(2), Barrier::new(2));
    thread::scope(|scope| {
        scope.spawn(|| {
            let quiet = quietly(|| {
                inside.wait();
                done.wait();
                fail("quiet thread");
            });
            assert!(quiet.is_err());
        });
        inside.wait();
        assert!(catch_unwind(|| fail("other thread")).is_err());
        done.wait();
    });
    assert_eq!((seen("quiet thread"), seen("other thread")), (0, 1));
}
