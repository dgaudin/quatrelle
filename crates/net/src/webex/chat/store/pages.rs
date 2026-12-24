// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The messages of a space, oldest page first, in pages of at most [`PAGE`] and at most [`MAX_KEPT`] in
//! all (the oldest go first): `messages/<hash of the space>/<n>.json`. They are in the order they were
//! created ([`Key`]); one deleted keeps its place, with nothing of what it said.
//!
//! A page read back is as hostile as an answer of Webex's: no more than [`MAX_PAGE`] bytes of it, its
//! messages within their counts, its links of the web alone, its names and quoted lines each on one line
//! ([`cleaned`]). One that would weigh more is written as several.
//!
//! The copy has no hole nobody knows of: a page that doesn't meet what it has leaves a [`Gap`], and what
//! is before one isn't given until it is filled ([`Copy::last_pages`], [`Copy::before`]).

use std::collections::{BTreeMap, HashMap, HashSet};

use quatrelle_mime::{sanitize_filename, web_address};
use quatrelle_model::pim::teams::{
    Attachment, ChatMessage, MAX_ATTACHMENTS, MAX_BLOCKS, MAX_MENTIONS, QUOTE_CHARS, Quote, Requote, Sender, one_line, short_line,
};
use quatrelle_model::pim::webex::assumed::LAG_MS;
use quatrelle_model::pim::webex::{MAX_KEPT, webex_id_ok};
use quatrelle_store::Result;

use super::spaces::{Key, PageRef, SpaceRecord, space_file};
use super::{Copy, hashed, json};

/// The most messages of a page.
pub(super) const PAGE: usize = 100;
/// The most bytes of a page read back, and those past which one is written as two: what is said of its
/// messages later (a quote, a file's name) still fits.
const MAX_PAGE: usize = 2 << 20;
const HEAVY: usize = 1 << 20;
/// The most pages of a space.
pub(super) const MAX_PAGES: usize = MAX_KEPT / PAGE + 10;

/// Where the pages of the space `id` are.
pub(super) fn folder(id: &str) -> String {
    format!("messages/{}", hashed(id))
}

fn page_key(id: &str, key: u32) -> String {
    format!("{}/{key}.json", folder(id))
}

/// Where `m` is in its space.
pub(in crate::webex::chat) fn key_of(m: &ChatMessage) -> Key {
    Key { at: m.created, id: m.id.clone() }
}

/// What messages put in the copy changed in it, oldest first.
#[derive(Debug, Default, PartialEq)]
pub(in crate::webex::chat) struct Upserted {
    /// Those it didn't have.
    pub(in crate::webex::chat) new: Vec<ChatMessage>,
    /// Those it had and that are otherwise now; those that quote one of them with them.
    pub(in crate::webex::chat) changed: Vec<ChatMessage>,
}

/// `new`, said by Webex at `now`, in the place of `old`, the same message: what the copy knows better
/// stays.
fn settled(old: &ChatMessage, new: &ChatMessage, now: i64) -> ChatMessage {
    if new.deleted.is_none() {
        // Deleted a moment ago, and still in a listing of Webex's.
        let lingers = old.deleted.is_some_and(|at| now.saturating_sub(at) < LAG_MS);
        if lingers || (new.unshowable && !old.unshowable && old.deleted.is_none()) {
            return old.clone();
        }
    }
    let mut m = new.clone().in_place_of(old);
    m.created = old.created;
    for a in &mut m.attachments {
        let Attachment::Shared { id, name, size, mime, .. } = a else { continue };
        let known = old.attachments.iter().find(|b| matches!(b, Attachment::Shared { id: other, .. } if other == id));
        // What a file is called comes from its address, asked once.
        if name.is_empty()
            && let Some(known) = known
        {
            *a = known.clone();
        } else if let (Some(Attachment::Shared { size: s, mime: t, .. }), true) = (known, size.is_none() || mime.is_none()) {
            *size = size.or(*s);
            *mime = mime.take().or_else(|| t.clone());
        }
    }
    if let (Some(q), Some(before)) = (&mut m.quoted, &old.quoted)
        && q.id == before.id
        && q.line.is_empty()
        && !q.deleted
    {
        *q = before.clone();
    }
    m
}

