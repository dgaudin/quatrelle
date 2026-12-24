// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Teams worker's people: the directory searched for a new conversation, and the conversation
//! created, or the one already there found. Both are online actions the engine asks for with a
//! job and hears of with an event; neither is ever made on its own.
//!
//! * One search is kept: the last thing typed (an earlier one is forgotten, an empty one
//!   forgets all). It is asked a second after the last one, and answered with the people found,
//!   never the user, at most [`PEOPLE_FOUND`] and each already cleaned by the client. With them come
//!   the people of other organisations, whom no request is made for (`outside.rs`): those met in a
//!   conversation, and whoever a whole address names. Nothing to ask (signed out, working offline), or
//!   the directory not answering, is said failed, with them alone. A personal address, which Graph
//!   reaches nobody by ([`personal_address`]), isn't asked of the directory.
//! * One creation is kept, waiting or under way. The people are looked for in the copy first
//!   (Review Focus 5): a one-to-one chat with the person, or a group (never a meeting's) whose
//!   members are exactly the people and the user, not left, the most recently active, is the
//!   answer without a request; by their ids alone: whoever is known by an address typed is for Graph to
//!   name, whatever address a member shows. Else `POST /chats` goes once; then the new chat's members are
//!   read, the chat is kept in the copy with them, its row is said, and then it is created for
//!   the engine. A chat of the copy that Graph gives back (a one-to-one already there that was
//!   left) keeps its record and is no longer left.
//! * The user begins it, so nobody in it is a stranger; but one Graph gives back, where someone from outside
//!   wrote and the user didn't, isn't begun: it stays theirs to accept ([`words`]), and the engine is told of
//!   it all the same, which sends nothing there.
//! * `POST /chats` isn't idempotent for a group: a creation is never made twice on its own. One
//!   that got no answer is said "offline" and left; the user sends again, and a group made then is looked
//!   for first (`lost.rs`). Neither is one with someone
//!   outside, even empty: it sends them a request. It goes when the user sends, never to see whether
//!   they can be written to; refused because of them ([`assumed::refused_outside`]), it is said so.
//!
//! What is hostile here: the directory's answers (read and bounded by the client), the engine's
//! people (ids that aren't object ids, addresses that aren't one, too many, the user, a person twice:
//! dropped with a warning, no request), Graph's answer to the creation, and the address a member shows, their
//! organisation's word or their own. What it protects: the
//! user's conversations (no second chat, no group made twice), what the user writes (it goes to whom they
//! chose, never to who says they are them), the people outside (one request, and only
//! when asked for) and Graph's limits. The log says counts and keyed hashes: never a name, an address,
//! what was typed or a topic.

use std::time::Instant;

use quatrelle_model::pim::teams::outside::assumed;
use quatrelle_model::pim::teams::{
    CLOCK_TOLERANCE_MS, Chat, ChatKind, ChatMessage, Event, MAX_MEMBERS, Member, NEW_CHAT_PEOPLE, NotCreated, PEOPLE_FOUND, Person, once_each,
    person_ok, personal_address,
};
use serde_json::Value;

use super::files::code_of;
use super::graph::{Range, chat_of, member_of, message_of, ms_of, search_term};
use super::limits::Route;
use super::store::{ChatRecord, local_ok};
use super::sync::{
    dirty, flush, http_code, is_strangers, is_whole, lone, others_word, rfc3339, server_ms, someone_wrote, users_word, with_outsiders,
};
use super::worker::{Worker, busy, kind, of_the_network};
use crate::NetError;

mod lost;
mod outside;

pub(crate) use lost::asked_for;

/// Graph's clocks may differ by as much: a chat made this long before it was asked for was made then.
const OVERLAP_MS: i64 = 2_000;
/// The most messages looked at to tell whether someone wrote (Graph sends the 50 asked).
const WORDS: usize = 200;

/// What the worker keeps of the people: the last search asked and not answered, the creation waiting or
/// under way (one of each), the people of other organisations the copy has, and those of the creations
/// whose answer was lost.
#[derive(Default)]
pub(crate) struct People {
    search: Option<String>,
    create: Option<Creation>,
    met: outside::Met,
    lost: lost::Asked,
}

impl People {
    /// Nobody signed in any more, or someone else: whom the last one asked for is forgotten.
    pub(crate) fn forget(&mut self) {
        self.lost = lost::Asked::default();
    }

