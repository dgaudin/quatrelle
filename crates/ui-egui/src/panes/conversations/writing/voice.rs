// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A voice message recorded from the box of a Talk conversation: the microphone's button beside
//! the paperclip, the recording in the box's place (a red mark, how long it is, how loud),
//! listened to before it is sent (`talk.sendVoice`), and, over the box, those on their way or not
//! sent, kept to be sent again. What is drawn is in `voice/bars.rs`, the controls it shares with
//! the players of the messages' sounds in `voice/deck.rs`; what is asked of the computer is done,
//! and followed at each wake, in `app/actions/sound.rs`.
//!
//! What it protects: the user's voice.
//! * A recording is said in one place, a conversation or one of its threads ([`Taking::thread`]), and
//!   goes there or nowhere, whatever is open since: another thread opened, or its own closed, stops the
//!   microphone as another conversation does, and what was recorded waits in its own. Only once that
//!   thread is no longer there does it wait in the conversation, which says why ([`SoundUi::come_back`]):
//!   nothing else would show it, and it goes from there by the user's click, to the same people.
//! * The microphone opens on the button alone ([`SoundAct::Record`]): no command, key of the
//!   window's own or option asks for it.
//! * It is never open unseen, as far as the window can tell: the recording's bar says at each frame
//!   that it was drawn ([`Taking::unseen`]), and the microphone closes once it isn't, whatever hid
//!   it. Another conversation or module, the window put away, minimized or closing, covered where
//!   the system says so, and a call that rings close it at once; so do [`LONGEST`] milliseconds.
//! * Under X11 and Windows a window behind a locked screen, or on another desktop, is drawn all the
//!   same: the microphone closes once it had no keyboard for [`LEFT_MAX`] seconds
//!   ([`Taking::left`]), and the computer's sound closes it when the computer slept
//!   ([`crate::Trouble::Slept`]).
//! * What was recorded is lost by the user's word only: closed by anything else, it waits in its
//!   conversation; not sent, it stays there too, with why. No window shows it once Quatrelle has
//!   closed, so it is deleted then, which closing asks about first (`app/frame/closing.rs`).
//! * A muted microphone is said while it records ([`Recording::quiet`]), not once the user has
//!   spoken for nothing.
//! * Nothing is played while the microphone is open.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use quatrelle_engine::Session;
use quatrelle_engine::model::pim::talk::VOICE_SECS;

use crate::{Playing, Recording, Trouble};

pub(super) mod bars;
pub(crate) mod deck;
pub(crate) mod engine;

pub(crate) use bars::question;

/// The longest recording, in milliseconds: the computer's sound stops there by itself, and so
/// does the window, whatever that one does.
pub(crate) const LONGEST: u64 = VOICE_SECS * 1_000;
/// A recording longer than this, in milliseconds, is let go only once the user is asked.
pub(crate) const ASKED_PAST: u64 = 5_000;
/// The wakes a recording's bar may miss before the microphone closes: one for the frame that
/// comes, and one for a frame the system was slow to ask for.
pub(crate) const UNSEEN_MAX: u8 = 2;
/// How long the window may be without the keyboard before the microphone closes, in seconds.
pub(crate) const LEFT_MAX: f64 = 60.0;
/// The most loudnesses kept, one a tenth of a second: more than the widest bar shows.
const LEVELS_MAX: usize = 400;
/// The most voice messages of a conversation waiting to be sent (the worker's own share): past
/// them the microphone isn't offered there.
const KEPT_MAX: usize = 4;
/// The most the sounds fetched take, all together, past the one played.
const FETCHED_MAX: usize = 25 << 20;

/// One of the user's recordings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    /// The one under way.
    Now,
    /// One kept, by its number.
    Kept(u64),
}

/// What a conversation asks of the computer's sound ([`crate::Action::Sound`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundAct {
    /// Open the microphone, for this conversation, or for this thread of it (the id of its first
    /// message): on the user's click only.
    Record { chat: String, thread: Option<String> },
    /// Close it: what was recorded is listened to before it goes.
    Stop,
    /// Let a recording go, the microphone closed if it is the one under way; past
    /// [`ASKED_PAST`], the user is asked first unless they are `sure`.
    Discard { what: Voice, sure: bool },
    /// The question before it answered no.
    Keep,
    /// Send this recording, or send it again.
    Send(u64),
    /// Listen to this recording.
    Review(u64),
    /// Listen to a message's sound: fetched first when it isn't there.
    Listen { chat: String, message: String, attachment: String },
    /// Hold the sound being played.
    Pause,
    /// Go to that place, in milliseconds, in the sound of that id.
    Seek { id: String, ms: u64 },
    /// Play at that percentage of the speed ([`crate::SPEEDS`]), this sound and the next.
    Speed(u16),
}

