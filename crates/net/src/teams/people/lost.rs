// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The conversations asked for whose answer never came: Graph may have made them. Whom each was for is
//! remembered while Quatrelle runs and the account stays signed in, at most [`LOST_MAX`], the latest.
//!
//! * Listed later, such a chat is the user's ([`asked_for`]), not a stranger's: made in their organisation,
//!   since it was asked for, with exactly those people, nobody else having written in it.
//! * Asked for again, a group is looked for before another is made ([`look`]): the user's list is read, a page a
//!   step, then the members of each group made since. Graph gives a one-to-one chat back by itself. Not found,
//!   it wasn't made, and is asked for.
//!
//! Asked for again is with the same people, each known the same way: whoever was chosen by who they are is not
//! who an address typed names, though they show it, nor the other way round.
//!
//! What is hostile here: the address a member shows, their organisation's word. It counts only here, for a chat
//! made in the user's own organisation, where nobody outside makes one ([`MADE_BY_ITS_TENANT`]), just after the
//! user asked for it with that address: a chat someone outside begins under it is made in theirs. While Graph hasn't
//! said the time, no chat is known to be made after, and it counts for nothing: none listed is taken for the one
//! asked for, and one with an address typed isn't looked for.
//!
//! [`MADE_BY_ITS_TENANT`]: quatrelle_model::pim::teams::outside::assumed::MADE_BY_ITS_TENANT

use std::collections::HashSet;
use std::time::Instant;

use quatrelle_model::pim::teams::outside::assumed::made_here;
use quatrelle_model::pim::teams::{CHAT_PAGES, Chat, ChatKind, MAX_MEMBERS, Member, NotCreated, Person, is_internal, person_key};

use super::{CLOCK_TOLERANCE_MS, Made, Stage, created, give_up, goes_on};
use crate::teams::files::code_of;
use crate::teams::graph::{chat_of, member_of};
use crate::teams::limits::Route;
use crate::teams::store::{ChatRecord, id_ok};
use crate::teams::sync::{is_strangers, is_whole, server_ms, someone_wrote};
use crate::teams::worker::{Worker, busy, kind, of_the_network};

/// The most creations remembered.
const LOST_MAX: usize = 20;
/// The most chats of a page looked at (Graph sends the 50 asked).
const PAGE: usize = 200;
/// The most groups made since whose members are read, the first listed.
const MAYBE_MAX: usize = 50;

/// A creation whose answer isn't known to have come: for whom, from when on its chat was made (Graph's clock),
/// and the chat made then, once known.
struct Lost {
    people: Vec<Person>,
    since: Option<i64>,
    chat: Option<String>,
}

/// The creations remembered, the latest last.
#[derive(Default)]
pub(super) struct Asked(Vec<Lost>);

impl Lost {
    /// Whether it was for these people: each by who they are, or by the address typed, never one for the other.
    fn is_for(&self, people: &[Person]) -> bool {
        self.people.len() == people.len() && people.iter().all(|p| self.people.iter().any(|q| person_key(p) == person_key(q)))
    }
}

impl Asked {
    /// The people of a creation, as it is asked for: the last word on them.
    pub(super) fn remember(&mut self, people: &[Person], since: Option<i64>, chat: Option<String>) {
        self.answered(people);
        if self.0.len() >= LOST_MAX {
            self.0.remove(0);
        }
        self.0.push(Lost { people: people.to_vec(), since, chat });
    }

    /// The conversation with these people is said to the engine: nothing of it is lost any more.
    pub(super) fn answered(&mut self, people: &[Person]) {
        self.0.retain(|l| !l.is_for(people));
    }

