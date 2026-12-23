// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files shared together in the open conversation, with the words that go with them, as the engine
//! keeps them ([`Parcels`]): what is on its way (`talk.sendFiles`), how far it is, and what wasn't
//! shared, given back to the window with its words as the command was given them
//! ([`Session::take_talk_parcel_left`]).
//!
//! * The words are never let go in silence: gone with the last file, or given back with those that
//!   didn't go, or alone.
//! * An account whose worker stops has its files given back at once. They may arrive all the same:
//!   what is heard of it since corrects what the window hasn't taken yet, and sent again, what
//!   is there is found rather than shared twice (the pool remembers it): the params given back say
//!   which nobody knows about (`again`), however long the window keeps them.
//! * What an agent sent is never given back in the user's box, where its words would go with theirs at
//!   the next Enter: what of it wasn't shared is told apart ([`Session::take_talk_parcel_unshared`]).
//!
//! What is hostile here: the paths are the command's, an agent's too (each is an ordinary file of 1
//! byte to [`FILE_MAX_UPLOAD`] or nothing is sent, and a recording of the user's voice is refused to
//! an agent: `Session::agent_may_run`), and what the worker says of a file is one of the sentences
//! it has, about a file that was given. What is kept is bounded: [`GOING_MAX`] lots on their way,
//! [`LEFT_MAX`] given back.

use quatrelle_model::pim::talk::{NewParcel, ParcelLeft, TALK_AWAY};

use super::*;

/// The most lots of files on their way at once.
const GOING_MAX: usize = 16;
/// The most lots waiting for the window to take them back, and those of stopped accounts still
/// listened for.
const LEFT_MAX: usize = 32;

/// Files on their way to a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkParcel {
    /// The conversation (a row id).
    pub chat: String,
    /// How many of them are there, and how many go.
    pub done: u32,
    pub of: u32,
}

/// What of the files sent to a conversation wasn't shared, for its box.
#[derive(Clone, Debug, PartialEq)]
pub struct TalkParcelLeft {
    pub chat: String,
    /// The params of `talk.sendFiles` for what is left: the files that weren't shared, and the words
    /// when they didn't go either. As a refused command's, they go back in the box.
    pub params: Value,
    /// Why, for each of these files, by its place among them.
    pub why: Vec<ParcelLeft>,
}

/// Files on their way, and what they were asked with.
#[derive(Debug)]
struct Going {
    account: String,
    files: Vec<String>,
    /// The command's params.
    given: Value,
    shown: TalkParcel,
    by_agent: bool,
}

impl Going {
    /// Whether words go with the files.
    fn spoken(&self) -> bool {
        self.given.get("text").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty())
    }

    /// What is given back when `left` wasn't shared, nor the words when `words`; none when all went.
    fn left(&self, left: &[ParcelLeft], words: bool) -> Option<TalkParcelLeft> {
        let (mut paths, mut why) = (Vec::new(), Vec::new());
        for (at, path) in (0u32..).zip(&self.files) {
            if let Some(l) = left.iter().find(|l| l.file == at) {
                why.push(ParcelLeft { file: u32::try_from(paths.len()).unwrap_or(u32::MAX), why: said(&l.why) });
                paths.push(path.as_str());
            }
        }
        if paths.is_empty() && !words {
            return None;
        }
        let mut params = self.given.clone();
        let fields = params.as_object_mut()?;
        // The answer goes with the words; without any, with what is left.
        if !words {
            fields.remove("text");
            fields.remove("mentions");
            if self.spoken() {
                fields.remove("replyTo");
            }
        }
        // What nobody knew about before is no better known for having been asked for once more.
        let before = fields.remove("again").unwrap_or_default();
        let before: Vec<&str> = before.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let again: Vec<&str> = paths.iter().copied().filter(|p| before.contains(p)).collect();
        if !again.is_empty() {
            fields.insert("again".into(), Value::from(again));
        }
        fields.insert("paths".into(), Value::from(paths));
        Some(TalkParcelLeft { chat: self.shown.chat.clone(), params, why })
    }
}

