// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A chat's incremental read: `lastModifiedDateTime gt` its watermark less 2 s (Graph's clocks
//! may differ by as much), a page a step; what changed goes in the copy, its unread messages
//! counted, and to the engine, `fresh` once the chat's first read is done. Once the pages are
//! read, the watermark moves to the newest change read, never past Graph's own clock and an hour.
//!
//! * A read stops at [`MESSAGE_PAGES`] pages, on a link already followed, or on a page that brings
//!   nothing new.
//! * A sender the chat's members don't have makes them read again before their messages go, once
//!   for that sender: who they are is the members' to say, not the message's.
//! * Refused (403, 404) from a chat's first read: Graph doesn't serve it here (tried again a day
//!   later); refused once read: the user is no longer in it.
//! * A message read deleted takes the user's changes to it still in the outbox with it
//!   (`outbox::gone`).

use super::news::say_news;
use super::strangers::{add_writers, is_strangers, is_whole, lone, users_word};
use super::*;
use crate::Result;
use crate::teams::graph::{Range, member_of, message_of};
use crate::teams::store::MAX_UNREAD;
use crate::teams::worker::with_ids;
use quatrelle_model::pim::teams::outside::assumed::MEMBERS_BY_EXPAND;
use quatrelle_model::pim::teams::{ChatMessage, Event, MAX_MEMBERS, MESSAGE_PAGES, Member, MessageKind};

/// The overlap of a read with the one before.
const OVERLAP_MS: i64 = 2_000;
/// How old the time a chat was read may be before a read that changed nothing writes it again.
const HOUR_MS: i64 = 3_600_000;
/// The latest time a range is asked from (the end of the year 9999).
const MAX_MS: i64 = 253_402_300_799_999;
/// The most reads held under way at once (a few, one per cadence, in practice).
const MAX_READS: usize = 64;

/// A chat's read under way.
#[derive(Default)]
pub(super) struct Read {
    /// The chat's first read: what it brings is the copy's start, not news.
    first: bool,
    /// Where its range starts: the watermark (held to Graph's clock), or the copy's start.
    start: i64,
    next: Option<String>,
    pages: usize,
    /// The links followed and the messages read, by keyed hashes.
    links: HashSet<u64>,
    ids: HashSet<u64>,
    /// The newest change read.
    newest: Option<i64>,
    changed: usize,
    /// Its pages are read.
    ended: bool,
    /// Messages from senders the members don't have, those senders, and which of the messages
    /// are news: sent once the members are read again.
    waiting: Option<(Vec<ChatMessage>, Vec<String>, Vec<ChatMessage>)>,
}

/// What a step of a read did.
pub(super) enum ReadStep {
    /// A request went, or the limiter holds the next: more to come.
    Asked,
    /// The read is over (`asked`: a request went in this step).
    Over { asked: bool },
}

/// A step of `chat`'s incremental read, one request at most: `Ok(true)` once the read is over
/// (the watermark moved, what changed sent), `Ok(false)` while a page is left (or the limiter
/// holds it: called again at a later turn). A refusal is dealt with here (the chat marked as
/// Graph doesn't serve it, or as left) and ends the read; any other failure is the caller's.
#[cfg(test)]
pub(crate) fn incremental(w: &mut Worker, chat: &str, now: Instant) -> Result<bool> {
    Ok(matches!(read_step(w, chat, now)?, ReadStep::Over { .. }))
}

pub(super) fn read_step(w: &mut Worker, chat: &str, now: Instant) -> Result<ReadStep> {
    if !w.sync.reads.contains_key(chat) {
        let Some(read) = begin(w, chat) else { return Ok(ReadStep::Over { asked: false }) };
        if w.sync.reads.len() >= MAX_READS {
            w.sync.reads.clear();
        }
        w.sync.reads.insert(chat.to_string(), read);
    }
    let waiting = w.sync.reads.get(chat).is_some_and(|r| r.waiting.is_some());
    let step = if waiting { strangers_step(w, chat, now) } else { page_step(w, chat, now) };
    if step.is_err() {
        w.sync.reads.remove(chat);
    }
    step
}

