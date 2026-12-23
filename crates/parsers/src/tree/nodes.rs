//! The tree of an XML text: elements, texts, comments and instructions in the order of the text.
//!
//! This and `read.rs` come from roxmltree 0.21.3 (<https://github.com/RazrFalcon/roxmltree>), whose
//! interface and results they keep. Here is what DocTwill uses of it. `read.rs` says what is read in
//! another way.
//!
//! The MIT License (MIT)
//!
//! Copyright (c) 2018 Yevhenii Reizner
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
use std::hash::{Hash, Hasher};
use std::num::NonZeroU32;
use std::ops::Range;
use std::sync::Arc;

pub(super) const XML_URI: &str = "http://www.w3.org/XML/1998/namespace";
pub(super) const XML: &str = "xml";

/// A place in a text, both numbers from 1.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TextPos {
    pub row: u32,
    pub col: u32,
}

impl TextPos {
    pub fn new(row: u32, col: u32) -> Self {
        Self { row, col }
    }
}

impl std::fmt::Display for TextPos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.row, self.col)
    }
}

/// The tree of a text. It has at least one element.
pub struct Document<'input> {
    pub(super) text: &'input str,
    pub(super) nodes: Vec<NodeData<'input>>,
    pub(super) attributes: Vec<AttributeData<'input>>,
    pub(super) namespaces: Namespaces<'input>,
}

impl<'input> Document<'input> {
    #[inline]
    pub fn root<'a>(&'a self) -> Node<'a, 'input> {
        self.node(NodeId::new(0))
    }

    #[inline]
    pub fn get_node<'a>(&'a self, id: NodeId) -> Option<Node<'a, 'input>> {
        let d = self.nodes.get(id.get_usize())?;
        Some(Node { id, doc: self, d })
    }

    /// A node that is there.
    #[inline]
    fn node<'a>(&'a self, id: NodeId) -> Node<'a, 'input> {
        Node {
            id,
            doc: self,
            d: &self.nodes[id.get_usize()],
        }
    }

    #[inline]
    pub fn root_element<'a>(&'a self) -> Node<'a, 'input> {
        // Reading ends with an error where there is none.
        let mut parts = self.root().children();
        parts
            .find(Node::is_element)
            .expect("a tree has an element at its root")
    }

    #[inline]
    pub fn descendants(&self) -> Descendants<'_, 'input> {
        self.root().descendants()
    }

    /// The text that the tree was read from.
    #[inline]
    pub fn input_text(&self) -> &'input str {
        self.text
    }
}

impl std::fmt::Debug for Document<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.descendants()).finish()
    }
}

/// A processing instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instruction<'input> {
    pub target: &'input str,
    pub value: Option<&'input str>,
}

/// A stretch of a list of the tree.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    #[inline]
    pub fn new(start: usize, end: usize) -> Self {
        // The lists are bounded below the numbers of 32 bits.
        Self {
            start: start as u32,
            end: end as u32,
        }
    }

    #[inline]
    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

/// The place of a node in the order of the text. The root has 0.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId(NonZeroU32);

impl NodeId {
    #[inline]
    pub fn new(id: u32) -> Self {
        // One more, so that `Option<NodeId>` takes no more room.
        Self(NonZeroU32::MIN.saturating_add(id))
    }

    #[inline]
    pub fn get(self) -> u32 {
        self.0.get() - 1
    }

    #[inline]
    pub fn get_usize(self) -> usize {
        self.get() as usize
    }
}

#[derive(Debug)]
pub(super) enum NodeKind<'input> {
    Root,
    Element {
        name: Name<'input>,
        attributes: Span,
        namespaces: Span,
    },
    Instruction(Instruction<'input>),
    Comment(&'input str),
    Text(Value<'input>),
}

#[derive(Debug)]
pub(super) struct NodeData<'input> {
    pub parent: Option<NodeId>,
    pub prev_sibling: Option<NodeId>,
    pub next_subtree: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub kind: NodeKind<'input>,
    pub range: Range<usize>,
}

/// A value as it stands in the text, or one that was put together.
#[derive(Clone, Debug)]
pub(super) enum Value<'input> {
    Borrowed(&'input str),
    Owned(Arc<str>),
}

impl Value<'_> {
    #[inline]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Borrowed(text) => text,
            Self::Owned(text) => text,
        }
    }
}

#[derive(Debug)]
pub(super) struct AttributeData<'input> {
    pub name: Name<'input>,
    pub value: Value<'input>,
    pub range: Range<usize>,
    pub qname_len: u32,
    /// With the spaces around the sign
    pub eq_len: u32,
}

