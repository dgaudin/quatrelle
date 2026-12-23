// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The avatars of the conversations, as the engine keeps them ([`Avatars`]): asked for the rows on
//! screen (`talk.avatar`) where the server has them and there is one worth it
//! ([`TalkRoom::pictured`]), what each conversation's is once known ([`TalkChats::avatar`]), and the
//! images for the window to decode, each once by its content.
//!
//! As the previews, they come without a click: from the user's own server, with the sign-in the
//! conversations are read with. What is hostile here: the image, chosen by a moderator or by another
//! server. It is named by its content, decoded off the window's thread; an emoji is one the window
//! draws itself.

use quatrelle_model::pim::talk::{AVATAR_FOR, AVATAR_MAX, AvatarLook};

use super::*;

/// The most avatars asked of the workers and not answered: past it none is asked for yet, so that
/// those a fast scroll went past don't come before those it stopped at.
const FLIGHT_MAX: usize = 16;
/// How long one that couldn't be asked for waits, in seconds, when nothing says the server is back.
const AGAIN: i64 = 300;

/// The avatar of a conversation, once known.
struct Known {
    /// The version it is of.
    version: String,
    look: AvatarLook,
    /// When it came (seconds); 0 for one of the copy that is to be read again.
    at: i64,
}

/// What the engine holds of the avatars, in memory only. Each by conversation (a row id).
#[derive(Default)]
pub(in super::super) struct Avatars {
    known: HashMap<String, Known>,
    /// Asked of the worker and not answered.
    flight: HashSet<String>,
    /// Couldn't be asked for, and since when (seconds).
    later: HashMap<String, i64>,
    /// Answered, for the window to take, each image once.
    pictures: VecDeque<(Picture, Vec<u8>)>,
}

impl Avatars {
    pub(in super::super) fn forget_account(&mut self, account: &str) {
        let others = |row: &str| talk::split_row_id(row).is_some_and(|(a, _)| a != account);
        self.known.retain(|row, _| others(row));
        self.flight.retain(|row| others(row));
        self.later.retain(|row, _| others(row));
    }

    pub(in super::super) fn forget_room(&mut self, row: &str) {
        self.known.remove(row);
        self.flight.remove(row);
        self.later.remove(row);
    }

    /// The image `hash` isn't here any more: what shows it is to be asked for again.
    fn let_go(&mut self, hash: &str) {
        self.known.retain(|_, k| !matches!(&k.look, AvatarLook::Image { hash: h } if h == hash));
    }

    /// An image for the window, unless it waits for it already; the oldest let go past the most
    /// held.
    fn queue(&mut self, hash: &str, bytes: Vec<u8>) {
        let picture = Picture::Avatar { hash: hash.to_string() };
        if self.pictures.iter().any(|(p, _)| *p == picture) {
            return;
        }
        self.pictures.push_back((picture, bytes));
        let mut held: usize = self.pictures.iter().map(|(_, b)| b.len()).sum();
        while self.pictures.len() > PICTURES_MAX || held > PICTURE_BYTES_MAX {
            let Some((dropped, b)) = self.pictures.pop_front() else { break };
            held = held.saturating_sub(b.len());
            if let Picture::Avatar { hash } = dropped {
                self.let_go(&hash);
            }
        }
    }
}

impl TalkChats {
    /// What the avatar of conversation `chat` (a row id) is, once known: the one there was, while a
    /// newer one is on its way. None once the conversation has none of its own any more.
    pub fn avatar(&self, chat: &str) -> Option<&AvatarLook> {
        self.room(chat).filter(|r| r.pictured(true))?;
        self.avatars.known.get(chat).map(|k| &k.look)
    }

    /// The avatars' images that came, for the window to take: each a [`Picture::Avatar`].
    pub fn take_avatars(&mut self) -> Vec<(Picture, Vec<u8>)> {
        self.avatars.pictures.drain(..).collect()
    }