    /// How many creations whose answer was lost are remembered.
    #[cfg(test)]
    pub(crate) fn lost_count(&self) -> usize {
        self.lost.len()
    }
}

/// A creation: what the engine asked for, and how far it is.
struct Creation {
    local: String,
    people: Vec<Person>,
    topic: Option<String>,
    stage: Stage,
}

/// How far a creation is: each is a request, or a few, one a step.
enum Stage {
    /// Asked for before, its answer lost: the group made then is looked for ([`lost::look`]).
    Look(lost::Look),
    /// To be asked for ([`make`]).
    Ask,
    /// Graph gave the chat: its members are to be read ([`members`]).
    Made(Made),
    /// One there already: whether someone wrote in it is to be asked ([`words`]). Its members, if read.
    Words(Made, Option<Vec<Member>>),
}

/// A chat Graph gave for a creation; `new`: made since it was asked for.
struct Made {
    chat: Chat,
    new: bool,
}

/// Whether Teams may be asked: signed in, going, and not working offline.
fn online(w: &Worker) -> bool {
    w.polling() && !w.offline() && w.client.is_some()
}

/// [`Job::Directory`]: `query` is the last thing typed; the search waits for [`step`]. An empty
/// one forgets the one waiting. Teams not to be asked: answered at once, with the people outside
/// known already.
///
/// [`Job::Directory`]: quatrelle_model::pim::teams::Job::Directory
pub(crate) fn directory(w: &mut Worker, query: String) {
    if query.is_empty() {
        w.people.search = None;
    } else if online(w) {
        w.people.search = Some(query);
    } else {
        w.people.search = None;
        found_people(w, query, Vec::new(), true);
    }
}

/// The people found for `query` said: the `directory`'s, and those of other organisations.
fn found_people(w: &Worker, query: String, directory: Vec<Person>, failed: bool) {
    let people = outside::with_others(w, &query, directory);
    w.say(Event::People { query, people, failed });
}

/// [`Job::Create`]: the conversation `local` with `people` (a topic for a group). People who
/// aren't people are dropped with a warning, no event. Not online: said so. One waiting already:
/// said too many. The copy's chat with the same people is said at once, else the creation waits
/// for [`step`].
///
/// [`Job::Create`]: quatrelle_model::pim::teams::Job::Create
pub(crate) fn create(w: &mut Worker, local: String, people: Vec<Person>, topic: Option<String>) {
    if let Some(why) = unusable(w, &local, &people) {
        log::warn!("teams: a new conversation was dropped: {why}");
        return;
    }
    if !online(w) {
        return not_created(w, local, NotCreated::Offline, None);
    }
    if w.people.create.is_some() {
        return not_created(w, local, NotCreated::TooMany, None);
    }
    if let Some(chat) = found(w, &people).or_else(|| lost::made(w, &people)) {
        log::info!("teams: a conversation with those people was found in the copy: {}", w.hashed(&chat));
        w.people.lost.answered(&people);
        return w.say(Event::Created { local, chat });
    }
    if !assumed::IN_GROUPS && people.len() > 1 && people.iter().any(Person::outside) {
        return not_created(w, local, NotCreated::Refused, None);
    }
    let stage = w.people.lost.look_for(&people).map_or(Stage::Ask, Stage::Look);
    w.people.create = Some(Creation { local, people, topic, stage });
}

/// Why people can't be created a conversation with, if they can't: 1 to [`NEW_CHAT_PEOPLE`], each
/// one a person once (by their id, and outside by their address too) and never the user, and a local id
/// as the outbox's.
fn unusable(w: &Worker, local: &str, people: &[Person]) -> Option<&'static str> {
    let me = |p: &Person| {
        let same = |a: &str, mine: &str| !a.is_empty() && a.eq_ignore_ascii_case(mine);
        same(&p.id, &w.settings.object_id) || (p.outside() && same(&p.address, &w.settings.address))
    };
    if !local_ok(local) {
        Some("not a local id")
    } else if people.is_empty() || people.len() > NEW_CHAT_PEOPLE {
        Some("not 1 to 20 people")
    } else if !people.iter().all(person_ok) {
        Some("someone who isn't a person")
    } else if people.iter().any(me) {
        Some("the user among the people")
    } else if !once_each(people) {
        Some("someone twice")
    } else {
        None
    }
}

