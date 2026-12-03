//! The keyboard help: every context's keys, made from the key map and the action registry, so
//! it always shows what the keys do now. The context it was opened from and its parents are
//! open first; the others are folded with their number of keys. The commands no key runs
//! (`:avatars`, `:images`, …) are listed under *Everywhere*, their command in place of keys. `/`
//! filters the rows; `Enter` runs the action of a row (or opens a section). The actions that send
//! a reaction or a message are listed only while one may be sent, and the actions on a message
//! sent from here only while messages may be. The composer's section first says how a message
//! is sent and that a sent one cannot be taken back (while none may be sent: that `Enter` keeps
//! the text). An action whose key
//! is a Shift letter a Korean input source cannot type ([`COMMAND_TOO`]) shows its command too.

use super::actions::MESSAGE_ACTIONS;
use super::sending::actions::ECHO_ACTIONS;
use super::{App, Guide};
use crate::action::{self, Action, ComposerAction, HelpAction, PaneAction};
use crate::keymap::hints::key_label;
use crate::keymap::{Ctx, Keymap, keys};
use slakio_core::i18n::{I18n, Label, Msg};
use std::cell::Cell;
use std::collections::HashSet;
use std::time::Instant;

/// The actions whose key is a Shift letter that a Korean input source sends as the jamo of the
/// letter without Shift (`K` arrives as `k`): their command is shown beside their keys.
const COMMAND_TOO: [Action; 1] = [Action::Pane(PaneAction::Reactions)];

/// One row of the help.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A context's header, open or folded, with its number of keys.
    Section { ctx: Ctx, open: bool, count: usize },
    /// An action of a context and every key that runs it there (` / ` between them).
    Entry { ctx: Ctx, action: Action, label: Label, keys: String },
    /// Words at the top of a context's section, with no action: what `Enter` does in a
    /// composer, and that a sent message stays sent. Not one of the section's keys.
    Note { ctx: Ctx, text: String },
}

#[derive(Clone, Debug)]
pub struct Help {
    /// Where the keyboard was when the help opened.
    pub origin: Ctx,
    pub open: HashSet<Ctx>,
    /// The row under the cursor.
    pub cursor: usize,
    /// The first row on screen. Kept by drawing, like the rows the box shows.
    pub top: Cell<usize>,
    pub height: Cell<usize>,
    /// What filters the rows.
    pub filter: String,
    /// The filter is being typed.
    pub typing: bool,
}

impl Help {
    pub fn new(origin: Ctx) -> Self {
        let mut open: HashSet<Ctx> = origin.chain().into_iter().collect();
        open.insert(Ctx::Global);
        Self { origin, open, cursor: 0, top: Cell::new(0), height: Cell::new(10), filter: String::new(), typing: false }
    }

    /// The contexts in the order the help lists them: where it was opened from and its parents,
    /// the global keys, then the others.
    fn order(&self) -> Vec<Ctx> {
        let mut out = self.origin.chain();
        out.push(Ctx::Global);
        let rest: Vec<Ctx> = Ctx::ALL.iter().copied().filter(|c| !out.contains(c)).collect();
        out.extend(rest);
        out
    }

    /// The rows now. With a filter, only the keys whose label or keys contain it (any case),
    /// under their open sections. An action that sends something only when `open` says its kind
    /// of write may be sent now ([`App::write_open`]); the actions on a message sent from here
    /// and the composer's words on sending only while `sending` (a message may be sent now,
    /// [`App::messages_allowed`]), else its words that `Enter` keeps the text.
    pub fn rows(&self, km: &Keymap, i18n: &I18n, open: &dyn Fn(Action) -> bool, sending: bool) -> Vec<Row> {
        let needle = self.filter.to_lowercase();
        let mut out = Vec::new();
        for ctx in self.order() {
            let mut entries: Vec<Row> = Vec::new();
            for (k, a) in km.bindings(ctx) {
                // An action on a message with a key of its own is listed by it, not by `m` and
                // that key again (the `m` popup lists those).
                if super::actions::m_alias(k) && km.bindings(ctx).any(|(o, b)| b == a && o.len() == 1) {
                    continue;
                }
                let shown = keys::label(k);
                match entries.iter_mut().find(|e| matches!(e, Row::Entry { action, .. } if *action == a)) {
                    Some(Row::Entry { keys, .. }) => {
                        keys.push_str(" / ");
                        keys.push_str(&shown);
                    }
                    _ => entries.push(Row::Entry { ctx, action: a, label: action::spec(a).label, keys: shown }),
                }
            }
            for e in &mut entries {
                if let Row::Entry { action, keys, .. } = e
                    && COMMAND_TOO.contains(action)
                    && let Some(command) = action::spec(*action).commands.first()
                {
                    keys.push_str(&format!(" / :{command}"));
                }
            }
            if ctx == Ctx::Root {
                entries.extend(commands_only(km));
            }
            entries.retain(
                |e| !matches!(e, Row::Entry { action, .. } if !open(*action) || (!sending && echo_only(*action))),
            );
            let mut entries = [notes(ctx, km, i18n, sending), entries].concat();
            if !needle.is_empty() {
                entries.retain(|e| match e {
                    Row::Entry { label, keys, .. } => {
                        i18n.label(*label).to_lowercase().contains(&needle) || keys.to_lowercase().contains(&needle)
                    }
                    Row::Note { text, .. } => text.to_lowercase().contains(&needle),
                    Row::Section { .. } => false,
                });
            }
            if entries.is_empty() {
                continue;
            }
            let open = !needle.is_empty() || self.open.contains(&ctx);
            let count = entries.iter().filter(|e| matches!(e, Row::Entry { .. })).count();
            out.push(Row::Section { ctx, open, count });
            if open {
                out.extend(entries);
            }
        }
        out
    }

