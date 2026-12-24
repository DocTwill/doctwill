//! Waiting for another program: Tesseract, ffmpeg or a converter of early drawings. A browser has none.
//! There the start itself is an error, and nobody gets as far as to wait.
#[cfg(not(target_family = "wasm"))]
pub(crate) use wait_timeout::ChildExt;

#[cfg(target_family = "wasm")]
pub(crate) trait ChildExt {
    fn wait_timeout(
        &mut self,
        limit: std::time::Duration,
    ) -> std::io::Result<Option<std::process::ExitStatus>>;
}

#[cfg(target_family = "wasm")]
impl ChildExt for std::process::Child {
    fn wait_timeout(
        &mut self,
        _: std::time::Duration,
    ) -> std::io::Result<Option<std::process::ExitStatus>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}