#[derive(Copy, Clone)]
pub struct Attribute<'a, 'input: 'a> {
    doc: &'a Document<'input>,
    data: &'a AttributeData<'input>,
}

impl<'a, 'input> Attribute<'a, 'input> {
    #[inline]
    pub fn namespace(&self) -> Option<&'a str> {
        self.data.name.uri(self.doc)
    }

    /// The name without its prefix.
    #[inline]
    pub fn name(&self) -> &'input str {
        self.data.name.local
    }

    #[inline]
    pub fn value(&self) -> &'a str {
        self.data.value.as_str()
    }

    /// Where it stands in the text, `name="value"`.
    #[cfg(test)]
    pub fn range(&self) -> Range<usize> {
        self.data.range.clone()
    }

    /// Where its value stands in the text, without the quotes.
    #[inline]
    pub fn range_value(&self) -> Range<usize> {
        let AttributeData {
            range,
            qname_len,
            eq_len,
            ..
        } = self.data;
        range.start + *qname_len as usize + *eq_len as usize + 1..range.end - 1
    }
}

impl std::fmt::Debug for Attribute<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}={:?}", self.name(), self.value())
    }
}

/// A prefix and what it stands for. The default namespace has no prefix.
#[derive(Clone, Debug)]
pub struct Namespace<'input> {
    pub(super) name: Option<&'input str>,
    pub(super) uri: Value<'input>,
}

impl<'input> Namespace<'input> {
    #[inline]
    pub fn name(&self) -> Option<&'input str> {
        self.name
    }

    #[inline]
    pub fn uri(&self) -> &str {
        self.uri.as_str()
    }
}

/// Each binding of a prefix that the text has, and those in force at each element.
#[derive(Default)]
pub(super) struct Namespaces<'input> {
    pub values: Vec<Namespace<'input>>,
    /// Places in `values`, in the order of the text
    pub order: Vec<u16>,
    /// Places in `values`, by their content, while the text is read
    pub sorted: Vec<u16>,
}

/// A name without its prefix, and the place of its namespace in [`Namespaces::values`].
#[derive(Clone, Copy, Debug)]
pub(super) struct Name<'input> {
    pub namespace: Option<u16>,
    pub local: &'input str,
}

impl Name<'_> {
    #[inline]
    pub fn uri<'a>(&self, doc: &'a Document<'_>) -> Option<&'a str> {
        let place = self.namespace?;
        Some(doc.namespaces.values[place as usize].uri())
    }
}

/// A name and its namespace.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ExpandedName<'a, 'b> {
    uri: Option<&'a str>,
    name: &'b str,
}

impl<'a, 'b> ExpandedName<'a, 'b> {
    #[inline]
    pub fn namespace(&self) -> Option<&'a str> {
        self.uri
    }

    #[inline]
    pub fn name(&self) -> &'b str {
        self.name
    }
}

impl<'b> From<&'b str> for ExpandedName<'_, 'b> {
    #[inline]
    fn from(name: &'b str) -> Self {
        Self { uri: None, name }
    }
}

impl<'a, 'b> From<(&'a str, &'b str)> for ExpandedName<'a, 'b> {
    #[inline]
    fn from((uri, name): (&'a str, &'b str)) -> Self {
        Self {
            uri: Some(uri),
            name,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Node<'a, 'input: 'a> {
    id: NodeId,
    doc: &'a Document<'input>,
    d: &'a NodeData<'input>,
}

impl Eq for Node<'_, '_> {}

impl PartialEq for Node<'_, '_> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && std::ptr::eq(self.doc, other.doc)
    }
}

impl Hash for Node<'_, '_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        std::ptr::from_ref(self.doc).hash(state);
    }
}

