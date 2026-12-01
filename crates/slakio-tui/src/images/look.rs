//! How a frame looks at a picture: what it is for drawing ([`Images::look`] and its kinds, a
//! frame's share of emoji, a tip's large emoji), noted as wanted when it is not here, and the
//! marks that say what a frame only laid out ([`Images::mark`], [`Images::not_shown`]).

use super::backoff::CDN_BACKOFF;
use super::decode::Shape;
use super::{EmojiShare, Entry, Images, Look, Mark, PHOTO, Why, note};
use slakio_core::diag::Stage;
use slakio_core::images::Source;
use slakio_core::model::WorkspaceId;

impl Images {
    /// What `source` (of workspace `ws`) is for drawing, as a preview or in the comfortable
    /// layout's photo slot ([`Images::look_as`]).
    pub fn look(&self, ws: &WorkspaceId, source: &Source) -> Look {
        let shape = match source {
            Source::Thumb(_) => Shape::Preview,
            Source::Avatar(_) => PHOTO,
            Source::Emoji(_) => Shape::Emoji,
        };
        self.look_as(ws, source, shape)
    }

    /// What `source` (of workspace `ws`) is for drawing as `shape`; noted as wanted when it is
    /// not here.
    pub fn look_as(&self, ws: &WorkspaceId, source: &Source, shape: Shape) -> Look {
        if !self.on {
            return Look::Pending;
        }
        let key = (source.clone(), shape);
        self.drawn.borrow_mut().push((key.clone(), true));
        match self.entries.get(&key) {
            Some(Entry::Ready { id, cols, rows, .. }) => {
                note::once(&self.diag, &key, Stage::Drawn, "ok", &[]);
                Look::Ready { id: *id, cols: *cols, rows: *rows }
            }
            Some(Entry::Failed { why, again }) => {
                let why = *why;
                if again.is_some() {
                    self.wanted.borrow_mut().push((ws.clone(), key, true));
                }
                Look::Failed(why)
            }
            Some(Entry::Asked(_) | Entry::Decoding(_) | Entry::Looking(_)) => Look::Pending,
            Some(Entry::Parked { .. }) | None => {
                self.wanted.borrow_mut().push((ws.clone(), key, true));
                Look::Pending
            }
        }
    }

    /// [`Images::look_emoji_in_share`], past the share [`Look::Pending`] too.
    pub fn look_emoji(&self, ws: &WorkspaceId, address: &str) -> Look {
        self.look_emoji_in_share(ws, address).unwrap_or(Look::Pending)
    }

    /// What the emoji picture at `address` (of workspace `ws`) is for drawing in two cells
    /// ([`Images::look_as`]); past [`Images::emoji_share`] distinct ones in a frame, not looked
    /// at (`None`: a small box stands in for it). One refused for a while, to be asked again, is
    /// [`Look::Pending`]: its box stays, until it keeps failing. A frame lays a message out once, so its width
    /// and its drawing agree. A message only laid out gives its part of the share back
    /// ([`Images::not_shown`]).
    pub fn look_emoji_in_share(&self, ws: &WorkspaceId, address: &str) -> Option<Look> {
        if !self.on {
            return Some(Look::Pending);
        }
        let key = (Source::Emoji(address.to_string()), Shape::Emoji);
        {
            let mut share = self.emoji_frame.borrow_mut();
            let EmojiShare { live, looks } = &mut *share;
            let most = self.emoji_share();
            if !live.contains_key(&key) && live.len() >= most {
                if self.diag.on() {
                    note::once(&self.diag, &key, Stage::Skipped, "share", &[("share", most.to_string())]);
                }
                self.share_wake.over.set(true);
                return None;
            }
            *live.entry(key.clone()).or_default() += 1;
            looks.push((key.clone(), true));
        }
        let look = self.look_as(ws, &key.0, key.1);
        // Refused for a while (the budget, a busy backend, the network): asked again soon, the
        // box stands in until then, so the row keeps its width. A final failure is text, and so
        // is one that keeps failing: from its third failure in a row, or told to wait over a
        // minute (`backoff::LONG_WAIT`), and while it is asked again after that (no flicker).
        let lasting = self.tries.get(&key).is_some_and(|(t, _, long)| *long || usize::from(*t) >= CDN_BACKOFF.len());
        match self.entries.get(&key) {
            Some(Entry::Failed { again: Some(_), .. }) => Some(if lasting { look } else { Look::Pending }),
            Some(Entry::Asked(_) | Entry::Decoding(_) | Entry::Looking(_)) if lasting => {
                Some(Look::Failed(Why::NotLoaded))
            }
            _ => Some(look),
        }
    }

    /// What the emoji picture at `address` (of workspace `ws`) is for drawing large in a tip
    /// ([`Shape::BigEmoji`]): only once its two cells are in the terminal, and then made from the
    /// bytes kept on disk, never fetched again ([`Images::ask`] asks no network for it). Not
    /// there (no cache, not kept, not read yet): [`Look::Pending`], and the tip is text.
    pub fn look_big_emoji(&self, ws: &WorkspaceId, address: &str) -> Look {
        let source = Source::Emoji(address.to_string());
        if !self.on || !matches!(self.entries.get(&(source.clone(), Shape::Emoji)), Some(Entry::Ready { .. })) {
            return Look::Pending;
        }
        self.look_as(ws, &source, Shape::BigEmoji)
    }

    /// The picture id of the emoji at `address` when its two cells are in the terminal already,
    /// counted as on screen; never asked for (`None`: drawn as its name instead).
    pub fn peek_emoji(&self, address: &str) -> Option<u32> {
        let key = (Source::Emoji(address.to_string()), Shape::Emoji);
        match self.entries.get(&key).filter(|_| self.on) {
            Some(Entry::Ready { id, cols: 2, rows: 1, .. }) => {
                let id = *id;
                self.drawn.borrow_mut().push((key, true));
                Some(id)
            }
            _ => None,
        }
    }

    /// Where what frames note stands now: what is noted after it, until a later mark, can be
    /// said to be only laid out ([`Images::not_shown`]).
    pub fn mark(&self) -> Mark {
        let looks = self.emoji_frame.borrow().looks.len();
        (self.wanted.borrow().len(), self.drawn.borrow().len(), self.customs.mark(), looks)
    }

    /// What was noted between `from` and `to` was laid out, not shown (a message measured off
    /// screen): it is neither asked for nor counted as drawn, a workspace's own emoji list it
    /// would want is not asked for because of it, and the emoji it looked at no longer count
    /// toward the frame's [`Images::emoji_share`] (unless what is shown looked at them too).
    pub fn not_shown(&self, from: Mark, to: Mark) {
        self.customs.not_shown(from.2, to.2);
        let mut share = self.emoji_frame.borrow_mut();
        let EmojiShare { live, looks } = &mut *share;
        for (key, counts) in looks.get_mut(from.3..to.3).into_iter().flatten().filter(|l| l.1) {
            *counts = false;
            if let Some(n) = live.get_mut(key) {
                *n -= 1;
                if *n == 0 {
                    live.remove(key);
                }
            }
        }
        for w in self.wanted.borrow_mut().get_mut(from.0..to.0).into_iter().flatten() {
            w.2 = false;
        }
        for d in self.drawn.borrow_mut().get_mut(from.1..to.1).into_iter().flatten() {
            d.1 = false;
        }
    }
}
