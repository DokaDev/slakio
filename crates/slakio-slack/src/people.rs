//! The people a workspace's messages and DMs name, looked up by id and kept for the session (in
//! memory): never a directory listing. What a view brings along is kept as it comes; the rest is
//! asked of the edge cache's `users/info`, [`LOOKUP_BATCH`] ids a request (the web client's batch),
//! each id once, at version 0 and for the whole profile (its photo with it). A lookup that fails is
//! not kept, so the id shows until a later page asks again; unknown is not absent. An id Slack
//! answered for without a name to show is not asked again this session; one it left out, listed as
//! pending (not ready yet) or as failed (which may pass) is asked again by a later lookup, at most
//! [`OMITTED_MAX`] times. Only what a lookup asked for is taken from its answer. The people who
//! reacted are asked in the background, after their page ([`People::reactors`]), each once a
//! session whatever the answer (unless the request failed).

use crate::client::Client;
use crate::governor::Priority;
use crate::method::Method;
use crate::request::Call;
use crate::wire;
use serde_json::{Map, Value, json};
use slakio_core::diag::{Diag, Kind};
use slakio_core::model::{Message, Org, Presence, REACTION_NAMED_MAX, User, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// How many people one edge lookup asks for.
pub const LOOKUP_BATCH: usize = 80;

/// How many lookups may leave an id out (or list it as pending or failed) before it is not asked
/// again.
pub const OMITTED_MAX: u8 = 3;

/// The people known this session, and the team they were looked up for.
#[derive(Debug, Default)]
pub(crate) struct People {
    known: Mutex<HashMap<String, User>>,
    /// Ids Slack was asked about and gave no name for.
    unnamed: Mutex<HashSet<String>>,
    /// Ids lookups left out or listed as pending or failed, and how many times.
    omitted: Mutex<HashMap<String, u8>>,
    /// Ids of people who reacted that a lookup of them was answered for (or is on its way)
    /// without naming them: never asked again for a reaction this session ([`People::reactors`]).
    tried: Mutex<HashSet<String>>,
    team: Mutex<Option<String>>,
    /// How many lookup status lines the diagnostics were given this session.
    status_lines: AtomicUsize,
    /// How many reactor lines the diagnostics were given this session.
    reactor_lines: AtomicUsize,
}

impl People {
    /// Signed in to `team`: lookups are for it.
    pub(crate) fn set_team(&self, team: &str) {
        *self.team.lock().unwrap_or_else(PoisonError::into_inner) = Some(team.to_string());
    }

    pub(crate) fn team(&self) -> Option<String> {
        self.team.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Keep what Slack sent of `persons` (a view's authors).
    pub(crate) fn learn(&self, persons: &[wire::Person]) {
        let Some(team) = self.team() else { return };
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        for p in persons {
            if let Some(u) = user(p, &team) {
                keep(&mut known, &p.id, u);
            }
        }
    }

    /// Person `p` as the live updates say their profile is now: kept, when they are known (a new
    /// photo, a guess too, replaces the old one, one they no longer have is gone,
    /// [`User::changed_over`]), and
    /// returned for the UI; `None` when Slack gave no name to show. A change tells the names and
    /// the photo: whether one known is a bot or of another organization stays as known.
    pub(crate) fn changed(&self, p: &wire::Person) -> Option<User> {
        let team = self.team()?;
        let mut u = user(p, &team)?;
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = known.get(&p.id) {
            let status = u.status_over(old.status.as_ref());
            u = User { bot: old.bot, org: old.org.clone(), presence: old.presence, status, ..u };
            u.keep_unsaid(old);
            // The change's photo wins over the one known, a guess too: that one is older.
            let (avatar, avatar_guessed) = u.changed_over(old.avatar.as_ref().map(|a| (a, old.avatar_guessed)));
            known.insert(p.id.clone(), User { avatar, avatar_guessed, ..u.clone() });
        }
        Some(u)
    }

    /// Forget person `id` when no photo of them is known, so the next [`People::names`] asks
    /// Slack for them again (the user's own record, when the start bundle has no photo): also
    /// when an earlier lookup gave no name for them.
    pub(crate) fn forget_unpictured(&self, id: &str) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.get(id).is_none_or(|u| u.avatar.is_none()) {
            known.remove(id);
            self.unnamed.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
            self.omitted.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
        }
    }

    /// Person `id` as known now, when a photo of them is: nothing is asked.
    pub(crate) fn pictured(&self, id: &str) -> Option<User> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner).get(id).filter(|u| u.avatar.is_some()).cloned()
    }

    /// Where person `id` stands before a lookup: `pictured` / `unpictured` (known, with a photo or
    /// without), `unnamed` (Slack gave no name for them: not asked again), or `unknown` (asked).
    pub(crate) fn standing(&self, id: &str) -> &'static str {
        if let Some(u) = self.known.lock().unwrap_or_else(PoisonError::into_inner).get(id) {
            return if u.avatar.is_some() { "pictured" } else { "unpictured" };
        }
        let unnamed = self.unnamed.lock().unwrap_or_else(PoisonError::into_inner).contains(id)
            || self.tried.lock().unwrap_or_else(PoisonError::into_inner).contains(id);
        if unnamed { "unnamed" } else { "unknown" }
    }

    /// The people of `ids` known now: nothing is asked.
    pub(crate) fn held(&self, ids: &[String]) -> Vec<User> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        ids.iter().filter_map(|id| known.get(id).cloned()).collect()
    }

    /// The people of `ids` (who reacted, [`reactors`]) not known yet, looked up in the background
    /// share: those it named. Each is asked once a session: one a lookup answered for without
    /// naming them (left out too) is not asked for a reaction again; one whose lookup failed is.
    pub(crate) async fn reactors(&self, client: &Client, ids: &[String]) -> Vec<User> {
        let missing: Vec<String> = ids.iter().filter(|id| self.standing(id) == "unknown").cloned().collect();
        if missing.is_empty() {
            return Vec::new();
        }
        self.ask(client, &missing, Priority::Background, None, true).await.0
    }

    /// Tell the diagnostics where the people of `kept` (of `ids` who reacted, [`reactors`])
    /// stand before a lookup: counts only, at most [`crate::shape::REACTOR_LINES_MAX`] lines a
    /// session.
    pub(crate) fn probe_reactors(&self, diag: &Diag, ids: usize, kept: &[String]) {
        if !diag.on() || ids == 0 {
            return;
        }
        if self.reactor_lines.fetch_add(1, Ordering::Relaxed) < crate::shape::REACTOR_LINES_MAX {
            let standings: Vec<&str> = kept.iter().map(|id| self.standing(id)).collect();
            crate::shape::reactors(diag, ids, &standings);
        }
    }

    /// The people of `ids` (in no order), those not known yet looked up first: in batches of
    /// [`LOOKUP_BATCH`], each id once. Those Slack does not name are left out.
    pub(crate) async fn names(&self, client: &Client, ids: &[String], priority: Priority) -> Vec<User> {
        self.lookup(client, ids, priority, None).await.0
    }

    /// [`People::names`], and whether this lookup's own answer had person `watched` (and a photo
    /// of them was taken; for the diagnostics): `None` when it did not ask for them or they were
    /// not in its answer. Nothing of it is kept, so no other lookup can say it.
    pub(crate) async fn lookup(
        &self,
        client: &Client,
        ids: &[String],
        priority: Priority,
        watched: Option<&str>,
    ) -> (Vec<User>, Option<bool>) {
        self.ask(client, ids, priority, watched, false).await
    }

    /// [`People::lookup`]; `once`: for people who reacted, each asked once a session
    /// ([`People::reactors`]).
    async fn ask(
        &self,
        client: &Client,
        ids: &[String],
        priority: Priority,
        watched: Option<&str>,
        once: bool,
    ) -> (Vec<User>, Option<bool>) {
        let Some(team) = self.team() else { return (Vec::new(), None) };
        let mut wanted: Vec<&String> = ids.iter().collect();
        wanted.sort_unstable();
        wanted.dedup();
        let missing: Vec<&String> = {
            let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            let unnamed = self.unnamed.lock().unwrap_or_else(PoisonError::into_inner);
            let mut tried = self.tried.lock().unwrap_or_else(PoisonError::into_inner);
            // For a reaction, an id is marked asked as it is taken, so two lookups never both ask.
            let fresh = |id: &&String| !known.contains_key(*id) && !unnamed.contains(*id);
            wanted.iter().copied().filter(fresh).filter(|id| !once || tried.insert((*id).clone())).collect()
        };
        let mut answer = None;
        for batch in missing.chunks(LOOKUP_BATCH) {
            let updated: Map<String, Value> = batch.iter().map(|id| ((*id).clone(), json!(0))).collect();
            // No `include_profile_only_if_stale`: with it the edge cache may judge its record not
            // stale and answer without the profile's photo, though no photo of the id is held here.
            let mut body = Map::new();
            body.insert("check_interaction".into(), json!(true));
            body.insert("updated_ids".into(), Value::Object(updated));
            let found = match client.call::<wire::EdgeUsers>(&Call::json(Method::EdgeUsersInfo, body), priority).await {
                Ok(found) => found,
                Err(e) => {
                    if once {
                        let mut tried = self.tried.lock().unwrap_or_else(PoisonError::into_inner);
                        batch.iter().for_each(|id| _ = tried.remove(*id));
                    }
                    let asked = batch.len().to_string();
                    crate::shape::failed(
                        client.diag(),
                        Kind::Avatar,
                        &e,
                        &[("lookup", "users-info"), ("asked", &asked)],
                    );
                    continue;
                }
            };
            crate::shape::photos(client.diag(), found.results.as_deref().unwrap_or_default(), "lookup");
            if client.diag().on() && self.status_lines.fetch_add(1, Ordering::Relaxed) < crate::shape::STATUS_LINES_MAX
            {
                crate::shape::statuses(client.diag(), found.results.as_deref().unwrap_or_default());
            }
            answer = answer.or(self.take(&team, batch, found, watched));
        }
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        (wanted.iter().filter_map(|id| known.get(*id).cloned()).collect(), answer)
    }

    /// What one lookup of `batch` found (only the ids it asked for): the people named kept; an
    /// id answered without a name not asked again, unless a name of it is known; one left out,
    /// pending or failed asked again later, at most [`OMITTED_MAX`] lookups. Whether it had
    /// person `watched` (with a photo taken or not).
    fn take(&self, team: &str, batch: &[&String], found: wire::EdgeUsers, watched: Option<&str>) -> Option<bool> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let mut unnamed = self.unnamed.lock().unwrap_or_else(PoisonError::into_inner);
        let mut omitted = self.omitted.lock().unwrap_or_else(PoisonError::into_inner);
        let asked: HashSet<&str> = batch.iter().map(|id| id.as_str()).collect();
        let mut answered = HashSet::new();
        let mut answer = None;
        for p in found.results.unwrap_or_default().into_iter().filter(|p| asked.contains(p.id.as_str())) {
            answered.insert(p.id.clone());
            if watched == Some(p.id.as_str()) {
                answer = Some(p.profile.as_ref().and_then(wire::Profile::avatar).is_some());
            }
            match user(&p, team) {
                Some(u) => keep(&mut known, &p.id, u),
                None if !known.contains_key(&p.id) => {
                    unnamed.insert(p.id.clone());
                }
                None => {}
            }
        }
        for id in batch.iter().filter(|id| !known.contains_key(**id) && !answered.contains(**id)) {
            let times = omitted.entry((*id).clone()).or_insert(0);
            *times += 1;
            if *times >= OMITTED_MAX {
                unnamed.insert((*id).clone());
            }
        }
        answer
    }
}

