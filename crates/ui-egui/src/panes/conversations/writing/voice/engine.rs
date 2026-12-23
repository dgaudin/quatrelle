// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the window asks the engine of a conversation's sounds, and of what its box can send (files,
//! a text later, without notifying anyone), all of it here, so that the window's tests can answer in
//! its place ([`pretend`]) and try the screen alone.

use quatrelle_engine::{CmdError, Session, TalkHeard, TalkParcelLeft, TalkVoiceSent};
use serde_json::Value;

use crate::conversations::writing::LaterLeft;

/// Whether a voice message can be sent to `chat`.
pub(crate) fn can_voice(s: &Session, chat: &str) -> bool {
    #[cfg(test)]
    if pretend::on() {
        return true;
    }
    s.talk_can_voice(chat)
}

/// Whether files can be sent to `chat`.
pub(crate) fn can_send_files(s: &Session, chat: &str) -> bool {
    #[cfg(test)]
    if let Some(can) = pretend::with(|p| p.files).flatten() {
        return can;
    }
    s.talk_can_send_files(chat)
}

/// Whether a text can be sent to `chat` later.
pub(crate) fn can_schedule(s: &Session, chat: &str) -> bool {
    #[cfg(test)]
    if let Some(can) = pretend::with(|p| p.later).flatten() {
        return can;
    }
    s.talk_can_schedule(chat)
}

/// Whether what is sent to `chat` can notify no one: a text, or, `with_files`, files and voice
/// messages.
pub(crate) fn can_silence(s: &Session, chat: &str, with_files: bool) -> bool {
    s.talk_can_silence(chat, with_files)
}

/// The files on their way to `chat`: how many are there, and how many go.
pub(crate) fn parcel(s: &Session, chat: &str) -> Option<(u32, u32)> {
    #[cfg(test)]
    if let Some(p) = pretend::with(|p| p.parcel).flatten() {
        return Some(p);
    }
    s.talk_parcel(chat).map(|p| (p.done, p.of))
}

/// What the next files sent together couldn't share, once each.
pub(crate) fn parcel_left(s: &mut Session) -> Option<TalkParcelLeft> {
    #[cfg(test)]
    if let Some(left) = pretend::with(|p| p.left.pop_front()).flatten() {
        return Some(left);
    }
    s.take_talk_parcel_left()
}

/// The next message that was to go later and that the server didn't take after all, once each. The
/// engine keeps none so far: it takes no message for later either ([`can_schedule`]).
pub(crate) fn later_left(_: &mut Session) -> Option<LaterLeft> {
    #[cfg(test)]
    if let Some(left) = pretend::with(|p| p.late.pop_front()).flatten() {
        return Some(left);
    }
    None
}

/// Whether this sound of the open conversation can be fetched to be listened to.
pub(crate) fn can_listen(s: &Session, message: &str, attachment: &str) -> bool {
    #[cfg(test)]
    if let Some(can) = pretend::with(|p| p.sounds.contains(&(message.to_string(), attachment.to_string()))) {
        return can;
    }
    s.talk_can_listen(message, attachment)
}

/// Whether it is being fetched.
pub(crate) fn fetching(s: &Session, message: &str, attachment: &str) -> bool {
    #[cfg(test)]
    if let Some(is) = pretend::with(|p| p.fetching.contains(&(message.to_string(), attachment.to_string()))) {
        return is;
    }
    s.talk_fetching_sound(message, attachment)
}

/// The next sound fetched, once each.
pub(crate) fn heard(s: &mut Session) -> Option<TalkHeard> {
    #[cfg(test)]
    if let Some(next) = pretend::with(|p| p.next_heard()) {
        return next;
    }
    s.take_talk_heard()
}

/// How many voice messages are on their way.
pub(crate) fn voices_sending(s: &Session) -> usize {
    #[cfg(test)]
    if let Some(going) = pretend::with(|p| p.going.len()) {
        return going;
    }
    s.talk_voices_sending()
}