impl<'a, 'input: 'a> Node<'a, 'input> {
    #[inline]
    pub fn is_element(&self) -> bool {
        matches!(self.d.kind, NodeKind::Element { .. })
    }

    #[inline]
    pub fn is_comment(&self) -> bool {
        matches!(self.d.kind, NodeKind::Comment(_))
    }

    #[inline]
    pub fn is_pi(&self) -> bool {
        matches!(self.d.kind, NodeKind::Instruction(_))
    }

    #[inline]
    pub fn is_text(&self) -> bool {
        matches!(self.d.kind, NodeKind::Text(_))
    }

    #[inline]
    pub fn document(&self) -> &'a Document<'input> {
        self.doc
    }

    /// The name of an element. Empty for every other node.
    #[inline]
    pub fn tag_name(&self) -> ExpandedName<'a, 'input> {
        match &self.d.kind {
            NodeKind::Element { name, .. } => ExpandedName {
                uri: name.uri(self.doc),
                name: name.local,
            },
            _ => "".into(),
        }
    }

    /// Whether an element has a name. Any namespace will do where none is given.
    pub fn has_tag_name<'n, 'm, N>(&self, name: N) -> bool
    where
        N: Into<ExpandedName<'n, 'm>>,
    {
        let wanted = name.into();
        match &self.d.kind {
            NodeKind::Element { name, .. } => {
                name.local == wanted.name
                    && (wanted.uri.is_none() || name.uri(self.doc) == wanted.uri)
            }
            _ => false,
        }
    }

    /// The prefix that stands for a namespace here.
    pub fn lookup_prefix(&self, uri: &str) -> Option<&'input str> {
        if uri == XML_URI {
            return Some(XML);
        }
        self.namespaces().find(|ns| ns.uri() == uri)?.name
    }

    /// What a prefix stands for here.
    pub fn lookup_namespace_uri(&self, prefix: Option<&str>) -> Option<&'a str> {
        let found = self.namespaces().find(|ns| ns.name == prefix)?;
        Some(found.uri())
    }

    pub fn attribute<'n, 'm, N>(&self, name: N) -> Option<&'a str>
    where
        N: Into<ExpandedName<'n, 'm>>,
    {
        self.attribute_node(name).map(|a| a.value())
    }

    /// The attribute of a name. Any namespace will do where none is given.
    pub fn attribute_node<'n, 'm, N>(&self, name: N) -> Option<Attribute<'a, 'input>>
    where
        N: Into<ExpandedName<'n, 'm>>,
    {
        let name = name.into();
        self.attributes().find(|a| {
            a.data.name.local == name.name && (name.uri.is_none() || a.namespace() == name.uri)
        })
    }

    #[inline]
    pub fn attributes(&self) -> Attributes<'a, 'input> {
        let attributes = match self.d.kind {
            NodeKind::Element { attributes, .. } => &self.doc.attributes[attributes.range()],
            _ => &[],
        };
        Attributes {
            doc: self.doc,
            attributes: attributes.iter(),
        }
    }

    /// The bindings in force at an element.
    #[inline]
    pub fn namespaces(&self) -> impl Iterator<Item = &'a Namespace<'input>> + use<'a, 'input> {
        let namespaces = &self.doc.namespaces;
        let order = match self.d.kind {
            NodeKind::Element { namespaces: at, .. } => &namespaces.order[at.range()],
            _ => &[],
        };
        order.iter().map(|&at| &namespaces.values[at as usize])
    }

    /// The text of a text or comment, or the one that an element begins with.
    #[inline]
    pub fn text(&self) -> Option<&'a str> {
        match &self.d.kind {
            NodeKind::Element { .. } => match &self.first_child()?.d.kind {
                NodeKind::Text(text) => Some(text.as_str()),
                _ => None,
            },
            NodeKind::Comment(text) => Some(text),
            NodeKind::Text(text) => Some(text.as_str()),
            _ => None,
        }
    }

    #[inline]
    pub fn pi(&self) -> Option<Instruction<'input>> {
        match self.d.kind {
            NodeKind::Instruction(instruction) => Some(instruction),
            _ => None,
        }
    }

    #[inline]
    pub fn parent(&self) -> Option<Self> {
        self.d.parent.map(|id| self.doc.node(id))
    }

    pub fn parent_element(&self) -> Option<Self> {
        self.ancestors().skip(1).find(Self::is_element)
    }

    #[inline]
    pub fn prev_sibling(&self) -> Option<Self> {
        self.d.prev_sibling.map(|id| self.doc.node(id))
    }

    #[inline]
    pub fn next_sibling(&self) -> Option<Self> {
        // What follows a node and all in it can also belong to an element around it.
        let next = self.doc.node(self.d.next_subtree?);
        (next.d.prev_sibling == Some(self.id)).then_some(next)
    }

    #[inline]
    pub fn first_child(&self) -> Option<Self> {
        self.d.last_child?;
        Some(self.doc.node(NodeId::new(self.id.get() + 1)))
    }

    #[inline]
    pub fn last_child(&self) -> Option<Self> {
        self.d.last_child.map(|id| self.doc.node(id))
    }

    pub fn first_element_child(&self) -> Option<Self> {
        self.children().find(Self::is_element)
    }

    /// The node itself and those around it.
    #[inline]
    pub fn ancestors(&self) -> Ancestors<'a, 'input> {
        Ancestors { node: Some(*self) }
    }

    #[inline]
    pub fn children(&self) -> Children<'a, 'input> {
        Children {
            front: self.first_child(),
            back: self.last_child(),
        }
    }

    /// The node itself and all in it.
    #[inline]
    pub fn descendants(&self) -> Descendants<'a, 'input> {
        let from = self.id.get_usize();
        let next = self.d.next_subtree;
        let until = next.map_or(self.doc.nodes.len(), NodeId::get_usize);
        Descendants {
            doc: self.doc,
            nodes: self.doc.nodes[from..until].iter().enumerate(),
            from,
        }
    }

    /// Where the node stands in the text, an element with its tags.
    #[inline]
    pub fn range(&self) -> Range<usize> {
        self.d.range.clone()
    }

    #[inline]
    pub fn id(&self) -> NodeId {
        self.id
    }
}

