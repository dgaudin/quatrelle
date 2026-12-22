// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Voice messages: a sound recorded here put on the user's server and shared in the room as one
//! ([`Job::Voice`]), and the bytes of a sound shared in a room fetched to be listened to
//! ([`Job::Listen`]).
//!
//! * A voice message is a WAV by its first bytes and at most [`VOICE_MAX`]: what was checked is
//!   what goes, held in memory (the file isn't read again). It is put in Talk's attachments
//!   folder under the time it is sent, then shared; it is never deleted here.
//! * It is shared once. When the answer to a share is lost, or the server failed while it made
//!   it, the room is looked through for the share's reference; not found, or the room out of
//!   reach, the message is said not to have gone and nothing is shared again by itself. The
//!   try is remembered ([`Try`], by the server and its user, the room and the sound itself): sent
//!   again by the user, the same sound is looked for first, and what is on the server already is
//!   shared rather than put a second time.
//! * The account's worker may stop meanwhile (its sign-in lost, a server that no longer says what
//!   it can): the user is told the message didn't go, while its thread goes on. So the tries are
//!   the pool's ([`Voices`]), not the worker's: sent again by the next worker, a message still
//!   going isn't sent a second time, and one that went after its worker had stopped is said to be
//!   there.
//! * A sound to listen to comes from the user's own server, on a click, into memory: at most
//!   [`LISTEN_MAX`], counted as it comes. One at a time: another asked for ends the one coming
//!   and takes its place, so a slow server holds one transfer, not one a click.
//!
//! What is hostile here: the file's path and size (a stranger's: the path is checked by the
//! client, the size is a hint), the bytes that come (never looked into here: the window's reader
//! says what they are), and the local file, which an agent may name: anything but a WAV is refused
//! before the server is asked. The log says neither a name nor a path.
//!
//! [`Job::Voice`]: quatrelle_model::pim::talk::Job::Voice
//! [`Job::Listen`]: quatrelle_model::pim::talk::Job::Listen

use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use quatrelle_model::dates::{Civil, Clock, civil};
use quatrelle_model::pim::talk::{LISTEN_MAX, VOICE_MAX};
use quatrelle_model::zone::Zone;
use sha2::{Digest, Sha256};

use super::super::talk_reference;
use super::*;
use crate::protocols::nextcloud::webdav::ShareMeta;

/// The most voice messages whose share isn't known to have been made that are remembered.
const TRIES_MAX: usize = 32;
/// What is said of a sound left for another.
const LEFT: &str = "Another sound was asked for";
/// What is said when the work stopped by a fault of its own.
const STOPPED: &str = "The transfer stopped unexpectedly";

/// The sounds being fetched.
#[derive(Default)]
pub(in super::super) struct Listening {
    fetching: Arc<Mutex<Fetching>>,
    /// Goes with the worker: how a transfer knows that nobody hears how it went.
    worker: Arc<()>,
}

/// The voice messages not known to have gone, or whose user wasn't told they had, whichever worker
/// sent them.
#[derive(Clone, Default)]
pub(crate) struct Voices(Arc<Mutex<Vec<Try>>>);

/// The sound being fetched and the one that takes its place.
#[derive(Default)]
struct Fetching {
    /// Set to end the one being fetched; none when none is.
    stop: Option<Arc<AtomicBool>>,
    next: Option<Sound>,
}

/// A sound to fetch.
struct Sound {
    ask: u64,
    n: Nextcloud,
    federated: bool,
    path: String,
}

/// A voice message on its way, or that may not have gone.
#[derive(Clone)]
struct Try {
    /// The server and its user, as the copy names them.
    who: String,
    token: String,
    /// The SHA-256 of the sound.
    sound: [u8; 32],
    /// It is being sent now.
    going: bool,
    reference: String,
    /// The newest message the copy had at the first try: the share's comes after it.
    since: i64,
    /// Where the sound is on the server, once put there.
    at: Option<String>,
    /// A share was asked for: its answer may have been lost.
    shared: bool,
    /// It went, its worker stopped by then: the user was told it didn't.
    untold: bool,
}