/// A read begun, from the chat's watermark, or from the copy's start (`S`, the server's time
/// when it began) for its first. A chat new since the copy's first listing is read from its last
/// message (the one that made it, say: a day back at most), and what that brings is news. Nothing
/// without Graph's clock to hold times to.
fn begin(w: &Worker, chat: &str) -> Option<Read> {
    let server = server_ms(w)?;
    let cap = server.saturating_add(CLOCK_TOLERANCE_MS);
    let copy = w.copy.as_ref()?;
    let r = copy.chat(chat)?;
    let news = r.watermark.is_none() && r.history_from.is_none() && copy.listed();
    let start = match r.watermark.or(r.history_from) {
        Some(at) => at,
        None if news => {
            let last = r.chat.preview.as_ref().map(|p| p.at).or(r.chat.last_activity).unwrap_or(server);
            last.max(server.saturating_sub(DAY_MS)).min(server)
        }
        None => server,
    };
    Some(Read { first: r.watermark.is_none() && !news, start: start.min(cap), ..Read::default() })
}

/// The next page of a read.
fn page_step(w: &mut Worker, chat: &str, now: Instant) -> Result<ReadStep> {
    let route = Route::Messages(w.key_of(chat));
    if !w.may(route, now) {
        return Ok(ReadStep::Asked);
    }
    let Some((start, next, first)) = w.sync.reads.get(chat).map(|r| (r.start, r.next.clone(), r.first)) else {
        return Ok(ReadStep::Over { asked: false });
    };
    let from = rfc3339(start.saturating_sub(OVERLAP_MS));
    let page = match w.request(route, now, |c| c.messages(chat, Range::After(&from), next.as_deref())) {
        Ok(page) => page,
        Err(e) if refusal(&e) => {
            w.sync.reads.remove(chat);
            refused(w, chat, &e);
            return Ok(ReadStep::Over { asked: true });
        }
        Err(e) => return Err(e),
    };
    #[cfg(test)]
    if w.hooks.trip_read.as_deref() == Some(chat) {
        panic!("a panic the test asked for");
    }
    let messages = with_ids(page.items.iter().take(MAX_PAGE_ITEMS).map(|v| message_of(chat, v)).collect());
    let keys: Vec<u64> = messages.iter().map(|m| w.key_of(&m.id)).collect();
    let next_key = page.next.as_deref().map(|n| w.key_of(n));
    let (changed, new) = match &w.copy {
        Some(copy) => copy.upsert_new(chat, &messages)?,
        None => Default::default(),
    };
    // A message Teams shows deleted takes the changes to it still to make with it.
    let deleted: Vec<&str> = changed.iter().filter(|m| m.deleted.is_some()).map(|m| m.id.as_str()).collect();
    crate::teams::outbox::gone(w, chat, &deleted);
    // Only what the copy didn't hold can be news: an edit of, or a reaction to, a message it held
    // (its newest too, whose time the watermark stands on) isn't, whenever it comes.
    let fresh: Vec<ChatMessage> = if first { Vec::new() } else { changed.iter().filter(|m| new.contains(&m.id)).cloned().collect() };
    count_unread(w, chat, &changed);
    let strangers = strangers(w, chat, &changed);
    let Some(read) = w.sync.reads.get_mut(chat) else { return Ok(ReadStep::Asked) };
    read.pages = read.pages.saturating_add(1);
    let mut news = false;
    for k in keys {
        news |= read.ids.insert(k);
    }
    read.newest = read.newest.max(messages.iter().map(|m| m.modified).max());
    read.changed = read.changed.saturating_add(changed.len());
    let more = news && read.pages < MESSAGE_PAGES;
    read.next = page.next.filter(|n| more && n.len() <= MAX_LINK && next_key.is_some_and(|k| read.links.insert(k)));
    read.ended = read.next.is_none();
    if !strangers.is_empty() {
        read.waiting = Some((changed, strangers, fresh));
        return Ok(ReadStep::Asked);
    }
    let ended = read.ended;
    say_messages(w, chat, &changed, !first, false);
    if !first {
        say_news(w, chat, &fresh, start.saturating_sub(OVERLAP_MS));
    }
    if ended {
        end(w, chat)?;
        return Ok(ReadStep::Over { asked: true });
    }
    Ok(ReadStep::Asked)
}

