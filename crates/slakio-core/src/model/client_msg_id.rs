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

    /// A new id for a message about to be sent: a random UUID (version 4), lowercase.
    pub fn random() -> Self {
        use std::hash::{BuildHasher, Hasher};
        let mut bytes = [0u8; 16];
        for (n, half) in bytes.chunks_mut(8).enumerate() {
            // The standard library's per-process random hash keys, fresh for each half.
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(n);
            half.copy_from_slice(&h.finish().to_le_bytes());
        }
        Self::from_bytes(bytes)
    }

    /// The id of `bytes` as a version 4 UUID: its version and variant bits set, the rest kept.
    pub fn from_bytes(mut bytes: [u8; 16]) -> Self {
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut text = [b'-'; LEN];
        let mut at = 0;
        for b in bytes {
            if HYPHENS.contains(&at) {
                at += 1;
            }
            text[at] = HEX[usize::from(b >> 4)];
            text[at + 1] = HEX[usize::from(b & 0x0f)];
            at += 2;
        }
        Self(text)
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
