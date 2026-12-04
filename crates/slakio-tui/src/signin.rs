//! Signing in and out where the Slack transport is not needed: the sign-in screen offered at
//! start (the Slack desktop app's workspaces first, else the paste screen) and `slakio logout`
//! (of one workspace, or of all).

use crate::cli::Which;
use crate::words::shown;
use slakio_auth::account;
use slakio_core::fault::{ErrorLog, Fault};
use slakio_core::i18n::{self, Label, Msg};
use slakio_core::paths::Paths;
use slakio_core::secret::{Credentials, SecretStore, StoreKind};
use slakio_tui::app::App;
use slakio_tui::app::signin::Pasted;
use slakio_tui::app::signin::PickerRow;
use std::io::Read;
use std::process::ExitCode;

/// Offer signing in: when the real keychain is in use and nothing failed yet, try the Slack
/// desktop app first and show its workspaces as a picker; otherwise (or when it finds nothing)
/// fall back to the paste screen, with a short reason.
pub(crate) fn offer_sign_in_screen(app: &mut App, desktop_ok: bool, why: Option<Label>) -> Option<slakio_auth::Found> {
    if why.is_some() || !desktop_ok {
        app.offer_sign_in(why);
        return None;
    }
    // At the start, before the terminal is set up (`:login` scans off the loop's thread): the
    // scan reads files only (no keychain, no network).
    show_scan(app, slakio_auth::desktop::scan())
}

/// What the desktop scan found, as the sign-in screen offers it: its workspaces as a picker,
/// else the paste screen with a short reason.
pub(crate) fn show_scan(
    app: &mut App,
    scanned: Result<slakio_auth::Found, slakio_auth::DesktopError>,
) -> Option<slakio_auth::Found> {
    use slakio_auth::DesktopError;
    match scanned {
        Ok(found) => {
            app.offer_desktop(
                found
                    .workspaces()
                    .iter()
                    .map(|w| PickerRow { team: w.team.clone(), name: shown(&w.name), host: shown(&w.host) })
                    .collect(),
            );
            return Some(found);
        }
        Err(DesktopError::NotSupported) => app.offer_sign_in(Some(Label::SigninDesktopUnsupported)),
        Err(e) if e.is_absent() => app.offer_sign_in(Some(Label::SigninDesktopMissing)),
        Err(_) => app.offer_sign_in(Some(Label::SigninDesktopFailed)),
    }
    None
}

/// `slakio logout [<workspace> | --all]`. Signed in to one workspace (or with `--all`): every
/// one is signed out of ([`sign_out_all`]). Signed in to several, the one named is signed out of
/// alone — its credentials, its line of the workspaces file and its part of the cache — and
/// the others stay; with none named it lists them and asks for one (and the exit says failure).
pub(crate) fn sign_out(
    store: &dyn SecretStore,
    path: Option<&std::path::Path>,
    i18n: &i18n::I18n,
    paths: &Paths,
    which: &Which,
) -> ExitCode {
    let errors = || ErrorLog::new(paths.errors_log());
    let accounts = match path.map(account::load).transpose() {
        Ok(a) => a.unwrap_or_default(),
        // Unreadable: which one is meant cannot be told; signing out of all still removes the
        // cache whatever the file says.
        Err(_) if !matches!(which, Which::Named(_)) => return sign_out_all(store, path, i18n, paths),
        Err(fault) => {
            errors().record("logout", &fault);
            eprintln!("{}", i18n.label(Label::LogoutFailed));
            return ExitCode::FAILURE;
        }
    };
    let list = |of: &[&account::Account]| {
        eprintln!("{}", i18n.label(Label::LogoutChoose));
        for a in of {
            eprintln!("{}", i18n.msg(&Msg::LogoutListed { workspace: shown(&a.name), host: shown(&a.host) }));
        }
        ExitCode::FAILURE
    };
    let one = match which {
        Which::All => return sign_out_all(store, path, i18n, paths),
        _ if accounts.len() <= 1 && !matches!(which, Which::Named(_)) => return sign_out_all(store, path, i18n, paths),
        Which::Only => return list(&accounts.iter().collect::<Vec<_>>()),
        Which::Named(q) => match account::named(&accounts, q)[..] {
            [] => {
                eprintln!("{}", i18n.msg(&Msg::LogoutUnknown { workspace: shown(q) }));
                return ExitCode::FAILURE;
            }
            [a] => a.clone(),
            ref several => return list(several),
        },
    };
    if accounts.len() == 1 {
        return sign_out_all(store, path, i18n, paths);
    }
    sign_out_one(store, path, i18n, paths, &one)
}