/// The people who reacted to `messages` that a tip may name, to be looked up after the authors:
/// of each reaction the first [`REACTION_NAMED_MAX`] other than the user (`me`), each once; and
/// how many people other than the user the reactions name in all (each once).
pub(crate) fn reactors(messages: &[Message], me: Option<&UserId>) -> (Vec<String>, usize) {
    let (mut kept, mut seen, mut all) = (Vec::new(), HashSet::new(), HashSet::new());
    for r in messages.iter().flat_map(|m| &m.reactions) {
        let others =
            r.users.iter().map(UserId::as_str).filter(|u| !u.is_empty() && me.is_none_or(|me| me.as_str() != *u));
        for (i, u) in others.enumerate() {
            all.insert(u);
            if i < REACTION_NAMED_MAX && seen.insert(u) {
                kept.push(u.to_string());
            }
        }
    }
    (kept, all.len())
}

/// Keep `u`, replacing what was known of them: a new photo replaces the old one, and one Slack
/// says they no longer have ([`User::no_photo`]) is gone; a photo known before stays when `u`
/// says nothing of it (a record without a photo does not say the photo is gone), or when `u`'s
/// is only slakio's guess and the old one Slack gave ([`User::photo_over`]). So does a status
/// known before, unless `u` says what it is now ([`User::status_over`]), a real name, and
/// whether they are deactivated ([`User::keep_unsaid`]).
fn keep(known: &mut HashMap<String, User>, id: &str, mut u: User) {
    let old = known.get(id).and_then(|old| Some((old.avatar.as_ref()?, old.avatar_guessed)));
    (u.avatar, u.avatar_guessed) = u.photo_over(old);
    u.status = u.status_over(known.get(id).and_then(|old| old.status.as_ref()));
    if let Some(old) = known.get(id) {
        u.keep_unsaid(old);
    }
    known.insert(id.to_string(), u);
}

