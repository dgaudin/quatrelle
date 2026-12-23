// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sounds in the open room, as the engine keeps them ([`Sounds`]): a voice message recorded by the
//! window sent (`talk.sendVoice`), and a shared sound's bytes fetched to be listened to
//! (`talk.listen`), handed to the window once ([`Session::take_talk_heard`]). The engine opens no
//! microphone and plays nothing: the window does.
//!
//! A voice message goes to the room it was recorded for, or not at all, and how it went is told
//! with its file ([`Session::take_talk_voice_sent`]): the file is kept until the server has the
//! message, so nothing the user said is lost, and nothing waits in the outbox. One said not to have
//! gone because its account stopped may still arrive: that is heard too. One sound is
//! fetched at a time: another asked for takes its place, and what comes once its room was left
//! is let go.
//!
//! What is hostile here: the message's file is a stranger's (its path is asked for only when it is
//! on the user's own server, its bytes are bounded and never written to the disk), and the
//! command's `path`, an agent's to give: it must be a WAV by its first bytes, and a file that isn't
//! one of the window's own recordings, as it was when it was sent, is never deleted. What it
//! protects is the user's voice: a recording was said to one conversation, and only its window
//! knows which, so the window alone sends it ([`Session::talk_send_recording`]); a command that
//! names one is refused, and so is any of an agent's (`Session::agent_may_run`).

use std::io::Read;
use std::time::SystemTime;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{LISTEN_MAX, VOICE_KEPT, VOICE_MAX};

use super::*;

/// The most voice messages on their way.
const SENDING_MAX: usize = 8;
/// The most followed once their account's worker stopped.
const LEFT_MAX: usize = 32;
/// The most ended ones waiting for the window.
const SENT_MAX: usize = 16;

/// A sound fetched, for the window to play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkHeard {
    /// The message and its file, as the window knows them.
    pub message: String,
    pub attachment: String,
    /// Its bytes, or why they couldn't be had (on one line).
    pub result: Result<Vec<u8>, String>,
}

/// How a voice message went, for the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkVoiceSent {
    pub ask: u64,
    /// The conversation it was for (a row id), and its file: kept when it wasn't sent.
    pub chat: String,
    pub path: String,
    /// Why it wasn't sent.
    pub error: Option<String>,
}

/// A voice message on its way.
#[derive(Clone, Debug)]
struct Sending {
    account: String,
    chat: String,
    path: String,
    /// The file as it was: its size and when it was last changed.
    was: (u64, Option<SystemTime>),
}

/// A sound asked for.
#[derive(Clone, Debug)]
struct Fetching {
    ask: u64,
    account: String,
    /// The room it is shared in (a row id).
    chat: String,
    message: String,
    attachment: String,
}

/// What the engine keeps of the sounds.
#[derive(Clone, Debug, Default)]
pub struct Sounds {
    sending: HashMap<u64, Sending>,
    /// Said not to have gone as their account's worker stopped, and going on without it: the last
    /// [`LEFT_MAX`] of them.
    left: BTreeMap<u64, Sending>,
    fetching: Option<Fetching>,
    /// The command running is the window's own, for one of its recordings.
    by_window: bool,
    /// The last sound that came, and its room.
    heard: Option<(String, TalkHeard)>,
    sent: VecDeque<TalkVoiceSent>,
}

impl Sounds {
    /// `account`'s worker stopped: what was asked of it isn't waited for. A voice message on its
    /// way is said not to have gone, its file kept; should it arrive all the same, that is still
    /// heard, or it would be sent twice.
    pub(in super::super) fn forget(&mut self, account: &str) {
        self.fetching.take_if(|f| f.account == account);
        self.heard.take_if(|(chat, _)| talk::split_row_id(chat).is_some_and(|(a, _)| a == account));
        let mut left: Vec<u64> = self.sending.iter().filter(|(_, s)| s.account == account).map(|(ask, _)| *ask).collect();
        left.sort_unstable();
        for ask in left {
            if let Some(s) = self.sending.remove(&ask) {
                self.told(TalkVoiceSent { ask, chat: s.chat.clone(), path: s.path.clone(), error: Some(VOICE_KEPT.into()) });
                self.left.insert(ask, s);
            }
        }
        while self.left.len() > LEFT_MAX {
            self.left.pop_first();
        }
    }

    fn told(&mut self, sent: TalkVoiceSent) {
        self.sent.push_back(sent);
        while self.sent.len() > SENT_MAX {
            self.sent.pop_front();
        }
    }
}

/// A file's size and when it was last changed; none for what isn't a file.
fn as_it_is(path: &str) -> Option<(u64, Option<SystemTime>)> {
    let meta = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    Some((meta.len(), meta.modified().ok()))
}

/// Whether the file at `path` is a WAV, by its first bytes.
fn is_wav(path: &str) -> bool {
    let mut first = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(12).read_to_end(&mut first));
    read.is_ok() && first.starts_with(b"RIFF") && first.get(8..12) == Some(b"WAVE")
}

