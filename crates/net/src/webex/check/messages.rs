// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A space's messages: how many come in a page by how many are asked for, what they carry, how a
//! mention is written, and what replies answer; then its members, a file's head, and where the
//! photos are.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::super::client::Pages;
use super::spaces::{Listed, Space};
use super::*;

/// The pages asked for, by their size: what a chat would read at first, then more, to find the most
/// Webex gives.
const SIZES: [usize; 4] = [50, 100, 200, 1000];
/// The recent spaces looked into for one with a full page.
const TRIED: usize = 3;
/// The members asked for, and the people whose photo is looked for.
const MEMBERS: usize = 500;
const PEOPLE: usize = 40;
/// The first messages of threads asked for by their id, when they aren't among those read.
const PARENTS: usize = 2;
/// The headers of a file's head worth telling.
const FILE_HEADERS: [&str; 9] =
    ["Content-Type", "Content-Length", "Content-Disposition", "Accept-Ranges", "Cache-Control", "ETag", "Last-Modified", "Retry-After", "Location"];

/// The space read.
pub(super) struct Read {
    pub(super) space: String,
    /// Its `lastActivity` before its messages were read.
    pub(super) at: Option<i64>,
}

/// What the messages read hold.
#[derive(Default)]
pub(super) struct Tally {
    /// Each message's id, and the one it answers.
    answers: HashMap<String, Option<String>>,
    with: [usize; FIELDS.len()],
    /// With only plain text: neither HTML nor Markdown.
    plain: usize,
    damaged: usize,
    mentions: ByName,
    file_hosts: ByName,
    file: Option<String>,
    order: Order,
}

/// In which order the longest page came.
#[derive(Default)]
struct Order {
    /// How many messages it had, and how many of them say no time.
    n: usize,
    untimed: usize,
    /// How many came with a time: newer than the one before them, or of the same moment.
    timed: usize,
    newer: usize,
    same: usize,
}

impl Order {
    fn of(items: &[Value]) -> Order {
        let mut order = Order { n: items.len(), ..Order::default() };
        let mut before: Option<i64> = None;
        for m in items {
            let Some(at) = time_at(m, "created") else {
                order.untimed += 1;
                continue;
            };
            order.timed += 1;
            order.newer += usize::from(before.is_some_and(|b| at > b));
            order.same += usize::from(before == Some(at));
            before = Some(at);
        }
        order
    }
}

/// The fields counted.
const FIELDS: [&str; 9] = ["text", "html", "markdown", "parentId", "files", "attachments", "updated", "mentionedPeople", "mentionedGroups"];

impl Tally {
    /// Count a page's messages, and note its order when it is the longest.
    fn page(&mut self, items: &[Value], is_file: impl Fn(&str) -> bool) {
        items.iter().for_each(|m| self.add(m, &is_file));
        if items.len() > self.order.n {
            self.order = Order::of(items);
        }
    }

    /// Count a message, once.
    fn add(&mut self, m: &Value, is_file: impl Fn(&str) -> bool) {
        let id = id_at(m, "id");
        if let Some(id) = &id {
            if self.answers.contains_key(id) {
                return;
            }
            self.answers.insert(id.clone(), text_at(m, "parentId").filter(|p| valid_id(p)).map(str::to_string));
        }
        let has = |field: &str| match field {
            "files" | "attachments" | "mentionedPeople" | "mentionedGroups" => some_at(m, field),
            _ => text_at(m, field).is_some(),
        };
        for (n, field) in self.with.iter_mut().zip(FIELDS) {
            *n += usize::from(has(field));
        }
        self.plain += usize::from(has("text") && !has("html") && !has("markdown"));
        self.damaged += usize::from(id.is_none() || m.get("errors").is_some_and(|e| !e.is_null()));
        if has("mentionedPeople") || has("mentionedGroups") {
            match text_at(m, "html") {
                None => self.mentions.add("no html".into()),
                Some(html) => tags_of(html).into_iter().for_each(|tag| self.mentions.add(tag)),
            }
        }
        for file in m.get("files").and_then(Value::as_array).into_iter().flatten().take(20).filter_map(Value::as_str) {
            self.file_hosts.add(host_of(file));
            if self.file.is_none() && is_file(file) {
                self.file = Some(file.to_string());
            }
        }
    }
}

