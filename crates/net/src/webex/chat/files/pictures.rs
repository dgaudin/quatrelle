// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The images shared in the open space, for the window to show with their messages: asked for as they come
//! on screen, one at a time, and handed over in memory. Webex has no smaller image to give than the file.
//!
//! Nobody asked for one by a click: they leave [`SPARE`] requests of each minute to what is read and
//! written; a space left is no longer asked for its own. One the antivirus is still at, or that stopped on
//! its way, is asked for again a little later, [`TRIES`] times in all; one the antivirus stopped, or
//! couldn't look into, is refused. What couldn't be asked for (Webex away) is told "later": the window
//! asks again once it is back.

use quatrelle_model::pim::talk::PreviewAnswer;
use quatrelle_model::pim::webex::{Event, shows_picture};

use super::*;

/// The most images that wait: more than the engine asks for at once.
const WAITING: usize = 32;
/// How many requests of any minute they leave to the rest: the messages read and sent, the files' names.
const SPARE: usize = 25;
/// How many times one is asked for, when Webex says to come back or it stops on its way.
const TRIES: u32 = 4;
/// How long until the next time, in seconds, when Webex doesn't say, and at least and at most.
const AGAIN: u64 = 10;
const SOONEST: u64 = 2;
const LATEST: u64 = 60;

/// An image on its way, or that waits.
#[derive(Debug)]
struct Unseen {
    chat: String,
    file: String,
    address: String,
    tries: u32,
    not_before: Duration,
}

#[derive(Default)]
pub(super) struct Pictures {
    getting: Option<Unseen>,
    waiting: VecDeque<Unseen>,
}

#[cfg(test)]
impl Pictures {
    pub(super) fn on_its_way(&self) -> bool {
        self.getting.is_some()
    }
}

/// The image `file` of `message` is on screen: answered by [`Event::Preview`].
pub(in crate::webex::chat) fn show(w: &mut Worker, chat: String, message: &str, file: String) {
    let p = &w.files.pictures;
    if p.getting.iter().chain(&p.waiting).any(|u| u.chat == chat && u.file == file) {
        return;
    }
    if p.waiting.len() >= WAITING || w.open.as_deref() != Some(chat.as_str()) {
        return tell(w, chat, file, PreviewAnswer::Later);
    }
    let message = w.sync.spaces.get(&chat).and_then(|r| w.copy.message(r, message)).filter(|m| m.deleted.is_none());
    let address = message.iter().flat_map(|m| &m.attachments).find_map(|a| match a {
        Attachment::Shared { id, path: Some(path), .. } if *id == file && shows_picture(a) && w.api.has_file(path) => Some(path.clone()),
        _ => None,
    });
    let Some(address) = address else { return tell(w, chat, file, PreviewAnswer::Refused) };
    w.files.pictures.waiting.push_back(Unseen { chat, file, address, tries: 0, not_before: Duration::ZERO });
    next(w);
}

/// The next image goes, when none does.
pub(super) fn next(w: &mut Worker) -> Turn {
    let open = w.open.clone();
    // Nobody looks at those of a space left.
    w.files.pictures.waiting.retain(|u| open.as_ref() == Some(&u.chat));
    if w.files.pictures.waiting.is_empty() {
        return Turn::Idle(None);
    }
    // (Told to wait, they do: nothing would say when to ask again.)
    if w.offline || w.theirs != Some(true) {
        for u in std::mem::take(&mut w.files.pictures.waiting) {
            tell(w, u.chat, u.file, PreviewAnswer::Later);
        }
        return Turn::Idle(None);
    }
    let now = w.now();
    if w.files.pictures.getting.is_some() || w.blocked().is_some() {
        return Turn::Idle(None);
    }
    if let Some(wait) = w.pace.may_ask_leaving(SPARE, now) {
        return Turn::Idle(Some(wait));
    }
    let p = &mut w.files.pictures;
    let Some(i) = p.waiting.iter().position(|u| u.not_before <= now) else {
        return Turn::Idle(p.waiting.iter().map(|u| u.not_before.saturating_sub(now)).min());
    };
    let Some(u) = p.waiting.remove(i) else { return Turn::Idle(None) };
    let mut line = w.api.line(w.d.clock.clone(), w.files.stop.clone());
    let address = u.address.clone();
    let panicked = News::Seen(Err(NotFetched::Why(FileWhy::Refused, None)));
    if on_a_thread(w, "picture", panicked, move || News::Seen(line.picture(&address))) {
        w.files.pictures.getting = Some(u);
    } else {
        tell(w, u.chat, u.file, PreviewAnswer::Later);
    }
    Turn::Worked
}

/// The image on its way came to this.
pub(super) fn seen(w: &mut Worker, result: Result<Vec<u8>, NotFetched>) {
    let Some(mut u) = w.files.pictures.getting.take() else { return };
    // How long until the next time, and what is told once it was asked for often enough.
    let (wait, answer) = match result {
        Ok(bytes) => (None, PreviewAnswer::Bytes { bytes }),
        Err(NotFetched::Scanning(wait)) => (Some(wait), PreviewAnswer::Refused),
        Err(NotFetched::Why(FileWhy::Offline | FileWhy::Stalled | FileWhy::Busy, _)) => (Some(None), PreviewAnswer::Refused),
        Err(NotFetched::Why(..)) => (None, PreviewAnswer::Refused),
        Err(NotFetched::Api(e)) => {
            w.trouble(&e);
            (Some(None), PreviewAnswer::Later)
        }
    };
    u.tries = u.tries.saturating_add(1);
    match wait.filter(|_| u.tries < TRIES) {
        Some(wait) => {
            u.not_before = w.now().saturating_add(Duration::from_secs(wait.unwrap_or(AGAIN).clamp(SOONEST, LATEST)));
            w.files.pictures.waiting.push_back(u);
        }
        None => tell(w, u.chat, u.file, answer),
    }
    next(w);
}

fn tell(w: &Worker, chat: String, attachment: String, answer: PreviewAnswer) {
    w.emit(Event::Preview { chat, attachment, answer });
}