/// What the engine keeps of the files going together.
#[derive(Debug, Default)]
pub(in super::super) struct Parcels {
    /// By ask.
    going: BTreeMap<u64, Going>,
    /// What wasn't shared, for the window, each with its ask: the user's, to go back in its box.
    left: VecDeque<(u64, TalkParcelLeft)>,
    /// An agent's, to be said.
    unshared: VecDeque<(u64, TalkParcelLeft)>,
    /// Given back as their account's worker stopped, and going on without it: the last
    /// [`LEFT_MAX`] of them.
    late: BTreeMap<u64, Going>,
}

impl Parcels {
    fn told(&mut self, by_agent: bool) -> &mut VecDeque<(u64, TalkParcelLeft)> {
        if by_agent { &mut self.unshared } else { &mut self.left }
    }

    fn give_back(&mut self, ask: u64, left: TalkParcelLeft, by_agent: bool) {
        let told = self.told(by_agent);
        told.push_back((ask, left));
        while told.len() > LEFT_MAX {
            told.pop_front();
            log::warn!("talk: files that weren't shared were never taken back by the window: the oldest are let go");
        }
    }
}

/// Whether the file at `path` (`name`: the param that names it) can be shared in a conversation: a
/// full path of an ordinary file, of 1 byte to [`FILE_MAX_UPLOAD`].
pub(super) fn shareable(name: &str, path: &str) -> Result<(), CmdError> {
    if !place_ok(path) {
        return Err(CmdError::Params(format!("`{name}` is a full path of at most {PLACE_MAX} bytes, without a control character")));
    }
    let meta = std::fs::metadata(path).map_err(|_| CmdError::Failed("that file can't be read".into()))?;
    if !meta.is_file() {
        return Err(CmdError::Params(format!("`{name}` isn't a file")));
    }
    match meta.len() {
        0 => Err(CmdError::Failed("an empty file can't be shared in a conversation".into())),
        n if n > FILE_MAX_UPLOAD => Err(CmdError::Failed("files shared in a conversation are limited to 100 MB".into())),
        _ => Ok(()),
    }
}

impl Session {
    /// Whether files can be sent to `chat` (a row id): offered only where they can.
    pub fn talk_can_send_files(&self, chat: &str) -> bool {
        self.talk_parcel_refused(chat).is_none()
    }

