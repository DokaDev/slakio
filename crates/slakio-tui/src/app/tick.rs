//! When the screen changes by itself: the loop sleeps until [`App::deadline`] and then calls
//! [`App::on_tick`].

use super::App;
use std::time::Instant;

impl App {
    /// When the screen changes next by itself, if ever (the loop sleeps until then): a notice
    /// goes away, the which-key popup shows, a tip shows, a moving picture's next frame is due,
    /// a failed list of user groups may be asked again, the read that tells about a message sent
    /// or deleted is due, or whom an `Enter` picks has been shown long enough.
    pub fn deadline(&self) -> Option<Instant> {
        let guide = self.guide.at.filter(|_| !self.guide.shown && !self.keys.pending().is_empty());
        let pictures = self.images.retry_at();
        let soon = [
            self.status.deadline(),
            guide,
            self.work.deadline(),
            self.search_deadline(),
            self.activity_deadline(),
            pictures,
            self.model.groups.retry_at(),
            self.images.frame_at(),
            self.tip_deadline(),
            self.undo_deadline(),
            self.mention_due(),
            self.sending.echoes.due(),
            self.deletion_due(),
        ];
        soon.into_iter().flatten().min()
    }

    /// The deadline passed. `true` when the screen changed.
    pub fn on_tick(&mut self, now: Instant) -> bool {
        let mut changed = self.status.expire(now) | self.work.deadline().is_some_and(|at| at <= now);
        changed |= self.work.expire_flash(now);
        changed |= self.search_tick(now);
        changed |= self.activity_tick(now);
        changed |= self.images.woke(now);
        changed |= self.model.groups.woke(now);
        changed |= self.images.advance(now);
        changed |= self.tip_tick(now);
        changed |= self.undo_tick(now);
        changed |= self.mention_tick(now);
        changed |= self.rechecks_due(now);
        changed |= self.deletions_due(now);
        if let Some(at) = self.guide.at
            && !self.guide.shown
            && now >= at
        {
            self.guide.shown = true;
            changed |= !self.keys.pending().is_empty();
        }
        changed
    }
}