/// The recording under way.
#[derive(Clone, Debug, Default)]
pub(crate) struct Taking {
    pub(crate) chat: String,
    /// The thread of it that it is for; none: the conversation itself.
    pub(crate) thread: Option<String>,
    /// The microphone was heard from: before, it is being opened.
    pub(crate) heard: bool,
    /// How long it is, in milliseconds.
    pub(crate) ms: u64,
    /// How loud it was, a tenth of a second each, the last at the end.
    pub(crate) levels: VecDeque<f32>,
    /// Why nothing but silence comes from the microphone, while that is so.
    pub(crate) quiet: Option<Trouble>,
    /// The wakes since its bar was last drawn.
    pub(crate) unseen: u8,
    /// Since when the window hasn't the keyboard, by the window's clock; none while it has.
    pub(crate) left: Option<f64>,
}

impl Taking {
    /// Where the recording stands now.
    pub(crate) fn follow(&mut self, r: Recording) {
        if !self.heard || r.ms / 100 != self.ms / 100 {
            if self.levels.len() >= LEVELS_MAX {
                self.levels.pop_front();
            }
            self.levels.push_back(r.level.clamp(0.0, 1.0));
        }
        (self.heard, self.ms, self.quiet) = (true, r.ms, r.quiet);
    }
}

/// Where a recording is on its way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stage {
    /// To be listened to, sent or let go.
    #[default]
    Ready,
    Sending,
    /// It wasn't sent: why, in the interface's language, when there is more to say than that.
    Failed(Option<String>),
}

/// A recording made, until the server has it or the user lets it go.
#[derive(Clone, Debug, Default)]
pub(crate) struct Kept {
    pub(crate) n: u64,
    pub(crate) chat: String,
    /// The thread of it that it is for; none: the conversation itself.
    pub(crate) thread: Option<String>,
    pub(crate) path: PathBuf,
    pub(crate) ms: u64,
    /// The message it answers.
    pub(crate) reply_to: Option<String>,
    pub(crate) stage: Stage,
    /// What it was last sent as.
    pub(crate) ask: Option<u64>,
    /// Why it stopped, when it wasn't by the user's click.
    pub(crate) why: Option<String>,
}

impl Kept {
    /// Whether it was said to `chat`, in `thread` (none: in no thread).
    pub(crate) fn is_of(&self, chat: &str, thread: Option<&str>) -> bool {
        self.chat == chat && self.thread.as_deref() == thread
    }
}

/// A sound there to be played, and where it was left.
#[derive(Clone, Debug)]
pub(crate) struct Fetched {
    pub(crate) id: String,
    pub(crate) bytes: Arc<[u8]>,
    pub(crate) ms: u64,
    /// How long it is: 0 until it was played.
    pub(crate) total: u64,
}

/// A message's sound being fetched.
#[derive(Clone, Debug)]
pub(crate) struct Waited {
    pub(crate) id: String,
    pub(crate) message: String,
    pub(crate) attachment: String,
}

/// What the screen knows of the computer's sound, as looked at at the last wake.
#[derive(Clone, Debug, Default)]
pub(crate) struct SoundUi {
    /// There is a way to the computer's sound: neither the microphone nor a player is offered
    /// without one.
    pub(crate) here: bool,
    /// The Talk conversation on screen: none in another module or behind another page.
    pub(crate) room: Option<String>,
    /// The thread open beside it.
    pub(crate) thread: Option<String>,
    pub(crate) taking: Option<Taking>,
    pub(crate) kept: Vec<Kept>,
    pub(crate) numbered: u64,
    /// The recording the user is asked about before it is let go.
    pub(crate) asking: Option<Voice>,
    /// The sound played last.
    pub(crate) playing: Option<Playing>,
    /// The sounds of the conversation `fetched_in` that are there, the last used at the end.
    pub(crate) fetched: Vec<Fetched>,
    pub(crate) fetched_in: Option<String>,
    pub(crate) waiting: Vec<Waited>,
    /// The sound clicked last, played as soon as it is there.
    pub(crate) wanted: Option<String>,
    /// The sounds that couldn't be had or played: why, by their id.
    pub(crate) failed: HashMap<String, String>,
    /// Why the microphone couldn't be had, under the box until it is asked for again, something
    /// is written or the user leaves.
    pub(crate) refused: Option<String>,
    /// The thread whose bar or box `refused`, `to_bar` and `to_box` are for; none: the conversation's.
    pub(crate) at: Option<String>,
    /// The place whose box or bar had the keyboard as it was last drawn (a thread, or none: the
    /// conversation), and the recording that Esc is for since this frame began ([`SoundUi::escapes`]).
    pub(crate) keyboard: Option<Option<String>>,
    pub(crate) escaped: Option<Voice>,
    /// The speed chosen (0: none was).
    pub(crate) speed: u16,
    /// The call that rings (its conversation, since when).
    pub(crate) ring: Option<(String, i64)>,
    /// The keyboard goes to the bar's main button, or back to the text box, at the next frame.
    pub(crate) to_bar: bool,
    pub(crate) to_box: bool,
}

/// Whether `thread` of conversation `chat` can no longer be opened.
pub(crate) fn is_left(s: &Session, chat: &str, thread: Option<&str>) -> bool {
    thread.and_then(|root| root.parse().ok()).is_some_and(|root| s.talk_chats.thread_left(chat, root))
}

