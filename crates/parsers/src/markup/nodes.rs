//! Names for the elements of a page: what is found out about an element before the page is converted
//! is looked up by its name.
//!
//! The converter reads neighbours with the same tag and the same attributes as one element, if each
//! of them holds nothing but a text. That one stands in no tree, and so has a name of its own.
use super::shallow::block;
use htmd::node::Node as Dom;
use std::hash::{Hash, Hasher};

/// A node of one tree, as its `Hash` names it: htmd writes the tree and the place of the node in
/// it, so equal bytes mean the same node.
pub(super) fn key(node: &Dom) -> Vec<u8> {
    #[derive(Default)]
    struct Bytes(Vec<u8>);
    impl Hasher for Bytes {
        fn write(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
        fn finish(&self) -> u64 {
            0
        }
    }
    let mut bytes = Bytes::default();
    node.hash(&mut bytes);
    bytes.0
}

/// The tag of an element. Two tags for bold text are the same one to the converter, and two for italics.
fn tag<'a>(node: &'a Dom) -> Option<&'a str> {
    Some(match node.tag_name()? {
        "b" => "strong",
        "i" => "em",
        tag => tag,
    })
}

/// Whether the converter reads an element as one with the element right behind it.
pub(super) fn joined(node: &Dom) -> bool {
    let own = tag(node);
    let text = |node: &Dom| {
        let child = node.first_child();
        child.is_some_and(|child| child.text().is_some() && child.next_sibling().is_none())
    };
    let next = node.next_sibling().filter(|next| tag(next) == own);
    !own.is_none_or(block)
        && next.is_some_and(|next| {
            text(node) && text(&next) && next.attrs().iter().eq(node.attrs().iter())
        })
}

/// Whether an element is one that the converter made of several. No other stands before it, and it is
/// not the first in the element around it.
pub(super) fn made(node: &Dom) -> bool {
    let around = node.parent().filter(|_| node.prev_sibling().is_none());
    let first = around.and_then(|around| around.first_child());
    first.is_some_and(|first| first != *node)
}

/// The name of such an element, which those it is made of share: the element around them, their tag
/// and their attributes.
pub(super) fn shared(node: &Dom) -> Vec<u8> {
    let mut name = node.parent().map(|node| key(&node)).unwrap_or_default();
    let mut add = |part: &str| {
        name.extend(part.len().to_le_bytes());
        name.extend(part.as_bytes());
    };
    add(tag(node).unwrap_or_default());
    for (key, value) in &node.attrs() {
        add(key);
        add(value);
    }
    name
}
