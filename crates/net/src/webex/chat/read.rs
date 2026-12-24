// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's answers read into the common types: a space, a message, a member, someone of the directory.
//! All of it is hostile: ids are checked, names and titles put on one line, dates bounded, and what can't
//! be read is left out alone, the rest of its page kept.
//!
//! * A row without an id fit for use is no row: whoever concludes from what isn't in a page is told so.
//! * A time further than an hour past Webex's own is no time: a message takes the place its page gives it,
//!   a space says nothing of its activity.
//! * A message Webex couldn't open (`errors`, or a text left encrypted) says so
//!   ([`ChatMessage::unshowable`]) and nothing else.
//! * The name a message says for its sender is their address: the name comes from the space's members.
//! * What its writer put in a mention isn't kept at all ([`called_by_no_one`]): whom it names is said by
//!   the members, so that nothing drawn from a message (a line of the list, a notification, a quote) can
//!   have someone's words pass for a colleague's name.

use std::collections::HashSet;

use quatrelle_mime::rich::webex::{WebexBody, webex_text};
use quatrelle_mime::sanitize_filename;
use quatrelle_model::pim::teams::{
    Attachment, CLOCK_TOLERANCE_MS, ChatKind, ChatMessage, ChatText, MAX_ATTACHMENTS, MAX_BLOCKS, MAX_MENTIONS, Member, Mention, NAME_CHARS, Person,
    Quote, Sender, ThreadMark, one_line,
};
use quatrelle_model::pim::webex::assumed::{CONTENTS, EVERYONE, SEALED};
use quatrelle_model::pim::webex::{AppLink, Space, app_link, app_link_ok, webex_id_ok};
use serde_json::Value;

use super::api::contents::named_by;
use super::store::hashed;
use crate::teams::graph::ms_of;
use crate::webex::{API, next_page_of};
use crate::worker::connect::fenced;

/// What a moderator of a space is, among a member's roles.
pub(super) const MODERATOR: &str = "moderator";
/// The longest address of a file kept.
const MAX_FILE_ADDRESS: usize = 2_048;
/// The most texts of an answer looked at by [`fuzz_answers`].
const LOOKED: usize = 1_000;

fn text_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|t| !t.is_empty())
}

fn id_at(v: &Value, key: &str) -> Option<String> {
    text_at(v, key).filter(|id| webex_id_ok(id)).map(str::to_string)
}

/// A time in milliseconds since 1970; 0: none that can be read.
fn time_at(v: &Value, key: &str) -> i64 {
    text_at(v, key).and_then(ms_of).unwrap_or(0).max(0)
}

