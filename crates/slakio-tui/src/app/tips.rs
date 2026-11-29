//! Tips: a few words over what the pointer rests on, and the words themselves ([`words`]).

use std::time::Duration;

pub mod words;

/// How long the pointer rests on something before its tip shows (longer than a double click's
/// pause, so a click never flashes one).
pub const TIP_DELAY: Duration = Duration::from_millis(500);
