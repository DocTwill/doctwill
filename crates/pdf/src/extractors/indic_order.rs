//! Some Unicode maps use the visual order of a left-hand vowel.
//! Other maps in the very same file use normal reading order. Learn
//! the convention separately for each font and script on a page.
use super::vowel_signs::{read, write};
use crate::{fonts::PageFont, layout::TextSpan};
use std::{collections::HashMap, sync::Arc};

type Letter = (char, f32);

fn short_i(c: char) -> bool {
    matches!(c, '\u{93f}' | '\u{a3f}' | '\u{abf}')
}

fn script(c: char) -> u32 {
    u32::from(c) & !0x7f
}

fn consonant(c: char) -> bool {
    matches!(c,'\u{915}'..='\u{939}'|'\u{958}'..='\u{95f}'|'\u{978}'..='\u{97f}'|
        '\u{a15}'..='\u{a39}'|'\u{a59}'..='\u{a5e}'|
        '\u{a95}'..='\u{ab9}'|'\u{af9}')
        && c.is_alphabetic()
}

fn vowel(c: char) -> bool {
    matches!(c,'\u{93e}'..='\u{94c}'|'\u{a3e}'..='\u{a4c}'|'\u{abe}'..='\u{acc}')
        && unicode_normalization::char::is_combining_mark(c)
}

/// The ground for reading a mark in front of its letter. A single
/// orphan, or one repeated by a shadow, is not enough. A word ending
/// in the same sign supplies contrary evidence.
#[derive(Default)]
struct Order {
    first: Option<char>,
    distinct: bool,
    logical: bool,
}

impl Order {
    fn see(&mut self, before: Option<char>, after: Option<char>, sign: char) {
        let Some(base) = after.filter(|&c| consonant(c) && script(c) == script(sign)) else {
            self.logical |= before.is_some_and(consonant);
            return;
        };
        if before.is_none_or(|c| c.is_whitespace() || "([{'\"«“‘".contains(c)) {
            self.distinct |= *self.first.get_or_insert(base) != base;
        }
    }
}

/// Do not move past a break, a dangling virama, another vowel of
/// the same syllable or a letter in a different alphabet.
fn end(chars: &[Letter], mut at: usize, block: u32) -> Option<usize> {
    let code = |i: usize| chars.get(i).map(|c| u32::from(c.0));
    for _ in 0..16 {
        let c = chars.get(at)?.0;
        if !consonant(c) || script(c) != block {
            return None;
        }
        at += 1;
        if code(at) == Some(block + 0x3c) {
            at += 1;
        }
        if code(at) != Some(block + 0x4d) {
            let other = chars.get(at).is_some_and(|c| vowel(c.0) && !short_i(c.0));
            return (!other).then_some(at);
        }
        at += 1;
        if code(at) == Some(0x200d) {
            at += 1;
        }
    }
    None
}

pub(super) fn repair(runs: &mut [TextSpan], fonts: &[Option<PageFont>]) {
    let relevant = |s: &TextSpan| !s.text.is_ascii() && s.text.contains(vowel);
    if !runs.iter().any(relevant) {
        return;
    }
    let key = |run: &TextSpan| {
        let font = fonts.get(run.sequence)?.as_ref()?;
        if run.wmode != 0 || run.mirrored || super::old_fonts::code(Some(font)).is_some() {
            return None;
        }
        Some(Arc::as_ptr(font.shared()))
    };
    let mut orders = HashMap::new();
    for run in runs.iter().filter(|s| relevant(s)) {
        let Some(id) = key(run) else {
            continue;
        };
        let mut chars = run.text.chars().peekable();
        let mut last = None;
        while let Some(c) = chars.next() {
            if short_i(c) {
                orders
                    .entry((id, script(c)))
                    .or_insert_with(Order::default)
                    .see(last, chars.peek().copied(), c);
            }
            last = Some(c);
        }
    }
    for run in runs.iter_mut().filter(|s| relevant(s)) {
        let Some(id) = key(run) else {
            continue;
        };
        let mut letters = read(run);
        let mut changed = false;
        // A normal space can stand for a lost letter. Only a blank
        // and a following mark with negligible advance can be joined.
        let narrow = |w: f32| w >= 0. && w < 0.08 * run.font_size;
        let mut kept = 0;
        for i in 0..letters.len() {
            let (c, w) = letters[i];
            if c == ' ' && narrow(w) && kept > 0 {
                let last = letters[kept - 1].0;
                if consonant(last)
                    && letters.get(i + 1).is_some_and(|&(m, width)| {
                        vowel(m) && !short_i(m) && narrow(width) && script(m) == script(last)
                    })
                {
                    letters[kept - 1].1 += w;
                    changed = true;
                    continue;
                }
            }
            letters[kept] = letters[i];
            kept += 1;
        }
        letters.truncate(kept);
        let mut at = 0;
        while at < letters.len() {
            let c = letters[at].0;
            let drawn = short_i(c)
                && orders
                    .get(&(id, script(c)))
                    .is_some_and(|e| e.distinct && !e.logical);
            if drawn {
                if let Some(next) = end(&letters, at + 1, script(c)) {
                    letters[at..next].rotate_left(1);
                    at = next;
                    changed = true;
                    continue;
                }
            }
            at += 1;
        }
        if changed {
            write(run, &letters);
        }
    }
}