/// A voice message to send.
struct Spoken {
    who: String,
    token: String,
    federated: bool,
    since: i64,
    file: String,
    /// Its name on the server.
    name: String,
    reply_to: Option<i64>,
    /// The worker it is sent for.
    worker: Weak<()>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Worker {
    /// The local sound `file` sent to `room` (a token or a row's id) as a voice message.
    pub(in super::super) fn voice_job(&mut self, room: &str, ask: u64, file: String, reply_to: Option<i64>) {
        let account = self.account.clone();
        let said = move |error: Option<String>| Event::VoiceSent { account: account.clone(), ask, error };
        let Some(token) = token_of(room) else { return self.emit(said(Some("That conversation can't be used".into()))) };
        let Some((federated, since)) = self.rooms.get(&token).map(|r| (r.room.federated, r.newest)) else {
            return self.emit(said(Some(NextcloudError::Gone.to_string())));
        };
        let n = match self.asking() {
            Ok(n) => n,
            Err(why) => return self.emit(said(Some(why))),
        };
        let name = voice_name(self.d.clock.unix(), crate::system_zone());
        let (who, worker) = (self.copy.account().to_string(), Arc::downgrade(&self.listening.worker));
        let spoken = Spoken { who, token, federated, since, file, name, reply_to, worker };
        let (Voices(tries), account, refused) = (self.d.voices.clone(), self.account.clone(), said.clone());
        let work = move || {
            let sent = fenced(|| send(&n, &spoken, &tries)).unwrap_or_else(|| Err(NextcloudError::Failed(STOPPED.into())));
            if let Err(e) = &sent {
                log::info!("{account}: talk: a voice message wasn't sent: {}", super::super::worker::kind(e));
            }
            said(sent.err().map(|e| e.to_string()))
        };
        self.transfer("voice", work, move |why| refused(Some(why)));
    }

    /// The bytes of the sound at `path`, shared in `room`.
    pub(in super::super) fn listen_job(&mut self, room: &str, ask: u64, path: String, size: Option<u64>) {
        let account = self.account.clone();
        let failed = move |why: String| Event::Heard { account: account.clone(), ask, result: Err(why) };
        let Some(token) = token_of(room) else { return self.emit(failed("That conversation can't be used".into())) };
        let Some(federated) = self.rooms.get(&token).map(|r| r.room.federated) else {
            return self.emit(failed(NextcloudError::Gone.to_string()));
        };
        if size.is_some_and(|s| s > LISTEN_MAX) {
            return self.emit(failed(NextcloudError::TooBig.to_string()));
        }
        let n = match self.asking() {
            Ok(n) => n,
            Err(why) => return self.emit(failed(why)),
        };
        let sound = Sound { ask, n, federated, path };
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut f = held(&self.listening.fetching);
            if let Some(going) = &f.stop {
                going.store(true, Ordering::SeqCst);
                let passed = f.next.replace(sound);
                drop(f);
                if let Some(passed) = passed {
                    self.emit(Event::Heard { account: self.account.clone(), ask: passed.ask, result: Err(LEFT.into()) });
                }
                return;
            }
            f.stop = Some(stop.clone());
        }
        let (fetching, emit, account) = (self.listening.fetching.clone(), self.d.emit.clone(), self.account.clone());
        let work = move || fetch_all(sound, stop, &fetching, &account, &*emit);
        let fetching = self.listening.fetching.clone();
        self.transfer("listen", work, move |why| {
            // No thread was started: nothing is being fetched.
            *held(&fetching) = Fetching::default();
            failed(why)
        });
    }
}

/// `sound` fetched, then the one that took its place, until none has: each is told by `emit`, the
/// last by what is given back.
fn fetch_all(mut sound: Sound, mut stop: Arc<AtomicBool>, fetching: &Mutex<Fetching>, account: &str, emit: &dyn Fn(Event)) -> Event {
    loop {
        let got = fenced(|| fetch(&sound, &stop)).unwrap_or_else(|| Err(NextcloudError::Failed(STOPPED.into())));
        let result = match got {
            // Left for another, however it ended: it isn't waited for any more.
            _ if stop.load(Ordering::SeqCst) => Err(LEFT.to_string()),
            Ok(bytes) => Ok(bytes),
            Err(e) => {
                log::info!("{account}: talk: a sound wasn't fetched: {}", super::super::worker::kind(&e));
                Err(e.to_string())
            }
        };
        let told = Event::Heard { account: account.to_string(), ask: sound.ask, result };
        let next = {
            let mut f = held(fetching);
            let next = f.next.take();
            stop = Arc::new(AtomicBool::new(false));
            f.stop = next.is_some().then(|| stop.clone());
            next
        };
        match next {
            Some(next) => {
                emit(told);
                sound = next;
            }
            None => return told,
        }
    }
}

fn fetch(s: &Sound, stop: &AtomicBool) -> Result<Vec<u8>, NextcloudError> {
    if s.federated && !s.n.capabilities()?.federated_files {
        return Err(NextcloudError::Failed(FEDERATED_FILES.into()));
    }
    s.n.dav_get_bytes_until(&s.path, LISTEN_MAX, stop)
}

/// What a voice message sent at `now` is named on the server, by the clock of `zone`.
pub(super) fn voice_name(now: i64, zone: Zone) -> String {
    let offset = i32::try_from(zone.offset_at(now)).unwrap_or(0);
    let Civil { year, month, day, hour, minute, .. } = civil(now, &Clock::new(now, offset));
    format!("Voice message {year:04}-{month:02}-{day:02} {hour:02}-{minute:02}-{:02}.wav", now.rem_euclid(60))
}