/// Sign out of `a` alone (others stay signed in): its credentials and line first, then its part
/// of the cache, every picture kept on disk, its "Frequently used" emoji and its first-send
/// flags. Not while a slakio runs and writes the cache: nothing is changed then, and the user is
/// told to quit it first.
fn sign_out_one(
    store: &dyn SecretStore,
    path: Option<&std::path::Path>,
    i18n: &i18n::I18n,
    paths: &Paths,
    a: &account::Account,
) -> ExitCode {
    let errors = || ErrorLog::new(paths.errors_log());
    let Some(path) = path else { return ExitCode::FAILURE };
    // The cache is held as its writer first, and until its part is removed: a slakio that runs
    // writes the cache, so nothing is signed out until it is quit, and one that starts meanwhile
    // cannot take the part — it is never left behind without a workspace that names it.
    let held = match crate::store::hold(paths) {
        Err(None) => {
            eprintln!("{}", i18n.label(Label::LogoutStillRunning));
            return ExitCode::FAILURE;
        }
        Err(Some(fault)) => Err(fault),
        Ok(held) => Ok(held),
    };
    if let Err(fault) = account::forget_one(store, path, &a.team) {
        errors().record("logout", &fault);
        eprintln!("{}", i18n.label(Label::LogoutFailed));
        return ExitCode::FAILURE;
    }
    let workspace = shown(&a.name);
    let forgot = held.and_then(|held| held.map_or(Ok(()), |mut cache| cache.forget(&a.team)));
    let emoji_use = state_files_gone(paths, |state| crate::emoji_files::forget_team(state, &a.team));
    let first_send = state_files_gone(paths, |state| crate::first_send_files::forget_team(state, &a.team));
    match forgot.and_then(|()| crate::store::remove_pictures(paths)).and(emoji_use).and(first_send) {
        Ok(()) => {
            println!("{}", i18n.msg(&Msg::LogoutDoneOne { workspace }));
            ExitCode::SUCCESS
        }
        Err(fault) => {
            println!("{}", i18n.msg(&Msg::LogoutDoneCacheKept { workspace }));
            errors().record("logout", &fault);
            eprintln!("{}", i18n.label(Label::LogoutCacheFailed));
            ExitCode::FAILURE
        }
    }
}

