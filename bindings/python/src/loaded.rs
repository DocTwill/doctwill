//! A document that may stand before the digest of its file, which takes as long as the file is large.
use doctwill::{Digest, Document};
use std::{
    ops::Deref,
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
};

/// Whoever looks at more than the text waits for the digest.
pub(crate) struct Loaded {
    early: Mutex<Option<(Document, Digest)>>,
    whole: OnceLock<Document>,
}

impl Loaded {
    pub fn new(doc: Document, digest: Option<Digest>) -> Self {
        let Some(digest) = digest else {
            return doc.into();
        };
        Self {
            early: Mutex::new(Some((doc, digest))),
            whole: OnceLock::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<(Document, Digest)>> {
        self.early.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// For what does not show the digest.
    pub fn early<T>(&self, look: impl FnOnce(&Document) -> T) -> T {
        if self.whole.get().is_none()
            && let Some((doc, _)) = &*self.lock()
        {
            return look(doc);
        }
        look(self)
    }
}

impl From<Document> for Loaded {
    fn from(doc: Document) -> Self {
        Self {
            early: Mutex::new(None),
            whole: OnceLock::from(doc),
        }
    }
}

impl Deref for Loaded {
    type Target = Document;

    fn deref(&self) -> &Document {
        self.whole.get_or_init(|| {
            let early = self.lock().take();
            let (mut doc, digest) = early.expect("a document is there from the start");
            doc.metadata.sha256 = digest.finish();
            doc
        })
    }
}
