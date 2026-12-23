// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The spaces: the hundred most recently active, as a chat would ask for them every few seconds;
//! all of them; and the one whose messages are read.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::super::client::{OddLink, Pages};
use super::*;

/// The most recently active ones asked for, and how many are asked for at a time to have them all.
const RECENT: &str = "rooms?sortBy=lastactivity&max=100";
const ALL: &str = "rooms?sortBy=lastactivity&max=1000";
/// The pages of all of them read at most.
const PAGES: usize = 5;
/// How a title still encrypted begins (a JSON object, in base64).
const SEALED: &str = "eyJ";

/// The space a person names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceAsked {
    /// By the API's id.
    Id(String),
    /// By the id in the link Webex copies (`webexteams://im?space=…`), in lower case.
    Link(String),
}

/// The space a person typed: the link Webex copies, the id in it, or the API's id. `None`: none of
/// these.
pub fn space_asked(typed: &str) -> Option<SpaceAsked> {
    let typed = typed.trim();
    let id = match typed.strip_prefix("webexteams://im?space=") {
        Some(rest) => rest.split(['&', '#']).next().unwrap_or_default(),
        None => typed,
    };
    if is_uuid(id) {
        return Some(SpaceAsked::Link(id.to_ascii_lowercase()));
    }
    let named = |id: &str| crate::ews::unb64(id).is_some_and(|name| name.starts_with(b"ciscospark://"));
    (id == typed && valid_id(id) && named(id)).then(|| SpaceAsked::Id(id.to_string()))
}