/// `m`, read back from the copy, as it would be from Webex.
fn cleaned(m: &mut ChatMessage) {
    m.body.blocks.truncate(MAX_BLOCKS);
    m.mentions.truncate(MAX_MENTIONS + 1);
    m.attachments.truncate(MAX_ATTACHMENTS + 1);
    for run in m.body.blocks.iter_mut().flat_map(|b| &mut b.runs) {
        run.link = run.link.take().and_then(|link| web_address(&link));
        (run.hosted, run.outside, run.attachment) = (None, None, None);
    }
    let named = |s: &mut Sender| {
        if let Sender::User { name, .. } = s {
            *name = one_line(name);
        }
    };
    named(&mut m.sender);
    if let Some(q) = &mut m.quoted {
        named(&mut q.sender);
        q.line = short_line(&q.line, QUOTE_CHARS);
    }
    for a in &mut m.attachments {
        if let Attachment::Shared { name, link, .. } = a {
            *link = None;
            if !name.is_empty() {
                *name = sanitize_filename(name);
            }
        }
    }
}

/// `all` in pages, as each is written: at most [`PAGE`] messages, and no more than [`HEAVY`] bytes but for
/// one alone.
fn in_pages(all: &[ChatMessage]) -> Result<Vec<(&[ChatMessage], Vec<u8>)>> {
    let (mut left, mut out): (Vec<&[ChatMessage]>, Vec<_>) = (all.chunks(PAGE).rev().collect(), Vec::new());
    while let Some(page) = left.pop() {
        let bytes = json("page", page)?;
        if bytes.len() > HEAVY && page.len() > 1 {
            let (first, rest) = page.split_at(page.len() / 2);
            left.extend([rest, first]);
        } else {
            out.push((page, bytes));
        }
    }
    Ok(out)
}

/// `m` as another one quotes it.
pub(in crate::webex::chat) fn quote_of(m: &ChatMessage) -> Quote {
    let deleted = m.deleted.is_some();
    let line = if deleted { String::new() } else { short_line(&m.plain_or_files(), QUOTE_CHARS) };
    Quote { id: m.id.clone(), sender: m.sender.clone(), line, deleted, ..Quote::default() }
}

/// Whether `m` quotes a message nothing is known of yet.
pub(in crate::webex::chat) fn quotes_unknown(m: &ChatMessage) -> Option<&str> {
    m.quoted.as_ref().filter(|q| q.line.is_empty() && !q.deleted && q.sender == Sender::Nobody).map(|q| q.id.as_str())
}

impl Copy {
    /// A page's messages: those of the space with an id, within their bounds, oldest first.
    fn page(&self, id: &str, key: u32) -> Vec<ChatMessage> {
        let Some(bytes) = self.read_within(&page_key(id, key), MAX_PAGE) else { return Vec::new() };
        let mut all: Vec<ChatMessage> = serde_json::from_slice(&bytes).unwrap_or_default();
        let mut seen = HashSet::new();
        all.retain(|m| m.chat == id && webex_id_ok(&m.id) && m.created > 0 && seen.insert(m.id.clone()));
        all.truncate(PAGE);
        all.iter_mut().for_each(cleaned);
        all.sort_by_cached_key(key_of);
        all
    }

