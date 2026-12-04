//! The app's frame: what the layout of [`crate::screen`] depends on now, and the layout itself
//! with the composer views it measured, so drawing does not wrap a composer's text twice.

use super::composer::View;
use super::{App, Focus};
use crate::screen::{self, FrameLayout};
use crate::text;
use slakio_core::i18n::Label;
use slakio_core::layout::PaneId;

impl App {
    /// What the layout depends on now besides the size. The list panel makes room for a thread
    /// panel only where one is laid out in that room (not one left out for room, or zoomed out).
    fn shape(&self) -> screen::Shape {
        let mut s = screen::Shape {
            list_hidden: self.shell.list_hidden,
            thread: self.work.has_panel() && !self.work.zoomed(),
            list_focused: matches!(self.focus(), Focus::List | Focus::ViewSwitcher),
            tabs: self.work.tabs().len() > 1,
            wide_list: self.shell.view == super::shell::View::Activity,
        };
        if s.thread {
            let work = screen::areas(self.size, s).work;
            let laid = self.work.layout().map(|t| screen::work_panes(work, t, self.work.active())).unwrap_or_default();
            s.thread = laid.iter().any(|(id, _)| self.work.owner(*id).is_some());
        }
        s
    }

    /// The work area with no thread panel taking the list panel's room: a split measures its
    /// room there, since it may take the panel out of the layout and the list come back.
    pub(super) fn plain_work(&self) -> ratatui::layout::Rect {
        screen::areas(self.size, screen::Shape { thread: false, ..self.shape() }).work
    }

    /// The screen's areas now.
    pub fn areas(&self) -> screen::Areas {
        screen::areas(self.size, self.shape())
    }

    /// The whole frame now: the areas and the panes with their parts, as drawn and clicked.
    pub fn frame(&self) -> FrameLayout {
        self.frame_with_views().0
    }

    /// The frame, and the view of the composer of each pane laid out (wrapped at its width).
    /// The panes go where the work area's layout puts them; on a screen too narrow for two, and
    /// in a zoomed tab, the active pane is the one shown. A thread pane has a close button, and
    /// where a reply may be sent from its composer ([`App::may_send`]), the row under it that
    /// says whether the reply goes to its conversation too (kept while it does:
    /// [`screen::pane_parts`]). A composer whose text may be sent now has a Send button at the
    /// end of its last row, where it leaves the text room enough ([`screen::beside_send`]): the
    /// text wraps short of it.
    pub(crate) fn frame_with_views(&self) -> (FrameLayout, Vec<(PaneId, View)>) {
        let (mut views, mut buttons) = (Vec::new(), Vec::new());
        let button = text::width(&self.i18n.label(Label::ComposerSendButton).to_string());
        let (tree, active) = (self.work.shown_layout(), self.work.active());
        let mut layout = screen::frame(self.size, self.shape(), tree.as_deref(), active, |id, width| {
            let Some(pane) = self.work.pane(id) else { return (1, None) };
            let draft = self.work.draft(pane);
            let sends = !draft.text().trim().is_empty() && self.may_send(&pane.target).is_ok();
            let beside = sends.then(|| screen::beside_send(width, button)).flatten();
            let view = draft.view(beside.unwrap_or(width));
            let lines = view.lines.len();
            views.push((id, view));
            if beside.is_some() {
                buttons.push(id);
            }
            let row = pane.is_thread() && self.may_send(&pane.target).is_ok();
            (lines, row.then(|| self.work.drafts.also_channel(&pane.target)))
        });
        for p in &mut layout.panes {
            if self.work.pane(p.id).is_some_and(|pane| pane.is_thread()) {
                p.close = screen::close_button(p.rect);
            }
            if buttons.contains(&p.id) && p.parts.divider.is_some() {
                p.parts.send = screen::send_button(p.parts.input, button as u16);
            }
        }
        (layout, views)
    }
}