/// The photo `p` gives is slakio's guess at its 72-pixel copy, made from the uploaded original
/// ([`wire::Taken::Sized`]), not an address Slack gave.
pub(crate) fn guessed(p: &wire::Profile) -> bool {
    p.photo().is_some_and(|(field, _)| p.candidates().iter().any(|(f, _, t)| *f == field && *t == wire::Taken::Sized))
}

/// `p` as the core's person of `team`; `None` when Slack gave no name to show.
fn user(p: &wire::Person, team: &str) -> Option<User> {
    let shown = p.shown_name()?.to_string();
    let status = p.profile.as_ref().and_then(wire::Profile::status);
    let org = match p.team_id.as_deref() {
        // An empty team is unknown, not another organization.
        Some(t) if !t.is_empty() && t != team => Org::External(Remote::new(t)),
        _ => Org::Own,
    };
    Some(User {
        id: UserId::new(&p.id),
        workspace: WorkspaceId::new(team),
        name: Remote::new(p.name.clone().unwrap_or_else(|| shown.clone())),
        display_name: Remote::new(shown),
        org,
        bot: p.is_bot == Some(true),
        presence: Presence::Unknown,
        avatar: p.profile.as_ref().and_then(wire::Profile::avatar),
        no_photo: p.profile.as_ref().is_some_and(wire::Profile::not_custom),
        avatar_guessed: p.profile.as_ref().is_some_and(guessed),
        no_status: status == Some(None),
        real_name: p.full_name().map(Remote::new),
        deactivated: p.deleted,
        status: status.flatten(),
    })
}

#[cfg(test)]
mod tests;