/// Messages from senders the members don't have: the members read again, then the messages go.
/// Should the members fail to come, the messages go all the same (in the copy already, they'd
/// never be read as news again), their senders External (the members don't have them), and the
/// failure is said.
fn strangers_step(w: &mut Worker, chat: &str, now: Instant) -> Result<ReadStep> {
    if !w.may(Route::Members, now) {
        return Ok(ReadStep::Asked);
    }
    let got = match read_members(w, chat, None, now) {
        Ok(false) => return Ok(ReadStep::Asked),
        got => got.map(|_| ()),
    };
    let Some(read) = w.sync.reads.get_mut(chat) else { return got.map(|()| ReadStep::Asked) };
    let Some((messages, senders, fresh)) = read.waiting.take() else { return got.map(|()| ReadStep::Asked) };
    let (first, ended, since) = (read.first, read.ended, read.start.saturating_sub(OVERLAP_MS));
    if got.is_ok() {
        look(w, chat, &senders);
    }
    say_messages(w, chat, &messages, !first, false);
    if !first {
        say_news(w, chat, &fresh, since);
    }
    got?;
    if ended {
        end(w, chat)?;
        return Ok(ReadStep::Over { asked: true });
    }
    Ok(ReadStep::Asked)
}

/// A read's pages are read: where it leaves the chat is kept ([`moved_on`]), and its row is sent
/// at once when it changed something (not at its round's end). After the first read of a chat the user
/// may have to accept, its history follows: they may have written in it before.
fn end(w: &mut Worker, chat: &str) -> Result<()> {
    let Some(read) = w.sync.reads.remove(chat) else { return Ok(()) };
    if w.copy
        .as_ref()
        .and_then(|c| c.chat(chat))
        .is_some_and(|r| r.watermark.is_none() && is_strangers(&r, &w.settings.object_id, &w.settings.tenant_id))
    {
        crate::teams::backfill::soon(w, chat);
    }
    let kept = moved_on(w, chat, &read);
    if read.changed > 0 {
        dirty(w, chat);
        flush(w);
    }
    kept
}

/// Where a read leaves its chat: the watermark to the newest change read (never past Graph's clock
/// and an hour, nor back), the time it was read, and a chat that was refused or left is served
/// again; its panics running are over. Written only when that changes something, or the time it
/// was read is an hour old: a chat read every three seconds isn't written every three seconds.
fn moved_on(w: &Worker, chat: &str, read: &Read) -> Result<()> {
    let Some(server) = server_ms(w) else { return Ok(()) };
    let cap = server.saturating_add(CLOCK_TOLERANCE_MS);
    let Some(copy) = &w.copy else { return Ok(()) };
    let Some(mut r) = copy.chat(chat) else { return Ok(()) };
    let watermark = Some(read.newest.map_or(read.start, |n| n.max(read.start)).min(cap));
    let back = r.chat.unreadable.is_some() || r.chat.left;
    let lately = r.read_at.is_some_and(|t| (0..HOUR_MS).contains(&server.saturating_sub(t)));
    if r.watermark != watermark || r.history_from.is_none() || back || r.panics != 0 || !lately {
        r.watermark = watermark;
        // Its history is what came before the read began.
        r.history_from.get_or_insert(read.start);
        r.read_at = Some(server);
        r.chat.unreadable = None;
        r.chat.left = false;
        r.panics = 0;
        copy.put_chat(&r)?;
    }
    if read.changed > 0 || read.pages > 1 || back {
        let again = if back { "; served again" } else { "" };
        log::info!("teams: conversation {}: {} messages changed, {} pages read{again}", w.hashed(chat), read.changed, read.pages);
    }
    Ok(())
}

/// Whether a failure is Graph refusing the chat itself: 403 or 404.
pub(crate) fn refusal(e: &NetError) -> bool {
    matches!(http_code(e), Some(403 | 404))
}

/// The HTTP status of a refusal as the client writes it (`HTTP 403 Forbidden`).
pub(crate) fn http_code(e: &NetError) -> Option<u16> {
    let NetError::Protocol(m) = e else { return None };
    let rest = m.strip_prefix("HTTP ")?;
    let code = rest.get(..3)?;
    let after = rest.get(3..)?;
    (code.bytes().all(|b| b.is_ascii_digit()) && (after.is_empty() || after.starts_with(' '))).then(|| code.parse().ok()).flatten()
}

