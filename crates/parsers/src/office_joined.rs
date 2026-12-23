//! A package in two pieces that read as one: the file as it came, and behind it what was added.
//!
//! Inflated and changed parts stand behind the file, with a new directory that finds them there, see
//! [`super::held`]. They are small, and the file can be large, mostly for its pictures. In one buffer
//! every addition moved the whole file to a new place. Here it stays where it is.
use bytes::Bytes;
use std::{
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    ops::Range,
};
use zip::ZipArchive;

/// Both pieces, and how far they are read.
#[derive(Clone, Copy, Default)]
pub(crate) struct Joined<B> {
    pub file: B,
    pub more: B,
    at: u64,
}

/// A package that a pass looks at.
pub(crate) type View<'a> = Joined<&'a [u8]>;
/// The entries of such a package.
pub(crate) type Zip<'a> = ZipArchive<View<'a>>;

impl From<Bytes> for Joined<Bytes> {
    fn from(file: Bytes) -> Self {
        Self::new(file, Bytes::new())
    }
}

impl From<Vec<u8>> for Joined<Bytes> {
    fn from(file: Vec<u8>) -> Self {
        Bytes::from(file).into()
    }
}

impl<'a> From<&'a [u8]> for View<'a> {
    fn from(file: &'a [u8]) -> Self {
        Self::new(file, &[])
    }
}

impl<B: AsRef<[u8]>> Joined<B> {
    pub fn new(file: B, more: B) -> Self {
        Self { file, more, at: 0 }
    }

    pub fn len(&self) -> usize {
        self.file.as_ref().len() + self.more.as_ref().len()
    }

    /// The package from its start.
    pub fn view(&self) -> View<'_> {
        View::new(self.file.as_ref(), self.more.as_ref())
    }
}

impl<'a> View<'a> {
    /// What stands from `at` on in the piece that holds this place.
    pub fn rest(self, at: usize) -> Option<&'a [u8]> {
        match at.checked_sub(self.file.len()) {
            Some(at) => self.more.get(at..),
            None => self.file.get(at..),
        }
    }

    /// Bytes that stand together in one of the pieces, as every entry does.
    pub fn get(self, range: Range<usize>) -> Option<&'a [u8]> {
        self.rest(range.start)?.get(..range.len())
    }
}

impl Joined<Bytes> {
    /// [`View::get`] for a reader that keeps them.
    pub fn slice(&self, range: Range<usize>) -> Option<Bytes> {
        let piece = match range.start < self.file.len() {
            true => &self.file,
            false => &self.more,
        };
        let part = self.view().get(range)?;
        Some(piece.slice_ref(part))
    }
}

impl<B: AsRef<[u8]>> Read for Joined<B> {
    fn read(&mut self, room: &mut [u8]) -> io::Result<usize> {
        let at = usize::try_from(self.at).unwrap_or(usize::MAX);
        let rest = self.view().rest(at).unwrap_or_default();
        let count = rest.len().min(room.len());
        room[..count].copy_from_slice(&rest[..count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl<B: AsRef<[u8]>> Seek for Joined<B> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (from, by) = match to {
            SeekFrom::Start(at) => (at, 0),
            SeekFrom::End(by) => (self.len() as u64, by),
            SeekFrom::Current(by) => (self.at, by),
        };
        // In the words of the cursor of the standard library.
        const OUTSIDE: &str = "invalid seek to a negative or overflowing position";
        let outside = || io::Error::new(ErrorKind::InvalidInput, OUTSIDE);
        self.at = from.checked_add_signed(by).ok_or_else(outside)?;
        Ok(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// The two pieces behave as one buffer does, wherever the first one ends.
    #[test]
    fn two_pieces_read_as_one() {
        let words: Vec<u8> = (0..200).collect();
        for cut in [0, 1, 77, 199, 200] {
            let (file, more) = words.split_at(cut);
            let mut joined = Joined::new(file, more);
            let mut whole = Cursor::new(&words[..]);
            assert_eq!(joined.len(), words.len());
            for to in [
                SeekFrom::Start(0),
                SeekFrom::Start(70),
                SeekFrom::Current(9),
                SeekFrom::Current(-60),
                SeekFrom::End(-12),
                SeekFrom::Start(300),
                SeekFrom::Current(-400),
                SeekFrom::End(i64::MAX),
                SeekFrom::End(-201),
                SeekFrom::Start(199),
            ] {
                let place = |at: io::Result<u64>| at.map_err(|e| (e.kind(), e.to_string()));
                assert_eq!(
                    place(joined.seek(to)),
                    place(whole.seek(to)),
                    "{cut} {to:?}"
                );
                let (mut one, mut two) = ([7; 16], [7; 16]);
                let read = |result: io::Result<()>| result.map_err(|e| e.kind());
                assert_eq!(
                    read(joined.read_exact(&mut one)),
                    read(whole.read_exact(&mut two)),
                    "{cut} {to:?}"
                );
                if one != [7; 16] && two != [7; 16] && joined.at <= 200 && whole.position() < 200 {
                    assert_eq!(one, two);
                }
            }
            joined.seek(SeekFrom::Start(3)).unwrap();
            let mut rest = Vec::new();
            joined.read_to_end(&mut rest).unwrap();
            assert_eq!(rest, words[3..]);
        }
    }

    #[test]
    fn bytes_are_found_in_the_piece_that_holds_them() {
        let owned = Joined::new(Bytes::from_static(b"abcdef"), Bytes::from_static(b"ghi"));
        let view = owned.view();
        for (range, found) in [
            (0..6, Some(&b"abcdef"[..])),
            (2..4, Some(b"cd")),
            (6..9, Some(b"ghi")),
            (7..8, Some(b"h")),
            (9..9, Some(b"")),
            // No entry of a package runs from one piece into the other.
            (5..7, None),
            (8..10, None),
            (10..10, None),
        ] {
            assert_eq!(view.get(range.clone()), found);
            assert_eq!(owned.slice(range).as_deref(), found);
        }
        assert_eq!(view.rest(4), Some(&b"ef"[..]));
        // A slice is a hold on the piece, not a copy.
        let kept = owned.slice(1..3).unwrap();
        assert_eq!(kept.as_ptr(), owned.file[1..].as_ptr());
    }
}