/// `path` deleted, if it is one of the window's own recordings (a file of the folder they are
/// made in, not deeper) and still is what was sent (`was`): any other WAV is its owner's.
fn recording_done(path: &str, was: (u64, Option<SystemTime>)) {
    let given = Path::new(path);
    let ours = crate::store::scratch_dir(crate::store::VOICE).is_some_and(|dir| given.parent() == Some(dir.as_path()));
    let named = given.file_name().and_then(|n| n.to_str()).is_some_and(|n| sanitize_filename(n) == n);
    if ours
        && named
        && as_it_is(path) == Some(was)
        && let Err(e) = std::fs::remove_file(given)
    {
        log::warn!("talk: a recording that was sent couldn't be deleted: {:?}", e.kind());
    }
}

impl Session {
    /// `talk.sendVoice` with these params, for the window: the only way one of its recordings goes,
    /// on the user's click, to the conversation it was recorded for.
    pub fn talk_send_recording(&mut self, params: &Value) -> CmdResult {
        self.talk_chats.sounds.by_window = true;
        let sent = self.run("talk.sendVoice", params);
        self.talk_chats.sounds.by_window = false;
        sent
    }

    /// Why voice messages can't be sent now, for a command to say.
    pub(crate) fn talk_voice_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable()
    }

    /// Why a shared sound can't be listened to now.
    pub(crate) fn talk_listen_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable()
    }

    /// Whether a voice message can be sent to `chat` (a row id): offered only where it can.
    pub fn talk_can_voice(&self, chat: &str) -> bool {
        self.talk_voice_refused(chat).is_none()
    }

    /// Why `chat` takes no voice message: its server's Talk has none, nothing can be written in
    /// it (read-only, or a lobby its moderators alone go past), or it is on another server that
    /// takes no files from here.
    fn talk_voice_refused(&self, chat: &str) -> Option<&'static str> {
        const GONE: &str = "that conversation isn't there";
        if let Some(why) = self.talk_voice_unavailable() {
            return Some(why);
        }
        let Some((account, _)) = talk::split_row_id(chat).filter(|(a, _)| self.talk_chats.running.contains_key(*a)) else { return Some(GONE) };
        let Some(room) = self.talk_chats.room(chat) else { return Some(GONE) };
        if !self.nextcloud.accounts.get(account).and_then(|n| n.caps.as_ref()).is_some_and(|c| c.voice) {
            Some("this Nextcloud server's Talk doesn't take voice messages")
        } else if !self.talk_chats.can_write(chat) {
            Some("this conversation is read-only")
        } else if room.lobby && !room.moderates() {
            Some("only moderators can write in this conversation for now")
        } else if room.federated && !self.talk_federated_files(account) {
            Some(FILES_FEDERATED)
        } else {
            None
        }
    }

    /// The path and size of the sound `attachment` of the open room's message `message`, when it
    /// can be fetched to be listened to.
    fn talk_sound(&self, message: &str, attachment: &str) -> Result<(String, Option<u64>), CmdError> {
        let refused = |why: &str| CmdError::Disabled(why.into());
        let (account, _, federated) = self.talk_files_room()?;
        let m = self.talk_chats.window.iter().find(|m| m.id == message && m.deleted.is_none());
        let m = m.ok_or_else(|| refused("that message isn't in the open conversation"))?;
        let found = m.attachments.iter().find_map(|a| match a {
            Attachment::Shared { id, path, size, mime, audio, voice, .. } if id == attachment => {
                let sound = *audio || *voice || mime.as_deref().is_some_and(|m| m.starts_with("audio/"));
                sound.then(|| (path.clone(), *size))
            }
            _ => None,
        });
        let (path, size) = found.ok_or_else(|| refused("that isn't a sound of the message"))?;
        let path = path.filter(|p| !p.is_empty()).ok_or_else(|| refused("this sound can only be opened through its link"))?;
        if size.is_some_and(|s| s > LISTEN_MAX) {
            return Err(refused("this sound is too big to be listened to here: open it, or save it"));
        }
        if federated && !self.talk_federated_files(&account) {
            return Err(refused(FILES_FEDERATED));
        }
        Ok((path, size))
    }

    /// Whether the sound `attachment` of the open room's message `message` can be fetched to be
    /// listened to: on the user's own server, within the size taken.
    pub fn talk_can_listen(&self, message: &str, attachment: &str) -> bool {
        self.talk_listen_unavailable().is_none() && self.talk_sound(message, attachment).is_ok()
    }

    /// The WAV at `path` sent to the open room `chat` as a voice message, answering `reply_to`
    /// when given; its ask.
    pub(crate) fn talk_send_voice(&mut self, chat: &str, path: &str, reply_to: Option<&str>) -> Result<u64, CmdError> {
        self.talk_still_open(chat)?;
        let (account, room, _) = self.talk_files_room()?;
        if let Some(why) = self.talk_voice_refused(chat) {
            return Err(CmdError::Disabled(why.into()));
        }
        let reply_to = self.talk_reply_target(reply_to)?;
        if !place_ok(path) {
            return Err(CmdError::Params(format!("`path` is a full path of at most {PLACE_MAX} bytes, without a control character")));
        }
        if !self.talk_chats.sounds.by_window && crate::store::is_recorded_voice(Path::new(path)) {
            return Err(CmdError::Params("`path` is a recording of Quatrelle's window: the user sends it from there".into()));
        }
        let was = as_it_is(path).ok_or_else(|| CmdError::Failed("that file can't be read".into()))?;
        if was.0 > VOICE_MAX {
            return Err(CmdError::Failed("voice messages are limited to 25 MB".into()));
        }
        if !is_wav(path) {
            return Err(CmdError::Params("`path` isn't a WAV file".into()));
        }
        let sending = &self.talk_chats.sounds.sending;
        if sending.values().any(|s| s.chat == chat && s.path == path) {
            return Err(CmdError::Disabled("this voice message is being sent already".into()));
        }
        if sending.len() >= SENDING_MAX {
            return Err(CmdError::Disabled("too many voice messages are being sent: wait for one to end".into()));
        }
        let ask = self.fresh_id();
        self.talk_chats.sounds.sending.insert(ask, Sending { account: account.clone(), chat: chat.into(), path: path.into(), was });
        self.push_job(Job::Talk { job: talk::Job::Voice { account, room, ask, file: path.into(), place: talk::Place::answering(reply_to) } });
        Ok(ask)
    }

    /// The sound `attachment` of message `message` of the open room `chat` asked for; whether it
    /// was: not again while it is being fetched. The one asked for before isn't waited for any more.
    pub(crate) fn talk_ask_sound(&mut self, chat: &str, message: &str, attachment: &str) -> Result<bool, CmdError> {
        self.talk_still_open(chat)?;
        let (account, room, _) = self.talk_files_room()?;
        let (path, size) = self.talk_sound(message, attachment)?;
        if self.talk_fetching_sound(message, attachment) {
            return Ok(false);
        }
        let ask = self.fresh_id();
        let sounds = &mut self.talk_chats.sounds;
        sounds.heard = None;
        sounds.fetching = Some(Fetching { ask, account: account.clone(), chat: chat.into(), message: message.into(), attachment: attachment.into() });
        self.push_job(Job::Talk { job: talk::Job::Listen { account, room, ask, path, size } });
        Ok(true)
    }

    /// The open room's message's sound `attachment` is being fetched.
    pub fn talk_fetching_sound(&self, message: &str, attachment: &str) -> bool {
        let open = self.talk_chats.open.as_deref();
        self.talk_chats.sounds.fetching.as_ref().is_some_and(|f| f.message == message && f.attachment == attachment && open == Some(f.chat.as_str()))
    }

    /// The next sound fetched, once each; none of a room left since.
    pub fn take_talk_heard(&mut self) -> Option<TalkHeard> {
        let (chat, heard) = self.talk_chats.sounds.heard.take()?;
        (self.talk_chats.open.as_deref() == Some(chat.as_str())).then_some(heard)
    }

    /// How many voice messages are on their way: lost, or not known to have gone, if Quatrelle
    /// closes now.
    pub fn talk_voices_sending(&self) -> usize {
        self.talk_chats.sounds.sending.len()
    }

    /// How the next voice message sent went, once each.
    pub fn take_talk_voice_sent(&mut self) -> Option<TalkVoiceSent> {
        self.talk_chats.sounds.sent.pop_front()
    }

    /// [`talk::Event::VoiceSent`]. Taken only for one asked, of that account: one that went after its
    /// worker had stopped too, but not one that didn't, which was said then.
    pub(in super::super) fn talk_voice_sent(&mut self, account: &str, ask: u64, error: Option<String>) {
        let sounds = &mut self.talk_chats.sounds;
        if sounds.sending.get(&ask).or_else(|| sounds.left.get(&ask)).is_none_or(|s| s.account != account) {
            return;
        }
        let late = sounds.left.remove(&ask).filter(|_| error.is_none());
        let Some(s) = sounds.sending.remove(&ask).or(late) else { return };
        if error.is_none() {
            recording_done(&s.path, s.was);
        }
        sounds.told(TalkVoiceSent { ask, chat: s.chat, path: s.path, error: error.as_deref().map(said) });
    }

    /// [`talk::Event::Heard`]. Taken only for the one asked for last, while its room is open.
    pub(in super::super) fn talk_sound_came(&mut self, account: &str, ask: u64, result: Result<Vec<u8>, String>) {
        let sounds = &mut self.talk_chats.sounds;
        let Some(f) = sounds.fetching.take_if(|f| f.ask == ask && f.account == account) else { return };
        if self.talk_chats.open.as_deref() != Some(f.chat.as_str()) {
            return;
        }
        let result = match result {
            Ok(bytes) if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > LISTEN_MAX => Err(NextcloudError::TooBig.to_string()),
            Ok(bytes) => Ok(bytes),
            Err(why) => Err(said(&why)),
        };
        self.talk_chats.sounds.heard = Some((f.chat, TalkHeard { message: f.message, attachment: f.attachment, result }));
    }
}