/// The sound of the file `path`: a WAV by its first bytes, of at most [`VOICE_MAX`].
fn sound_of(path: &Path) -> Result<Vec<u8>, NextcloudError> {
    let unread = |_| NextcloudError::Failed("The file couldn't be read".into());
    // Looked at before it is opened: opening a pipe would wait for its other end.
    let meta = std::fs::metadata(path).map_err(unread)?;
    if !meta.is_file() {
        return Err(NextcloudError::Failed("This isn't a file".into()));
    }
    if meta.len() > VOICE_MAX {
        return Err(NextcloudError::TooBig);
    }
    let mut bytes = Vec::new();
    File::open(path).map_err(unread)?.take(VOICE_MAX.saturating_add(1)).read_to_end(&mut bytes).map_err(unread)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > VOICE_MAX {
        return Err(NextcloudError::TooBig);
    }
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(NextcloudError::Failed("A voice message is a WAV file".into()));
    }
    Ok(bytes)
}

/// A try being made: said not to be any more when this goes, whatever ended it, and forgotten
/// once the message is known to be there.
struct Going<'a> {
    tries: &'a Mutex<Vec<Try>>,
    made: Try,
    sent: bool,
    worker: Weak<()>,
}

impl<'a> Going<'a> {
    /// The try of `sound` in the room of `s`: the one before it gone on with, or a new one; refused
    /// while the same is being sent. None when it went already and the user wasn't told: said this
    /// time, so that it goes again if they ask once more.
    fn begin(tries: &'a Mutex<Vec<Try>>, s: &Spoken, sound: [u8; 32]) -> Result<Option<Going<'a>>, NextcloudError> {
        let mut all = held(tries);
        let worker = s.worker.clone();
        if let Some(i) = all.iter().position(|t| t.who == s.who && t.token == s.token && t.sound == sound) {
            if all.get(i).is_some_and(|t| t.untold) {
                all.remove(i);
                return Ok(None);
            }
            let Some(t) = all.get_mut(i).filter(|t| !t.going) else {
                return Err(NextcloudError::Failed("This voice message is being sent already".into()));
            };
            t.going = true;
            return Ok(Some(Going { tries, made: t.clone(), sent: false, worker }));
        }
        if all.len() >= TRIES_MAX
            && let Some(oldest) = all.iter().position(|t| !t.going)
        {
            all.remove(oldest);
        }
        let made = Try {
            who: s.who.clone(),
            token: s.token.clone(),
            sound,
            going: true,
            reference: talk_reference(),
            since: s.since,
            at: None,
            shared: false,
            untold: false,
        };
        all.push(made.clone());
        Ok(Some(Going { tries, made, sent: false, worker }))
    }

    /// Whether the message is in the room, looked for by its reference.
    fn is_there(&self, n: &Nextcloud) -> Result<bool, NextcloudError> {
        Ok(n.talk_sent(&self.made.token, &self.made.reference, self.made.since)?.is_some())
    }
}

impl Drop for Going<'_> {
    fn drop(&mut self) {
        let mut all = held(self.tries);
        let Some(i) = all.iter().position(|t| t.reference == self.made.reference) else { return };
        let untold = self.sent && self.worker.strong_count() == 0;
        // It went and is told; or nothing of it is on the server: the next try is as the first.
        if (self.sent && !untold) || (self.made.at.is_none() && !self.made.shared) {
            all.remove(i);
        } else if let Some(t) = all.get_mut(i) {
            *t = Try { going: false, untold, ..self.made.clone() };
        }
    }
}

/// `s` put on the server and shared in its room, unless a try before did.
fn send(n: &Nextcloud, s: &Spoken, tries: &Mutex<Vec<Try>>) -> Result<(), NextcloudError> {
    let sound = sound_of(Path::new(&s.file))?;
    let Some(mut going) = Going::begin(tries, s, Sha256::digest(&sound).into())? else { return Ok(()) };
    if going.made.shared && going.is_there(n)? {
        going.sent = true;
        return Ok(());
    }
    let caps = n.capabilities()?;
    if !caps.voice {
        return Err(NextcloudError::Failed("This server's Talk doesn't take voice messages".into()));
    }
    if s.federated && !caps.federated_files {
        return Err(NextcloudError::Failed(FEDERATED_FILES.into()));
    }
    let there = match &going.made.at {
        Some(at) if n.dav_exists(at)? => Some(at.clone()),
        _ => None,
    };
    let at = match there {
        Some(at) => at,
        None => {
            let folder = n.folder_made(&caps.attachments_folder)?;
            let at = n.free_place(&folder, &s.name)?;
            let len = u64::try_from(sound.len()).unwrap_or(u64::MAX);
            n.dav_put_from(&at, sound.as_slice(), len, VOICE_MAX)?;
            going.made.at = Some(at.clone());
            at
        }
    };
    let before = std::mem::replace(&mut going.made.shared, true);
    let meta = ShareMeta { voice: true, reply_to: s.reply_to, ..ShareMeta::default() };
    let Err(e) = n.talk_share(&going.made.token, &at, &going.made.reference, &meta) else {
        going.sent = true;
        return Ok(());
    };
    // A refusal is an answer: nothing was made, unless a try before did while its answer was lost.
    let refused = matches!(e, NextcloudError::Refused { status: 400..=499, .. } | NextcloudError::SignIn | NextcloudError::TooBig);
    if refused && !before {
        going.made.shared = false;
        return Err(e);
    }
    if going.is_there(n).unwrap_or(false) {
        going.sent = true;
        return Ok(());
    }
    Err(e)
}
