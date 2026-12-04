//! The rows of the messages sent from here, under a pane's messages ([`App::echo_rows`]), and
//! their selection: `j` past the newest message selects the first, `k` from the first goes back
//! to the newest message, `Esc` lets go, a click selects one. One selection at a time: a row
//! counts only while no message is selected, and the input that selected it acts on nothing
//! there ([`App::echo_guard`]).

use super::echo::{Echo, EchoState};
use crate::app::App;
use crate::app::dialog::SEND_GUARD;
use crate::app::pane::Pane;
use slakio_core::layout::PaneId;
use slakio_core::model::ClientMsgId;
use std::time::Instant;

impl App {
    /// The rows under `pane`'s messages: the messages sent to what it shows, in send order, but
    /// those sent whose copy its messages hold already (they show there).
    pub fn echo_rows<'a>(&'a self, pane: &'a Pane) -> impl Iterator<Item = &'a Echo> + 'a {
        let tl = self.work.timeline(pane);
        self.sending.echoes.of(&pane.target).filter(move |e| match e.state {
            EchoState::Sent { ts, .. } => tl.position(ts).is_none(),
            _ => true,
        })
    }

    /// The row selected in the active pane, if a row is: the pane, and its message.
    pub(crate) fn echo_selected(&self) -> Option<(PaneId, &Echo)> {
        let id = self.work.active()?;
        let p = self.work.pane(id)?;
        let client = p.echo.filter(|_| p.selected.is_none())?;
        Some((id, self.echo_rows(p).find(|e| e.client == client)?))
    }

    /// `j` (`by` 1) or `k` (-1) in the active pane: among its messages, and past the newest one
    /// among the rows ([`App::step_echo`]).
    pub(in crate::app) fn step_messages(&mut self, by: isize) {
        if !self.step_echo(by) {
            self.work.step(by);
        }
    }

    /// `j` (`by` 1) or `k` (-1) where it moves among the rows: from the newest message onto the
    /// first, from one row to the next, from the first back to the newest message. `false` where
    /// it is the messages' own move.
    fn step_echo(&mut self, by: isize) -> bool {
        let Some(p) = self.work.focused().filter(|p| p.visual.is_none()) else { return false };
        let rows: Vec<ClientMsgId> = self.echo_rows(p).map(|e| e.client).collect();
        let tl = self.work.timeline(p);
        let last = tl.items.len().checked_sub(1);
        let at = p.echo.filter(|_| p.selected.is_none()).and_then(|c| rows.iter().position(|r| *r == c));
        let on_newest = p.selected.map_or(last.is_none(), |_| p.selected_index(tl) == last);
        let to = match at {
            Some(k) if by > 0 => Some(rows[(k + 1).min(rows.len() - 1)]),
            Some(k) if k > 0 => Some(rows[k - 1]),
            // Up from the first: the newest message, if there is one.
            Some(_) => last.is_none().then_some(rows[0]),
            None if by > 0 && on_newest && !rows.is_empty() => Some(rows[0]),
            None => return false,
        };
        let burst = self.burst.id;
        self.work.with_pane(|p, tl| match to {
            Some(c) => select(p, c, burst),
            None => {
                p.echo = None;
                p.select_newest(tl);
            }
        });
        true
    }

    /// Select the row of message `client` in pane `pane` (a click on it).
    pub(in crate::app) fn select_echo(&mut self, pane: PaneId, client: ClientMsgId) {
        let burst = self.burst.id;
        if let Some(p) = self.work.pane(pane).filter(|_| self.work.active() == Some(pane))
            && self.echo_rows(p).any(|e| e.client == client)
        {
            self.work.with_pane(|p, _| select(p, client, burst));
        }
    }

    /// A key at `now` may act on row `e` of pane `p`: not one of the input that selected it, nor
    /// of pasted text, nor one a syllable stands for after the first (its `m` and the key after
    /// it come from two key events), nor one after an `m` that came so (U+C73C then U+B098 give
    /// `d m` and `s k`: two key events, but the `m` came with the `d`), nor within
    /// [`SEND_GUARD`] of the row's last change.
    pub(in crate::app) fn echo_guard(&self, p: &Pane, e: &Echo, now: Instant) -> bool {
        let b = &self.burst;
        b.id != p.echo_burst && !b.paste && !b.same_key && !b.run_inside && now >= e.changed + SEND_GUARD
    }
}

/// `p` selects the row of message `client`, by input `burst` (unless it was selected already).
fn select(p: &mut Pane, client: ClientMsgId, burst: u64) {
    if p.echo != Some(client) || p.selected.is_some() {
        p.echo_burst = burst;
    }
    (p.echo, p.selected, p.visual) = (Some(client), None, None);
    p.follow();
}
