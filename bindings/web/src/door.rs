//! What `doctwill.js` calls. Numbers are places in the memory of the module, and sizes in bytes.
//!
//! The page asks for [`doctwill_room`] three times, fills it with the name, the bytes and the settings,
//! and calls [`doctwill_read`], which takes all three. Then [`doctwill_part`] and [`doctwill_size`] tell
//! where each part of the answer lies, until the next call.
use crate::{Answer, Settings, read};
use doctwill::Error;
use serde_json::json;
use std::cell::RefCell;

thread_local! {
    static ANSWER: RefCell<Answer> = const {
        RefCell::new(Answer {
            markdown: String::new(),
            passages: String::new(),
            json: String::new(),
            explain: String::new(),
            facts: String::new(),
        })
    };
}

/// Room for so many bytes, or 0 where there is not as much memory.
#[unsafe(no_mangle)]
pub extern "C" fn doctwill_room(size: usize) -> *mut u8 {
    let mut room = Vec::new();
    if room.try_reserve_exact(size).is_err() {
        return std::ptr::null_mut();
    }
    room.resize(size, 0);
    Box::into_raw(room.into_boxed_slice()).cast()
}

/// Read a file. 0 if it was read; else the facts hold what is wrong.
///
/// # Safety
/// Each pair is what [`doctwill_room`] gave for that size, and nobody uses it afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn doctwill_read(
    name: *mut u8,
    name_size: usize,
    data: *mut u8,
    size: usize,
    settings: *mut u8,
    settings_size: usize,
) -> u32 {
    let [name, data, settings] = [(name, name_size), (data, size), (settings, settings_size)]
        // SAFETY: the caller vouches for it.
        .map(|(room, size)| unsafe {
            Vec::from(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                room, size,
            )))
        });
    // The memory of the last answer is free before the next file is read.
    ANSWER.set(Answer::default());
    let name = String::from_utf8_lossy(&name);
    let read = serde_json::from_slice::<Settings>(&settings)
        .map_err(|error| Error::Option(error.to_string()))
        .and_then(|settings| read(&name, data, &settings));
    let (answer, refused) = match read {
        Ok(answer) => (answer, 0),
        Err(error) => (refusal(&error), 1),
    };
    ANSWER.set(answer);
    refused
}

fn refusal(error: &Error) -> Answer {
    let (kind, limit) = match error {
        Error::Io(_) => ("io", None),
        Error::Unsupported(_) => ("unsupported", None),
        Error::Invalid(_) => ("invalid", None),
        Error::Limit(name, _) => ("limit", Some(name)),
        Error::Option(_) => ("option", None),
    };
    Answer {
        facts: json!({"error": error.to_string(), "kind": kind, "limit": limit}).to_string(),
        ..Answer::default()
    }
}

fn part<T>(number: u32, look: impl FnOnce(&str) -> T) -> T {
    ANSWER.with_borrow(|answer| {
        look(match number {
            0 => &answer.markdown,
            1 => &answer.passages,
            2 => &answer.json,
            4 => &answer.explain,
            _ => &answer.facts,
        })
    })
}

/// Where a part of the answer lies: 0 is the Markdown, 1 the passages, 2 the JSON, 3 the facts and 4 the short
/// reading.
#[unsafe(no_mangle)]
pub extern "C" fn doctwill_part(number: u32) -> *const u8 {
    part(number, str::as_ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn doctwill_size(number: u32) -> usize {
    part(number, str::len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(name: &str, data: &[u8], settings: &str) -> (u32, [String; 5]) {
        let given = [name.as_bytes(), data, settings.as_bytes()].map(|bytes| {
            let room = doctwill_room(bytes.len());
            // SAFETY: there is room for as many bytes.
            unsafe { room.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
            (room, bytes.len())
        });
        let [name, data, settings] = given;
        // SAFETY: all three are fresh, and nobody uses them again.
        let refused =
            unsafe { doctwill_read(name.0, name.1, data.0, data.1, settings.0, settings.1) };
        let parts = [0, 1, 2, 3, 4].map(|number| {
            // SAFETY: the answer lies there until the next call.
            let bytes =
                unsafe { std::slice::from_raw_parts(doctwill_part(number), doctwill_size(number)) };
            String::from_utf8(bytes.to_vec()).unwrap()
        });
        (refused, parts)
    }

    #[test]
    fn a_file_goes_in_and_its_text_comes_out() {
        let (refused, parts) = asked("a.md", b"# Pumps\n\nTwo of them.\n", "{}");
        assert_eq!(refused, 0);
        assert!(parts[0].contains("Two of them."));
        assert!(parts[1].contains("a.md, lines 1-3"), "{}", parts[1]);
        assert_eq!(parts[2], "");
        assert!(parts[3].contains("\"format\":\"md\""));
        assert_eq!(parts[4], "");
        let (_, parts) = asked("a.md", b"# Pumps\n\nTwo of them.\n", r#"{"explain": true}"#);
        // A text as short as this one has its place in the short form.
        assert!(parts[4].starts_with("L1-3\n# Pumps\n"), "{}", parts[4]);
    }

    #[test]
    fn what_is_wrong_is_said_in_words() {
        let (refused, parts) = asked("a.pdf", b"%PDF-1.7 and no more", "{}");
        assert_eq!((refused, parts[0].as_str()), (1, ""));
        assert!(parts[3].contains("\"kind\":\"invalid\""), "{}", parts[3]);
        let (refused, parts) = asked("a.txt", b"words", r#"{"colour": 1}"#);
        assert_eq!(refused, 1);
        assert!(parts[3].contains("unknown field"), "{}", parts[3]);
        let (refused, parts) = asked("", b"", "{}");
        assert_eq!(parts[1], "[]", "{refused} {}", parts[3]);
    }
}
