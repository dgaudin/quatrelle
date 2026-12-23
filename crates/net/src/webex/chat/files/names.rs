// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the files of the open space are called, their types and their sizes: a message says none of it.
//! Each is asked for once its message is shown, the newest first, and kept in the copy with it.
//!
//! The person sees them, so they go at once, beside the requests nobody asked for: [`PER_MINUTE`] at
//! most, so that a space full of files leaves room for what is done meanwhile. One that Webex says
//! nothing of is asked for again when its space is opened again.

use super::*;
use crate::webex::chat::api::contents::{Head, Said};
use crate::webex::chat::sync;

/// The most files waiting for their name: past them, the oldest go.
const WAITING: usize = 40;
/// The most names asked for in a minute.
const PER_MINUTE: usize = 20;
const MINUTE: Duration = Duration::from_secs(60);
/// How many times a name is asked for, when Webex says to come back or can't be reached.
const TRIES: u32 = 3;
/// How long until the next time, in seconds, when Webex doesn't say, and at least and at most.
const AGAIN: u64 = 10;
const SOONEST: u64 = 5;
const LATEST: u64 = 60;

#[derive(Default)]
pub(super) struct Names {
    /// The space they are of.
    chat: String,
    waiting: VecDeque<Unnamed>,
    /// The files asked for since the space was opened, those that wait among them.
    asked: HashSet<(String, String)>,
    /// When those of the last minute were asked for.
    recent: VecDeque<Duration>,
}

/// A file whose name isn't known.
#[derive(Clone, Debug)]
struct Unnamed {
    message: String,
    file: String,
    address: String,
    tries: u32,
    not_before: Duration,
}

/// `messages` of `chat` are shown, oldest first: the names their files miss are to be asked for.
pub(in crate::webex::chat) fn shown(w: &mut Worker, chat: &str, messages: &[ChatMessage]) {
    if w.open.as_deref() != Some(chat) {
        return;
    }
    let api = &w.api;
    let n = &mut w.files.names;
    if n.chat != chat {
        *n = Names { chat: chat.to_string(), recent: std::mem::take(&mut n.recent), ..Names::default() };
    }
    for m in messages.iter().filter(|m| m.deleted.is_none()) {
        for a in &m.attachments {
            let Attachment::Shared { id, name, path: Some(address), .. } = a else { continue };
            let key = (m.id.clone(), id.clone());
            if name.is_empty() && api.has_file(address) && !n.asked.contains(&key) {
                n.asked.insert(key);
                n.waiting.push_front(Unnamed {
                    message: m.id.clone(),
                    file: id.clone(),
                    address: address.clone(),
                    tries: 0,
                    not_before: Duration::ZERO,
                });
            }
        }
    }
    while n.waiting.len() > WAITING {
        if let Some(u) = n.waiting.pop_back() {
            n.asked.remove(&(u.message, u.file));
        }
    }
}

/// The next name.
pub(super) fn turn(w: &mut Worker) -> Turn {
    let now = w.now();
    let n = &mut w.files.names;
    if w.open.as_deref() != Some(n.chat.as_str()) {
        // Shown again, they are asked for again.
        (n.chat, n.waiting, n.asked) = Default::default();
        return Turn::Idle(None);
    }
    let Some(soonest) = n.waiting.iter().map(|u| u.not_before).min() else { return Turn::Idle(None) };
    if soonest > now {
        return Turn::Idle(Some(soonest.saturating_sub(now)));
    }
    while n.recent.front().is_some_and(|at| at.saturating_add(MINUTE) <= now) {
        n.recent.pop_front();
    }
    if let Some(first) = n.recent.front().filter(|_| n.recent.len() >= PER_MINUTE) {
        return Turn::Idle(Some(first.saturating_add(MINUTE).saturating_sub(now)));
    }
    let Some(u) = n.waiting.iter().position(|u| u.not_before <= now).and_then(|i| n.waiting.remove(i)) else { return Turn::Idle(None) };
    n.recent.push_back(now);
    match w.ask(|api| api.file_said(&u.address)) {
        Ok(Head::Said(said)) => named(w, &u, said),
        Ok(Head::Later(wait)) => again(w, u, wait),
        Ok(Head::Nothing) => {}
        Err(ApiError::Busy { .. } | ApiError::Network | ApiError::SignIn) => again(w, u, Some(0)),
        Err(_) => {}
    }
    Turn::Worked
}

/// `u` is asked for once more, unless it was often enough.
fn again(w: &mut Worker, mut u: Unnamed, wait: Option<u64>) {
    u.tries = u.tries.saturating_add(1);
    if u.tries < TRIES {
        u.not_before = w.now().saturating_add(Duration::from_secs(wait.unwrap_or(AGAIN).clamp(SOONEST, LATEST)));
        w.files.names.waiting.push_back(u);
    }
}

/// What Webex says of a file: kept with its message, and shown.
fn named(w: &mut Worker, u: &Unnamed, said: Said) {
    let chat = w.files.names.chat.clone();
    let Some(called) = said.name else { return };
    let Some(mut m) = w.sync.spaces.get(&chat).and_then(|r| w.copy.message(r, &u.message)) else { return };
    for a in &mut m.attachments {
        if let Attachment::Shared { id, name, size, mime, .. } = a
            && *id == u.file
        {
            (*name, *size, *mime) = (called.clone(), said.size, said.mime.clone());
        }
    }
    sync::known(w, &chat, m);
}
