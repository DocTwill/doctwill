//! How many tokens of o200k a piece of text is. The tokenizer crate gives its vocabulary when this
//! library is built (`build.rs`), so a process that counts reads no vocabulary and keeps no maps.
//! The merging is that of the crate.
use super::o200k_tables::{OFFSET, SLOTS, hash, slot, tag};
use std::{cmp::Reverse, collections::BinaryHeap};

static TOKENS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tokens"));
static PLACES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/slots"));

/// No pair of this text is a token.
pub(super) const NONE: u32 = u32::MAX;

/// Where a token stands in the vocabulary. The tokens stand there in the order of their ranks, so
/// the smaller place is also the smaller rank.
pub(super) fn place(text: &[u8]) -> u32 {
    let hash = hash(text);
    let mut at = slot(hash);
    loop {
        let entry = &PLACES[at * 4..][..4];
        let entry = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
        if entry == 0 {
            return NONE;
        }
        if entry & !OFFSET == tag(hash) {
            let place = entry & OFFSET;
            let token = &TOKENS[place as usize..];
            if usize::from(token[0]) == text.len() && token[1..].starts_with(text) {
                return place;
            }
        }
        at = (at + 1) % SLOTS;
    }
}

/// How many tokens a piece is that the pattern of the tokenizer matches.
pub(super) fn count(piece: &[u8]) -> usize {
    let mut count = 0;
    ends(piece, |_| count += 1);
    count
}

/// The ends of the tokens of a piece, in order.
pub(super) fn ends(piece: &[u8], mut end: impl FnMut(usize)) {
    // In the vocabulary each length fits in one byte.
    if piece.len() <= u8::MAX as usize && place(piece) != NONE {
        return end(piece.len());
    }
    merge(piece, end);
}

/// In a uniform run o200k joins equal pairs from the left, doubling up to this many
/// characters per token. A short final group can instead join its neighbour.
fn padding(piece: &[u8]) -> Option<usize> {
    let (size, width) = match piece {
        [b' ', ..] => (1, 128),
        [b'\t', ..] => (1, 16),
        _ if piece.starts_with("\u{a0}".as_bytes()) => (2, 8),
        _ if piece.starts_with("\u{3000}".as_bytes()) => (3, 16),
        _ => return None,
    };
    (piece.len().is_multiple_of(size) && piece[size..] == piece[..piece.len() - size])
        .then_some(size * width)
}

/// Join the pair of neighbours that is the first in the vocabulary, the leftmost of equal ones,
/// until no pair is a token. Every byte is a token.
fn merge(piece: &[u8], mut end: impl FnMut(usize)) {
    const SHORT: usize = 64;
    // Avoid one queue entry per byte of padding. Leave the last full group with
    // the remainder so the vocabulary decides their exact boundaries.
    if piece.len() >= 256
        && let Some(width) = padding(piece)
    {
        let stop = (piece.len() / width - 1) * width;
        for at in (width..=stop).step_by(width) {
            end(at);
        }
        return long(&piece[stop..], |at| end(stop + at));
    }
    if piece.len() > SHORT {
        return long(piece, end);
    }
    // Where each token starts, and the place of the pair that it is with the next one.
    let mut parts = [(0u8, NONE); SHORT + 1];
    let mut count = piece.len();
    for (at, part) in parts[..=count].iter_mut().enumerate() {
        let pair = piece.get(at..at + 2).map_or(NONE, place);
        *part = (at as u8, pair);
    }
    let pair = |parts: &[(u8, u32)], at: usize, count: usize| match at + 2 <= count {
        true => place(&piece[usize::from(parts[at].0)..usize::from(parts[at + 2].0)]),
        false => NONE,
    };
    loop {
        let mut first = (NONE, 0);
        for (at, &(_, place)) in parts[..count].iter().enumerate() {
            if place < first.0 {
                first = (place, at);
            }
        }
        let (place, at) = first;
        if place == NONE {
            break;
        }
        parts.copy_within(at + 2..=count, at + 1);
        count -= 1;
        parts[at].1 = pair(&parts, at, count);
        if at > 0 {
            parts[at - 1].1 = pair(&parts, at - 1, count);
        }
    }
    for part in &parts[1..=count] {
        end(usize::from(part.0));
    }
}

/// The same with a queue, for a piece whose pairs take too long to search again for each join.
fn long(piece: &[u8], mut end: impl FnMut(usize)) {
    /// So many bits say where a part starts. The other ones hold a place in the vocabulary.
    const PART: u32 = 40;
    struct Part {
        before: usize,
        end: usize,
        /// The pair that this part is with the next one.
        pair: u32,
    }
    // The place and the pair that starts there, in one number: the smallest is the next to join.
    let key = |pair: u32, at: usize| Reverse(u64::from(pair) << PART | at as u64);
    let n = piece.len();
    assert!((n as u64) < 1 << PART, "a piece of a text in memory");
    let mut queue = BinaryHeap::with_capacity(n);
    let mut parts: Vec<_> = (0..n)
        .map(|at| {
            let pair = piece.get(at..at + 2).map_or(NONE, place);
            queue.extend((pair != NONE).then(|| key(pair, at)));
            Part {
                before: at.wrapping_sub(1),
                end: at + 1,
                pair,
            }
        })
        .collect();
    while let Some(Reverse(next)) = queue.pop() {
        let (pair, at) = ((next >> PART) as u32, (next & ((1 << PART) - 1)) as usize);
        // A pair that is gone, because one of its halves is.
        if parts[at].pair != pair {
            continue;
        }
        let next = parts[at].end;
        let end = parts[next].end;
        parts[next].pair = NONE;
        parts[at].end = end;
        if let Some(behind) = parts.get_mut(end) {
            behind.before = at;
        }
        for at in [Some(at), (at > 0).then(|| parts[at].before)]
            .into_iter()
            .flatten()
        {
            let end = parts.get(parts[at].end).map(|next| next.end);
            let pair = end.map_or(NONE, |end| place(&piece[at..end]));
            parts[at].pair = pair;
            queue.extend((pair != NONE).then(|| key(pair, at)));
        }
    }
    let mut at = 0;
    while at < n {
        at = parts[at].end;
        end(at);
    }
}
