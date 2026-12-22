//! The notice in the status line, fitted to the room it has: one about a workspace keeps its
//! name, a host that opens its end, and one about a file its name's extension; a download's
//! line drops the name before how much has come and the key that stops it; a reaction applied
//! cuts its emoji's name before the key that undoes it; one about someone picked keeps their name
//! and drops the key that takes them out.

use crate::app::App;
use crate::app::status::NOTICE_MAX;
use crate::opener::host_tail;
use crate::text::{clip, clip_name, width};
use slakio_core::i18n::{Label, Msg};

/// The most of a workspace's name the hints make room for in a notice about it.
const NOTICE_NAME: usize = 24;

/// The least of a workspace's name a notice about it keeps, however short the line.
const NOTICE_NAME_KEPT: usize = 8;

/// The least of an emoji's name the words that a reaction was applied keep.
const EMOJI_KEPT: usize = 4;

/// The name of the workspace notice `msg` is about.
pub(super) fn named(msg: &Msg) -> Option<&str> {
    match msg {
        Msg::FailWorkspace { workspace, .. } | Msg::FailWorkspaceAuth { workspace } => Some(workspace),
        _ => None,
    }
}

/// Notice `msg` about a workspace, with `name` for the workspace's.
fn renamed(msg: &Msg, name: String) -> Msg {
    match msg {
        Msg::FailWorkspace { why, .. } => Msg::FailWorkspace { workspace: name, why: why.clone() },
        Msg::FailWorkspaceAuth { .. } => Msg::FailWorkspaceAuth { workspace: name },
        other => other.clone(),
    }
}

/// The room the hints make for notice `msg`: [`NOTICE_MAX`], or more for one about a workspace,
/// so its whole reason fits beside its name cut to [`NOTICE_NAME`] cells. One about someone
/// picked says how to take them out, which nothing else does, before the place is whole (the pane
/// says it too): wherever it fits in `beside`, the cells the place cut to its least leaves.
pub(super) fn notice_max(app: &App, msg: &Msg, beside: usize) -> usize {
    if let Msg::OpenOpening { host } = msg {
        return width(&app.i18n.msg(&Msg::OpenOpening { host: host_tail(host, app.host_room()) }));
    }
    if let Msg::MentionPicked { name } | Msg::MentionPickedOnce { name } = msg {
        let whole = width(&app.i18n.msg(msg));
        let only = || width(&app.i18n.msg(&Msg::MentionPickedOnly { name: name.clone() }));
        return if whole <= beside { whole } else { only() }.min(NOTICE_MAX + NOTICE_NAME);
    }
    // A file saved: its name and its folder, as far as a workspace's notice goes; so is a
    // theme file that is not used, with why.
    if matches!(filed(msg), Some((_, Some(_)))) || matches!(msg, Msg::ThemeNotUsed { .. }) {
        return NOTICE_MAX.max(width(&app.i18n.msg(msg)).min(NOTICE_MAX + NOTICE_NAME));
    }
    let Some(name) = named(msg) else { return NOTICE_MAX };
    NOTICE_MAX.max(width(&app.i18n.msg(&renamed(msg, clip(name, NOTICE_NAME)))))
}

/// Notice `msg` in `room` cells. One about a workspace always names it: its name is cut with
/// `…` (never under [`NOTICE_NAME_KEPT`] cells) before the words after it lose their end.
pub(super) fn fit_notice(app: &App, msg: &Msg, room: usize) -> String {
    let whole = app.i18n.msg(msg).to_string();
    match msg {
        _ if width(&whole) <= room => return whole,
        Msg::JumpDateQuiet { .. } => return clip(&app.i18n.label(Label::JumpDateQuietShort).to_string(), room),
        // Whom a pick mentions, their handle too, before how to take them out.
        Msg::MentionPicked { name } | Msg::MentionPickedOnce { name } => {
            return clip(&app.i18n.msg(&Msg::MentionPickedOnly { name: name.clone() }).to_string(), room);
        }
        _ => {}
    }
    if let Msg::Label(l) = msg
        && let Some(short) = shorter(*l)
    {
        return clip(&app.i18n.label(short).to_string(), room);
    }
    // A host that opens is cut from its start, to the cells free.
    if let Msg::OpenOpening { host } = msg {
        let around = width(&whole).saturating_sub(width(host));
        return clip(&app.i18n.msg(&Msg::OpenOpening { host: host_tail(host, room.saturating_sub(around)) }), room);
    }
    // A reaction applied keeps the key that undoes it: its emoji's name is cut first.
    if let Msg::ReactSent { emoji } | Msg::ReactRemoved { emoji } = msg {
        let around = width(&whole).saturating_sub(width(emoji));
        let emoji = clip(emoji, room.saturating_sub(around).max(EMOJI_KEPT.min(width(emoji))));
        let cut =
            if matches!(msg, Msg::ReactSent { .. }) { Msg::ReactSent { emoji } } else { Msg::ReactRemoved { emoji } };
        return clip(&app.i18n.msg(&cut), room);
    }
    if let Some(fit) = fit_file(app, msg, room) {
        return fit;
    }
    let Some(name) = named(msg) else { return clip(&whole, room) };
    let around = width(&whole).saturating_sub(width(name));
    let kept = room.saturating_sub(around).max(NOTICE_NAME_KEPT.min(width(name)));
    clip(&app.i18n.msg(&renamed(msg, clip(name, kept))), room)
}

