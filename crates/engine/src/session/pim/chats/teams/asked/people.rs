// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation of Teams' and the people in it, as an agent's question says them: those of other
//! organisations each on a line of their own, by the name they chose and the address Teams gives, with what
//! doesn't add up between the two; the organisation's together. And those a conversation, a page of Teams'
//! or a mail would be begun with.

use quatrelle_model::pim::teams::{ChatKind, NEW_CHAT_PEOPLE, Person, own_domains, person_key};

use super::*;

/// Whom what is asked for reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// Nobody: it shows a conversation, or is the user's own to see. Who is there may be unknown.
    Nobody,
    /// Whoever waits to be accepted, who then can be answered: they must be known.
    Accepted,
    /// The people of the conversation: they must be known, and none of them a stranger.
    Them,
}

impl<'a> Asking<'a> {
    /// Someone of the open conversation, as its members name them, else by their id alone.
    pub(super) fn person(&self, id: &str) -> (String, String) {
        let t = &self.s.prefs.teams;
        let by = |address: &str| short_line(if address.trim().is_empty() { id } else { address }, MAX_NAME);
        match self.s.teams.member(id) {
            Some(m) => (one_line(&m.name), by(&m.address)),
            None if id.eq_ignore_ascii_case(&t.object_id) => (one_line(&t.name), by(&t.address)),
            None => (String::new(), by("")),
        }
    }

    /// What doesn't add up between the name of someone outside, their address and the people the user knows.
    fn doubts(&mut self, name: &str, address: &str) {
        let o = self.s.teams_outsider(name, address);
        if o.no_domain {
            self.does(Does::NoDomain);
        }
        if o.colleagues_name {
            self.does(Does::ColleaguesName);
        }
        if o.own_domain {
            self.does(Does::OwnDomain);
        }
        if let Some(w) = o.warning {
            self.say(Said::Careful(w));
        }
    }

    /// Someone outside the organisation, by name and address; without one (`allowed`: what is asked for reaches
    /// nobody), that is said.
    fn outsider_there(&mut self, name: &str, address: &str, allowed: bool) {
        if address.is_empty() {
            self.say(Said::NoAddress { name: one_line(name), allowed });
        } else {
            self.outsider(name, address);
        }
    }

    /// Someone outside the organisation, by name and address.
    pub(super) fn outsider(&mut self, name: &str, address: &str) {
        self.say(Said::Outside { name: one_line(name), id: short_line(address, MAX_NAME) });
        self.doubts(name, address);
    }

