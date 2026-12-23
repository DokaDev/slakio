//! Copies of a text SQLite left behind while it was still kept. As rows move from one page of the
//! database to another, the page they left keeps their old bytes in its unallocated space, between
//! its list of cells and the cells; `secure_delete` writes zeros over the row deleted, not over
//! such a copy. About one message in a thousand has one. So once a text went, the unallocated
//! space of every page is looked through for it: mostly it is all zeros, and passed over.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// The bytes a piece of a text is looked for by; a shorter text is looked for whole, after its
/// author's id (which stands right before it in a row).
const PIECE: usize = 24;

/// The bytes read at once (a whole number of pages: the largest page is this large).
const READ: usize = 1 << 16;

/// What the texts that went are looked for by.
#[derive(Debug, Default)]
pub(crate) struct Went {
    pieces: HashSet<Vec<u8>>,
    /// The texts shorter than a piece, after their authors' ids.
    short: HashSet<Vec<u8>>,
    /// There were more: a copy of one is taken to be left.
    more: bool,
}

impl Went {
    /// The most pieces, and the most short texts, kept.
    const MAX: usize = 8192;

    pub(crate) fn is_empty(&self) -> bool {
        self.pieces.is_empty() && self.short.is_empty()
    }

    /// `text` by `user` is no longer kept.
    pub(crate) fn add(&mut self, user: &str, text: &str) {
        if self.pieces.len() >= Self::MAX || self.short.len() >= Self::MAX {
            self.more = true;
        } else if text.len() >= PIECE {
            self.pieces.extend(text.as_bytes().chunks_exact(PIECE).map(<[u8]>::to_vec));
        } else if !text.is_empty() {
            self.short.insert([user, text].concat().into_bytes());
        }
    }

    /// Some of them is in the unallocated space of a page of `database` (the write-ahead log put
    /// into it).
    pub(crate) fn left_in(&self, mut database: &File) -> std::io::Result<bool> {
        if self.more {
            return Ok(true);
        }
        database.seek(SeekFrom::Start(0))?;
        let mut head = [0; 100];
        database.read_exact(&mut head)?;
        // 1 stands for the one size that does not fit.
        let size = match u16::from_be_bytes([head[16], head[17]]) {
            1 => READ,
            n => usize::from(n),
        };
        if size < 512 || !READ.is_multiple_of(size) {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        database.seek(SeekFrom::Start(0))?;
        let mut buf = vec![0; READ];
        let mut first = true;
        loop {
            let mut n = 0;
            while n < READ {
                match database.read(&mut buf[n..])? {
                    0 => break,
                    more => n += more,
                }
            }
            for page in buf[..n].chunks_exact(size) {
                let free = unallocated(page, if std::mem::take(&mut first) { head.len() } else { 0 });
                if free.iter().any(|b| *b != 0) && self.any_in(free) {
                    return Ok(true);
                }
            }
            if n < READ {
                return Ok(false);
            }
        }
    }

    fn any_in(&self, bytes: &[u8]) -> bool {
        bytes.windows(PIECE).any(|w| self.pieces.contains(w))
            || self.short.iter().any(|s| bytes.windows(s.len()).any(|w| w == s))
    }
}

/// The space of `page` between its list of cells and its cells, when it is a leaf of a table (the
/// pages texts are in); its header starts at `at`.
fn unallocated(page: &[u8], at: usize) -> &[u8] {
    const LEAF: u8 = 13;
    let number = |i: usize| usize::from(u16::from_be_bytes([page[at + i], page[at + i + 1]]));
    if page[at] != LEAF {
        return &[];
    }
    // 0 stands for 65536.
    let cells = if number(5) == 0 { page.len() } else { number(5) };
    page.get(at + 8 + 2 * number(3)..cells).unwrap_or_default()
}