    /// The window let go of the image `hash` for room: the conversations that show it are asked for
    /// again once on screen (the worker's copy has it).
    pub fn avatar_let_go(&mut self, hash: &str) {
        self.avatars.let_go(hash);
    }
}

impl Session {
    /// Whether the avatar of conversation `chat` (a row id) is to be asked for: its server has them,
    /// it has one, and nothing here has it as it is now. Asked at every frame for each row on
    /// screen.
    pub fn talk_wants_avatar(&self, chat: &str) -> bool {
        let a = &self.talk_chats.avatars;
        let now = self.clock.now;
        if a.flight.len() >= FLIGHT_MAX
            || a.flight.contains(chat)
            || a.later.get(chat).is_some_and(|at| (0..AGAIN).contains(&now.saturating_sub(*at)))
        {
            return false;
        }
        let Some(room) = self.talk_chats.room(chat) else { return false };
        let as_it_is = a
            .known
            .get(chat)
            .is_some_and(|k| k.version == room.avatar && (room.kind != ChatKind::OneOnOne || (0..AVATAR_FOR).contains(&now.saturating_sub(k.at))));
        !as_it_is && self.talk_avatar_refused(chat).is_none()
    }

    fn talk_avatar_refused(&self, chat: &str) -> Option<&'static str> {
        let Ok((account, _, room)) = self.talk_aimed(chat) else { return Some("that conversation isn't listed") };
        if !self.talk_caps(&account).is_some_and(|c| c.avatars) {
            return Some(NOT_THERE);
        }
        (!room.pictured(true)).then_some("this conversation has no avatar of its own")
    }

    /// The avatar of the listed conversation `chat` asked for, for what the window shows. Whether it
    /// was: not while it is waited for, nor when it is known as it is now. Offline too: the worker's
    /// copy may have it.
    pub(crate) fn talk_ask_avatar(&mut self, chat: &str) -> Result<bool, CmdError> {
        let (account, token, room) = self.talk_aimed(chat)?;
        if let Some(why) = self.talk_avatar_refused(chat) {
            return Err(CmdError::Disabled(why.into()));
        }
        if !self.talk_wants_avatar(chat) {
            return Ok(false);
        }
        let a = &mut self.talk_chats.avatars;
        a.later.remove(chat);
        a.flight.insert(chat.to_string());
        self.push_job(Job::Talk { job: talk::Job::Avatar { account, room: token, version: room.avatar } });
        Ok(true)
    }

    /// [`talk::Event::Avatar`]; no `look`: it may be asked for again, later. One that wasn't waited
    /// for is the copy's, shown until the server can be asked.
    pub(in super::super) fn talk_avatar_came(&mut self, account: &str, room: &str, version: &str, look: Option<AvatarLook>, bytes: Vec<u8>) {
        let row = talk::row_id(account, room);
        let now = self.clock.now;
        let listed = self.talk_chats.room(&row).is_some();
        let a = &mut self.talk_chats.avatars;
        let waited = a.flight.remove(&row);
        if !listed {
            return;
        }
        let Some(look) = look else {
            a.later.insert(row, now);
            return;
        };
        let look = if look.sound() { look } else { AvatarLook::None };
        let look = match look {
            AvatarLook::Image { hash } if !bytes.is_empty() && bytes.len() <= AVATAR_MAX => {
                a.queue(&hash, bytes);
                AvatarLook::Image { hash }
            }
            AvatarLook::Image { .. } => AvatarLook::None,
            other => other,
        };
        a.known.insert(row, Known { version: version.to_string(), look, at: if waited { now } else { 0 } });
    }

    /// The account's server can be asked again: the avatars that couldn't be are let go, to be
    /// asked again by the window.
    pub(in super::super) fn talk_avatars_again(&mut self, account: &str) {
        self.talk_chats.avatars.later.retain(|row, _| talk::split_row_id(row).is_some_and(|(a, _)| a != account));
    }
}
