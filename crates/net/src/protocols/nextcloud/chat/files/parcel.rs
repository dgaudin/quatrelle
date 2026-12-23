// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files shared together in a room ([`Job::Parcel`]): all put on the server first, then shared one
//! after the other, the words and the answer they are with the last of them. A file alone
//! ([`Job::Attach`]) goes as the only one of a parcel.
//!
//! * A file that can't be read, is too big or is refused is known before anything is seen: the
//!   others go, and the words with the last of those. A network cut, a sign-in lost or a server that
//!   asks to wait stops there, with nothing shared of what waited; a server with no room left takes
//!   no more, and what it took is shared.
//! * Two files or more say that they go together by their references: the same sixty digits, drawn at
//!   random for each parcel, then the number of each.
//! * Each is shared once, whatever becomes of the answers and of the worker (`tries.rs`,
//!   `parcel/sharing.rs`): sent again by the user, what is in the room already is said to have gone,
//!   or, when it may be another share that is wanted, is given back and said to be there.
//!   Those that went are known to have been heard of only once the worker has told how the whole
//!   parcel did: stopped before it, it leaves them all to be given back.
//! * The words are never let go: with the last file, or as a message of their own when no file can
//!   carry them (a server without `media-caption`, files that went before without them), or said not
//!   to have gone. That message goes by the outbox, so from the worker's thread.
//! * A parcel takes one of the account's transfers; those of a room go one at a time, so that their
//!   files aren't mixed. At most [`PARCELS_WAITING`] wait, and none without the network.
//!
//! What is hostile here: the paths, which an agent may give: a file is an ordinary one of 1 byte
//! to [`MAX_UPLOAD`], looked at before it is opened, and what was read first is what must go. The
//! log says how many files went, never a name or a path.
//!
//! [`Job::Parcel`]: quatrelle_model::pim::talk::Job::Parcel
//! [`Job::Attach`]: quatrelle_model::pim::talk::Job::Attach

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::mpsc::SendError;

use quatrelle_mime::sanitize_filename;
use quatrelle_model::pim::talk::{
    FILES_FEDERATED, NewParcel, PARCEL_MAYBE, PARCEL_NO_ROOM, PARCEL_NOT_SHARED, PARCEL_THERE, PARCEL_TWICE, PARCEL_UNREAD, PARCELS_WAITING,
    ParcelLeft, TALK_AWAY,
};
use sha2::{Digest, Sha256};

use super::super::outbox::MAX_OUTBOX;
use super::super::talk_reference;
use super::tries::{Given, Going, Sending, Spot};
use super::*;
use crate::protocols::nextcloud::webdav::{MAX_UPLOAD, ShareMeta};
use sharing::{Item, Places, Unshared};

pub(super) mod sharing;

/// What is said when the work stopped by a fault of its own.
const STOPPED: &str = "The transfer stopped unexpectedly";
/// How many digits the references of files that go together share.
const GROUP: usize = 60;

/// The parcels waiting for their turn, in memory only.
#[derive(Default)]
pub(in super::super) struct Parcels {
    waiting: VecDeque<Waiting>,
    /// Those on their way: their ask and their room.
    going: Vec<(u64, String)>,
}

/// A parcel, and where it goes.
struct Waiting {
    ask: u64,
    token: String,
    parcel: NewParcel,
}

/// A parcel that leaves: what its thread needs.
struct Leaving {
    n: Nextcloud,
    by: Sending,
    federated: bool,
    parcel: NewParcel,
    tries: Tries,
}

impl Leaving {
    /// The files put, then shared: how it went. Each put is told by `step`.
    fn go(&self, step: &dyn Fn(u32, u32)) -> Told {
        let mut told = Told::nothing(&self.parcel, STOPPED);
        // What went before a fault of its own is known all the same.
        let _ = fenced(|| share_all(self, step, &mut told));
        told
    }
}

/// What a parcel's thread tells the worker as it ends.
pub(crate) struct ParcelNews {
    ask: u64,
    token: String,
    left: Vec<ParcelLeft>,
    caption_left: bool,
    /// The words to send as a message of their own, and how.
    message: Option<(String, Place)>,
    /// The files that are there: their user hears of them once this is told.
    there: Vec<Going>,
}

