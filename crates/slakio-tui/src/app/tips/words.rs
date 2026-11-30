//! The words of a tip: who reacted to a message, and until when a person's status holds. Pure:
//! the model and the catalog in, text out.
//!
//! Who reacted is said as Slack says it: the user first ("You"), then the people the cache
//! knows by name, then how many more; a person it does not know is only counted, never named,
//! and a reaction that names nobody says how many people reacted (never "nobody").

use crate::app::model::Model;
use crate::app::pane::ShownReaction;
use crate::time::{self, Zone};
use slakio_core::i18n::{I18n, Label, Msg};
use slakio_core::model::{Status, Ts, WorkspaceId};

/// The most a tip names (the user counts as one); the rest are counted.
pub const NAMES_MAX: usize = slakio_core::model::REACTION_NAMED_MAX;

/// Who reacted, as a tip words it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reactors {
    /// The user is among them.
    pub me: bool,
    /// The names of the others the cache knows, in Slack's order (sanitised).
    pub names: Vec<String>,
    /// How many more reacted than `me` and `names` say.
    pub others: u64,
    /// How many reacted in all.
    pub total: u64,
}

/// Who reacted with `r` to a message of `ws`, naming `max` at most (the user among them).
pub fn reactors(model: &Model, ws: &WorkspaceId, r: &ShownReaction, max: usize) -> Reactors {
    let own = model.me(ws);
    let me = r.mine || own.is_some_and(|me| r.users.contains(me));
    let people: Vec<_> = r.users.iter().filter(|u| Some(*u) != own).collect();
    let total = u64::from(r.count).max(r.users.len() as u64).max(u64::from(me) + people.len() as u64);
    let room = max.saturating_sub(usize::from(me));
    let names: Vec<String> = people
        .into_iter()
        .filter_map(|u| model.user(ws, u))
        .filter_map(|p| [p.display_name.line(), p.name.line()].into_iter().find(|n| !n.as_str().trim().is_empty()))
        .map(|n| n.as_str().to_string())
        .take(room)
        .collect();
    let others = total - u64::from(me) - names.len() as u64;
    Reactors { me, names, others, total }
}

/// The people of `who` as a tip lists them: the user first, each other name in its form.
fn items(i18n: &I18n, who: &Reactors) -> Vec<String> {
    let you = who.me.then(|| i18n.label(Label::TipYouName).to_string());
    let named = who.names.iter().map(|n| i18n.msg(&Msg::TipName { name: n.clone() }).to_string());
    you.into_iter().chain(named).collect()
}

/// The tip over a reaction with `emoji` (its glyph, or `:name:`): who reacted with it.
pub fn tip(i18n: &I18n, who: &Reactors, emoji: &str) -> String {
    let emoji = emoji.to_string();
    let count = who.others;
    let m = match items(i18n, who).as_slice() {
        [] => Msg::TipPeople { count: who.total, emoji },
        [_] if who.me && count == 0 => Msg::TipYou { emoji },
        [a] if count == 0 => Msg::TipOne { a: a.clone(), emoji },
        [a, b] if count == 0 => Msg::TipTwo { a: a.clone(), b: b.clone(), emoji },
        [a, b, c] if count == 0 => Msg::TipThree { a: a.clone(), b: b.clone(), c: c.clone(), emoji },
        [a] => Msg::TipOneOthers { a: a.clone(), count, emoji },
        [a, b] => Msg::TipTwoOthers { a: a.clone(), b: b.clone(), count, emoji },
        [a, b, c, rest @ ..] => {
            let count = count + rest.len() as u64;
            Msg::TipThreeOthers { a: a.clone(), b: b.clone(), c: c.clone(), count, emoji }
        }
    };
    i18n.msg(&m).to_string()
}

/// Every name of `who` on one line (the user first), and how many more; none known: how many
/// people.
pub fn names_line(i18n: &I18n, who: &Reactors) -> String {
    let mut names = vec![];
    if who.me {
        names.push(i18n.label(Label::TipYouName).to_string());
    }
    names.extend(who.names.iter().cloned());
    match (names.is_empty(), who.others) {
        (true, _) => i18n.msg(&Msg::TipPeopleCount { count: who.total }).to_string(),
        (false, 0) => names.join(", "),
        (false, count) => i18n.msg(&Msg::GroupOthers { names: names.join(", "), count }).to_string(),
    }
}

/// The phrases of who reacted that a line never breaks inside: each name (as a tip and as the
/// popup list it), and how many more ("and 2 others") or how many people.
pub fn kept(i18n: &I18n, who: &Reactors) -> Vec<String> {
    let mut out = items(i18n, who);
    out.extend(who.names.iter().cloned());
    if who.others > 0 {
        let more = i18n.msg(&Msg::GroupOthers { names: String::new(), count: who.others });
        out.push(more.trim().to_string());
    }
    out.push(i18n.msg(&Msg::TipPeopleCount { count: who.total }).to_string());
    out
}

/// A person's status `s` in words at `now` (seconds since the epoch): its emoji (a standard
/// one's glyph, else `:name:`), its text, and until when it holds; `None` once it has ended.
pub fn status_line(i18n: &I18n, zone: &Zone, s: &Status, now: u64) -> Option<String> {
    if !s.holds(now) {
        return None;
    }
    let code = s.emoji.line();
    let mut out = crate::emoji::get(code.as_str()).map_or_else(|| format!(":{}:", code.as_str()), str::to_string);
    let text = s.text.line();
    if !text.as_str().trim().is_empty() {
        out.push(' ');
        out.push_str(text.as_str());
    }
    if let Some(end) = s.expires {
        out.push_str(" \u{b7} ");
        out.push_str(&until(i18n, zone, end));
    }
    Some(out)
}

/// When something ends (`secs` since the epoch), in `zone`: "Until Sun 3 January, 23:30".
pub fn until(i18n: &I18n, zone: &Zone, secs: u64) -> String {
    let ts = Ts(secs.saturating_mul(1_000_000));
    let day = time::day(ts, zone);
    let (_, month, date) = time::ymd(day);
    let word = |l: Label, i: usize| i18n.label(l).split(' ').nth(i).unwrap_or_default().to_string();
    // 1970-01-01 was a Thursday; Sunday is the first word.
    let weekday = word(Label::TipWeekdays, (day + 4).rem_euclid(7) as usize);
    let month = word(Label::TipMonths, month as usize - 1);
    i18n.msg(&Msg::TipUntil { weekday, day: date.to_string(), month, time: time::hm(ts, zone) }).to_string()
}

#[cfg(test)]
mod tests;
