//! The allocator of this library. Python keeps its own.
use std::ffi::{c_int, c_long};

/// A document becomes millions of short texts, and a fifth of the time went
/// into the allocator of the system.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// `mi_option_purge_delay` of mimalloc: how many milliseconds free memory
/// stays with the process.
const DELAY: c_int = 15;

unsafe extern "C" {
    fn mi_option_set_default(option: c_int, value: c_long);
}

/// Give free memory back to the system after a hundredth of a second, as this
/// version of mimalloc does by itself. With a tenth of a second, a process
/// that reads many documents of mixed formats holds three quarters more in
/// `load()` and half more in `ingest()`, and takes a fortieth less processor
/// time. `MIMALLOC_PURGE_DELAY` goes before this.
pub fn keep() {
    // SAFETY: the function checks the option and writes one number.
    unsafe { mi_option_set_default(DELAY, 10) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command};

    unsafe extern "C" {
        fn mi_option_get(option: c_int) -> c_long;
    }

    /// Another version of mimalloc could count its options in another way. The variable belongs to
    /// the name of the option, so a process of its own shows both: the number is the one of the
    /// delay, and the variable goes before the program.
    #[test]
    fn the_option_that_is_set_is_the_delay() {
        const VARIABLE: &str = "MIMALLOC_PURGE_DELAY";
        keep();
        // SAFETY: the function checks the option and reads one number.
        let delay = unsafe { mi_option_get(DELAY) };
        if env::var(VARIABLE).is_ok_and(|set| set == "33") {
            assert_eq!(delay, 33);
            return;
        }
        assert_eq!(delay, 10);
        let again = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "memory::tests::the_option_that_is_set_is_the_delay",
            ])
            .env(VARIABLE, "33")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&again.stdout);
        assert!(
            again.status.success() && said.contains("1 passed"),
            "{said}"
        );
    }
}