impl Worker {
    /// The files of `parcel` shared in `room` (a token or a row's id).
    pub(in super::super) fn parcel_job(&mut self, room: &str, ask: u64, parcel: NewParcel) {
        let token = match (parcel.check(), token_of(room)) {
            (Err(why), _) => Err(why),
            (_, None) => Err("That conversation can't be used"),
            (_, Some(_)) if self.parcels.waiting.len() >= PARCELS_WAITING => Err("Too many files are going up or down: wait for one to end"),
            (_, Some(token)) => Ok(token),
        };
        match token {
            Err(why) => self.parcel_refused(ask, &parcel, why),
            Ok(token) => {
                self.parcels.waiting.push_back(Waiting { ask, token, parcel });
                self.parcels_turn();
            }
        }
    }

    /// Nothing of `parcel` went, for `why`.
    fn parcel_refused(&self, ask: u64, parcel: &NewParcel, why: &str) {
        let left = (0u32..).zip(&parcel.files).map(|(file, _)| ParcelLeft { file, why: why.to_string() }).collect();
        self.emit(Event::ParcelDone { account: self.account.clone(), ask, left, caption_left: parcel.words().is_some() });
    }

    /// The next parcels waiting started, as far as there are places among the transfers; at every
    /// turn of the worker, and as soon as a transfer ends. Without the network none waits: they
    /// are given back.
    pub(in super::super) fn parcels_turn(&mut self) {
        while !self.parcels.waiting.is_empty() {
            if self.offline || self.blocked() {
                for w in std::mem::take(&mut self.parcels.waiting) {
                    self.parcel_refused(w.ask, &w.parcel, TALK_AWAY);
                }
                return;
            }
            if self.transfers.load(std::sync::atomic::Ordering::SeqCst) >= MAX_TRANSFERS {
                return;
            }
            let busy = |token: &str| self.parcels.going.iter().any(|(_, t)| t == token);
            let Some(next) = self.parcels.waiting.iter().position(|w| !busy(&w.token)) else { return };
            if let Some(w) = self.parcels.waiting.remove(next) {
                self.start_parcel(w);
            }
        }
    }

    /// `parcel` ready to leave for the room `token`, or why it can't now.
    fn leaving(&mut self, token: &str, parcel: NewParcel) -> Result<Leaving, String> {
        if let Some(why) = unplaced(&parcel.place) {
            return Err(why.into());
        }
        let known = self.rooms.get(token).map(|r| (r.room.federated, r.newest));
        let (federated, since) = known.ok_or_else(|| NextcloudError::Gone.to_string())?;
        let n = self.asking()?;
        let by = Sending {
            who: self.copy.account().to_string(),
            token: token.into(),
            spot: Spot::of(&parcel.place),
            since,
            worker: Arc::downgrade(&self.alive),
            clock: self.d.clock.clone(),
        };
        Ok(Leaving { n, by, federated, parcel, tries: self.d.tries.clone() })
    }

    fn start_parcel(&mut self, w: Waiting) {
        let leaving = match self.leaving(&w.token, w.parcel.clone()) {
            Ok(leaving) => leaving,
            Err(why) => return self.parcel_refused(w.ask, &w.parcel, &why),
        };
        let (ask, token, account) = (w.ask, w.token.clone(), self.account.clone());
        let (emit, tx, back) = (self.d.emit.clone(), self.tx.clone(), self.tx.clone());
        self.parcels.going.push((w.ask, w.token.clone()));
        let work = move || {
            let told = leaving.go(&|done, of| emit(Event::ParcelStep { account: account.clone(), ask, done, of }));
            log::info!("{account}: talk: {} of {} files shared", told.gone(), told.why.len());
            match tx.send(Msg::Parcel(told.news(ask, token, &leaving.parcel))) {
                // The worker stopped meanwhile: told from here, but words alone have no one to send them.
                Err(SendError(Msg::Parcel(news))) => Some(news.told(&account)),
                _ => None,
            }
        };
        self.transfer("parcel", work, move |why| {
            let _ = back.send(Msg::Parcel(Told::nothing(&w.parcel, &why).news(w.ask, w.token, &w.parcel)));
            None::<Event>
        });
    }

