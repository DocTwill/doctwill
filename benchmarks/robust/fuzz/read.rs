//! Give changed documents to `Loader::load_bytes`, the function behind every binding. See ../README.md.
//!
//! EXT is the format. OCR=tesseract adds the local recognizer, OCR=caller one of the caller's own that answers at
//! once: both make the reader decode and draw pictures, the second without the time of reading them. FOUND is the
//! folder for inputs that make the reader panic or take over 1 GiB: the smallest one for each place in the code, so
//! that a known failure does not stop the search for others. CURRENT always holds the input that is being read, for an
//! end without a panic: a full stack, an abort.
#![no_main]

mod mutate;

use doctwill::Loader;
use libfuzzer_sys::{fuzz_mutator, fuzz_target};
use std::{
    backtrace::Backtrace,
    env, fs,
    panic::{self, PanicHookInfo},
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
    thread,
};

struct Setup {
    ext: String,
    found: PathBuf,
    current: PathBuf,
}

static SETUP: LazyLock<Setup> = LazyLock::new(|| {
    let get = |key| env::var(key).unwrap_or_else(|_| panic!("set {key}"));
    Setup {
        ext: get("EXT"),
        found: get("FOUND").into(),
        current: get("CURRENT").into(),
    }
});
static LAST: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

fn remember(info: &PanicHookInfo) {
    let place = info.location().map_or("unknown".into(), |l| {
        format!("{}:{}:{}", l.file(), l.line(), l.column())
    });
    *LAST.lock().unwrap() = (place, format!("{info}\n{}", Backtrace::force_capture()));
}

/// Keep the input if it is the smallest one so far for this place.
fn keep(data: &[u8]) {
    let (place, report) = LAST.lock().unwrap().clone();
    let name: String = place.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    let name = &name[name.len().saturating_sub(90)..];
    let path = SETUP.found.join(format!("{name}.{}", SETUP.ext));
    if path.metadata().is_ok_and(|m| m.len() <= data.len() as u64) {
        return;
    }
    let draft = path.with_extension(format!("{}", std::process::id()));
    fs::write(&draft, data).unwrap();
    fs::rename(&draft, &path).unwrap();
    fs::write(path.with_extension(format!("{}.txt", SETUP.ext)), report).unwrap();
}

/// Memory of this process in KiB: what it has, and the most it had since the last call.
fn memory() -> (u64, u64) {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let get = |key| {
        let line = status.lines().find_map(|l| l.strip_prefix(key)).unwrap();
        line.trim().trim_end_matches(" kB").parse().unwrap()
    };
    let both = (get("VmRSS:"), get("VmHWM:"));
    fs::write("/proc/self/clear_refs", "5").unwrap();
    both
}

/// A recognizer as a caller writes one for a service: it gets each picture and answers with a line of its own.
struct Caller;

impl doctwill::Recognizer for Caller {
    fn identity(&self) -> Option<String> {
        None
    }
    fn recognize(&self, picture: &[u8], _: &[Vec<u8>]) -> doctwill::Result<doctwill::Answer> {
        Ok(doctwill::Answer { text: format!("A picture of {} bytes.", picture.len()), ..Default::default() })
    }
}

fn loader() -> Loader {
    let mut loader = Loader::default();
    match env::var("OCR").as_deref() {
        Ok("tesseract") => loader.services.ocr = Some(Arc::new(doctwill::Tesseract::default())),
        Ok("caller") => loader.services.ocr = Some(Arc::new(Caller)),
        _ => {}
    }
    loader
}

fn read(raw: Vec<u8>) {
    let Ok(doc) = loader().load_bytes(format!("input.{}", SETUP.ext), raw) else {
        return;
    };
    // What callers do next with a document.
    let _ = doctwill::chunks(&doc, 1000);
    let _ = doctwill::passages(&doc, 1000, 2000, 1);
}

// libfuzzer-sys ends the process at every panic, also at those of other libraries that the reader catches.
fuzz_target!(init: panic::set_hook(Box::new(remember)), |data: &[u8]| {
    fs::write(&SETUP.current, data).unwrap();
    let raw = data.to_vec();
    let before = memory().0;
    // The threads of `batch` have this stack, the smallest one that a caller gets.
    let reader = thread::Builder::new().stack_size(2 << 20).spawn(move || read(raw)).unwrap();
    if reader.join().is_err() {
        keep(data);
    } else if memory().1 > before + (1 << 20) {
        *LAST.lock().unwrap() = ("memory over 1 GiB".into(), String::new());
        keep(data);
    }
});

fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    mutate::any(data, size, max_size, seed)
});
