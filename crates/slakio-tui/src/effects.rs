//! The loop's part of the app's effects: what only the binary can do, done in the order the app
//! queued it.

use crate::saving::Saved;
use crate::{Wiring, inapp, pictures};
use slakio_core::fault::ErrorLog;
use slakio_tui::app::{App, Effect};
use slakio_tui::terminal::osc52;
use std::io::{self, Write};
use std::time::Instant;

/// What the loop keeps for the effects that end later: a sign-in being checked, the desktop
/// app's workspaces being read, pictures being decoded.
pub(crate) struct Running<'a> {
    pub(crate) signing_in: &'a mut inapp::Signing,
    pub(crate) scanning: &'a mut Option<inapp::Scan>,
    pub(crate) decodes: &'a pictures::Pictures,
}

/// Does every effect the app queued; whether the screen is to be drawn again.
pub(crate) fn apply(app: &mut App, saved: &mut Saved, wiring: &mut Wiring, running: Running<'_>) -> io::Result<bool> {
    let mut redraw = false;
    for effect in app.take_effects() {
        match effect {
            Effect::Copy(text) => {
                let mut out = io::stdout();
                out.write_all(osc52(&text).as_bytes())?;
                out.flush()?;
            }
            Effect::Record { context, fault } => ErrorLog::new(saved.errors.clone()).record(context, &fault),
            Effect::SignIn(pasted) => inapp::start(running.signing_in, wiring.clone().sign_in_app(pasted)),
            Effect::DesktopPick(t) => inapp::start(running.signing_in, wiring.clone().sign_in_desktop_all(t)),
            Effect::Network(on) => app.net_switched(on, wiring.governor.switch(on), Instant::now()),
            Effect::Reactions(on) => wiring.governor.set_reactions(on),
            Effect::Messages(on) => wiring.governor.set_messages(on),
            Effect::SignInAgain(team) if running.scanning.is_none() => {
                *running.scanning = inapp::offer(app, wiring, team);
            }
            Effect::SignInAgain(_) => {}
            Effect::Save { key, value } => redraw |= saved.save(key, &value, app),
            e @ (Effect::OpenLink(_) | Effect::OpenFile(_)) => saved.outside(e, app),
            Effect::Decode(job) => running.decodes.start(job),
        }
    }
    Ok(redraw)
}
