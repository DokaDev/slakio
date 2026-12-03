use super::*;

fn parse(args: &[&str]) -> Result<Cli, String> {
    parse_args(args.iter().map(OsString::from))
}

fn run(config: Option<&str>, demo: bool, offline: bool) -> Result<Cli, String> {
    Ok(Cli::Run { config: config.map(PathBuf::from), demo, offline })
}

#[test]
fn options() {
    assert_eq!(parse(&[]), run(None, false, false));
    assert_eq!(parse(&["--demo"]), run(None, true, false));
    assert_eq!(parse(&["--offline"]), run(None, false, true));
    assert_eq!(parse(&["--version"]), Ok(Cli::Version));
    assert_eq!(parse(&["-V"]), Ok(Cli::Version));
    assert_eq!(parse(&["-h"]), Ok(Cli::Help));
    assert_eq!(parse(&["--config", "/tmp/c.toml"]), run(Some("/tmp/c.toml"), false, false));
    assert_eq!(parse(&["--config=/tmp/c.toml"]), run(Some("/tmp/c.toml"), false, false));
}

#[test]
fn login_and_logout() {
    assert_eq!(parse(&["login"]), Ok(Cli::Login { config: None, offline: false, paste: false }));
    assert_eq!(parse(&["--offline", "login"]), Ok(Cli::Login { config: None, offline: true, paste: false }));
    assert_eq!(parse(&["login", "--paste"]), Ok(Cli::Login { config: None, offline: false, paste: true }));
    assert_eq!(parse(&["logout"]), Ok(Cli::Logout(Which::Only)));
    assert_eq!(parse(&["logout", "acme"]), Ok(Cli::Logout(Which::Named("acme".into()))));
    assert_eq!(parse(&["logout", "--all"]), Ok(Cli::Logout(Which::All)));
    assert_eq!(parse(&["--all", "logout"]), Ok(Cli::Logout(Which::All)));
    for args in [
        &["login", "--demo"][..],
        &["logout", "--offline"],
        &["login", "logout"],
        &["login", "x"],
        &["--paste"],
        &["logout", "--paste"],
        &["logout", "a", "b"],
        &["logout", "a", "--all"],
        &["login", "--all"],
        &["--all"],
    ] {
        assert!(parse(args).unwrap_err().contains("usage: slakio"), "{args:?}");
    }
}

#[test]
fn mistakes_are_errors_with_the_usage() {
    for args in [&["--demo=1"][..], &["extra"], &["--config"]] {
        let e = parse(args).unwrap_err();
        assert!(!e.is_empty(), "{args:?}");
    }
    assert!(parse(&["--nope"]).unwrap_err().contains("usage: slakio"));
}

/// `--help` says what is sent and how to stop it: messages and reactions only when asked,
/// `SLAKIO_WRITES=off` sends neither for the run.
#[test]
fn the_help_says_writes_off_sends_no_message_and_no_reaction() {
    assert!(!HELP.contains("read-only except reactions"), "{HELP}");
    assert!(HELP.contains("Enter in a composer sends"), "{HELP}");
    assert!(HELP.contains(":set messages=off"), "{HELP}");
    let writes = HELP.split_once("\n  SLAKIO_WRITES=off").map(|(_, rest)| rest).expect("the variable");
    let said = writes.split("\n  SLAKIO_").next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(said.contains("no message and no reaction"), "{said}");
    let messages = HELP.split_once("\nmessages: ").map(|(_, rest)| rest).expect("what is said of messages");
    let paragraph = messages.split("\n\n").next().unwrap_or_default();
    assert!(paragraph.lines().all(|l| l.chars().count() <= 80), "{paragraph}");
    let said = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(said.contains("more than 4,000 characters as sent (&, < and > count as more than one)"), "{said}");
}
