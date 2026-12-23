//! The allocator of this library. Python keeps its own.
use std::ffi::{c_int, c_long};

/// A document becomes millions of short texts, and a fifth of the time went
/// into the allocator of the system.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// `mi_option_purge_delay` of mimalloc: how many milliseconds free pages stay
/// with the process.
const DELAY: c_int = 15;
/// `mi_option_arena_purge_mult`: how many times as long free blocks of many
/// pages stay.
const BLOCKS: c_int = 24;

/// Free pages go back to the system after 50 ms, free blocks after twice that.
///
/// By itself this version of mimalloc waits for 10 ms and for ten times that.
/// The first number is felt while one document is read: a large one takes
/// longer than 10 ms and asks for the same pages again and again. The second
/// one decides how much a process holds between two documents. Processor time
/// and memory held, for 1,640 public files of mixed formats in one process:
///
/// | pages, blocks | `load()` | `ingest()` |
/// | --- | --- | --- |
/// | 10 ms, 100 ms | 5.41 s, 130 MiB | 11.47 s, 120 MiB |
/// | 50 ms, 100 ms | 5.32 s, 170 MiB | 11.20 s, 145 MiB |
/// | 100 ms, 1 s | 5.27 s, 230 MiB | 11.14 s, 204 MiB |
const SET: [(c_int, c_long); 2] = [(DELAY, 50), (BLOCKS, 2)];

unsafe extern "C" {
    fn mi_option_set_default(option: c_int, value: c_long);
}

/// Set both delays. `MIMALLOC_PURGE_DELAY` and `MIMALLOC_ARENA_PURGE_MULT` go
/// before this.
pub fn keep() {
    for (option, value) in SET {
        // SAFETY: the function checks the option and writes one number.
        unsafe { mi_option_set_default(option, value) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command};

    unsafe extern "C" {
        fn mi_option_get(option: c_int) -> c_long;
    }

    /// Another version of mimalloc could count its options in another way. A variable belongs to
    /// the name of its option, so a process of its own shows both: the numbers are those of the two
    /// delays, and the variables go before the program.
    #[test]
    fn the_options_that_are_set_are_the_two_delays() {
        const DELAYS: &str = "MIMALLOC_PURGE_DELAY";
        const MULTIPLES: &str = "MIMALLOC_ARENA_PURGE_MULT";
        keep();
        // SAFETY: the function checks the option and reads one number.
        let found = SET.map(|(option, _)| unsafe { mi_option_get(option) });
        if env::var(DELAYS).is_ok_and(|set| set == "33") {
            assert_eq!(found, [33, 7]);
            return;
        }
        assert_eq!(found, [50, 2]);
        let again = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "memory::tests::the_options_that_are_set_are_the_two_delays",
            ])
            .env(DELAYS, "33")
            .env(MULTIPLES, "7")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&again.stdout);
        assert!(
            again.status.success() && said.contains("1 passed"),
            "{said}"
        );
    }
}