    /// The local file `file` shared alone in `room`, at `place`: as the only one of a parcel, but at
    /// once, and answered by [`Event::Attached`].
    pub(in super::super) fn attach_job(&mut self, room: &str, ask: u64, file: String, place: Place) {
        let account = self.account.clone();
        let said = move |error: Option<String>| Event::Attached { account: account.clone(), ask, error };
        let parcel = NewParcel { files: vec![file], place, ..NewParcel::default() };
        let leaving = match (parcel.check(), token_of(room)) {
            (Err(why), _) => Err(why.to_string()),
            (_, None) => Err("That conversation can't be used".to_string()),
            (_, Some(token)) => self.leaving(&token, parcel),
        };
        let leaving = match leaving {
            Ok(leaving) => leaving,
            Err(why) => return self.emit(said(Some(why))),
        };
        let refused = said.clone();
        let work = move || {
            let mut told = leaving.go(&|_, _| {});
            heard(&mut told.there);
            said(told.why.into_iter().flatten().next())
        };
        self.transfer("attach", work, move |why| refused(Some(why)));
    }

    /// A parcel ended: how it went is told, and its words sent when no file carried them.
    pub(in super::super) fn parcel_news(&mut self, mut news: ParcelNews) {
        self.parcels.going.retain(|(a, _)| *a != news.ask);
        let mut there = std::mem::take(&mut news.there);
        // The outbox takes the words, or the window has them back.
        if self.outbox.len() < MAX_OUTBOX
            && let Some((text, place)) = news.message.take()
        {
            // They are said beside the files: whoever sends these again has said them too.
            if let Some(last) = there.last_mut() {
                last.made.carried = Some(text.clone());
            }
            self.send_job(&news.token, format!("parcel-{}", talk_reference()), text, place);
        }
        self.emit(news.told(&self.account));
        heard(&mut there);
    }
}

impl ParcelNews {
    /// As the engine hears it; words still to be sent as a message didn't go.
    fn told(self, account: &str) -> Event {
        Event::ParcelDone { account: account.into(), ask: self.ask, left: self.left, caption_left: self.caption_left || self.message.is_some() }
    }
}

/// The user hears that these went, as long as their worker is there to tell.
fn heard(there: &mut [Going]) {
    there.iter_mut().for_each(|g| g.unheard = false);
}

/// How a parcel's files went, as far as it is known.
struct Told {
    /// Why each wasn't shared; none: it was.
    why: Vec<Option<String>>,
    /// A file in the room carries the words (and is the answer they are).
    carried: bool,
    /// The server lets words go with a file.
    captions: bool,
    /// Those that are there, the ones given back for being there already included.
    there: Vec<Going>,
}

impl Told {
    fn nothing(parcel: &NewParcel, why: &str) -> Told {
        Told { why: vec![Some(why.to_string()); parcel.files.len()], carried: false, captions: true, there: Vec::new() }
    }

    /// `file` is there. Its user hears of it with the others, not before.
    fn went(&mut self, file: usize, mut going: Going) {
        self.set(file, None);
        going.unheard = true;
        self.there.push(going);
    }

    /// `file` is there from before, and isn't shared again unless it is asked for once more: its user
    /// hears of it with the others.
    fn already(&mut self, file: usize, mut going: Going) {
        self.set(file, Some(PARCEL_THERE.into()));
        going.unheard = true;
        self.there.push(going);
    }

    fn set(&mut self, file: usize, why: Option<String>) {
        if let Some(w) = self.why.get_mut(file) {
            *w = why;
        }
    }

    fn gone(&self) -> usize {
        self.why.iter().filter(|w| w.is_none()).count()
    }

    fn news(self, ask: u64, token: String, parcel: &NewParcel) -> ParcelNews {
        let gone = self.gone();
        let words = parcel.words().filter(|_| !self.carried);
        // On their own when files went that can't carry them, or none is left to: else they go
        // back with what is left.
        let alone = gone > 0 && (!self.captions || gone == self.why.len());
        let message = words.filter(|_| alone).map(|w| (w.to_string(), parcel.place.clone()));
        let left = (0u32..).zip(self.why).filter_map(|(file, why)| Some(ParcelLeft { file, why: why? })).collect();
        ParcelNews { ask, token, left, caption_left: words.is_some() && !alone, message, there: self.there }
    }
}

/// A file open, whose content was read once.
pub(super) struct Opened {
    file: File,
    len: u64,
    name: String,
    /// The SHA-256 of its name and of what is in it.
    content: [u8; 32],
}

impl Opened {
    fn begun(name: &str) -> Sha256 {
        Sha256::new().chain_update(name.as_bytes()).chain_update([0])
    }