/// A read refused. Never read before: Graph doesn't serve this chat here; it is listed all the
/// same and tried again a day later (server time). Read before: the user is no longer in it; it
/// is kept, read-only, and said.
pub(crate) fn refused(w: &mut Worker, chat: &str, e: &NetError) {
    let server = server_ms(w);
    let Some(copy) = &w.copy else { return };
    let Some(mut r) = copy.chat(chat) else { return };
    let gone = r.watermark.is_some() || r.chat.left;
    let said = r.chat.left;
    if gone {
        r.chat.left = true;
    } else if let Some(t) = server {
        r.chat.unreadable = Some(t);
    }
    if let Err(e) = copy.put_chat(&r) {
        log::warn!("teams: a conversation couldn't be kept: {}", kind(&NetError::Store(e)));
    }
    if gone {
        log::info!("teams: conversation {} is no longer the user's ({}); kept to read", w.hashed(chat), kind(e));
        if !said {
            w.say(Event::Removed { chat: chat.to_string() });
        }
        crate::teams::outbox::left(w, chat);
    } else {
        log::info!("teams: conversation {} isn't served here ({}); tried again in a day", w.hashed(chat), kind(e));
    }
}

/// A chat's members read again (`updated`: the list's `lastUpdatedDateTime`, kept with them).
/// Refused (403, 404), as Graph does for a chat another organisation made, or said to be the user alone where
/// someone else must be ([`lone`]): they are asked for with the
/// chat itself at the next step ([`MEMBERS_BY_EXPAND`]), once: `false`, called again. That refused too,
/// those read before stay; with none, the people are those who wrote ([`add_writers`]). Some of them only (Graph
/// says so, or one of them can't be read),
/// they are kept without the user, as those who wrote are: a list the user isn't in is never taken for all
/// of it ([`is_whole`]). The preview's
/// sender, still not among them, isn't looked for again. A chat the user asked for, its answer lost, is theirs
/// once its people are known ([`asked_for`]). Whether it is over.
///
/// [`asked_for`]: crate::teams::people::asked_for
pub(super) fn read_members(w: &mut Worker, chat: &str, updated: Option<Option<i64>>, now: Instant) -> Result<bool> {
    let key = w.key_of(chat);
    let whole = w.sync.members_whole.remove(&key);
    let got = w.request(Route::Members, now, |c| if whole { c.members_with_chat(chat) } else { c.members_all(chat).map(|m| (m, true)) });
    let Some(mut r) = w.copy.as_ref().and_then(|c| c.chat(chat)) else {
        return got.map_or_else(|e| if refusal(&e) { Ok(true) } else { Err(e) }, |_| Ok(true));
    };
    let (me, ours) = (w.settings.object_id.clone(), w.settings.tenant_id.clone());
    let another_way = |w: &mut Worker, why: String| {
        let asks = !whole && MEMBERS_BY_EXPAND && w.sync.members_whole.len() < MAX_CHATS;
        let then = if asks { "asked for with it" } else { "kept as they were" };
        log::info!("teams: the members of conversation {} were {why}; {then}", w.hashed(chat));
        asks && w.sync.members_whole.insert(key)
    };
    let members = match got {
        // Graph describes the chat, and says nobody in it.
        Ok((values, false)) if values.is_empty() => None,
        Ok((values, all)) => {
            let read: Vec<Member> = values.iter().filter_map(member_of).take(MAX_MEMBERS).collect();
            let all = all && read.len() == values.len().min(MAX_MEMBERS);
            let lone = lone(&r.chat, &read, &me, &ours);
            if lone && another_way(w, "the user alone".into()) {
                return Ok(false);
            }
            Some((read, all && !lone))
        }
        Err(e) if refusal(&e) => {
            if another_way(w, format!("refused ({})", kind(&e))) {
                return Ok(false);
            }
            None
        }
        Err(e) => return Err(e),
    };
    w.sync.members_named = members.is_some();
    let Some(copy) = &w.copy else { return Ok(true) };
    match members {
        Some((m, true)) => {
            r.chat.members = m;
            w.sync.members_unsaid.remove(&key);
        }
        // Graph never gave them, or not all of them (the user would be one): whoever wrote is known by that.
        some if some.is_some() || !is_whole(&r.chat.kind, &r.chat.members, &me) => {
            if let Some((m, _)) = some {
                r.chat.members = m.into_iter().filter(|m| !m.user_id.eq_ignore_ascii_case(&me)).collect();
            }
            add_writers(&mut r.chat.members, r.chat.preview.as_ref().map(|p| &p.sender), &copy.last_pages(chat, 2), &me);
            if w.sync.members_unsaid.len() < MAX_CHATS {
                w.sync.members_unsaid.insert(key);
            }
        }
        _ => {}
    }
    if let Some(u) = updated {
        r.chat.updated = u;
    }
    r.asked = true;
    if crate::teams::people::asked_for(w, &r) {
        r.known();
    }
    if let Some(copy) = &w.copy {
        copy.put_chat(&r)?;
    }
    if let Some(Sender::User { id, .. }) = r.chat.preview.as_ref().map(|p| &p.sender)
        && !r.chat.members.iter().any(|m| m.user_id.eq_ignore_ascii_case(id))
    {
        let id = id.clone();
        look(w, chat, &[id]);
    }
    Ok(true)
}