/// A page of a space's messages.
struct MessagePage {
    items: Vec<Value>,
    more: bool,
    took: Duration,
}

impl<S: SignIn> Check<'_, S> {
    fn message_page(&mut self, space: &str, max: usize) -> Result<MessagePage, CallError> {
        let mut pages = Pages::new(&format!("messages?roomId={space}&max={max}"), 1);
        let page = self.ask(|c| c.page(&mut pages).unwrap_or(Err(CallError::Unreadable)))?;
        Ok(MessagePage { items: page.items, more: pages.more() || pages.odd.is_some(), took: page.took })
    }

    /// The space's messages, by pages of each size; `None`: none could be read.
    pub(super) fn messages(&mut self, space: &Space, listed: &Listed, tally: &mut Tally) -> Option<Read> {
        let candidates = match space {
            Space::Given(id, _) => vec![id.clone()],
            Space::Recent => listed.candidates().into_iter().take(TRIED).collect(),
        };
        let first = SIZES.first().copied().unwrap_or(50);
        // The first with a full page, else the one with the most.
        let (mut best, mut failed): (Option<(String, usize, bool, Duration)>, Option<CallError>) = (None, None);
        for id in candidates {
            match self.message_page(&id, first) {
                Err(e) => failed = Some(e),
                Ok(page) => {
                    tally.page(&page.items, |a| self.client.is_file(a));
                    self.checked.read.push(listed.place(&id));
                    if best.as_ref().is_none_or(|(_, n, _, _)| page.items.len() > *n) {
                        best = Some((id, page.items.len(), page.more, page.took));
                    }
                }
            }
            if best.as_ref().is_some_and(|(_, n, more, _)| *n >= first || *more) {
                break;
            }
        }
        let Some((id, got, more, took)) = best else {
            let why = failed.as_ref().map_or("no space to read".to_string(), why);
            self.say(format!("messages: no ({why})"));
            return None;
        };
        let at = match space {
            Space::Given(_, at) => *at,
            Space::Recent => listed.at(&id),
        };
        self.say(format!("messages, spaces read: {}", self.checked.read.len()));
        self.say(format!("messages, {first} asked for: {got} given in {} (more {})", ms(took), yes(more)));
        if got >= first || more {
            self.larger_pages(&id, tally);
        } else {
            self.say(format!("messages, more asked for: not tried, the space holds fewer than {first} (--space names a busier one)"));
        }
        self.what_they_hold(tally);
        self.replies(tally);
        Some(Read { space: id, at })
    }

    fn larger_pages(&mut self, id: &str, tally: &mut Tally) {
        for max in SIZES.into_iter().skip(1) {
            let line = match self.message_page(id, max) {
                Err(e) => format!("no ({})", why(&e)),
                Ok(page) => {
                    tally.page(&page.items, |a| self.client.is_file(a));
                    format!("{} given in {} (more {})", page.items.len(), ms(page.took), yes(page.more))
                }
            };
            self.say(format!("messages, {max} asked for: {line}"));
        }
    }

    fn what_they_hold(&mut self, t: &Tally) {
        let Order { untimed, timed, newer, same, .. } = t.order;
        if timed > 1 {
            let in_order = if newer == 0 { "yes (".to_string() } else { format!("no ({newer} of {} out of order; ", timed - 1) };
            self.say(format!("messages, the newest first: {in_order}of the same moment {same}, without a time {untimed})"));
        }
        let with: Vec<String> = FIELDS.iter().zip(t.with).map(|(field, n)| format!("{field} {n}")).collect();
        self.say(format!("messages looked at: {}, with {}", t.answers.len(), with.join(", ")));
        self.say(format!("messages with text alone, neither html nor markdown: {}; damaged: {}", t.plain, t.damaged));
        self.say(format!("tags of the html of those that mention someone: {}", counted(&t.mentions)));
    }

    /// Replies: how many, whether one answers another, and what became of the messages they answer
    /// that aren't among those read.
    fn replies(&mut self, t: &Tally) {
        let mut answered: Vec<&String> = t.answers.values().flatten().collect::<HashSet<_>>().into_iter().collect();
        answered.sort();
        let is_reply = |id: &String| t.answers.get(id).is_some_and(Option::is_some);
        let nested = t.answers.values().flatten().filter(|p| is_reply(p)).count();
        let away: Vec<&String> = answered.iter().copied().filter(|p| !t.answers.contains_key(*p)).collect();
        let (mut found, mut nested_away) = (ByName::default(), 0usize);
        for id in away.iter().take(PARENTS) {
            match self.ask(|c| c.get(&format!("messages/{id}"))) {
                Ok(a) => {
                    nested_away += usize::from(text_at(&a.body, "parentId").is_some());
                    found.add("there".into());
                }
                Err(e) => found.add(why(&e)),
            }
        }
        let asked = if away.is_empty() { String::new() } else { format!(" (asked for {}: {})", away.len().min(PARENTS), counted(&found)) };
        self.say(format!(
            "replies: to {} messages; a reply to a reply seen: {}; answering a message not among those read: {}{asked}",
            answered.len(),
            yes(nested + nested_away > 0),
            away.len()
        ));
    }

    /// The space's members, what is said of each, and how many are of another organisation; their
    /// ids.
    pub(super) fn members(&mut self, space: &str) -> Vec<String> {
        let mut pages = Pages::new(&format!("memberships?roomId={space}&max={MEMBERS}"), 1);
        let page = match self.ask(|c| c.page(&mut pages).unwrap_or(Err(CallError::Unreadable))) {
            Ok(page) => page,
            Err(e) => {
                self.say(format!("members: no ({})", why(&e)));
                return Vec::new();
            }
        };
        let with = |key: &str| page.items.iter().filter(|m| text_at(m, key).is_some()).count();
        let others = match &self.organisation {
            None => "not known".to_string(),
            Some(mine) => page.items.iter().filter(|m| text_at(m, "personOrgId").is_some_and(|o| o != mine)).count().to_string(),
        };
        let line = format!(
            "members: {} given in {} (more {}), with a name {}, an address {}, an organisation {}; of another organisation {others}",
            page.items.len(),
            ms(page.took),
            yes(pages.more() || pages.odd.is_some()),
            with("personDisplayName"),
            with("personEmail"),
            with("personOrgId")
        );
        self.say(line);
        page.items.iter().filter_map(|m| id_at(m, "personId")).take(PEOPLE).collect()
    }

    /// Where the files are, and what Webex says of one without its bytes.
    pub(super) fn files(&mut self, t: &Tally) {
        self.say(format!("files, the hosts of their addresses: {}", counted(&t.file_hosts)));
        let Some(file) = &t.file else {
            self.say("a file's head: not asked (no file at Webex's API among the messages looked at)");
            return;
        };
        let line = match self.ask(|c| c.file_head(file)) {
            Err(e) => format!("no ({})", why(&e)),
            Ok(head) => {
                let value = |name: &str| head.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
                let there: Vec<&str> = FILE_HEADERS.into_iter().filter(|name| value(name).is_some()).collect();
                let there = if there.is_empty() { "none of those looked for".to_string() } else { there.join(", ") };
                let to = value("Location").map_or(String::new(), |to| format!("; sent on to {}, not followed", host_of(to)));
                format!("HTTP {} in {}, headers: {there}{to}", head.status, ms(head.took))
            }
        };
        self.say(format!("a file's head: {line}"));
    }

    /// Where the photos of some members are: never asked for.
    pub(super) fn photos(&mut self, people: &[String]) {
        if people.is_empty() {
            return;
        }
        let ids = people.join(",");
        let line = match self.ask(|c| c.page(&mut Pages::new(&format!("people?id={ids}"), 1)).unwrap_or(Err(CallError::Unreadable))) {
            Err(e) => format!("no ({})", why(&e)),
            Ok(page) => {
                let mut hosts = ByName::default();
                let photos: Vec<&str> = page.items.iter().filter_map(|p| text_at(p, "avatar")).collect();
                photos.iter().for_each(|p| hosts.add(host_of(p)));
                format!(
                    "{} people asked for, {} given in {}, with a photo {}; hosts, none asked: {}",
                    people.len(),
                    page.items.len(),
                    ms(page.took),
                    photos.len(),
                    counted(&hosts)
                )
            }
        };
        self.say(format!("photos: {line}"));
    }
}