fn is_uuid(id: &str) -> bool {
    let steps: Vec<&str> = id.split('-').collect();
    let lengths: Vec<usize> = steps.iter().map(|s| s.len()).collect();
    lengths == [8, 4, 4, 4, 12] && steps.iter().all(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The id a link has, out of the API's: its base64 ends with it.
fn link_id(id: &str) -> Option<String> {
    let text = String::from_utf8(crate::ews::unb64(id)?).ok()?;
    text.rsplit('/').next().filter(|end| is_uuid(end)).map(str::to_ascii_lowercase)
}

/// The API's id, made from a link's as Webex's examples have it.
fn api_id(link: &str) -> String {
    crate::oauth::b64url(format!("ciscospark://us/ROOM/{link}").as_bytes())
}

/// A space as the list gives it.
pub(super) struct Row {
    id: Option<String>,
    group: bool,
    direct: bool,
    team: bool,
    /// When something last happened in it (milliseconds).
    at: Option<i64>,
    /// Its row says Webex couldn't read some of it, or its title came encrypted.
    errors: bool,
    sealed: bool,
}

impl Row {
    fn of(v: &Value) -> Row {
        let kind = text_at(v, "type");
        Row {
            id: id_at(v, "id"),
            group: kind == Some("group"),
            direct: kind == Some("direct"),
            team: text_at(v, "teamId").is_some(),
            at: time_at(v, "lastActivity"),
            errors: v.get("errors").is_some_and(|e| !e.is_null()),
            sealed: text_at(v, "title").is_some_and(|t| t.starts_with(SEALED)),
        }
    }
}

/// The spaces listed, the most recently active first.
#[derive(Default)]
pub(super) struct Listed {
    recent: Vec<Row>,
    all: Vec<Row>,
}

impl Listed {
    fn rows(&self) -> &[Row] {
        if self.all.is_empty() { &self.recent } else { &self.all }
    }

    /// A space's place in the list, from 1.
    pub(super) fn place(&self, id: &str) -> Option<usize> {
        self.rows().iter().position(|r| r.id.as_deref() == Some(id)).map(|at| at + 1)
    }

    /// When something last happened in a space, as the list says it.
    pub(super) fn at(&self, id: &str) -> Option<i64> {
        self.rows().iter().find(|r| r.id.as_deref() == Some(id)).and_then(|r| r.at)
    }

    /// The spaces worth reading: groups first (more people, more to see), the others next, each the
    /// most recently active first; none whose row is damaged.
    pub(super) fn candidates(&self) -> Vec<String> {
        let sound = |r: &&Row| !r.errors && !r.sealed;
        let of = |group: bool| self.rows().iter().filter(sound).filter(move |r| r.group == group).filter_map(|r| r.id.clone());
        of(true).chain(of(false)).collect()
    }
}

/// The space to read.
pub(super) enum Space {
    /// This one, named by the person: it is there, and when something last happened in it.
    Given(String, Option<i64>),
    /// The first of the candidates with enough in it.
    Recent,
}

impl<S: SignIn> Check<'_, S> {
    /// The spaces listed, by the hundred then all.
    pub(super) fn spaces(&mut self) -> Listed {
        let mut listed = Listed::default();
        let mut pages = Pages::new(RECENT, 1);
        let line = match self.ask(|c| c.page(&mut pages).unwrap_or(Err(CallError::Unreadable))) {
            Err(e) => format!("no ({})", why(&e)),
            Ok(page) => {
                listed.recent = page.items.iter().map(Row::of).collect();
                let more = pages.more() || pages.odd.is_some();
                format!("{} in {} (more {}), sorted by activity: {}", listed.recent.len(), ms(page.took), yes(more), sorted(&listed.recent))
            }
        };
        self.say(format!("spaces, the 100 most recently active: {line}"));
        if self.over.is_none() {
            listed.all = self.all_spaces();
        }
        self.damaged(listed.rows());
        listed
    }

    fn all_spaces(&mut self) -> Vec<Row> {
        let mut pages = Pages::new(ALL, PAGES);
        let (mut all, mut sizes, mut took, mut seen, mut twice) = (Vec::new(), Vec::new(), Duration::ZERO, HashSet::new(), 0usize);
        let mut end = String::new();
        loop {
            match self.ask(|c| c.page(&mut pages).transpose()) {
                Ok(None) => break,
                Err(e) => {
                    end = format!("; the next page: no ({})", why(&e));
                    break;
                }
                Ok(Some(page)) => {
                    took += page.took;
                    sizes.push(page.items.len().to_string());
                    for row in page.items.iter().map(Row::of) {
                        if row.id.as_ref().is_none_or(|id| seen.insert(id.clone())) {
                            all.push(row);
                        } else {
                            twice += 1;
                        }
                    }
                }
            }
        }
        if sizes.is_empty() {
            self.say(format!("spaces, all: no{}", end.replacen("; the next page: no", "", 1)));
            return all;
        }
        let of = |test: fn(&Row) -> bool| all.iter().filter(|r| test(r)).count();
        let (direct, group, team) = (of(|r| r.direct), of(|r| r.group), of(|r| r.team));
        let least = if pages.more() || !end.is_empty() { "at least " } else { "" };
        let odd = match pages.odd {
            None => "",
            Some(OddLink::Elsewhere) => "; the next page is said to be outside this list, not asked",
            Some(OddLink::Again) => "; the next page is said to be one already read, not asked",
        };
        let again = if twice > 0 { format!("; given twice {twice}") } else { String::new() };
        self.say(format!(
            "spaces, all: {least}{} (one-to-one {direct}, group {group}, other {}; in a team {team}), pages {} of 1000 asked ({} given), in {}{again}{odd}{end}",
            all.len(),
            all.len().saturating_sub(direct).saturating_sub(group),
            sizes.len(),
            sizes.join(", "),
            ms(took)
        ));
        all
    }

    fn damaged(&mut self, rows: &[Row]) {
        if rows.is_empty() {
            return;
        }
        let of = |test: fn(&Row) -> bool| rows.iter().filter(|r| test(r)).count();
        self.say(format!(
            "spaces damaged: with errors {}, with a title still encrypted {}, without an id fit for use {}, without lastActivity {}",
            of(|r| r.errors),
            of(|r| r.sealed),
            of(|r| r.id.is_none()),
            of(|r| r.at.is_none())
        ));
    }

    /// The space to read: the one given, once Webex says it is there, or a recent one.
    pub(super) fn space(&mut self, listed: &Listed) -> Option<Space> {
        let id = match &self.asked.space {
            None => return Some(Space::Recent).filter(|_| self.over.is_none()),
            Some(SpaceAsked::Id(id)) => id.clone(),
            Some(SpaceAsked::Link(link)) => {
                let made = api_id(link);
                let listed = listed.rows().iter().filter_map(|r| r.id.clone()).find(|id| link_id(id).as_deref() == Some(link));
                self.say(format!(
                    "the space given, by its link: listed {}{}",
                    yes(listed.is_some()),
                    listed.as_ref().map_or(String::new(), |id| format!(", under the id its link gives {}", yes(*id == made)))
                ));
                listed.unwrap_or(made)
            }
        };
        match self.activity(&id) {
            Ok(at) => {
                self.say(format!("the space given: yes (lastActivity {})", yes(at.is_some())));
                Some(Space::Given(id, at))
            }
            Err(e) => {
                self.say(format!("the space given: no ({}); no message read", why(&e)));
                None
            }
        }
    }

    /// When something last happened in a space, asked for by its id.
    pub(super) fn activity(&mut self, id: &str) -> Result<Option<i64>, CallError> {
        self.ask(|c| c.get(&format!("rooms/{id}"))).map(|a| time_at(&a.body, "lastActivity"))
    }

    /// Whether `lastActivity` moved while the check read: the space's, and the hundred's.
    pub(super) fn last_activity(&mut self, read: &super::messages::Read, before: &Listed) {
        let line = match self.activity(&read.space) {
            Err(e) => format!("no ({})", why(&e)),
            Ok(at) => format!("moved since it was read: {}", yes(at != read.at)),
        };
        self.say(format!("lastActivity, the space read: {line}"));
        let was: HashMap<&str, Option<i64>> = before.recent.iter().filter_map(|r| Some((r.id.as_deref()?, r.at))).collect();
        let line = match self.ask(|c| c.page(&mut Pages::new(RECENT, 1)).unwrap_or(Err(CallError::Unreadable))) {
            Err(e) => format!("no ({})", why(&e)),
            Ok(page) => {
                let now: Vec<Row> = page.items.iter().map(Row::of).collect();
                let moved = now.iter().filter(|r| r.id.as_deref().and_then(|id| was.get(id)).is_some_and(|at| *at != r.at)).count();
                let new = now.iter().filter(|r| r.id.as_deref().is_some_and(|id| !was.contains_key(id))).count();
                format!("moved since the check began {moved}, not among them then {new}; listed again in {}", ms(page.took))
            }
        };
        self.say(format!("lastActivity, the 100 most recently active: {line}"));
    }
}

/// Whether the rows come the most recently active first.
fn sorted(rows: &[Row]) -> String {
    let at: Vec<i64> = rows.iter().filter_map(|r| r.at).collect();
    let (pairs, wrong) = (at.windows(2).count(), at.windows(2).filter(|w| matches!(w, [a, b] if a < b)).count());
    match (pairs, wrong) {
        (0, _) => "not known (fewer than two)".into(),
        (_, 0) => "yes".into(),
        _ => format!("no ({wrong} of {pairs} out of order)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "3f0e8f10-93a1-11f0-a6d5-0123456789ab";

    #[test]
    fn a_space_is_named_by_its_link_or_its_id() {
        let link = Some(SpaceAsked::Link(LINK.into()));
        assert_eq!(space_asked(&format!(" webexteams://im?space={LINK} ")), link);
        assert_eq!(space_asked(&format!("webexteams://im?space={}&x=1", LINK.to_uppercase())), link);
        assert_eq!(space_asked(LINK), link);
        assert_eq!(space_asked(&api_id(LINK)), Some(SpaceAsked::Id(api_id(LINK))));
        assert_eq!(link_id(&api_id(LINK)).as_deref(), Some(LINK));
        // Hostile: nothing that could become another address.
        for bad in [
            "",
            "webexteams://im?space=",
            "webexteams://im?email=zoe@contoso.example",
            "webexteams://im?space=../people/me",
            "https://evil.example/?space=3f0e8f10-93a1-11f0-a6d5-0123456789ab",
            "3f0e8f10-93a1-11f0-a6d5-0123456789ag",
            "3f0e8f10-93a1-11f0-a6d5-0123456789ab/../x",
            "Y2lzY29zcGFyazovL3VzL1JPT00v?max=1",
            "Y2lzY29zcGFyazovL3VzL1JPT00v\r\nX: y",
            "short",
            "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
        ] {
            assert_eq!(space_asked(bad), None, "{bad}");
        }
        assert_eq!(space_asked(&"a".repeat(201)), None);
        for junk in ["", "!!!", "YQ", "Y2lzY29zcGFyazovL3VzL1JPT00v"] {
            assert_eq!(link_id(junk), None, "{junk}");
        }
    }

    #[test]
    fn the_order_is_judged_by_neighbours() {
        let rows = |at: &[Option<i64>]| at.iter().map(|at| Row { at: *at, ..Row::of(&Value::Null) }).collect::<Vec<_>>();
        assert_eq!(sorted(&rows(&[Some(3), None, Some(3), Some(1)])), "yes");
        assert_eq!(sorted(&rows(&[Some(3), Some(1), Some(2), Some(5)])), "no (2 of 3 out of order)");
        assert_eq!(sorted(&rows(&[Some(3)])), "not known (fewer than two)");
    }
}