/// Whether `sender` was looked for among `chat`'s members already.
pub(super) fn looked(w: &Worker, chat: &str, sender: &str) -> bool {
    w.sync.looked.contains(&w.key_of(&format!("{chat}\0{sender}")))
}

/// Senders looked for among a chat's members: not again for them.
fn look(w: &mut Worker, chat: &str, senders: &[String]) {
    let keys: Vec<u64> = senders.iter().map(|s| w.key_of(&format!("{chat}\0{s}"))).collect();
    let looked = &mut w.sync.looked;
    if looked.len().saturating_add(keys.len()) > MAX_LOOKED {
        looked.clear();
    }
    looked.extend(keys);
}

/// The senders of `messages` the chat's members don't have, and not looked for yet.
fn strangers(w: &Worker, chat: &str, messages: &[ChatMessage]) -> Vec<String> {
    let Some(r) = w.copy.as_ref().and_then(|c| c.chat(chat)) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for m in messages {
        if let Sender::User { id, .. } = &m.sender
            && !r.chat.members.iter().any(|x| x.user_id.eq_ignore_ascii_case(id))
            && !out.contains(id)
            && !looked(w, chat, id)
        {
            out.push(id.clone());
        }
    }
    out
}

/// A chat's unread messages as `changed` come: one from someone else, made after the user last
/// read the chat and not deleted, counts (once, edited or not); one deleted no longer does.
///
/// They say too whether the user wrote in it: whoever is there is no stranger then, the history's
/// messages counting as any; and who is in it, where Graph doesn't.
pub(crate) fn count_unread(w: &mut Worker, chat: &str, changed: &[ChatMessage]) {
    if changed.is_empty() {
        return;
    }
    let Some(copy) = &w.copy else { return };
    let Some(mut r) = copy.chat(chat) else { return };
    let before = r.unread.clone();
    let after = r.last_read().unwrap_or(i64::MIN);
    for m in changed {
        r.unread.retain(|(id, _)| *id != m.id);
        let counts = theirs(&m.sender, &w.settings.object_id) && m.deleted.is_none() && m.kind == MessageKind::Message && m.created > after;
        if counts && r.unread.len() < MAX_UNREAD {
            r.unread.push((m.id.clone(), m.created));
        }
    }
    let written = r.vetted == Some(false) && users_word(changed, &w.settings.object_id);
    if written {
        r.known();
    }
    let mut moved = written;
    if w.sync.members_unsaid.contains(&w.key_of(chat)) {
        let people = r.chat.members.len();
        add_writers(&mut r.chat.members, None, changed, &w.settings.object_id);
        moved |= r.chat.members.len() != people;
    }
    if (moved || r.unread != before)
        && let Err(e) = copy.put_chat(&r)
    {
        log::warn!("teams: a conversation's unread messages couldn't be kept: {}", kind(&NetError::Store(e)));
    }
    if moved {
        dirty(w, chat);
    }
}

/// Whether a message is someone else's than the user's (`me`, their object id): a person's or an
/// application's; a system line is no one's.
pub(super) fn theirs(s: &Sender, me: &str) -> bool {
    match s {
        Sender::User { id, .. } | Sender::Guest { id, .. } | Sender::Federated { id, .. } => !me.is_empty() && !id.eq_ignore_ascii_case(me),
        Sender::App { .. } => true,
        Sender::Nobody | Sender::Deleted => false,
    }
}

/// Milliseconds since 1970 as a range's RFC 3339 time (`2026-10-30T09:12:34.567Z`), held to
/// the years 1970 to 9999.
pub(crate) fn rfc3339(ms: i64) -> String {
    let ms = ms.clamp(0, MAX_MS);
    let day = crate::graph::utc(ms.div_euclid(1000));
    format!("{}.{:03}Z", day.trim_end_matches('Z'), ms.rem_euclid(1000))
}