    /// Move the cursor by `by` rows within `n` rows.
    pub fn step(&mut self, by: isize, n: usize) {
        self.cursor = self.cursor.saturating_add_signed(by).min(n.saturating_sub(1));
    }

    /// Open (`true`) or fold the section of the row under the cursor; the cursor goes to its
    /// header.
    pub fn set_open(&mut self, rows: &[Row], open: bool) {
        let at = self.cursor.min(rows.len().saturating_sub(1));
        let Some(header) =
            rows[..=at.min(rows.len().saturating_sub(1))].iter().rposition(|r| matches!(r, Row::Section { .. }))
        else {
            return;
        };
        if let Row::Section { ctx, .. } = rows[header] {
            if open {
                self.open.insert(ctx);
            } else {
                self.open.remove(&ctx);
                self.cursor = header;
            }
        }
    }
}

/// What the composer's section says before its keys: while a message may be sent (`sending`),
/// how (`Enter`; the newline key that works in this terminal, never one that needs a keyboard
/// protocol it may not speak; a paste never sends) and that a sent one cannot be taken back;
/// else that `Enter` keeps the text. Nothing in other sections.
fn notes(ctx: Ctx, km: &Keymap, i18n: &I18n, sending: bool) -> Vec<Row> {
    if ctx != Ctx::ComposerInsert {
        return Vec::new();
    }
    let texts = if sending {
        let newline = key_label(km, Action::Composer(ComposerAction::Newline), ctx).unwrap_or_default();
        vec![i18n.msg(&Msg::HelpSendKeys { newline }).to_string(), i18n.label(Label::HelpSendFinal).to_string()]
    } else {
        vec![i18n.label(Label::ComposerSendingOff).to_string()]
    };
    texts.into_iter().map(|text| Row::Note { ctx, text }).collect()
}

/// An action only the row of a message sent from here offers (send again, edit, discard, check
/// again): one of [`ECHO_ACTIONS`] that no message offers.
fn echo_only(a: Action) -> bool {
    ECHO_ACTIONS.iter().any(|m| m.action == a) && !MESSAGE_ACTIONS.iter().any(|m| m.action == a)
}

/// The rows of the actions no key runs, only their command (`:avatars`), in the registry's order.
fn commands_only(km: &Keymap) -> impl Iterator<Item = Row> + '_ {
    action::REGISTRY
        .iter()
        .filter(move |s| !s.commands.is_empty() && !km.all().iter().any(|b| b.action == s.action))
        .map(|s| Row::Entry { ctx: Ctx::Root, action: s.action, label: s.label, keys: format!(":{}", s.commands[0]) })
}

/// The help's actions, routed here by [`App`].
impl App {
    /// Open the keyboard help for context `ctx`.
    pub(super) fn open_help(&mut self, ctx: Ctx) {
        self.keys.clear();
        self.guide = Guide::default();
        self.help = Some(Help::new(ctx));
    }