impl std::fmt::Debug for Node<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.d.kind {
            NodeKind::Root => write!(f, "Root"),
            NodeKind::Element { name, .. } => {
                write!(f, "<{}", name.local)?;
                for attribute in self.attributes() {
                    write!(f, " {attribute:?}")?;
                }
                write!(f, ">")
            }
            NodeKind::Instruction(instruction) => write!(f, "{instruction:?}"),
            NodeKind::Comment(text) => write!(f, "Comment({text:?})"),
            NodeKind::Text(text) => write!(f, "Text({:?})", text.as_str()),
        }
    }
}

#[derive(Clone)]
pub struct Attributes<'a, 'input> {
    doc: &'a Document<'input>,
    attributes: std::slice::Iter<'a, AttributeData<'input>>,
}

impl<'a, 'input> Iterator for Attributes<'a, 'input> {
    type Item = Attribute<'a, 'input>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let data = self.attributes.next()?;
        Some(Attribute {
            doc: self.doc,
            data,
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.attributes.size_hint()
    }
}

impl DoubleEndedIterator for Attributes<'_, '_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        let data = self.attributes.next_back()?;
        Some(Attribute {
            doc: self.doc,
            data,
        })
    }
}

impl ExactSizeIterator for Attributes<'_, '_> {}

#[derive(Clone)]
pub struct Ancestors<'a, 'input: 'a> {
    node: Option<Node<'a, 'input>>,
}

impl<'a, 'input: 'a> Iterator for Ancestors<'a, 'input> {
    type Item = Node<'a, 'input>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let node = self.node?;
        self.node = node.parent();
        Some(node)
    }
}

#[derive(Clone)]
pub struct Children<'a, 'input: 'a> {
    front: Option<Node<'a, 'input>>,
    back: Option<Node<'a, 'input>>,
}

impl<'a, 'input: 'a> Iterator for Children<'a, 'input> {
    type Item = Node<'a, 'input>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let node = self.front?;
        if self.front == self.back {
            (self.front, self.back) = (None, None);
        } else {
            self.front = node.next_sibling();
        }
        Some(node)
    }
}

impl<'a, 'input: 'a> DoubleEndedIterator for Children<'a, 'input> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        let node = self.back?;
        if self.back == self.front {
            (self.front, self.back) = (None, None);
        } else {
            self.back = node.prev_sibling();
        }
        Some(node)
    }
}

#[derive(Clone)]
pub struct Descendants<'a, 'input> {
    doc: &'a Document<'input>,
    nodes: std::iter::Enumerate<std::slice::Iter<'a, NodeData<'input>>>,
    from: usize,
}

impl<'a, 'input> Descendants<'a, 'input> {
    #[inline]
    fn node(&self, (at, d): (usize, &'a NodeData<'input>)) -> Node<'a, 'input> {
        Node {
            id: NodeId::new((self.from + at) as u32),
            doc: self.doc,
            d,
        }
    }
}

impl<'a, 'input> Iterator for Descendants<'a, 'input> {
    type Item = Node<'a, 'input>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let next = self.nodes.next()?;
        Some(self.node(next))
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        let next = self.nodes.nth(n)?;
        Some(self.node(next))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.nodes.size_hint()
    }
}

impl DoubleEndedIterator for Descendants<'_, '_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        let next = self.nodes.next_back()?;
        Some(self.node(next))
    }
}

impl ExactSizeIterator for Descendants<'_, '_> {}