fn yes_at(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn list_at<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn name_at(v: &Value, key: &str) -> String {
    text_at(v, key).map(one_line).unwrap_or_default()
}

/// Whether Webex says it couldn't give all of it.
fn has_errors(v: &Value) -> bool {
    v.get("errors").is_some_and(|e| !e.is_null())
}

/// A text its key server left encrypted: one word that begins so.
fn is_sealed(text: &str) -> bool {
    text.starts_with(SEALED) && !text.contains(char::is_whitespace)
}

/// Whether a time is one: not further than an hour past `now`, Webex's.
fn is_time(at: i64, now: i64) -> bool {
    at > 0 && at <= now.saturating_add(CLOCK_TOLERANCE_MS)
}

/// A space, by a row of the list; none without an id fit for use. Its times are Webex's word:
/// [`within`] bounds them.
pub(super) fn space_of(v: &Value) -> Option<Space> {
    let said = text_at(v, "title").filter(|t| !is_sealed(t));
    Some(Space {
        id: id_at(v, "id")?,
        title: said.map(one_line).filter(|t| !t.is_empty()),
        kind: if text_at(v, "type") == Some("direct") { ChatKind::OneOnOne } else { ChatKind::Group },
        activity: time_at(v, "lastActivity"),
        created: time_at(v, "created"),
        locked: yes_at(v, "isLocked"),
        read_only: yes_at(v, "isReadOnly"),
        announcements: yes_at(v, "isAnnouncementOnly"),
        broken: has_errors(v) || said.is_none(),
    })
}

/// `space` with the times that are ones at `now` (Webex's, in milliseconds); the others are 0, not said.
pub(super) fn within(mut space: Space, now: i64) -> Space {
    for at in [&mut space.activity, &mut space.created] {
        if !is_time(*at, now) {
            *at = 0;
        }
    }
    space
}

/// A message; none without an id fit for use. Its time is Webex's word, 0 when it says none: [`page_of`]
/// bounds it.
pub(super) fn message_of(v: &Value) -> Option<ChatMessage> {
    let id = id_at(v, "id")?;
    let sender = match id_at(v, "personId") {
        Some(id) => Sender::User { id, name: name_at(v, "personEmail"), identity_type: None, tenant_id: None },
        None => Sender::Nobody,
    };
    let parent = id_at(v, "parentId").filter(|p| *p != id);
    let created = time_at(v, "created");
    let mut m = ChatMessage {
        chat: id_at(v, "roomId").unwrap_or_default(),
        sender,
        created,
        edited: Some(time_at(v, "updated")).filter(|at| *at > created),
        quoted: parent.clone().map(|id| Quote { id, ..Quote::default() }),
        thread: parent.map(|root| ThreadMark { root, title: None, replies: None }),
        id,
        ..ChatMessage::default()
    };
    m.modified = m.edited.unwrap_or(created);
    m.unshowable = has_errors(v) || ["html", "markdown", "text"].iter().any(|form| text_at(v, form).is_some_and(is_sealed));
    if !m.unshowable {
        what_it_says(&mut m, v);
    }
    m.replyable = !m.unshowable;
    Some(m)
}

/// What a mention says until its name is put there ([`super::sync::telling`]).
pub(super) const UNNAMED: &str = "…";

/// The mentions of `m` say [`UNNAMED`], or that they are for everyone, in place of what the message says:
/// each once, however many pieces it came in.
fn called_by_no_one(m: &mut ChatMessage) {
    for mention in &mut m.mentions {
        let everyone = mention.user_id.as_deref() == Some(EVERYONE);
        let name = if everyone { format!("@{EVERYONE}") } else { UNNAMED.to_string() };
        call(&mut m.body, mention, &name);
    }
}

/// `mention` of `body` says `name`, after the `@` it had.
pub(super) fn call(body: &mut ChatText, mention: &mut Mention, name: &str) {
    let mut runs = body.blocks.iter_mut().flat_map(|b| &mut b.runs).filter(|r| r.mention == Some(mention.id));
    if let Some(first) = runs.next() {
        let at = if first.text.starts_with('@') && !name.starts_with('@') { "@" } else { "" };
        first.text = format!("{at}{name}");
        runs.for_each(|r| r.text.clear());
    }
    mention.text = name.to_string();
}

/// The words of a message, whom it mentions, and what it carries.
fn what_it_says(m: &mut ChatMessage, v: &Value) {
    let people: Vec<String> = {
        let mut seen = HashSet::new();
        let ids = list_at(v, "mentionedPeople").filter_map(Value::as_str).filter(|id| webex_id_ok(id));
        ids.take(MAX_MENTIONS).filter(|id| seen.insert(*id)).map(str::to_string).collect()
    };
    let everyone = list_at(v, "mentionedGroups").take(MAX_MENTIONS).any(|g| g.as_str() == Some(EVERYONE));
    let body = WebexBody { html: text_at(v, "html"), markdown: text_at(v, "markdown"), text: text_at(v, "text"), people: &people, everyone };
    // A stranger's text the reader can't take is that message's trouble alone.
    let Some(mut read) = fenced(|| webex_text(&body)) else {
        m.unshowable = true;
        return;
    };
    read.body.blocks.truncate(MAX_BLOCKS);
    // Nobody but those Webex itself says it mentions.
    read.mentions.retain(|x| x.user_id.as_ref().is_some_and(|id| people.contains(id) || (everyone && id == EVERYONE)));
    for id in people.into_iter().chain(everyone.then(|| EVERYONE.to_string())) {
        if !read.mentions.iter().any(|x| x.user_id.as_ref() == Some(&id)) {
            // Webex says it mentions them, its text doesn't show where.
            let n = read.mentions.iter().map(|x| x.id).max().map_or(0, |n| n.saturating_add(1));
            read.mentions.push(Mention { id: n, text: String::new(), user_id: Some(id) });
        }
    }
    (m.body, m.mentions) = (read.body, read.mentions);
    called_by_no_one(m);
    let voice = yes_at(v, "isVoiceClip");
    for address in list_at(v, "files").filter_map(Value::as_str).take(MAX_ATTACHMENTS) {
        let (id, path) = file_of(address);
        if m.attachments.iter().any(|a| matches!(a, Attachment::Shared { id: other, .. } if *other == id)) {
            continue;
        }
        m.attachments.push(Attachment::Shared {
            id,
            name: String::new(),
            path,
            link: None,
            size: None,
            mime: None,
            preview: None,
            audio: voice,
            voice,
            no_save: false,
        });
    }
    if list_at(v, "attachments").next().is_some() {
        m.attachments.push(Attachment::Card);
    }
}

/// A file by the address a message gives: its id, and the address, for what fetches it to judge
/// (`Client::is_file`); never a link a click would open. One that isn't plain text has no address.
fn file_of(address: &str) -> (String, Option<String>) {
    let plain = address.len() <= MAX_FILE_ADDRESS && address.bytes().all(|b| b.is_ascii_graphic());
    let named = address.rsplit_once(&format!("/{CONTENTS}")).map(|(_, id)| id).filter(|id| plain && webex_id_ok(id));
    (named.map_or_else(|| hashed(address), str::to_string), plain.then(|| address.to_string()))
}

/// What a page of messages proves of those that aren't in it, by how Webex gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Proof {
    /// Each row says which message it is, and none is newer than the one before it: one that isn't there
    /// isn't of its time.
    pub(super) whole: bool,
    /// Besides, each is older than the one before it: one that isn't there is gone.
    pub(super) strict: bool,
}