    pub(super) fn help(&mut self, a: HelpAction, now: Instant) {
        if a == HelpAction::Open {
            if self.dialog.is_some() || self.prefs.screen.is_some() {
                return;
            }
            match self.help {
                Some(_) => self.help = None,
                None => self.open_help(self.screen_context()),
            }
            return;
        }
        let Some(mut h) = self.help.take() else { return };
        let rows = h.rows(&self.keymap, &self.i18n, &|a| self.write_open(a), self.messages_allowed());
        let page = h.height.get().max(1) as isize;
        match a {
            HelpAction::Open | HelpAction::Close => return,
            HelpAction::Next => h.step(1, rows.len()),
            HelpAction::Prev => h.step(-1, rows.len()),
            HelpAction::PageDown => h.step(page, rows.len()),
            HelpAction::PageUp => h.step(-page, rows.len()),
            HelpAction::First => h.cursor = 0,
            HelpAction::Last => h.cursor = rows.len().saturating_sub(1),
            HelpAction::Expand => h.set_open(&rows, true),
            HelpAction::Collapse => h.set_open(&rows, false),
            HelpAction::Search => {
                h.typing = true;
                h.cursor = 0;
            }
            HelpAction::SearchDone => h.typing = false,
            HelpAction::SearchCancel => {
                h.typing = false;
                h.filter.clear();
                h.cursor = 0;
            }
            HelpAction::Run => match rows.get(h.cursor) {
                Some(Row::Section { open, .. }) => h.set_open(&rows, !open),
                Some(Row::Entry { action, .. }) => {
                    // The help closes, then the key's action runs where the keyboard was.
                    let action = *action;
                    if !matches!(action, Action::Help(_) | Action::Dialog(_)) {
                        self.dispatch(action, now);
                    }
                    return;
                }
                Some(Row::Note { .. }) | None => {}
            },
        }
        self.help = Some(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::{AppAction, ShellAction};
    use slakio_core::i18n::Lang;

    #[test]
    fn the_help_opens_where_the_keyboard_is_and_folds_the_rest() {
        let km = Keymap::default();
        let i18n = I18n::new(Lang::En);
        let h = Help::new(Ctx::List);
        let rows = h.rows(&km, &i18n, &|_| true, true);
        assert_eq!(rows[0], Row::Section { ctx: Ctx::List, open: true, count: rows_of(&rows, Ctx::List) });
        let next = rows
            .iter()
            .find(|r| matches!(r, Row::Entry { action: Action::Shell(ShellAction::ListNext), .. }))
            .expect("the list's keys");
        assert!(matches!(next, Row::Entry { keys, .. } if keys == "j / Down"), "{next:?}");
        assert!(
            rows.iter().any(|r| matches!(r, Row::Section { ctx: Ctx::ViewSwitcher, open: false, count } if *count > 0))
        );
        let quit = rows.iter().any(|r| matches!(r, Row::Entry { action: Action::App(AppAction::Quit), .. }));
        assert!(quit, "the global keys are open too");
    }

    fn rows_of(rows: &[Row], ctx: Ctx) -> usize {
        rows.iter().filter(|r| matches!(r, Row::Entry { ctx: c, .. } if *c == ctx)).count()
    }

    #[test]
    fn a_filter_keeps_the_matching_keys_of_every_context() {
        let km = Keymap::default();
        let i18n = I18n::new(Lang::En);
        let mut h = Help::new(Ctx::List);
        h.filter = "HELP".into();
        let rows = h.rows(&km, &i18n, &|_| true, true);
        assert!(rows.iter().all(|r| match r {
            Row::Entry { label, keys, .. } =>
                i18n.label(*label).to_lowercase().contains("help") || keys.contains("help"),
            Row::Note { text, .. } => text.to_lowercase().contains("help"),
            Row::Section { open, .. } => *open,
        }));
        assert!(rows.iter().any(|r| matches!(r, Row::Entry { action: Action::Help(HelpAction::Open), .. })));
        h.filter = "no such key".into();
        assert!(h.rows(&km, &i18n, &|_| true, true).is_empty());
    }

    #[test]
    fn sections_open_and_fold() {
        let km = Keymap::default();
        let i18n = I18n::new(Lang::En);
        let mut h = Help::new(Ctx::List);
        let rows = h.rows(&km, &i18n, &|_| true, true);
        h.cursor = 2;
        h.set_open(&rows, false);
        assert_eq!(h.cursor, 0, "the cursor goes to the header");
        let folded = h.rows(&km, &i18n, &|_| true, true);
        assert!(matches!(folded[0], Row::Section { open: false, .. }));
        h.set_open(&folded, true);
        assert_eq!(h.rows(&km, &i18n, &|_| true, true), rows);
    }
}
