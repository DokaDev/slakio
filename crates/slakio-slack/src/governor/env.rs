//! The environment's switches, read once at start: whether the network may be used at all
//! ([`NETWORK_ENV`]) and whether writes may ([`WRITES_ENV`]). A value that is not understood is
//! an error, and the binary exits: a typo must not leave either on.

/// The environment variable that switches the network off for the whole process: `off`, or
/// `on` (the default; the config file's `network` decides).
pub const NETWORK_ENV: &str = "SLAKIO_NETWORK";

/// The environment variable that locks writes for the whole process: `off`, or `on` (the
/// default). Nothing inside the program (no setting, no command) turns them on again.
pub const WRITES_ENV: &str = "SLAKIO_WRITES";

/// Whether the network may be used, from [`NETWORK_ENV`] (`env`) and the config's `network`
/// (`config`, already checked). Either one `off` wins; a value of the variable that is not
/// understood is an error (the binary exits): a typo must not leave the network on.
pub fn network_on(env: Option<&str>, config: &str) -> Result<bool, String> {
    match env.map(str::to_ascii_lowercase).as_deref() {
        None | Some("" | "on") => Ok(config != "off"),
        Some("off") => Ok(false),
        Some(other) => Err(format!("{NETWORK_ENV}={other} is not understood (on or off)")),
    }
}

/// Whether writes may be sent, from [`WRITES_ENV`] (`env`): `off` locks them for the run; a
/// value that is not understood is an error (the binary exits).
pub fn writes_on(env: Option<&str>) -> Result<bool, String> {
    match env.map(str::to_ascii_lowercase).as_deref() {
        None | Some("" | "on") => Ok(true),
        Some("off") => Ok(false),
        Some(other) => Err(format!("{WRITES_ENV}={other} is not understood (on or off)")),
    }
}

/// Whether the network may be used ([`network_on`]) and whether writes may ([`writes_on`]), from
/// the environment `env` and the config's `network`.
pub fn switches(env: impl Fn(&str) -> Option<String>, config: &str) -> Result<(bool, bool), String> {
    Ok((network_on(env(NETWORK_ENV).as_deref(), config)?, writes_on(env(WRITES_ENV).as_deref())?))
}