    /// The newest messages created at `at` or before, `max` at most, without a hole; oldest first. That
    /// one moment is in it, as another message may be of it.
    pub(in crate::webex::chat) fn before(&self, r: &SpaceRecord, at: i64, max: usize) -> Vec<ChatMessage> {
        let from = r.gap.as_ref().map(|g| g.above.clone()).unwrap_or_default();
        let mut out: Vec<ChatMessage> = Vec::new();
        for (i, p) in r.pages.iter().enumerate().rev() {
            if out.len() >= max || r.pages.get(i.saturating_add(1)).is_some_and(|next| next.first <= from) {
                break;
            }
            if p.first.at > at {
                continue;
            }
            let mut page = self.page(&r.space.id, p.key);
            page.retain(|m| m.created <= at && key_of(m) >= from);
            page.append(&mut out);
            out = page;
        }
        // As they are, unless the record lies about its pages.
        if !out.is_sorted_by(|a, b| (a.created, &a.id) < (b.created, &b.id)) {
            out.sort_by_cached_key(key_of);
            out.dedup_by(|a, b| a.id == b.id);
        }
        let extra = out.len().saturating_sub(max);
        out.drain(..extra);
        out
    }

    /// The newest messages of the space, `max` at most, without a hole; oldest first.
    pub(in crate::webex::chat) fn last_pages(&self, r: &SpaceRecord, max: usize) -> Vec<ChatMessage> {
        self.before(r, i64::MAX, max)
    }

    /// The message `id` of the space, when the copy has it.
    pub(in crate::webex::chat) fn message(&self, r: &SpaceRecord, id: &str) -> Option<ChatMessage> {
        r.pages.iter().rev().find_map(|p| self.page(&r.space.id, p.key).into_iter().find(|m| m.id == id))
    }

    /// Those of the messages `ids` of the space that the copy has, its pages read once for all of them.
    pub(in crate::webex::chat) fn messages(&self, r: &SpaceRecord, ids: &HashSet<&str>) -> Vec<ChatMessage> {
        let mut out: Vec<ChatMessage> = Vec::new();
        for p in r.pages.iter().rev() {
            if out.len() >= ids.len() {
                break;
            }
            out.extend(self.page(&r.space.id, p.key).into_iter().filter(|m| ids.contains(m.id.as_str())));
        }
        out
    }

    /// The messages from `low` to `high`, neither of them.
    pub(in crate::webex::chat) fn between(&self, r: &SpaceRecord, low: &Key, high: &Key) -> Vec<ChatMessage> {
        let from = r.pages.iter().rposition(|p| p.first <= *low).unwrap_or(0);
        let mut out = Vec::new();
        for p in r.pages.iter().skip(from).take_while(|p| p.first < *high) {
            out.extend(self.page(&r.space.id, p.key).into_iter().filter(|m| {
                let key = key_of(m);
                key > *low && key < *high
            }));
        }
        out
    }

    /// How many messages someone else than `me` wrote after `mark`, without a hole.
    pub(in crate::webex::chat) fn unread(&self, r: &SpaceRecord, me: &str) -> u32 {
        let from = r.gap.as_ref().map(|g| g.above.clone()).unwrap_or_default().max(r.mark.clone());
        let first = r.pages.iter().rposition(|p| p.first <= from).unwrap_or(0);
        let mut n = 0u32;
        for p in r.pages.iter().skip(first) {
            let theirs = |m: &&ChatMessage| {
                let key = key_of(m);
                key > r.mark && key >= from && m.deleted.is_none() && !matches!(&m.sender, Sender::User { id, .. } if id == me)
            };
            let page = self.page(&r.space.id, p.key);
            n = n.saturating_add(u32::try_from(page.iter().filter(theirs).count()).unwrap_or(u32::MAX));
        }
        n
    }