/// The chat of the copy these people are the other members of, if there's one: a one-to-one chat
/// for one person, a group (not a meeting's, not left) for several, whose members are exactly
/// them and the user, by their ids (`outside::of_these`); the most recently active. None with someone known
/// by an address typed: Graph is asked who has it, and answers with that chat if it is theirs. Nor one a
/// stranger began.
fn found(w: &Worker, people: &[Person]) -> Option<String> {
    let copy = w.copy.as_ref()?;
    let (me, ours) = (&w.settings.object_id, &w.settings.tenant_id);
    let kind = if people.len() == 1 { ChatKind::OneOnOne } else { ChatKind::Group };
    copy.chats()
        .into_iter()
        .filter(|r| !is_strangers(r, me, ours))
        .map(|r| r.chat)
        .filter(|c| !c.left && c.kind == kind && outside::of_these(c, people, me))
        .max_by(|a, b| (a.last_activity, &a.id).cmp(&(b.last_activity, &b.id)))
        .map(|c| c.id)
}

/// Whether a search or a creation waits for a request.
pub(crate) fn waiting(w: &Worker) -> bool {
    w.people.search.is_some() || w.people.create.is_some()
}

/// Nothing more is asked of Teams: what waits is given up and said, so that the window doesn't
/// wait for it (a creation already made, its members not read, is found by the list's next pass, which
/// `lost.rs` tells it is the user's).
/// Switched off or signed out, the people met are forgotten too.
pub(crate) fn stop(w: &mut Worker) {
    let (search, create) = (w.people.search.take(), w.people.create.take());
    if !w.polling() {
        w.people.met = outside::Met::default();
    }
    if let Some(query) = search {
        found_people(w, query, Vec::new(), true);
    }
    if let Some(c) = create {
        not_created(w, c.local, NotCreated::Offline, None);
    }
}

/// One step, a request at most: the creation, else the search. Whether a request went.
pub(crate) fn step(w: &mut Worker, now: Instant) -> bool {
    match w.people.create.as_ref().map(|c| &c.stage) {
        Some(Stage::Look(_)) => lost::look(w, now),
        Some(Stage::Ask) => make(w, now),
        Some(Stage::Made(_)) => members(w, now),
        Some(Stage::Words(..)) => words(w, now),
        None => search(w, now),
    }
}

fn not_created(w: &Worker, local: String, why: NotCreated, code: Option<String>) {
    w.say(Event::NotCreated { local, why, code });
}

/// The creation says it was not made, and is forgotten: never made again on its own.
fn give_up(w: &mut Worker, why: NotCreated, code: Option<String>) {
    if let Some(c) = w.people.create.take() {
        not_created(w, c.local, why, code);
    }
}

/// The creation goes on with `stage`.
fn goes_on(w: &mut Worker, stage: Stage) {
    if let Some(c) = w.people.create.as_mut() {
        c.stage = stage;
    }
}

/// Whether a creation that failed so may have been carried out: no answer came, or a server's error.
fn may_be_made(e: &NetError) -> bool {
    of_the_network(e) || matches!(e, NetError::Closed(m) if m.starts_with("HTTP 5"))
}

/// `POST /chats`, once. The people are remembered until it is over, for the chat to be known should the
/// answer, or what follows it, be lost.
fn make(w: &mut Worker, now: Instant) -> bool {
    let Some((me, people, topic)) = w.people.create.as_ref().map(|c| (w.settings.object_id.clone(), c.people.clone(), c.topic.clone())) else {
        return false;
    };
    if !w.may(Route::Create, now) {
        return false;
    }
    let since = server_ms(w).map(|t| t.saturating_sub(OVERLAP_MS));
    let made = w.request(Route::Create, now, |c| c.create_chat(&me, &people, topic.as_deref()));
    match made {
        Ok(value) => match chat_of(&value) {
            Some(chat) => {
                // Graph gives back the chat of two there is; a group is always another. One made just before by
                // whoever is at the other end is made in their organisation.
                let ours = &w.settings.tenant_id;
                let here = !ours.is_empty() && chat.tenant_id.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(ours));
                let new = people.len() > 1 || (here && created(&value).zip(since).is_some_and(|(at, since)| at >= since));
                if new {
                    w.people.lost.remember(&people, since, Some(chat.id.clone()));
                }
                goes_on(w, Stage::Made(Made { chat, new }));
            }
            None => {
                log::warn!("teams: a conversation was created but Graph's answer couldn't be read");
                w.people.lost.remember(&people, since, None);
                give_up(w, NotCreated::Refused, None);
            }
        },
        Err(e) => {
            log::warn!("teams: a conversation wasn't created: {}", kind(&e));
            if may_be_made(&e) {
                w.people.lost.remember(&people, since, None);
            }
            let (why, code) = failure(w, &e, people.iter().any(Person::outside), now);
            give_up(w, why, code);
        }
    }
    true
}