/// A page of `chat`'s messages as Webex lists them, the newest first, read at `now` (Webex's time): the
/// oldest first; and what it proves. One of another space is let go.
pub(super) fn page_of(items: &[Value], chat: &str, now: i64) -> (Vec<ChatMessage>, Proof) {
    let (mut out, mut after, mut seen) = (Vec::with_capacity(items.len()), now, HashSet::new());
    let (mut whole, mut strict, mut before) = (true, true, i64::MAX);
    for v in items {
        let Some(mut m) = message_of(v).filter(|m| m.chat.is_empty() || m.chat == chat) else {
            whole = false;
            continue;
        };
        m.chat = chat.to_string();
        if is_time(m.created, now) {
            whole &= m.created <= before;
            strict &= m.created < before;
            before = m.created;
        } else {
            strict = false;
            // No later than the message listed before it.
            m.created = after;
        }
        after = m.created;
        m.edited = m.edited.filter(|at| is_time(*at, now) && *at > m.created);
        m.modified = m.edited.unwrap_or(m.created);
        if seen.insert(m.id.clone()) {
            out.push(m);
        }
    }
    out.sort_by(|a, b| (a.created, &a.id).cmp(&(b.created, &b.id)));
    (out, Proof { whole, strict: whole && strict })
}

/// A member of a space; none without an id fit for use.
pub(super) fn member_of(v: &Value) -> Option<Member> {
    Some(Member {
        user_id: id_at(v, "personId")?,
        name: name_at(v, "personDisplayName"),
        address: name_at(v, "personEmail"),
        kind: String::new(),
        tenant_id: id_at(v, "personOrgId"),
        roles: if yes_at(v, "isModerator") { vec![MODERATOR.to_string()] } else { Vec::new() },
    })
}

