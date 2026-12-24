//! A place for bytes that are written once and then read piece by piece. A program has a file without a
//! name for them, a browser has nothing but its memory.
use std::io;

#[cfg(not(target_family = "wasm"))]
pub(super) type Spool = std::fs::File;
#[cfg(target_family = "wasm")]
pub(super) type Spool = io::Cursor<Vec<u8>>;

pub(super) fn spool() -> io::Result<Spool> {
    #[cfg(not(target_family = "wasm"))]
    return tempfile::tempfile();
    #[cfg(target_family = "wasm")]
    Ok(Spool::default())
}