    /// The conversation `chat`, which something is done in: its name, how many are in it, and who, as its row
    /// says them ([`ChatRow::people`]).
    pub(super) fn space(&mut self, chat: &str, reach: Reach) -> Option<&'a ChatRow> {
        let Some(row) = self.s.teams.row(chat) else {
            self.unknown(chat);
            return None;
        };
        let other = row.people.first().filter(|_| row.kind == ChatKind::OneOnOne);
        let id = other.map(|p| p.known_by.as_str()).filter(|a| !a.is_empty()).unwrap_or(&row.id);
        let count = usize::try_from(row.members).unwrap_or(usize::MAX);
        self.say(Said::Room { name: one_line(&row.name), id: short_line(id, MAX_NAME), people: Some(count).filter(|n| *n > 0 && other.is_none()) });
        self.stamp.push(row.id.clone());
        let allowed = reach == Reach::Nobody;
        match other {
            _ if row.people.is_empty() => self.say(Said::PeopleUnsaid { allowed }),
            Some(p) if p.known_by.is_empty() => self.say(Said::NoAddress { name: one_line(&p.name), allowed }),
            Some(p) if p.outside => {
                self.does(Does::Outsider);
                self.doubts(&p.name, &p.known_by);
            }
            Some(_) => {}
            None => self.people(row, count, allowed),
        }
        if row.stranger {
            self.say(Said::Stranger { allowed: reach != Reach::Them });
        }
        Some(row)
    }

    /// The people of the group or the meeting's conversation `row`, of `count` with the user.
    fn people(&mut self, row: &'a ChatRow, count: usize, allowed: bool) {
        for p in row.people.iter().filter(|p| p.outside) {
            self.outsider_there(&p.name, &p.known_by, allowed);
        }
        let ours: Vec<_> = row.people.iter().filter(|p| !p.outside).map(|p| (one_line(&p.name), short_line(&p.known_by, MAX_NAME))).collect();
        let more = count.saturating_sub(row.people.len()).saturating_sub(1);
        if more > 0 && ours.is_empty() {
            // Those outside come first: the others may be too.
            self.does(Does::MoreMembers(row.people.len().saturating_add(1)));
        } else if !ours.is_empty() {
            self.say(Said::Inside { people: ours, more });
        }
    }

    /// The conversation the `chat` param names.
    pub(super) fn room(&mut self, reach: Reach) -> Option<&'a ChatRow> {
        let chat = self.needed("chat")?;
        self.space(chat, reach)
    }

    /// The open conversation; there must be one.
    pub(super) fn open_room(&mut self, reach: Reach) -> Option<&'a ChatRow> {
        match self.s.teams.open.as_deref() {
            Some(chat) => self.space(chat, reach),
            None => {
                self.unknown("`chat`");
                None
            }
        }
    }

    /// The conversation the `chat` param names, else the open one.
    pub(super) fn room_or_open(&mut self) -> Option<&'a ChatRow> {
        if self.v.get("chat").is_some_and(|c| !c.is_null()) { self.room(Reach::Them) } else { self.open_room(Reach::Them) }
    }

    /// Whether a stranger's conversation has someone at `address`: what would be written there is for them, as
    /// far as they say.
    fn a_strangers(&self, address: &str) -> bool {
        let theirs = |r: &&ChatRow| r.stranger && r.people.iter().any(|p| p.known_by.eq_ignore_ascii_case(address));
        !address.is_empty() && self.s.teams.rows.iter().any(|r| theirs(&r))
    }

    /// That whoever is at `address` waits to be accepted, when they do: nothing is begun with them before.
    fn not_a_strangers(&mut self, address: &str) {
        if self.a_strangers(address) {
            self.say(Said::Stranger { allowed: false });
        }
    }

    /// Someone a conversation is begun with.
    fn chosen(&mut self, p: &Person) {
        let (name, id) = (one_line(&p.name), short_line(if p.address.is_empty() { &p.id } else { &p.address }, MAX_NAME));
        if p.outside() {
            // By the address alone, it is their name.
            self.outsider(if p.id.is_empty() { "" } else { &p.name }, &p.address);
            self.not_a_strangers(&p.address);
        } else if p.guest {
            self.say(Said::Who { source: TalkSource::Guest, name, id });
            self.does(Does::GuestMustSwitch);
        } else {
            self.say(Said::Who { source: TalkSource::User, name, id });
        }
    }

    /// A conversation begun, or the one of two there is written to.
    pub(super) fn create(&mut self) {
        let s = self.s;
        self.params.extend(["people", "topic"]);
        let given: Vec<&str> = self.v.get("people").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let whole = self.v.get("people").and_then(Value::as_array).is_some_and(|p| p.len() == given.len());
        let mut people: Vec<&Person> = Vec::new();
        for key in given.iter().take(NEW_CHAT_PEOPLE) {
            match s.teams.known.get(key) {
                Some(p) => people.push(p),
                None => self.unknown(key),
            }
        }
        if !whole || !(1..=NEW_CHAT_PEOPLE).contains(&given.len()) {
            self.unknown("`people`");
        }
        // The one there is, which is written to.
        let there = match &people[..] {
            [only] if !only.id.is_empty() => s.teams.chat_with(&only.id),
            _ => None,
        };
        let outside = match there {
            Some(chat) => self.space(chat, Reach::Them).is_some_and(|r| r.external),
            None => {
                people.iter().for_each(|p| self.chosen(p));
                people.iter().any(|p| p.guest || p.outside())
            }
        };
        if there.is_none() && people.iter().any(|p| p.outside()) {
            self.does(Does::SendsRequest);
        }
        match self.v.get("topic") {
            None | Some(Value::Null) => {}
            // Of a group alone: with one person, it names nothing.
            Some(Value::String(topic)) if people.len() >= 2 => self.field(Field::GroupName, topic, MAX_NAME),
            Some(Value::String(_)) => {}
            Some(_) => self.unknown("`topic`"),
        }
        self.stamp.extend(people.iter().map(|p| person_key(p)));
        // No mention: the members aren't known yet.
        self.written(None, &[]);
        self.account();
        self.files(outside);
    }

    /// The whole addresses `people` gives: whom a page of Teams', or a mail, is begun with.
    pub(super) fn addresses(&mut self) {
        self.params.push("people");
        let Ok(people) = crate::cmd::addresses_given(self.v) else { return self.unknown("`people`") };
        let own = own_domains(&self.s.prefs.teams);
        for a in people {
            let inside = a.rsplit_once('@').is_some_and(|(_, d)| own.iter().any(|o| o.eq_ignore_ascii_case(d)));
            if inside {
                self.say(Said::Who { source: TalkSource::Email, name: String::new(), id: short_line(&a, MAX_NAME) });
            } else {
                self.outsider("", &a);
                self.not_a_strangers(&a);
            }
        }
    }

    /// A mail begun in place of a conversation, or of a message that wasn't sent, with its files.
    pub(super) fn mail_instead(&mut self) {
        if self.v.get("seq").is_none() {
            self.addresses();
            self.params.push("text");
            match self.v.get("text") {
                None | Some(Value::Null) => {}
                Some(Value::String(t)) if t.len() <= teams::SEND_MAX => self.say(Said::Text(t.clone())),
                Some(_) => self.unknown("`text`"),
            }
        } else if let Some(o) = self.outgoing() {
            self.space(&o.chat, Reach::Nobody);
            let to = self.s.teams_mailed_to(o);
            if to.is_empty() {
                self.unknown("`seq`");
            }
            to.iter().for_each(|a| self.outsider("", a));
            self.say(Said::Text(o.body.plain()));
            self.parts_of(o);
        }
        self.does(Does::OpensMail);
    }
}
