//! Lay out the vocabulary of o200k and the classes of characters that its pattern asks about as
//! tables that need no reading. The tokenizer crate reads its vocabulary into maps the first time
//! that a process counts, which takes longer than most documents and tens of megabytes.
use regex_syntax::hir::{Class, HirKind};
use std::{collections::HashMap, env, fs, path::PathBuf};
use tiktoken_rs::o200k_base_singleton;

#[path = "o200k_tables.rs"]
mod o200k_tables;
use o200k_tables::{OFFSET, SLOTS, hash, slot, tag};

pub(super) fn run() {
    println!("cargo::rerun-if-changed=src/tokens/generate.rs");
    println!("cargo::rerun-if-changed=src/tokens/o200k_tables.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("a folder for the tables"));
    let (tokens, slots) = vocabulary();
    let (pages, places) = classes();
    for (name, table) in [
        ("tokens", tokens),
        ("slots", slots),
        ("pages", pages),
        ("places", places),
    ] {
        fs::write(out.join(name), table).expect("a table");
    }
}

/// All tokens in the order of their ranks, each behind its length, and an open hash table of their
/// places. A place is never zero, which marks an empty slot.
fn vocabulary() -> (Vec<u8>, Vec<u8>) {
    let encoder = o200k_base_singleton();
    let mut tokens = vec![0];
    let mut slots = vec![0u32; SLOTS];
    // The ranks run without a gap up to the special tokens, which are never text.
    let mut rank = 0;
    while let Ok(token) = encoder.decode_bytes(&[rank]) {
        let place = u32::try_from(tokens.len()).expect("a small vocabulary");
        assert!(place <= OFFSET, "a slot holds every place");
        tokens.push(u8::try_from(token.len()).expect("a short token"));
        tokens.extend_from_slice(&token);
        let hash = hash(&token);
        let mut at = slot(hash);
        while slots[at] != 0 {
            at = (at + 1) % SLOTS;
        }
        slots[at] = tag(hash) | place;
        rank += 1;
    }
    assert_eq!(rank, 199_998, "the whole vocabulary");
    (tokens, slots.iter().flat_map(|s| s.to_le_bytes()).collect())
}

/// The kinds of all characters as the regular expressions of the tokenizer know them, in pages of
/// 256. Equal pages stand there once.
fn classes() -> (Vec<u8>, Vec<u8>) {
    use o200k_tables::{LETTER, LOWER, NUMBER, SPACE, UPPER};
    let classes = [
        (r"[\p{Lu}\p{Lt}]", UPPER | LETTER),
        (r"\p{Ll}", LOWER | LETTER),
        (r"[\p{Lm}\p{Lo}]", UPPER | LOWER | LETTER),
        (r"\p{M}", UPPER | LOWER),
        (r"\p{N}", NUMBER),
        (r"\s", SPACE),
    ];
    let mut kinds = vec![0u8; char::MAX as usize + 1];
    for (class, kind) in classes {
        let class = regex_syntax::parse(class).expect("a class of characters");
        let HirKind::Class(Class::Unicode(class)) = class.kind() else {
            unreachable!("a class of characters");
        };
        for range in class.ranges() {
            for kinds in &mut kinds[range.start() as usize..=range.end() as usize] {
                *kinds |= kind;
            }
        }
    }
    let (mut pages, mut places, mut known) = (Vec::new(), Vec::new(), HashMap::new());
    for page in kinds.chunks(256) {
        let next = known.len();
        let place = *known.entry(page).or_insert(next);
        if place == next {
            pages.extend_from_slice(page);
        }
        places.push(u8::try_from(place).expect("few different pages"));
    }
    (pages, places)
}