    /// The file `path`, an ordinary one of 1 byte to [`MAX_UPLOAD`]; else what is said of it.
    pub(super) fn of(path: &str) -> Result<Opened, String> {
        let unread = |_| PARCEL_UNREAD.to_string();
        // Looked at before it is opened: opening a pipe would wait for its other end.
        if !std::fs::metadata(path).map_err(unread)?.is_file() {
            return Err(PARCEL_UNREAD.into());
        }
        let file = File::open(path).map_err(unread)?;
        let len = file.metadata().map_err(unread)?.len();
        if len == 0 {
            return Err(PARCEL_UNREAD.into());
        }
        if len > MAX_UPLOAD {
            return Err(NextcloudError::TooBig.to_string());
        }
        let name = sanitize_filename(&Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let mut hash = Opened::begun(&name);
        let mut reading = Read::take(&file, len);
        let mut piece = vec![0u8; 64 << 10];
        loop {
            match reading.read(&mut piece) {
                Ok(0) => break,
                Ok(n) => hash.update(piece.get(..n).unwrap_or_default()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(unread(e)),
            }
        }
        Ok(Opened { file, len, name, content: hash.finalize().into() })
    }

    /// Put at `at`, from its start: only what was read when it was opened is taken to have gone.
    /// `unread`: what stopped it is the file's (it changed, or can't be read any more).
    pub(super) fn put(&self, n: &Nextcloud, at: &str, unread: &mut bool) -> Result<(), NextcloudError> {
        let mut from = &self.file;
        let changed = || NextcloudError::Failed(PARCEL_UNREAD.into());
        if from.seek(SeekFrom::Start(0)).is_err() {
            *unread = true;
            return Err(changed());
        }
        let mut hashed = Hashed { from, hash: Opened::begun(&self.name), broke: false };
        let put = n.dav_put_from(at, &mut hashed, self.len, MAX_UPLOAD);
        let Hashed { hash, broke, .. } = hashed;
        let same = <[u8; 32]>::from(hash.finalize()) == self.content;
        let whole = self.file.metadata().is_ok_and(|m| m.len() == self.len);
        *unread = broke || !whole || (put.is_ok() && !same);
        if put.is_ok() && !same {
            n.talk_draft_dropped(at);
            return Err(changed());
        }
        put
    }
}

/// A file being sent: what goes is what was read first, or it isn't it that went.
struct Hashed<'a> {
    from: &'a File,
    hash: Sha256,
    broke: bool,
}

impl Read for Hashed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.from.read(buf);
        match &read {
            Ok(n) => self.hash.update(buf.get(..*n).unwrap_or_default()),
            Err(e) => self.broke |= e.kind() != std::io::ErrorKind::Interrupted,
        }
        read
    }
}

/// How an error reads to the user: in the words of a parcel where there are.
fn why(e: &NextcloudError) -> String {
    match e {
        NextcloudError::Network(_) => TALK_AWAY.into(),
        NextcloudError::Refused { status: 507, .. } => PARCEL_NO_ROOM.into(),
        e => e.to_string(),
    }
}

/// Whether what follows would fare no better.
fn stops(e: &NextcloudError) -> bool {
    matches!(
        e,
        NextcloudError::Network(_)
            | NextcloudError::SignIn
            | NextcloudError::Busy { .. }
            | NextcloudError::ThreadGone
            | NextcloudError::Refused { status: 507, .. }
    )
}