    /// `messages`, as Webex says them at `now` (its time, in milliseconds), put in their places: those the
    /// copy has are replaced where they are, the others added. `r` is changed only when all of it is
    /// written.
    pub(in crate::webex::chat) fn upsert(&self, r: &mut SpaceRecord, messages: Vec<ChatMessage>, now: i64) -> Result<Upserted> {
        let id = r.space.id.clone();
        let mut new = messages;
        let mut seen = HashSet::new();
        new.retain(|m| m.chat == id && webex_id_ok(&m.id) && m.created > 0 && seen.insert(m.id.clone()));
        new.sort_by_cached_key(key_of);
        let (Some(low), Some(high), true) = (new.first().map(key_of), new.last().map(key_of), webex_id_ok(&id)) else {
            return Ok(Upserted::default());
        };
        let mut rec = r.clone();
        // The pages these fall in; the first one, when they are before it and it has room.
        let from = rec.pages.iter().rposition(|p| p.first <= low).unwrap_or(0);
        let mut end = rec.pages.iter().rposition(|p| p.first <= high).map_or(0, |i| i.saturating_add(1));
        if end == 0 && rec.pages.first().is_some_and(|p| (p.count as usize) < PAGE) {
            end = 1;
        }
        let touched: Vec<PageRef> = rec.pages.drain(from.min(end)..end).collect();
        let kept: Vec<Vec<ChatMessage>> = touched.iter().map(|p| self.page(&id, p.key)).collect();
        let mut all: Vec<ChatMessage> = kept.iter().flatten().cloned().collect();
        let places: HashMap<String, usize> = all.iter().enumerate().map(|(i, m)| (m.id.clone(), i)).collect();
        let (mut added, mut changed) = (HashSet::new(), HashSet::new());
        for m in new {
            match places.get(&m.id).and_then(|i| all.get_mut(*i)) {
                Some(old) => {
                    let now = settled(old, &m, now);
                    if now != *old {
                        changed.insert(m.id);
                        *old = now;
                    }
                }
                None => {
                    added.insert(m.id.clone());
                    all.push(m);
                }
            }
        }
        if added.is_empty() && changed.is_empty() {
            return Ok(Upserted::default());
        }
        all.sort_by_cached_key(key_of);
        self.quote(r, &mut all, |m| added.contains(&m.id) || changed.contains(&m.id));
        let (mut files, mut pages, mut keys) = (Vec::new(), Vec::new(), touched.iter().map(|p| p.key));
        for (i, (chunk, bytes)) in in_pages(&all)?.into_iter().enumerate() {
            let key = keys.next().unwrap_or_else(|| {
                let key = rec.next_key;
                rec.next_key = rec.next_key.wrapping_add(1);
                key
            });
            if kept.get(i).is_none_or(|page| page != chunk) {
                files.push((page_key(&id, key), bytes));
            }
            let first = chunk.first().map(key_of).unwrap_or_default();
            pages.push(PageRef { key, first, count: u32::try_from(chunk.len()).unwrap_or(0) });
        }
        let mut gone: Vec<u32> = keys.collect();
        rec.pages.splice(from.min(end)..from.min(end), pages);
        while rec.pages.len() > 1 && (rec.pages.len() > MAX_PAGES || rec.pages.iter().map(|p| p.count as usize).sum::<usize>() > MAX_KEPT) {
            gone.push(rec.pages.remove(0).key);
            rec.more_before = true;
        }
        rec.gap.take_if(|g| rec.pages.first().is_some_and(|p| p.first >= g.above));
        files.push(space_file(&rec)?);
        self.write(&files)?;
        for key in gone {
            // A page left behind is an orphan, never read again.
            let _ = self.remove(&page_key(&id, key));
        }
        *r = rec;
        let mut done = Upserted::default();
        for m in all {
            if added.contains(&m.id) {
                done.new.push(m);
            } else if changed.contains(&m.id) {
                done.changed.push(m);
            }
        }
        done.changed.extend(self.requote(r, &done.changed)?);
        done.changed.sort_by_cached_key(key_of);
        Ok(done)
    }

