//! What the names in a form stand for, kept from one of its places to the next.
//!
//! A page can draw a form a hundred thousand times (ISO 32000-1, 8.10), and the
//! form can name thousands of fonts and other forms. They are the same at each
//! place, so a reader looks them up once.
use crate::object::{Object, ObjectRef};
use std::collections::HashMap;

/// How many forms are kept. A page draws few that name much.
const KEPT: usize = 1 << 10;

/// Where the resources of a form stand: in an object that other forms may
/// share, or in the form itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Shared(ObjectRef),
    Own(ObjectRef),
}

impl Key {
    pub fn of(form: ObjectRef, resources: &Object) -> Self {
        resources
            .as_reference()
            .map_or(Self::Own(form), Self::Shared)
    }
}

#[derive(Debug)]
pub(crate) struct Scopes<T>(HashMap<Key, T>);

impl<T> Default for Scopes<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T> Scopes<T> {
    /// What a reader has kept, to be given back after the form. A form within
    /// the form that shares its resources looks them up again.
    pub fn take(&mut self, key: Key) -> Option<T> {
        self.0.remove(&key)
    }

    pub fn keep(&mut self, key: Key, scope: T) {
        if self.0.len() < KEPT {
            self.0.insert(key, scope);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_with_the_same_resources_share_what_these_name() {
        let [one, other, list] = [7, 8, 9].map(|id| ObjectRef::new(id, 0));
        let shared = Object::Reference(list);
        let own = Object::Dictionary(HashMap::new());
        assert_eq!(Key::of(one, &shared), Key::of(other, &shared));
        assert_ne!(Key::of(one, &own), Key::of(other, &own));
        // A damaged file can name a form as the resources of another one.
        assert_ne!(Key::of(list, &own), Key::of(one, &shared));
        let mut scopes = Scopes::default();
        for id in 0..2 * KEPT as u32 {
            scopes.keep(Key::Own(ObjectRef::new(id, 0)), id);
        }
        assert_eq!(scopes.take(Key::Own(one)), Some(7));
        assert_eq!(scopes.take(Key::Own(one)), None);
        assert!(scopes.0.len() < KEPT);
    }
}