    /// Why `chat` takes no files: nothing can be written in it (read-only, or a waiting room its
    /// moderators alone go past), or it is on another server that takes none from here.
    fn talk_parcel_refused(&self, chat: &str) -> Option<&'static str> {
        let Ok((account, _, room)) = self.talk_aimed(chat) else { return Some("that conversation isn't listed") };
        if !self.talk_chats.can_write(chat) {
            Some("this conversation is read-only")
        } else if room.lobby && !room.moderates() {
            Some("only moderators can write in this conversation for now")
        } else {
            (room.federated && !self.talk_federated_files(&account)).then_some(FILES_FEDERATED)
        }
    }

    /// `parcel` (checked: [`NewParcel::check`]) sent to the open conversation `chat`; `given`, the
    /// command's params, kept for what isn't shared. Nothing goes when one of its files can't. Its ask.
    pub(crate) fn talk_send_parcel(&mut self, chat: &str, parcel: NewParcel, given: &Value) -> Result<u64, CmdError> {
        self.talk_still_open(chat)?;
        let (account, room, _) = self.talk_files_room()?;
        if let Some(why) = self.talk_parcel_refused(chat) {
            return Err(CmdError::Disabled(why.into()));
        }
        parcel.files.iter().try_for_each(|path| shareable("paths", path))?;
        if self.talk_chats.parcels.going.len() >= GOING_MAX {
            return Err(CmdError::Disabled("too many files are being sent: wait for one to end".into()));
        }
        let ask = self.fresh_id();
        let of = u32::try_from(parcel.files.len()).unwrap_or(u32::MAX);
        let shown = TalkParcel { chat: chat.into(), done: 0, of };
        let going =
            Going { account: account.clone(), files: parcel.files.clone(), given: given.clone(), shown, by_agent: self.talk_chats.groups.by_agent };
        self.talk_chats.parcels.going.insert(ask, going);
        self.push_job(Job::Talk { job: talk::Job::Parcel { account, room, ask, parcel } });
        Ok(ask)
    }

    /// The files going to `chat`, the first asked for.
    pub fn talk_parcel(&self, chat: &str) -> Option<&TalkParcel> {
        self.talk_chats.parcels.going.values().map(|g| &g.shown).find(|p| p.chat == chat)
    }

    /// How many lots of files are on their way: lost, or not known to have gone, if Quatrelle
    /// closes now.
    pub fn talk_parcels_sending(&self) -> usize {
        self.talk_chats.parcels.going.len()
    }

    /// What the next lot of files of the user's couldn't share, once each, the oldest first. Its files may be
    /// none, when its words alone didn't go.
    pub fn take_talk_parcel_left(&mut self) -> Option<TalkParcelLeft> {
        self.talk_chats.parcels.left.pop_front().map(|(_, left)| left)
    }

    /// What the next lot of files an agent sent couldn't share, once each, the oldest first: said by
    /// the window as a notice, never put in the user's box.
    pub fn take_talk_parcel_unshared(&mut self) -> Option<TalkParcelLeft> {
        self.talk_chats.parcels.unshared.pop_front().map(|(_, left)| left)
    }

    /// [`talk::Event::ParcelStep`]. Taken only for one asked, of that account; it never goes back.
    pub(in super::super) fn talk_parcel_step(&mut self, account: &str, ask: u64, done: u32, _of: u32) {
        if let Some(g) = self.talk_chats.parcels.going.get_mut(&ask).filter(|g| g.account == account) {
            g.shown.done = g.shown.done.max(done).min(g.shown.of);
        }
    }

    /// [`talk::Event::ParcelDone`]. Taken only for one asked, of that account: what wasn't shared goes
    /// back to the window. Told of one given back as its account stopped, whose files arrived all
    /// the same: what the window hasn't taken yet is no longer given back.
    pub(in super::super) fn talk_parcel_done(&mut self, account: &str, ask: u64, left: Vec<ParcelLeft>, caption_left: bool) {
        let p = &mut self.talk_chats.parcels;
        let of = |g: &Going| g.account == account;
        if p.going.get(&ask).is_some_and(of) {
            if let Some(g) = p.going.remove(&ask)
                && let Some(left) = g.left(&left, caption_left)
            {
                p.give_back(ask, left, g.by_agent);
            }
        } else if p.late.get(&ask).is_some_and(of)
            && let Some(g) = p.late.remove(&ask)
            && let told = p.told(g.by_agent)
            && let Some(at) = told.iter().position(|(a, _)| *a == ask)
        {
            match (g.left(&left, caption_left), told.get_mut(at)) {
                (Some(left), Some(kept)) => kept.1 = left,
                _ => drop(told.remove(at)),
            }
        }
    }

    /// `account`'s worker stopped: what was on its way for it is given back, as nobody knows how it
    /// went; a file attached alone or fetched is said not to have gone or come.
    pub(in super::super) fn talk_parcels_stopped(&mut self, account: &str) {
        let f = &mut self.talk_chats.files;
        let waited = f.attaches.len() + f.downloads.len();
        f.attaches.retain(|_, a| a != account);
        f.downloads.retain(|_, a| a.account != account);
        if f.attaches.len() + f.downloads.len() < waited {
            f.error = Some(TALK_AWAY.into());
        }
        let p = &mut self.talk_chats.parcels;
        let asks: Vec<u64> = p.going.iter().filter(|(_, g)| g.account == account).map(|(ask, _)| *ask).collect();
        for ask in asks {
            let Some(g) = p.going.remove(&ask) else { continue };
            let all: Vec<ParcelLeft> = (0..g.shown.of).map(|file| ParcelLeft { file, why: TALK_AWAY.into() }).collect();
            if let Some(mut left) = g.left(&all, g.spoken()) {
                if let Some(fields) = left.params.as_object_mut()
                    && let Some(paths) = fields.get("paths").cloned()
                {
                    fields.insert("again".into(), paths);
                }
                p.give_back(ask, left, g.by_agent);
            }
            p.late.insert(ask, g);
        }
        while p.late.len() > LEFT_MAX {
            p.late.pop_first();
        }
    }
}
