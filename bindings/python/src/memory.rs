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

/// Keep free memory for a tenth of a second. Usually it goes back to the
/// system after a hundredth, so in a process that reads many documents each
/// one had to ask for the same memory again. That was a thirtieth of the time
/// of PDF files. `MIMALLOC_PURGE_DELAY` goes before this.
pub fn keep() {
    // SAFETY: the function checks the option and writes one number.
    unsafe { mi_option_set_default(DELAY, 100) }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        fn mi_option_get(option: c_int) -> c_long;
    }

    /// Another version of mimalloc could count its options in another way.
    #[test]
    fn the_option_that_is_set_is_the_delay() {
        // SAFETY: the function checks the option and reads one number.
        let delay = || unsafe { mi_option_get(DELAY) };
        assert_eq!(delay(), 10);
        keep();
        assert_eq!(delay(), 100);
    }
}