/// When a chat was made, as Graph says (milliseconds since 1970).
fn created(chat: &Value) -> Option<i64> {
    chat.get("createdDateTime").and_then(Value::as_str).and_then(ms_of)
}

/// How a creation that failed is said. Graph busy: waited for, and refused all the same (never
/// made again on its own). No answer (the network, a connection closed) or the sign-in refused:
/// offline. A refusal that is about them, with someone `outside`: said so ([`assumed::refused_outside`]).
/// Anything else, a server's error too, is Graph's answer: refused, with its code.
fn failure(w: &mut Worker, e: &NetError, outside: bool, now: Instant) -> (NotCreated, Option<String>) {
    if busy(e) {
        w.busy_wait(now);
        return (NotCreated::Refused, code_of(e));
    }
    if of_the_network(e) {
        w.pause(e, now);
        return (NotCreated::Offline, None);
    }
    if matches!(e, NetError::Auth(_)) {
        return (NotCreated::Offline, None);
    }
    let theirs = outside && http_code(e).is_some_and(assumed::refused_outside);
    (if theirs { NotCreated::Outside } else { NotCreated::Refused }, code_of(e))
}

/// The made chat's members, read; then it is kept in the copy, its row said, and it is created, unless
/// someone may have written in it first ([`words`]).
/// Members that can't be read, or not all, leave the chat kept without them (the list's next pass reads them).
/// Graph busy: asked again later.
fn members(w: &mut Worker, now: Instant) -> bool {
    let Some(Stage::Made(Made { chat, .. })) = w.people.create.as_ref().map(|c| &c.stage) else { return false };
    let chat = chat.id.clone();
    if !w.may(Route::Members, now) {
        return false;
    }
    let read = w.request(Route::Members, now, |c| c.members_all(&chat));
    // A sign-in refused twice has stopped the worker, and what waited has been said.
    let Some(creation) = w.people.create.take() else { return true };
    let Stage::Made(made) = creation.stage else { return true };
    let read = match read {
        Ok(values) => {
            let read: Vec<Member> = values.iter().filter_map(member_of).take(MAX_MEMBERS).collect();
            let (me, ours) = (w.settings.object_id.as_str(), w.settings.tenant_id.as_str());
            // Some of them only: left to the list's next pass, which asks for them another way.
            let all = read.len() == values.len().min(MAX_MEMBERS) && is_whole(&made.chat.kind, &read, me) && !lone(&made.chat, &read, me, ours);
            all.then_some(read)
        }
        Err(e) if busy(&e) => {
            w.busy_wait(now);
            w.people.create = Some(Creation { stage: Stage::Made(made), ..creation });
            return true;
        }
        Err(e) => {
            log::warn!("teams: the members of a conversation created couldn't be read: {}", kind(&e));
            None
        }
    };
    match begun_here(w, &made, read.as_deref()) {
        Some(known) => keep(w, creation.local, &creation.people, made.chat, read, known),
        None => w.people.create = Some(Creation { stage: Stage::Words(made, read), ..creation }),
    }
    true
}

/// Whether nobody in the chat Graph gave is a stranger, the user having asked for it: known already, of the
/// organisation's people alone (its `members`, when they were read), or made just now. Not when someone else
/// wrote in it, as the copy has it, and the user has neither written nor accepted. `None`: only Graph can say.
fn begun_here(w: &Worker, made: &Made, members: Option<&[Member]>) -> Option<bool> {
    let (me, ours) = (w.settings.object_id.as_str(), w.settings.tenant_id.as_str());
    let record = w.copy.as_ref().and_then(|c| c.chat(&made.chat.id));
    let inside = members.is_some_and(|m| !with_outsiders(&Chat { members: m.to_vec(), ..made.chat.clone() }, me, ours));
    match &record {
        Some(r) if r.vetted != Some(false) => Some(true),
        _ if inside => Some(true),
        Some(r) if someone_wrote(w, r) => Some(false),
        _ if made.new => Some(true),
        _ => None,
    }
}