/// `slakio logout --all` (or of the one workspace there is): every signed-in workspace's
/// credentials leave the store, then the file, and the local cache (with the "Frequently used"
/// emoji and the first-send flags) goes whether or not that worked: nothing of the sign-in is left. What it says names
/// the cache only when it is gone, once (it is one cache), and a keychain entry no workspace
/// names by its team id. When the keychain could not be searched for such entries, it says so
/// and still ends well: the ones the file names are gone. A slakio still running keeps showing
/// what it showed until it is quit, so the user is told to quit it (and the exit says failure).
fn sign_out_all(store: &dyn SecretStore, path: Option<&std::path::Path>, i18n: &i18n::I18n, paths: &Paths) -> ExitCode {
    let errors = || ErrorLog::new(paths.errors_log());
    let forgot = path.map(|p| account::forget(store, p));
    let running = crate::store::in_use(paths);
    let cache = (crate::store::remove(paths))
        .and(state_files_gone(paths, crate::emoji_files::forget_all))
        .and(state_files_gone(paths, crate::first_send_files::forget_all));
    let gone = cache.is_ok();
    let mut ok = gone;
    let mut several = false;
    match forgot {
        Some(Ok(done)) if !done.accounts.is_empty() => {
            several = done.accounts.len() > 1;
            for line in signed_out_lines(i18n, &done.accounts, gone) {
                println!("{line}");
            }
            unlisted(i18n, paths, done.unlisted);
        }
        Some(Ok(done)) => {
            println!("{}", i18n.label(if gone { Label::LogoutNone } else { Label::LogoutNoneCacheKept }));
            unlisted(i18n, paths, done.unlisted);
        }
        None => println!("{}", i18n.label(if gone { Label::LogoutNone } else { Label::LogoutNoneCacheKept })),
        Some(Err(fault)) => {
            errors().record("logout", &fault);
            eprintln!("{}", i18n.label(Label::LogoutFailed));
            ok = false;
        }
    }
    if let Err(fault) = cache {
        errors().record("logout", &fault);
        eprintln!("{}", i18n.label(Label::LogoutCacheFailed));
    }
    if running {
        eprintln!("{}", i18n.label(if several { Label::LogoutStillRunningSeveral } else { Label::LogoutStillRunning }));
        ok = false;
    }
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Files in the state directory removed by `forget`: the "Frequently used" emoji, the first-send
/// flags (signing out removes them with the cache, and says so as the cache).
fn state_files_gone(paths: &Paths, forget: impl FnOnce(&std::path::Path) -> std::io::Result<()>) -> Result<(), Fault> {
    paths.state.as_deref().map_or(Ok(()), forget).map_err(|e| Fault::io(&e))
}

/// What signing out of `accounts` says, one line each, then (when the cache is `gone` too) that
/// it is deleted: with one workspace, on its line; with several, once at the end. A keychain
/// entry no workspace names (no host) is named by its team id.
fn signed_out_lines(i18n: &i18n::I18n, accounts: &[account::Account], gone: bool) -> Vec<String> {
    let several = accounts.len() > 1;
    let mut lines: Vec<String> = accounts
        .iter()
        .map(|a| {
            let workspace = if a.host.is_empty() {
                i18n.msg(&Msg::LogoutUnnamed { team: a.team.clone() }).to_string()
            } else {
                shown(&a.name)
            };
            let msg =
                if gone && !several { Msg::LogoutDone { workspace } } else { Msg::LogoutDoneCacheKept { workspace } };
            i18n.msg(&msg).to_string()
        })
        .collect();
    if gone && several {
        lines.push(i18n.label(Label::LogoutCacheDeleted).to_string());
    }
    lines
}

/// The keychain could not be searched for entries no workspace names (`why`): one warning line,
/// and the reason in the error log.
fn unlisted(i18n: &i18n::I18n, paths: &Paths, why: Option<slakio_core::fault::Fault>) {
    if let Some(fault) = why {
        ErrorLog::new(paths.errors_log()).record("logout", &fault);
        eprintln!("{}", i18n.label(Label::LogoutUnlisted));
    }
}

/// `SLAKIO_TEST_CREDENTIALS` (`<team>|<token>|<cookie>`, several separated by `;`), debug builds
/// with the memory store only: the tests start the binary signed in, as keychain entries from an
/// earlier run would. A release build, or the real keychain, never reads it.
pub(crate) fn test_credentials(store: &dyn SecretStore, kind: StoreKind) {
    if !cfg!(debug_assertions) || kind != StoreKind::Memory {
        return;
    }
    let Ok(value) = std::env::var("SLAKIO_TEST_CREDENTIALS") else { return };
    for entry in value.split(';') {
        if let [team, token, cookie] = entry.splitn(3, '|').collect::<Vec<_>>()[..]
            && account::valid_team(team)
        {
            let _ = store.set(team, &account::encode(&Credentials::new(token, cookie)));
        }
    }
}

/// `slakio login` with the paste on standard input: the workspace it signs in to is added to
/// those signed in to (or updated, when it is one of them).
pub(crate) fn sign_in_piped(wiring: &crate::Wiring, i18n: &i18n::I18n) -> ExitCode {
    let mut text = Pasted(String::new());
    let read = std::io::stdin().take(slakio_auth::curl::PASTE_MAX as u64 + 1).read_to_string(&mut text.0);
    let result = match read {
        Err(_) => Err(Label::SigninEmpty),
        Ok(_) => match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt.block_on(wiring.clone().sign_in(text)),
            Err(_) => Err(Label::SigninFailed),
        },
    };
    match result {
        Ok(s) => {
            println!("{}", i18n.msg(&Msg::SigninSignedIn { workspace: shown(&s.account.name) }));
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{}", i18n.label(why));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(team: &str, name: &str) -> account::Account {
        account::Account { team: team.into(), name: name.into(), host: format!("{name}.slack.com"), user: "U1".into() }
    }

    #[test]
    fn signing_out_of_all_says_the_cache_is_deleted_once_and_names_an_unnamed_entry_by_its_team() {
        let unnamed = account::Account {
            team: "TORPHAN1".into(),
            name: "TORPHAN1".into(),
            host: String::new(),
            user: String::new(),
        };
        let all = [named("T1", "a-team"), named("T2", "b-team"), unnamed];
        let en = i18n::I18n::new(i18n::Lang::En);
        let lines = signed_out_lines(&en, &all, true);
        assert_eq!(
            lines,
            [
                "Signed out of a-team: its credentials are removed from the keychain",
                "Signed out of b-team: its credentials are removed from the keychain",
                "Signed out of team TORPHAN1 (not in the workspaces file): its credentials are removed from the keychain",
                "The local cache is deleted",
            ]
        );
        // Korean says it the same way: once, at the end; the entry by its team id.
        let ko = i18n::I18n::new(i18n::Lang::Ko);
        let lines = signed_out_lines(&ko, &all, true);
        let cache = ko.label(Label::LogoutCacheDeleted).to_string();
        assert_eq!(lines.iter().filter(|l| l.contains(&cache)).count(), 1, "{lines:?}");
        assert_eq!(lines.last(), Some(&cache));
        assert!(
            lines[2].contains("TORPHAN1")
                && lines[2].contains(&*ko.msg(&Msg::LogoutUnnamed { team: "TORPHAN1".into() }))
        );
        // The cache kept: no line says it is deleted.
        assert!(signed_out_lines(&en, &all, false).iter().all(|l| !l.contains("cache")));
        // One workspace: one line, the cache on it.
        let one = signed_out_lines(&en, &[named("T1", "a-team")], true);
        assert_eq!(
            one,
            ["Signed out of a-team: its credentials are removed from the keychain, and the local cache is deleted"]
        );
    }
}