/// What is left of notice `label` where it does not fit whole: what to do now.
fn shorter(label: Label) -> Option<Label> {
    Some(match label {
        Label::MentionNoOne | Label::MentionNoOneHeld | Label::MentionHeld => Label::MentionWaitShort,
        Label::MentionNoOneTap | Label::MentionTapSend | Label::MentionTapPick => Label::MentionTapShort,
        Label::MentionNoOneClick => Label::MentionClickShort,
        Label::MentionChoose => Label::MentionChooseShort,
        _ => return None,
    })
}

/// The least of a file's name a notice about it keeps before its folder is cut (or a download's
/// line drops the name).
const FILE_NAME_KEPT: usize = 10;

/// The least of a folder's end a notice about a file saved keeps.
const FOLDER_KEPT: usize = 8;

/// The name of the file notice `msg` is about, and the folder it was saved in when it says so.
fn filed(msg: &Msg) -> Option<(&str, Option<&str>)> {
    match msg {
        Msg::FileWaiting { name, .. }
        | Msg::FileDownloading { name, .. }
        | Msg::FileProgress { name, .. }
        | Msg::FileAlready { name }
        | Msg::FileCancelled { name } => Some((name, None)),
        Msg::FileSaved { name, folder }
        | Msg::FileSavedOnly { name, folder }
        | Msg::FileSavedUnmarked { name, folder }
        | Msg::FileSavedDemo { name, folder } => Some((name, Some(folder))),
        _ => None,
    }
}

/// Notice `msg` about a file, with `name` (and `folder`) for its own.
fn refiled(msg: &Msg, name: String, folder: String) -> Msg {
    match msg.clone() {
        Msg::FileWaiting { stop, .. } => Msg::FileWaiting { name, stop },
        Msg::FileDownloading { stop, .. } => Msg::FileDownloading { name, stop },
        Msg::FileProgress { percent, stop, .. } => Msg::FileProgress { name, percent, stop },
        Msg::FileAlready { .. } => Msg::FileAlready { name },
        Msg::FileCancelled { .. } => Msg::FileCancelled { name },
        Msg::FileSaved { .. } => Msg::FileSaved { name, folder },
        Msg::FileSavedOnly { .. } => Msg::FileSavedOnly { name, folder },
        Msg::FileSavedUnmarked { .. } => Msg::FileSavedUnmarked { name, folder },
        Msg::FileSavedDemo { .. } => Msg::FileSavedDemo { name, folder },
        other => other,
    }
}

/// A download's line without the name: how much has come, and the key that stops it.
fn nameless(msg: &Msg) -> Option<Msg> {
    Some(match msg.clone() {
        Msg::FileProgress { percent, stop, .. } => Msg::FileProgressShort { percent, stop },
        Msg::FileWaiting { stop, .. } | Msg::FileDownloading { stop, .. } => Msg::FileStopShort { stop },
        Msg::FileDownloadingMany { count, stop } => Msg::FileManyShort { count, stop },
        _ => return None,
    })
}

/// Notice `msg` about a file in `room` cells, `None` when it is not about one: a file saved has
/// its folder cut from its start first (down to [`FOLDER_KEPT`] cells); then the name is cut in
/// its middle (its extension kept) down to [`FILE_NAME_KEPT`] cells; then a download's line
/// drops it (how much has come and the key that stops it stay).
fn fit_file(app: &App, msg: &Msg, room: usize) -> Option<String> {
    let said = |m: &Msg| app.i18n.msg(m).to_string();
    let Some((name, folder)) = filed(msg) else {
        return nameless(msg).map(|m| clip(&said(&m), room));
    };
    let folder = folder.unwrap_or_default();
    let around = width(&said(msg)).saturating_sub(width(folder));
    let folder = host_tail(folder, room.saturating_sub(around).max(FOLDER_KEPT.min(width(folder))));
    let msg = refiled(msg, name.to_string(), folder.clone());
    let around = width(&said(&msg)).saturating_sub(width(name));
    let kept = FILE_NAME_KEPT.min(width(name));
    if room >= around + kept {
        return Some(said(&refiled(&msg, clip_name(name, room - around), folder)));
    }
    if let Some(short) = nameless(&msg) {
        return Some(clip(&said(&short), room));
    }
    Some(clip(&said(&refiled(&msg, clip_name(name, kept), folder)), room))
}