    /// What to look for before a group with these people is made, when one may have been already: not by an
    /// address typed when it isn't known from when on it was made.
    pub(super) fn look_for(&self, people: &[Person]) -> Option<Look> {
        let lost = self.0.iter().find(|l| people.len() > 1 && l.is_for(people))?;
        if lost.since.is_none() && people.iter().any(|p| p.id.is_empty()) {
            return None;
        }
        Some(Look { since: lost.since, ..Look::default() })
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
}

/// The chat of the copy made for these people by a creation whose answer was lost, once it is known, and
/// nobody else began it since.
pub(super) fn made(w: &Worker, people: &[Person]) -> Option<String> {
    let chat = w.people.lost.0.iter().find(|l| l.is_for(people))?.chat.as_deref()?;
    let r = w.copy.as_ref()?.chat(chat)?;
    (!r.chat.left && !is_strangers(&r, &w.settings.object_id, &w.settings.tenant_id)).then_some(r.chat.id)
}

/// Whether `m` is this person, in a chat made as the user asked for them.
fn is(m: &Member, p: &Person, ours: &str) -> bool {
    if p.id.is_empty() { !is_internal(m, ours) && m.address.trim().eq_ignore_ascii_case(&p.address) } else { m.user_id.eq_ignore_ascii_case(&p.id) }
}

/// Whether `members` are the user (`me`) and exactly these people, each once.
fn are(kind: &ChatKind, members: &[Member], people: &[Person], me: &str, ours: &str) -> bool {
    let others: Vec<&Member> = members.iter().filter(|m| !m.user_id.eq_ignore_ascii_case(me)).collect();
    is_whole(kind, members, me)
        && others.len() == people.len()
        && people.iter().all(|p| others.iter().any(|m| is(m, p, ours)))
        && others.iter().all(|m| people.iter().any(|p| is(m, p, ours)))
}

/// Whether a chat made at `at` in the organisation `tenant` may be one asked for from `since` on.
fn made_since(at: Option<i64>, since: Option<i64>, tenant: Option<&str>, ours: &str) -> bool {
    made_here(tenant, ours) && since.is_none_or(|s| at.is_some_and(|at| at >= s))
}

/// Whether `r`, a chat new to the copy whose members were just read, is one the user asked for, its answer
/// lost: it is remembered as that one, and nobody in it is a stranger.
pub(crate) fn asked_for(w: &mut Worker, r: &ChatRecord) -> bool {
    if r.vetted != Some(false) || w.people.lost.0.is_empty() {
        return false;
    }
    let (me, ours) = (w.settings.object_id.as_str(), w.settings.tenant_id.as_str());
    let written = someone_wrote(w, r);
    let wanted = |l: &Lost| match &l.chat {
        // Graph said so: made then, whoever wrote since.
        Some(id) => *id == r.chat.id,
        // Without a message, a chat was last active when it was made.
        None => {
            !written
                && l.since.is_some()
                && made_since(r.chat.last_activity, l.since, r.chat.tenant_id.as_deref(), ours)
                && matches!((&r.chat.kind, l.people.len()), (ChatKind::OneOnOne, 1) | (ChatKind::Group, 2..))
                && are(&r.chat.kind, &r.chat.members, &l.people, me, ours)
        }
    };
    let Some(i) = w.people.lost.0.iter().rposition(wanted) else { return false };
    if let Some(l) = w.people.lost.0.get_mut(i) {
        l.chat = Some(r.chat.id.clone());
    }
    log::info!("teams: conversation {} is one asked for, whose answer was lost", w.hashed(&r.chat.id));
    true
}

/// A group looked for before it is made again: how far the list is read, and the groups made since, their
/// members not read yet.
#[derive(Default)]
pub(super) struct Look {
    since: Option<i64>,
    next: Option<String>,
    pages: usize,
    /// The links followed, by keyed hashes.
    links: HashSet<u64>,
    listed: bool,
    maybe: Vec<Chat>,
}

/// A step of the look: a page of the list, else the members of the next group made since. The one with
/// exactly those people is the creation's; none, it is asked for. Not answered, the creation is given up: the
/// user sends again. Whether a request went.
pub(super) fn look(w: &mut Worker, now: Instant) -> bool {
    let Some(Stage::Look(look)) = w.people.create.as_mut().map(|c| &mut c.stage) else { return false };
    if !look.listed {
        let next = look.next.clone();
        return w.may(Route::ChatList, now) && page(w, next.as_deref(), now);
    }
    if look.maybe.is_empty() {
        goes_on(w, Stage::Ask);
        return false;
    }
    w.may(Route::Members, now) && candidate(w, now)
}

/// A page of the user's list, and the groups of it that may be the one.
fn page(w: &mut Worker, next: Option<&str>, now: Instant) -> bool {
    let read = w.request(Route::ChatList, now, |c| c.chats(next));
    let page = match read {
        Ok(page) => page,
        Err(e) => return given_up(w, &e, now),
    };
    let ours = w.settings.tenant_id.clone();
    let cap = server_ms(w).map(|t| t.saturating_add(CLOCK_TOLERANCE_MS));
    let key = page.next.as_deref().map(|n| w.key_of(n));
    let Some(Stage::Look(look)) = w.people.create.as_mut().map(|c| &mut c.stage) else { return true };
    for v in page.items.iter().take(PAGE) {
        let at = created(v).filter(|at| cap.is_none_or(|cap| *at <= cap));
        let may = |c: &Chat| id_ok(&c.id) && c.kind == ChatKind::Group && made_since(at, look.since, c.tenant_id.as_deref(), &ours);
        if look.maybe.len() < MAYBE_MAX
            && let Some(chat) = chat_of(v).filter(may)
        {
            look.maybe.push(chat);
        }
    }
    look.pages = look.pages.saturating_add(1);
    let more = look.pages < CHAT_PAGES && key.is_some_and(|k| look.links.insert(k));
    look.next = page.next.filter(|_| more);
    look.listed = look.next.is_none();
    true
}

/// The members of the next group made since, compared with the people asked for.
fn candidate(w: &mut Worker, now: Instant) -> bool {
    let Some(Stage::Look(look)) = w.people.create.as_mut().map(|c| &mut c.stage) else { return false };
    let Some(chat) = look.maybe.pop() else { return false };
    let read = w.request(Route::Members, now, |c| c.members_all(&chat.id));
    let members: Vec<Member> = match read {
        Ok(values) => values.iter().filter_map(member_of).take(MAX_MEMBERS).collect(),
        // Refused for this one: it isn't known to be the one, and the others are looked at.
        Err(e) if !busy(&e) && !of_the_network(&e) => {
            log::info!("teams: the members of a conversation made lately were refused: {}", kind(&e));
            return true;
        }
        Err(e) => {
            if busy(&e)
                && let Some(Stage::Look(look)) = w.people.create.as_mut().map(|c| &mut c.stage)
            {
                look.maybe.push(chat);
            }
            return given_up(w, &e, now);
        }
    };
    let (me, ours) = (w.settings.object_id.clone(), w.settings.tenant_id.clone());
    let Some(c) = w.people.create.as_mut() else { return true };
    if are(&chat.kind, &members, &c.people, &me, &ours) {
        log::info!("teams: a conversation asked for before was found made: {}", w.hashed(&chat.id));
        // Whether someone wrote in it since is asked, as of any there already.
        goes_on(w, Stage::Words(Made { chat, new: false }, Some(members)));
    }
    true
}

/// The look failed. Graph busy: it goes on after the wait. Else the creation is given up, and said: made
/// again without knowing, it could be a second one.
fn given_up(w: &mut Worker, e: &crate::NetError, now: Instant) -> bool {
    log::warn!("teams: whether a conversation was made couldn't be read: {}", kind(e));
    if busy(e) {
        w.busy_wait(now);
    } else if of_the_network(e) || matches!(e, crate::NetError::Auth(_)) {
        if of_the_network(e) {
            w.pause(e, now);
        }
        give_up(w, NotCreated::Offline, None);
    } else {
        give_up(w, NotCreated::Refused, code_of(e));
    }
    true
}