    /// Each of `all` that is `asked` for and quotes a message nothing was known of is given what the copy
    /// has of it.
    fn quote(&self, r: &SpaceRecord, all: &mut [ChatMessage], asked: impl Fn(&ChatMessage) -> bool) {
        let mut wanted: BTreeMap<String, Option<Quote>> =
            all.iter().filter(|m| asked(m)).filter_map(quotes_unknown).map(|id| (id.to_string(), None)).collect();
        if wanted.is_empty() {
            return;
        }
        let find = |among: &[ChatMessage], wanted: &mut BTreeMap<String, Option<Quote>>| {
            for m in among {
                if let Some(q) = wanted.get_mut(&m.id) {
                    *q = Some(quote_of(m));
                }
            }
        };
        find(all, &mut wanted);
        for p in r.pages.iter().rev() {
            if wanted.values().all(Option::is_some) {
                break;
            }
            find(&self.page(&r.space.id, p.key), &mut wanted);
        }
        for m in all.iter_mut().filter(|m| asked(m)) {
            if let Some(Some(q)) = quotes_unknown(m).and_then(|id| wanted.get(id)) {
                m.quoted = Some(q.clone());
            }
        }
    }

    /// What `changes` (edits, deletions) say of the messages that quote them: those, as they are now.
    fn requote(&self, r: &SpaceRecord, changes: &[ChatMessage]) -> Result<Vec<ChatMessage>> {
        let says = Requote::of(changes);
        let Some(first) = changes.iter().map(key_of).min().filter(|_| !says.is_empty()) else { return Ok(Vec::new()) };
        let (mut files, mut done) = (Vec::new(), Vec::new());
        let told: HashSet<&str> = changes.iter().map(|m| m.id.as_str()).collect();
        for p in r.pages.iter().skip(r.pages.iter().rposition(|p| p.first <= first).unwrap_or(0)) {
            let mut page = self.page(&r.space.id, p.key);
            let mut touched = false;
            for m in &mut page {
                if says.apply(m) {
                    touched = true;
                    if !told.contains(m.id.as_str()) {
                        done.push(m.clone());
                    }
                }
            }
            if touched {
                files.push((page_key(&r.space.id, p.key), json("page", &page)?));
            }
        }
        self.write(&files)?;
        Ok(done)
    }

    /// The messages `ids` are deleted, since `at` (milliseconds): each keeps its place and who wrote it,
    /// and no word. What changed, with those that quote them.
    pub(in crate::webex::chat) fn delete_messages(&self, r: &mut SpaceRecord, ids: &[String], at: i64) -> Result<Vec<ChatMessage>> {
        let mut changed = Vec::new();
        for id in ids {
            let Some(m) = self.message(r, id).filter(|m| m.deleted.is_none()) else { continue };
            let gone = ChatMessage {
                id: m.id,
                chat: m.chat,
                sender: m.sender,
                created: m.created,
                modified: at,
                deleted: Some(at),
                kind: m.kind,
                thread: m.thread,
                ..ChatMessage::default()
            };
            changed.extend(self.upsert(r, vec![gone], at)?.changed);
        }
        Ok(changed)
    }

    /// The messages before `from` let go: Webex has them still.
    pub(in crate::webex::chat) fn cut_before(&self, r: &mut SpaceRecord, from: &Key) -> Result<()> {
        let mut rec = r.clone();
        let id = rec.space.id.clone();
        let at = rec.pages.iter().rposition(|p| p.first <= *from).unwrap_or(0);
        let mut gone: Vec<PageRef> = rec.pages.drain(..at).collect();
        let mut files = Vec::new();
        if let Some(p) = rec.pages.first_mut().filter(|p| p.first < *from) {
            let mut page = self.page(&id, p.key);
            page.retain(|m| key_of(m) >= *from);
            match page.first() {
                Some(first) => {
                    (p.first, p.count) = (key_of(first), u32::try_from(page.len()).unwrap_or(0));
                    files.push((page_key(&id, p.key), json("page", &page)?));
                }
                None => gone.push(rec.pages.remove(0)),
            }
        }
        (rec.gap, rec.more_before) = (None, true);
        files.push(space_file(&rec)?);
        self.write(&files)?;
        for p in gone {
            let _ = self.remove(&page_key(&id, p.key));
        }
        *r = rec;
        Ok(())
    }
}