/// Someone of the directory; a guest when they aren't of the organisation `org`. None without an id fit
/// for use, nor without a name or an address.
pub(super) fn person_of(v: &Value, org: &str) -> Option<Person> {
    let address = list_at(v, "emails").find_map(Value::as_str).map(one_line).unwrap_or_default();
    let name = Some(name_at(v, "displayName")).filter(|n| !n.is_empty()).unwrap_or_else(|| address.clone());
    let guest = org.is_empty() || text_at(v, "orgId") != Some(org);
    Some(Person { id: id_at(v, "id")?, name, address, guest, tenant: None }).filter(|p| !p.name.is_empty())
}

/// An answer of Webex's as hostile JSON (the `webex_chat` fuzz target): what of it passes for an id
/// stays one step of an address of the API, an address that makes a link makes one that is opened, and
/// what is read of a page is within its bounds. `Err` says what doesn't hold.
pub fn fuzz_answers(data: &[u8]) -> Result<(), String> {
    let Ok(v) = serde_json::from_slice::<Value>(data) else { return Ok(()) };
    rows_hold(&v)?;
    let (mut left, mut looked) = (vec![&v], 0);
    while let Some(v) = left.pop().filter(|_| looked < LOOKED) {
        looked += 1;
        match v {
            Value::Array(items) => left.extend(items),
            Value::Object(fields) => left.extend(fields.values()),
            Value::String(text) => {
                let address = format!("{API}/{text}");
                if webex_id_ok(text) && next_page_of(API, &address, &format!("<{address}>; rel=\"next\"")).as_deref() != Some(&address) {
                    return Err(format!("an id that isn't one step of an address: {text:?}"));
                }
                if let Some(name) = named_by(text).filter(|name| sanitize_filename(name) != *name || name.is_empty()) {
                    return Err(format!("a file's name that isn't its own safe name: {name:?}"));
                }
                for to in [AppLink::Im, AppLink::Call] {
                    if let Some(link) = app_link(to, text).filter(|link| !app_link_ok(link) || link.matches(['&', '=', '?', '#', ' ']).count() != 2) {
                        return Err(format!("a link to the application that says more: {link:?}"));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The rows of a page read each way.
fn rows_hold(v: &Value) -> Result<(), String> {
    /// Webex's time, as the answers of the seeds have it.
    const NOW: i64 = 1_798_000_000_000;
    let items: Vec<Value> = list_at(v, "items").take(LOOKED).cloned().collect();
    let name_ok = |n: &str| n.chars().count() <= NAME_CHARS && one_line(n) == n;
    let check = |ok: bool, what: &str| if ok { Ok(()) } else { Err(what.to_string()) };
    for v in &items {
        if let Some(s) = space_of(v).map(|s| within(s, NOW)) {
            check(webex_id_ok(&s.id) && s.title.as_deref().is_none_or(name_ok), "a space's id or title")?;
            check((0..=NOW + CLOCK_TOLERANCE_MS).contains(&s.activity) && (s.broken || s.title.is_some()), "a space's activity")?;
        }
        if let Some(m) = member_of(v) {
            check(webex_id_ok(&m.user_id) && name_ok(&m.name) && name_ok(&m.address), "a member")?;
        }
        if let Some(p) = person_of(v, "T1JH") {
            check(webex_id_ok(&p.id) && name_ok(&p.name) && !p.name.is_empty() && name_ok(&p.address), "a person")?;
        }
    }
    let chat = "Y2lzY29zcGFyazovL3VzL1JPT00vMQ";
    let (page, _) = page_of(&items, chat, NOW);
    let mut ids = HashSet::new();
    for m in &page {
        check(webex_id_ok(&m.id) && ids.insert(&m.id) && m.chat == chat, "a message's id or space")?;
        check(is_time(m.created, NOW) && m.edited.is_none_or(|at| is_time(at, NOW)), "a message's time")?;
        check(m.attachments.len() <= MAX_ATTACHMENTS + 1 && m.mentions.len() <= MAX_MENTIONS + 1, "what a message carries")?;
        check(m.body.blocks.len() <= MAX_BLOCKS && !(m.unshowable && !m.body.blocks.is_empty()), "a message's text")?;
        check(m.mentions.iter().all(|x| x.user_id.as_deref().is_some_and(webex_id_ok)), "a mention")?;
    }
    check(page.is_sorted_by_key(|m| m.created), "a page's order")
}