/// Whether someone wrote in a chat Graph gave back that was there already, by its last messages: theirs and
/// none of the user's, it stays a stranger's; so while Graph doesn't say. Then the chat is kept and said.
fn words(w: &mut Worker, now: Instant) -> bool {
    let Some(Stage::Words(Made { chat, .. }, _)) = w.people.create.as_ref().map(|c| &c.stage) else { return false };
    let chat = chat.id.clone();
    let route = Route::Messages(w.key_of(&chat));
    if !w.may(route, now) {
        return false;
    }
    let since = rfc3339(0);
    let read = w.request(route, now, |c| c.messages(&chat, Range::After(&since), None));
    let Some(creation) = w.people.create.take() else { return true };
    let Stage::Words(made, members) = creation.stage else { return true };
    let known = match read {
        Ok(page) => {
            let me = w.settings.object_id.as_str();
            let said: Vec<ChatMessage> = page.items.iter().take(WORDS).map(|v| message_of(&chat, v)).collect();
            users_word(&said, me) || !said.iter().any(|m| others_word(m, me))
        }
        Err(e) if busy(&e) => {
            w.busy_wait(now);
            w.people.create = Some(Creation { stage: Stage::Words(made, members), ..creation });
            return true;
        }
        Err(e) => {
            log::warn!("teams: whether someone wrote in a conversation there already couldn't be read: {}", kind(&e));
            false
        }
    };
    keep(w, creation.local, &creation.people, made.chat, members, known);
    true
}

/// The chat in the copy (its record kept when it's there already, and no longer left), its row
/// said, then [`Event::Created`]. `known`: the user begins it, and nobody in it is a stranger; else someone
/// wrote first, and it is as any chat of theirs: to be accepted.
fn keep(w: &mut Worker, local: String, people: &[Person], made: Chat, members: Option<Vec<Member>>, known: bool) {
    let id = made.id.clone();
    let Some(copy) = &w.copy else { return not_created(w, local, NotCreated::Offline, None) };
    let mut record = match copy.chat(&id) {
        Some(mut r) => {
            r.chat.left = false;
            r
        }
        None => ChatRecord { vetted: Some(false), ..ChatRecord::new(Chat { updated: None, ..made.clone() }) },
    };
    if let Some(members) = members {
        record.chat.members = members;
        record.asked = true;
        record.chat.updated = made.updated;
    }
    if known {
        record.known();
    }
    if let Err(e) = copy.put_chat(&record) {
        log::warn!("teams: a conversation created couldn't be kept: {}", kind(&NetError::Store(e)));
        return not_created(w, local, NotCreated::Refused, None);
    }
    log::info!("teams: a conversation {}: {}", if known { "created" } else { "there already, to be accepted" }, w.hashed(&id));
    w.people.lost.answered(people);
    if known {
        outside::learn(w, &record.chat);
    }
    dirty(w, &id);
    flush(w);
    w.say(Event::Created { local, chat: id });
}

/// The directory searched for the last thing typed, once, after the people met are read from the copy (a
/// slice each turn, no request).
fn search(w: &mut Worker, now: Instant) -> bool {
    let Some(query) = w.people.search.clone() else { return false };
    if search_term(&query).is_empty() {
        w.people.search = None;
        w.say(Event::People { query, people: Vec::new(), failed: false });
        return false;
    }
    if !outside::read(w, now) {
        return false;
    }
    if personal_address(&query).is_some() {
        w.people.search = None;
        found_people(w, query, Vec::new(), false);
        return false;
    }
    if !w.may(Route::Directory, now) {
        return false;
    }
    // A newer search typed while this one runs replaces it: it is answered when it is asked.
    w.people.search = None;
    let asked = query.clone();
    match w.request(Route::Directory, now, |c| c.users_search(&asked)) {
        Ok(found) => {
            let me = w.settings.object_id.clone();
            let people: Vec<Person> = found.into_iter().filter(|p| !p.id.eq_ignore_ascii_case(&me)).take(PEOPLE_FOUND).collect();
            log::info!("teams: a directory search found {} people", people.len());
            found_people(w, query, people, false);
        }
        Err(e) => {
            log::warn!("teams: a directory search failed: {}", kind(&e));
            if busy(&e) {
                w.busy_wait(now);
            } else if of_the_network(&e) {
                w.pause(&e, now);
            }
            found_people(w, query, Vec::new(), true);
        }
    }
    true
}