/// The id a message's sound is played under.
pub(crate) fn sound_id(chat: &str, message: &str, attachment: &str) -> String {
    format!("{chat}\n{message}\n{attachment}")
}

/// The id the user's recording number `n` is played under: no message's.
pub(crate) fn kept_id(n: u64) -> String {
    format!("\n{n}")
}

impl SoundUi {
    /// What was said to a thread of `chat` that is no longer there is the conversation's to show; it
    /// answers nothing there. Not one on its way: how it went is known first.
    pub(crate) fn come_back(&mut self, s: &Session, chat: &str) {
        for k in self.kept.iter_mut().filter(|k| k.chat == chat && k.stage != Stage::Sending) {
            if is_left(s, chat, k.thread.as_deref()) {
                (k.thread, k.reply_to) = (None, None);
                k.why = Some(tl!("This thread is no longer there").to_string());
                if let Stage::Failed(why) = &mut k.stage {
                    *why = None;
                }
            }
        }
    }

    /// The recording kept under number `n`.
    pub(crate) fn of(&mut self, n: u64) -> Option<&mut Kept> {
        self.kept.iter_mut().find(|k| k.n == n)
    }

    /// A recording of `chat`, or of its `thread`, in the place of the box there: under way, or to be
    /// listened to.
    pub(crate) fn in_place(&self, chat: &str, thread: Option<&str>) -> Option<Voice> {
        if self.taking.as_ref().is_some_and(|t| t.chat == chat && t.thread.as_deref() == thread) {
            return Some(Voice::Now);
        }
        self.kept.iter().find(|k| k.is_of(chat, thread) && k.stage == Stage::Ready).map(|k| Voice::Kept(k.n))
    }

    /// Whether what was said to `chat`, or to its `thread`, is on screen.
    pub(crate) fn on_screen(&self, chat: &str, thread: Option<&str>) -> bool {
        self.room.as_deref() == Some(chat) && (thread.is_none() || self.thread.as_deref() == thread)
    }

    /// The recording Esc lets go of: the one in the place of the box that had the keyboard, else the
    /// only one there is on screen. None while the keyboard is in the other box, which Esc is for, nor
    /// while it can't be told which of two is meant: what was said isn't lost by a guess.
    pub(crate) fn escapes(&self) -> Option<Voice> {
        let chat = self.room.as_deref()?;
        let here = self.in_place(chat, None).map(|v| (None, v));
        let there = self.thread.as_deref().and_then(|t| Some((Some(t), self.in_place(chat, Some(t))?)));
        match &self.keyboard {
            Some(place) => here.into_iter().chain(there).find(|(t, _)| *t == place.as_deref()).map(|(_, v)| v),
            None if here.is_some() && there.is_some() => self.taking.is_some().then_some(Voice::Now),
            None => here.or(there).map(|(_, v)| v),
        }
    }

    /// Whether the keyboard is in the box of `thread` of the open conversation (none: the
    /// conversation's own), or in the bar in its place: said as each is drawn.
    pub(crate) fn keyboard_at(&mut self, thread: Option<&str>, has: bool) {
        if has {
            self.keyboard = Some(thread.map(str::to_string));
        } else if self.keyboard.as_ref().is_some_and(|k| k.as_deref() == thread) {
            self.keyboard = None;
        }
    }

    /// How long this recording is.
    pub(crate) fn length(&self, what: Voice) -> Option<u64> {
        match what {
            Voice::Now => self.taking.as_ref().map(|t| t.ms),
            Voice::Kept(n) => self.kept.iter().find(|k| k.n == n).map(|k| k.ms),
        }
    }

    /// The sound `id` is there: kept with the others while there is room, those used longest ago
    /// let go first.
    pub(crate) fn put(&mut self, id: String, bytes: Arc<[u8]>) {
        self.fetched.retain(|f| f.id != id);
        self.fetched.push(Fetched { id, bytes, ms: 0, total: 0 });
        while self.fetched.len() > 1 && self.fetched.iter().map(|f| f.bytes.len()).fold(0, usize::saturating_add) > FETCHED_MAX {
            self.fetched.remove(0);
        }
    }

    /// The speed sounds are played at.
    pub(crate) fn at_speed(&self) -> u16 {
        if crate::SPEEDS.contains(&self.speed) { self.speed } else { crate::SPEEDS[0] }
    }
}

/// Whether a voice message can be recorded for `chat`, or for its `thread`, now: there is a
/// microphone's way and nothing is recorded, the server takes them there, none is in the box's place
/// and few enough wait in the conversation, its threads' with its own.
pub(super) fn offered(s: &Session, now: &SoundUi, chat: &str, thread: Option<&str>) -> bool {
    let free = now.here && now.taking.is_none() && now.in_place(chat, thread).is_none();
    free && now.kept.iter().filter(|k| k.chat == chat).count() < KEPT_MAX && engine::can_voice(s, chat)
}

/// Whether Esc is a recording's: one is in the place of a box of the open conversation, and the
/// keyboard isn't in the other.
pub(crate) fn takes_escape(now: &SoundUi) -> bool {
    now.asking.is_some() || now.escaped.is_some()
}