/// The files of `parcel` put on the server, then shared: what becomes of each is noted in `told`
/// as it is known, and how many are put (or won't be) is told by `step`.
fn share_all(leaving: &Leaving, step: &dyn Fn(u32, u32), told: &mut Told) {
    let Leaving { n, by, federated, parcel, tries } = leaving;
    let words = parcel.words();
    let there = |told: &mut Told, file: usize, going: Going| {
        told.carried |= going.made.carried.as_deref() == Some(words.unwrap_or_default());
        told.went(file, going);
    };
    // Read here first: what can't be is known before the server is asked anything.
    let mut opened: Vec<(usize, Opened, Going)> = Vec::new();
    for (i, path) in parcel.files.iter().enumerate() {
        let given = if parcel.again.contains(path) { Given::Back } else { Given::Anew };
        match Opened::of(path).and_then(|f| Ok((Going::begin(tries, by, f.content, given, PARCEL_TWICE).map_err(|e| e.to_string())?, f))) {
            Ok((going, file)) => opened.push((i, file, going)),
            Err(why) => told.set(i, Some(why)),
        }
    }
    if opened.is_empty() {
        return;
    }
    let caps = match n.capabilities() {
        Ok(caps) if *federated && !caps.federated_files => Err(FILES_FEDERATED.to_string()),
        Ok(caps) => Ok(caps),
        Err(e) => Err(why(&e)),
    };
    let caps = match caps {
        Ok(caps) => caps,
        Err(why) => return opened.iter().for_each(|(i, ..)| told.set(*i, Some(why.clone()))),
    };
    told.captions = caps.captions;

    // All put before the first is shared, where nobody sees them.
    let mut places = Places::new(n, &caps, (&by.token, parcel.place.thread), *federated, opened.iter().map(|(_, f, _)| f.name.clone()).collect());
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let (of, mut done) = (parcel.files.len(), parcel.files.len().saturating_sub(opened.len()));
    let mut ready: Vec<(usize, Opened, Going)> = Vec::new();
    let mut stopped: Option<NextcloudError> = None;
    for (i, file, mut going) in opened {
        if let Some(e) = &stopped {
            told.set(i, Some(why(e)));
            continue;
        }
        let mut unread = false;
        let mut put = |n: &Nextcloud, to: &str| file.put(n, to, &mut unread);
        let mut item = Item { name: &file.name, put: &mut put };
        let went = going.went_before(n).and_then(|went| if went { Ok(true) } else { places.put(&mut going, &mut item).map(|()| false) });
        match went {
            Ok(true) if going.went_unheard() => told.already(i, going),
            Ok(true) => there(told, i, going),
            Ok(false) => ready.push((i, file, going)),
            Err(_) if unread => told.set(i, Some(PARCEL_UNREAD.into())),
            Err(e) => {
                told.set(i, Some(why(&e)));
                stopped = Some(e).filter(stops);
            }
        }
        done = done.saturating_add(1);
        step(count(done), count(of));
    }
    // A full server shares what it took; one that can't be asked shares nothing.
    if let Some(e) = stopped.filter(|e| !matches!(e, NextcloudError::Refused { .. })) {
        return ready.iter().for_each(|(i, ..)| told.set(*i, Some(why(&e))));
    }

    // Those that go together say so. One whose share was asked for keeps the reference it is looked
    // for by; one that was to go with others before keeps theirs.
    if ready.len() > 1 {
        let group: String = talk_reference().chars().take(GROUP).collect();
        for (at, (.., going)) in (1u32..).zip(&mut ready) {
            if !going.made.shared && !grouped(&going.made.reference) {
                going.made.reference = format!("{group}-{at:03}");
            }
        }
    }
    let last = ready.len().saturating_sub(1);
    let mut stopped: Option<NextcloudError> = None;
    for (at, (i, file, mut going)) in ready.into_iter().enumerate() {
        if let Some(e) = &stopped {
            told.set(i, Some(why(e)));
            continue;
        }
        let closes = at == last && !told.carried;
        // Without `media-caption` the words are a message, and the answer is theirs.
        let answers = closes && (caps.captions || words.is_none());
        let place = if answers { parcel.place.clone() } else { Place { reply_to: None, title: None, ..parcel.place.clone() } };
        let caption = words.filter(|_| closes && caps.captions).map(str::to_string);
        going.made.carried = answers.then(|| caption.clone().unwrap_or_default());
        let meta = ShareMeta { voice: false, caption, place };
        let mut unread = false;
        let mut put = |n: &Nextcloud, to: &str| file.put(n, to, &mut unread);
        match places.share(&mut going, &mut Item { name: &file.name, put: &mut put }, &meta) {
            Ok(()) => {
                told.went(i, going);
                told.carried |= answers;
            }
            Err(e) => {
                let said = match &e {
                    _ if unread => PARCEL_UNREAD.into(),
                    // An answer lost, an error of the server's own: the room doesn't have it.
                    Unshared::NotThere(e)
                        if !matches!(
                            e,
                            NextcloudError::Refused { status: 400..=499 | 507, .. } | NextcloudError::Busy { .. } | NextcloudError::ThreadGone
                        ) =>
                    {
                        PARCEL_NOT_SHARED.into()
                    }
                    Unshared::AtIt(_) => PARCEL_MAYBE.into(),
                    Unshared::Refused(e) | Unshared::NotThere(e) | Unshared::Unknown(e) => why(e),
                };
                told.set(i, Some(said));
                stopped = Some(e.why()).filter(stops);
            }
        }
    }
}

/// Whether `reference` is one of those of files that went together.
fn grouped(reference: &str) -> bool {
    reference.as_bytes().get(GROUP) == Some(&b'-')
}
