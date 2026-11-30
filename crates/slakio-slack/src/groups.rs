//! A workspace's user groups: Slack's `usergroups.list` without their members
//! (`include_users=false`), read when the UI asks (a message names a group by its id alone), in
//! the background share of the request budget, so a mention of a group shows its `@handle`.
//! What is kept of each group is its id (a plain one, [`plain_id`]) and its handle (text of at
//! most [`HANDLE_MAX_BYTES`], sanitised where it is drawn as any other remote text), at most
//! [`GROUPS_MAX`] of them; anything else is left out.
//!
//! Slack refusing it (a missing scope, any `ok: false` but a request to slow down) is remembered
//! for the session: asked again, it fails at once with the same code, nothing sent, so the UI
//! shows the groups' ids. A refusal never ends the sign-in. A failure of the network may be asked
//! again.

use crate::adapter::Session;
use crate::client::Client;
use crate::error::SlackError;
use crate::governor::Priority;
use crate::method::Method;
use crate::request::Call;
use serde_json::Value;
use slakio_core::backend::Event;
use slakio_core::sanitize::{LINE_MAX_INPUT_BYTES, Remote};
use std::sync::{Arc, PoisonError};

/// The most groups kept of a workspace.
pub const GROUPS_MAX: usize = 10_000;

/// The longest group id taken.
const ID_MAX: usize = 32;

/// The longest handle taken, in bytes (what the sanitiser reads of a line at most).
pub const HANDLE_MAX_BYTES: usize = LINE_MAX_INPUT_BYTES;

/// A group id of Slack's plain shape: 1 to [`ID_MAX`] ASCII letters and digits.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= ID_MAX && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The groups of an answer of `usergroups.list`: each one's id and handle, those of another
/// shape left out, at most [`GROUPS_MAX`].
pub(crate) fn read(v: &Value) -> Vec<(String, Remote)> {
    let listed = v.get("usergroups").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    (listed.iter())
        .filter_map(|g| {
            let id = g.get("id").and_then(Value::as_str).filter(|id| plain_id(id))?;
            let handle = g.get("handle").and_then(Value::as_str).filter(|h| h.len() <= HANDLE_MAX_BYTES)?;
            let handle = Remote::new(handle.strip_prefix('@').unwrap_or(handle));
            (!handle.line().is_empty()).then(|| (id.to_string(), handle))
        })
        .take(GROUPS_MAX)
        .collect()
}

/// The workspace's user groups, as [`Event::Groups`]; once Slack refused them this session,
/// that refusal again, nothing sent.
pub(crate) async fn groups(client: Arc<Client>, ctx: Arc<Session>) -> Result<Event, SlackError> {
    if let Some(code) = ctx.groups_refused.lock().unwrap_or_else(PoisonError::into_inner).clone() {
        return Err(SlackError::Api { code });
    }
    let call = Call::form(Method::UsergroupsList, &[("include_users", "false")]).no_sign_out();
    match client.call::<Value>(&call, Priority::Background).await {
        Ok(v) => Ok(Event::Groups { groups: read(&v) }),
        // Refused (a sign-in refused for it too: it ends nothing here): kept as Slack's word.
        Err(SlackError::Api { code } | SlackError::Auth { code }) => {
            *ctx.groups_refused.lock().unwrap_or_else(PoisonError::into_inner) = Some(code.clone());
            Err(SlackError::Api { code })
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
