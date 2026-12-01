//! The id a client gives a message it sends (`client_msg_id`): Slack's own clients put one on
//! every message a person writes, and Slack keeps it with the message, so a message read back
//! can be told to be the one a client sent. Read from Slack only by a strict check
//! ([`ClientMsgId::parse`]): anything else a remote party sent is no id.

use std::fmt;

/// The length of the id's text: a UUID's 32 hex digits and 4 hyphens.
const LEN: usize = 36;

/// Where the hyphens of the id's text are.
const HYPHENS: [usize; 4] = [8, 13, 18, 23];

/// A client's id of a message: a UUID's text, lowercase (`3f2b…-…`), kept as its bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClientMsgId([u8; LEN]);

impl ClientMsgId {
    /// `s` as an id: exactly 36 characters, hyphens at 8, 13, 18 and 23 and lowercase hex
    /// digits elsewhere; anything else is `None`.
    pub fn parse(s: &str) -> Option<Self> {
        let bytes: [u8; LEN] = s.as_bytes().try_into().ok()?;
        let fits = bytes.iter().enumerate().all(|(i, b)| {
            if HYPHENS.contains(&i) { *b == b'-' } else { b.is_ascii_digit() || (b'a'..=b'f').contains(b) }
        });
        fits.then_some(Self(bytes))
    }

    pub fn as_str(&self) -> &str {
        // Only ever ASCII (checked when made).
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

/// Never prints the id: it names one message, and logs and panics must not.
impl fmt::Debug for ClientMsgId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClientMsgId(..)")
    }
}

#[cfg(test)]
mod tests;