/// How the next voice message went, once each.
pub(crate) fn voice_sent(s: &mut Session) -> Option<TalkVoiceSent> {
    #[cfg(test)]
    if let Some(next) = pretend::with(|p| p.next_sent()) {
        return next;
    }
    s.take_talk_voice_sent()
}

/// `talk.listen`, run.
pub(crate) fn listen(s: &mut Session, params: &Value) -> Result<Value, CmdError> {
    #[cfg(test)]
    if let Some(answer) = pretend::with(|p| p.run("talk.listen", params)) {
        return answer;
    }
    s.run("talk.listen", params)
}

/// `talk.sendVoice` run for one of the window's recordings, which no other caller can send.
pub(crate) fn send_recording(s: &mut Session, params: &Value) -> Result<Value, CmdError> {
    #[cfg(test)]
    if let Some(answer) = pretend::with(|p| p.run("talk.sendVoice", params)) {
        return answer;
    }
    s.talk_send_recording(params)
}

/// An engine made up by a test, for the tests of its thread.
#[cfg(test)]
pub(crate) mod pretend {
    use std::cell::RefCell;
    use std::collections::{HashSet, VecDeque};

    use serde_json::json;

    use super::*;

    #[derive(Default)]
    pub(crate) struct Made {
        /// The sounds that can be listened to, and those being fetched: a message's and a file's id.
        pub(crate) sounds: HashSet<(String, String)>,
        pub(crate) fetching: HashSet<(String, String)>,
        pub(crate) heard: VecDeque<TalkHeard>,
        pub(crate) sent: VecDeque<TalkVoiceSent>,
        /// Whether files can be sent, and a text later: as the engine says when it isn't said here.
        pub(crate) files: Option<bool>,
        pub(crate) later: Option<bool>,
        /// The files on their way to the open conversation, and what of others wasn't shared.
        pub(crate) parcel: Option<(u32, u32)>,
        pub(crate) left: VecDeque<TalkParcelLeft>,
        /// What was to go later and wasn't taken.
        pub(crate) late: VecDeque<LaterLeft>,
        /// The voice messages on their way, by their asks.
        pub(super) going: HashSet<u64>,
        /// The next command is refused.
        pub(crate) refuses: bool,
        /// The commands run since they were last looked at.
        pub(crate) ran: Vec<(String, Value)>,
        asks: u64,
    }

    thread_local! {
        static MADE: RefCell<Option<Made>> = const { RefCell::new(None) };
    }

    /// Made up from now on, until it is dropped.
    pub(crate) struct Pretence;

    impl Pretence {
        pub(crate) fn new() -> Pretence {
            MADE.with(|m| *m.borrow_mut() = Some(Made::default()));
            Pretence
        }
    }

    impl Drop for Pretence {
        fn drop(&mut self) {
            MADE.with(|m| *m.borrow_mut() = None);
        }
    }

    pub(crate) fn on() -> bool {
        with(|_| ()).is_some()
    }

    pub(crate) fn with<T>(f: impl FnOnce(&mut Made) -> T) -> Option<T> {
        MADE.with(|m| m.borrow_mut().as_mut().map(f))
    }

    impl Made {
        pub(super) fn next_heard(&mut self) -> Option<TalkHeard> {
            let next = self.heard.pop_front()?;
            self.fetching.remove(&(next.message.clone(), next.attachment.clone()));
            Some(next)
        }

        pub(super) fn next_sent(&mut self) -> Option<TalkVoiceSent> {
            let next = self.sent.pop_front()?;
            self.going.remove(&next.ask);
            Some(next)
        }

        pub(super) fn run(&mut self, command: &str, params: &Value) -> Result<Value, CmdError> {
            self.ran.push((command.to_string(), params.clone()));
            if std::mem::take(&mut self.refuses) {
                return Err(CmdError::Disabled("made up".into()));
            }
            if command == "talk.listen" {
                let of = |k: &str| params[k].as_str().unwrap_or_default().to_string();
                return Ok(json!({"asked": self.fetching.insert((of("message"), of("attachment")))}));
            }
            self.asks += 1;
            self.going.insert(self.asks);
            Ok(json!({"ask": self.asks}))
        }
    }
}
