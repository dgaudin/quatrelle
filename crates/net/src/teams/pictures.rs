// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Pictures and presence, fetched by the Teams worker for what is on screen, only when the engine
//! asks:
//!
//! * A message's hosted image ([`Picture::Hosted`]): only one of the first
//!   [`HOSTED_PER_MESSAGE`] the copy's message shows, never one of a message the copy holds as
//!   deleted or doesn't hold. The client builds the address from the message's own chat and ids
//!   (`TeamsClient::hosted`, which checks them again), reads [`MAX_PICTURE`] bytes at most, a
//!   chat's at most one a second. Kept in the copy's image cache under its bytes' hash.
//! * The image of a file shared in a message ([`Picture::File`]), from the organisation's own drives
//!   alone: `pictures/files.rs`, on a lane of its own. Kept the same way.
//! * Someone's photo ([`Picture::Photo`]): kept the same way. None (404) means initials, and is
//!   remembered a day on Graph's clock.
//! * An image from another site ([`Picture::Outside`]): the user clicked it, Teams being on. Over
//!   `https` only, to the internet only (`http::get_public`: never this computer or its network,
//!   whatever the name resolves to, redirects included), [`MAX_PICTURE`] bytes at most, a minute
//!   in all, on a thread of its own (a slow server never holds the worker); never kept. The
//!   minute is the fetch's own (`http::get_public_within`): a server that trickles its answer
//!   holds that thread no longer, and its place is free again then.
//! * A picture the copy has is answered from it at once, without a request (a hosted one only
//!   while its message shows it); one that can't be had (refused, too big, not the message's own,
//!   busy or offline three times, an outside fetch that failed) is said so, once for each ask
//!   ([`NoPicture`](teams::Event::NoPicture)), and isn't asked again in this run: asked again,
//!   it's answered at once, without a request. After a failure, the cadences have the next turn.
//! * Presence ([`Job::Visible`](quatrelle_model::pim::teams::Job::Visible)): the people shown, at
//!   most [`PRESENCE_IDS`], asked every minute in one request, said in events of [`EVENT_ITEMS`],
//!   kept in memory only. Those of another organisation ([`elsewhere`]) are asked for in a request of
//!   their own, at the next step, as [`assumed::PRESENCE`] has it: one Graph doesn't know could fail
//!   everyone's. Refused once, theirs isn't asked for again until Quatrelle starts again.
//! * Nor is the photo of one of them asked for ([`assumed::PHOTOS`]): initials.
//!
//! The worker never decodes a picture: the window does, off its own thread, within its limits.
//! What is hostile here: what a sender wrote (its hosted images' ids, its pictures' addresses), and
//! the copy read back. What it protects: nothing a sender wrote makes Quatrelle reach out on its
//! own (pictures are asked for what the screen shows, an outside one on a click), the work a
//! message can cause (twenty images of ten megabytes), and a deleted message's pictures staying
//! gone.

use std::collections::{HashSet, VecDeque};
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::time::{Duration, Instant};

use quatrelle_model::pim::teams::outside::assumed::{self, PresenceOutside};
use quatrelle_model::pim::teams::{
    self, Attachment, ChatMessage, EVENT_ITEMS, HOSTED_PER_MESSAGE, MAX_PICTURE, Member, PRESENCE_IDS, Picture, Presence, mentionable,
};

use super::backfill::room;
use super::graph::{TeamsClient, presence_of};
use super::limits::{Cadence, Route, retry_wait};
use super::store::id_ok;
use super::worker::{Emit, Worker, busy, kind, of_the_network};
use crate::NetError;
use crate::http::{self, Url};
use crate::stream::is_public;
use crate::worker::connect::fenced;

mod files;

pub(crate) use files::{again, came};

/// The most pictures waiting to be fetched: past it, the oldest asked for is let go (what the
/// screen shows now matters more).
const MAX_PENDING: usize = 200;
/// The most pictures remembered as not to be had in this run.
const MAX_REFUSED: usize = 1_000;
/// The most pages of a chat looked through for a picture's message, newest first.
const LOOKUP_PAGES: usize = 200;
/// Short of disk, pictures are looked at again this long after.
const ROOM_LOOK: Duration = Duration::from_secs(10);
/// How long Graph's word that someone has no photo holds.
const DAY_MS: i64 = 86_400_000;
/// The longest outside picture's address fetched.
const MAX_ADDRESS: usize = 4096;
/// How many times a picture is asked for when Graph is busy or the network fails, in this run.
const TRIES: u8 = 3;
/// The outside pictures clicked and waiting for their thread: past it, a click is refused.
const OUTSIDE_QUEUE: usize = 4;
/// How long an outside picture is waited for, all of it (connections, redirects, the bytes).
const OUTSIDE_DEADLINE: Duration = Duration::from_secs(60);
/// The most outside fetches still running, their deadline passed or not: past it, a click is
/// refused until one ends (a server that trickles holds a thread, never the worker).
const MAX_STALLED: usize = 2;

/// What fetches an outside picture within a deadline: `http::get_public_within`, or a test's
/// stand-in.
type Fetch = fn(&str, usize, Duration) -> crate::Result<http::Response>;

/// The most people of other organisations remembered, and the most of the user's own.
const MAX_ELSEWHERE: usize = 20_000;

/// What the pictures and the presence hold between two steps, in memory only. Every collection is
/// bounded ([`MAX_PENDING`], [`MAX_REFUSED`], [`PRESENCE_IDS`],
/// [`MAX_ELSEWHERE`]).
#[derive(Default)]
pub(crate) struct Pictures {
    /// Asked for and not fetched yet, oldest first, each once, with the tries it has had.
    pending: VecDeque<(Picture, u8)>,
    /// Those not to be had in this run: refused, too big, not their message's own.
    refused: HashSet<Picture>,
    /// The people shown (user ids).
    visible: Vec<String>,
    /// The presence's last minute came with nobody shown: someone shown now is asked at once.
    idle: bool,
    /// The people met in the chats who are of another organisation, or not known to be of the user's (user
    /// ids, in small letters).
    elsewhere: HashSet<String>,
    /// Those a chat's members proved to be of the user's: a chat that says less of them changes nothing.
    ours: HashSet<String>,
    /// Those of them shown, to be asked for once the colleagues were.
    apart: Vec<String>,
    /// Graph refused theirs: not asked for again.
    apart_refused: bool,
    /// Short of disk: no picture fetched before then.
    not_before: Option<Instant>,
    /// The page where a message of this chat was last found: looked at first next time.
    found: Option<(String, u32)>,
    /// A picture's request just failed: the next turn is the cadences'.
    failed: bool,
    /// Graph gave a file's thumbnail an address that isn't on Microsoft's file hosts: the files
    /// themselves are asked for, in this run.
    whole: bool,
    /// Those Graph has no thumbnail of: the file itself is asked for.
    unshrunk: HashSet<Picture>,
    /// The address of the file whose image is under way, as its message had it.
    under_way: String,
    /// Where outside pictures go to be fetched: their thread, started at the first click.
    outside: Option<SyncSender<(String, Fetch, Duration)>>,
}

impl Pictures {
    /// Nothing under way any more (switched off, signed out, another sign-in): the people shown
    /// stay, the window still shows them.
    pub(crate) fn halt(&mut self) {
        *self = Pictures {
            visible: std::mem::take(&mut self.visible),
            elsewhere: std::mem::take(&mut self.elsewhere),
            ours: std::mem::take(&mut self.ours),
            apart_refused: self.apart_refused,
            whole: self.whole,
            outside: self.outside.take(),
            ..Pictures::default()
        };
    }

    /// Nobody signed in any more, or someone else: the people shown and the pictures asked for
    /// are forgotten, never asked about under another account's token.
    pub(crate) fn forget_people(&mut self) {
        self.visible.clear();
        self.pending.clear();
        self.elsewhere.clear();
        self.ours.clear();
        self.apart.clear();
        self.apart_refused = false;
    }

    /// The members of a chat, as Graph gives them: which of them are of another organisation than
    /// `tenant`. A guest of this one is in its directory: their photo and presence are asked for as anyone's.
    /// Whoever one chat proves to be of it is, whatever a chat whose members Graph refuses knows of them.
    pub(crate) fn met(&mut self, members: &[Member], tenant: &str) {
        for m in members {
            let id = m.user_id.to_ascii_lowercase();
            if mentionable(m, tenant) {
                self.elsewhere.remove(&id);
                if self.ours.len() < MAX_ELSEWHERE {
                    self.ours.insert(id);
                }
            } else if self.elsewhere.len() < MAX_ELSEWHERE && !self.ours.contains(&id) {
                self.elsewhere.insert(id);
            }
        }
    }

    /// Whether someone is of another organisation, as far as the chats' members say.
    pub(crate) fn elsewhere(&self, user: &str) -> bool {
        self.elsewhere.contains(&user.to_ascii_lowercase())
    }
}

/// [`Job::Picture`](quatrelle_model::pim::teams::Job::Picture): answered from the copy at once
/// when it has it (a hosted image only when its message, as the copy holds it, shows it), an
/// outside picture handed to its own thread (the user clicked it), any other left to the next
/// steps. One without a usable id is answered with nothing.
pub(crate) fn picture(w: &mut Worker, picture: Picture) {
    let usable = match &picture {
        Picture::Hosted { chat, message, hosted } => [chat, message, hosted].into_iter().all(|id| id_ok(id)),
        Picture::File { chat, message, attachment } => [chat, message, attachment].into_iter().all(|id| id_ok(id)),
        Picture::Photo { user } => id_ok(user),
        Picture::Outside { url } => return outside(w, url),
        // A Talk preview is the Talk worker's, never Graph's.
        Picture::Shared { .. } | Picture::Avatar { .. } => return log::info!("teams: a picture of Talk's isn't Teams' to fetch"),
    };
    if !usable {
        return log::info!("teams: a picture without a usable id passed over");
    }
    if let Picture::Hosted { chat, message, hosted } = &picture {
        match own(w, chat, message, hosted) {
            Some(true) => {}
            Some(false) => {
                refuse(w, picture);
                return;
            }
            // No copy yet to tell: nothing said, nothing remembered.
            None => return,
        }
    }
    if let Picture::File { chat, message, attachment } = &picture
        && files::shown(w, chat, message, attachment).is_none()
    {
        // Not remembered: the user's drive may not be known yet.
        return w.say(teams::Event::NoPicture { picture });
    }
    if let Some(bytes) = kept(w, &picture) {
        return say(w, picture, bytes);
    }
    let p = &mut w.pictures;
    let never = !assumed::PHOTOS && matches!(&picture, Picture::Photo { user } if p.elsewhere(user));
    if never || p.refused.contains(&picture) {
        return w.say(teams::Event::NoPicture { picture });
    }
    if p.pending.iter().any(|(q, _)| *q == picture) || w.transfers.shows(&picture) {
        return;
    }
    if p.pending.len() >= MAX_PENDING {
        p.pending.pop_front();
    }
    p.pending.push_back((picture, 0));
}

/// Whether a picture waits that may be fetched at `now`, as far as the disk goes, or the presence of the
/// people outside: the loop comes back to it at once.
pub(crate) fn waiting(w: &Worker, now: Instant) -> bool {
    let picture = || w.pictures.pending.iter().any(|(p, _)| its_turn(w, p));
    !w.pictures.apart.is_empty() || (w.pictures.not_before.is_none_or(|at| now >= at) && picture())
}

/// Whether `p`'s turn can come now, whatever the limiter says: a file's image waits for the one under way,
/// whose end wakes the loop (`files::wake`).
fn its_turn(w: &Worker, p: &Picture) -> bool {
    !matches!(p, Picture::File { .. }) || !w.transfers.showing()
}

/// One picture fetched: the first one waiting whose route the limiter lets go now. Whether a
/// request was made.
pub(crate) fn step(w: &mut Worker, now: Instant) -> bool {
    if !waiting(w, now) || std::mem::take(&mut w.pictures.failed) {
        return false;
    }
    if !room(w, now) {
        w.pictures.not_before = now.checked_add(ROOM_LOOK);
        return false;
    }
    w.pictures.not_before = None;
    let routes: Vec<(usize, Route)> =
        w.pictures.pending.iter().enumerate().filter(|(_, (p, _))| its_turn(w, p)).map(|(i, (p, _))| (i, route(w, p))).collect();
    let Some(at) = routes.iter().find(|(_, r)| w.limiter.wait(*r, now).is_zero()).map(|(i, _)| *i) else {
        // Told when the first may go: the loop doesn't turn again before.
        if let Some((_, r)) = routes.first() {
            w.may(*r, now);
        }
        return false;
    };
    match w.pictures.pending.remove(at) {
        Some((Picture::Hosted { chat, message, hosted }, tries)) => fetch_hosted(w, chat, message, hosted, tries, now),
        Some((Picture::File { chat, message, attachment }, tries)) => files::fetch(w, chat, message, attachment, tries, now),
        Some((Picture::Photo { user }, tries)) => fetch_photo(w, user, tries, now),
        Some((Picture::Outside { .. } | Picture::Shared { .. } | Picture::Avatar { .. }, _)) | None => false,
    }
}

/// [`Job::Visible`](quatrelle_model::pim::teams::Job::Visible): the people now shown, each once,
/// the first [`PRESENCE_IDS`] with a usable id. Shown after a minute with nobody, they're asked at
/// once; otherwise at the minute.
pub(crate) fn visible(w: &mut Worker, users: Vec<String>) {
    let mut seen = HashSet::new();
    let users: Vec<String> = users.into_iter().filter(|u| id_ok(u) && seen.insert(u.clone())).take(PRESENCE_IDS).collect();
    let someone = !users.is_empty();
    w.pictures.visible = users;
    if someone && std::mem::take(&mut w.pictures.idle) {
        w.limiter.prompt(Cadence::Presence);
    }
}

/// The presence's minute: the people shown asked in one request, said by user id, only those
/// asked for; those of another organisation in one of their own, at the next step
/// ([`assumed::PRESENCE`]). Whether a request was made.
pub(crate) fn presence(w: &mut Worker, now: Instant) -> bool {
    if !w.pictures.apart.is_empty() {
        if !w.may(Route::Presence, now) {
            return false;
        }
        let ids = std::mem::take(&mut w.pictures.apart);
        return ask_presence(w, &ids, true, now);
    }
    if !w.limiter.due(Cadence::Presence, now) {
        return false;
    }
    if w.pictures.visible.is_empty() {
        w.limiter.ran(Cadence::Presence, now);
        w.pictures.idle = true;
        return false;
    }
    if !w.may(Route::Presence, now) {
        return false;
    }
    w.limiter.ran(Cadence::Presence, now);
    w.pictures.idle = false;
    let (mut theirs, mut ids): (Vec<String>, Vec<String>) = w.pictures.visible.iter().cloned().partition(|u| w.pictures.elsewhere(u));
    match assumed::PRESENCE {
        PresenceOutside::Never => theirs.clear(),
        PresenceOutside::Apart if w.pictures.apart_refused => theirs.clear(),
        PresenceOutside::Apart => {}
        PresenceOutside::Together => ids.append(&mut theirs),
    }
    if ids.is_empty() {
        return !theirs.is_empty() && ask_presence(w, &theirs, true, now);
    }
    w.pictures.apart = theirs;
    ask_presence(w, &ids, false, now)
}

/// The presence of `ids`, `apart` for people of other organisations: refused, theirs isn't asked for again.
/// A request was made: `true`.
fn ask_presence(w: &mut Worker, ids: &[String], apart: bool, now: Instant) -> bool {
    match w.request(Route::Presence, now, |c| c.presences(ids)) {
        Ok(found) => {
            let asked: HashSet<&str> = ids.iter().map(String::as_str).collect();
            let mut said = HashSet::new();
            let presences: Vec<(String, Presence)> =
                found.iter().filter_map(presence_of).filter(|(id, _)| asked.contains(id.as_str()) && said.insert(id.clone())).collect();
            for chunk in presences.chunks(EVENT_ITEMS) {
                w.say(teams::Event::Presence { presences: chunk.to_vec() });
            }
        }
        // Busy or offline: as any cadence. Refused (a permission not granted): the dots stay
        // grey, and the rest goes on.
        Err(e) if busy(&e) || of_the_network(&e) => w.failed(Cadence::Presence, "presence", &e, now),
        Err(e) if apart && matches!(e, NetError::Protocol(_)) => {
            log::warn!("teams: the presence of people of other organisations was refused ({}); not asked for again", kind(&e));
            w.pictures.apart_refused = true;
        }
        Err(e) => log::warn!("teams: presence failed: {}", kind(&e)),
    }
    true
}

/// What limits a picture's request: its chat's images, hosted or of its files, or the photos.
fn route(w: &Worker, p: &Picture) -> Route {
    match p {
        Picture::Hosted { chat, .. } | Picture::File { chat, .. } => Route::Hosted(w.key_of(chat)),
        Picture::Photo { .. } | Picture::Outside { .. } | Picture::Shared { .. } | Picture::Avatar { .. } => Route::Photo,
    }
}

/// A picture as the copy has it.
fn kept(w: &mut Worker, picture: &Picture) -> Option<Vec<u8>> {
    if let Picture::File { chat, message, attachment } = picture {
        let url = files::shown(w, chat, message, attachment)?;
        return w.copy.as_ref()?.file_image(chat, message, &url);
    }
    let copy = w.copy.as_ref()?;
    match picture {
        Picture::Hosted { chat, message, hosted } => copy.hosted(chat, message, hosted),
        Picture::Photo { user } => copy.photo(user).0,
        Picture::Outside { .. } | Picture::File { .. } | Picture::Shared { .. } | Picture::Avatar { .. } => None,
    }
}

fn say(w: &Worker, picture: Picture, bytes: Vec<u8>) {
    w.say(teams::Event::Picture { picture, bytes });
}

/// A message's hosted image from Graph: only one of the first twenty the copy's message shows, the
/// message not deleted; kept, then said. Whether a request was made.
fn fetch_hosted(w: &mut Worker, chat: String, message: String, hosted: String, tries: u8, now: Instant) -> bool {
    let picture = Picture::Hosted { chat: chat.clone(), message: message.clone(), hosted: hosted.clone() };
    // Nothing changes the copy between this look and the picture kept: a deletion that purged
    // its pictures is never undone by a late fetch.
    if own(w, &chat, &message, &hosted) != Some(true) {
        return refuse(w, picture);
    }
    if let Some(bytes) = kept(w, &picture) {
        say(w, picture, bytes);
        return false;
    }
    let route = Route::Hosted(w.key_of(&chat));
    match w.request(route, now, |c| c.hosted(&chat, &message, &hosted, MAX_PICTURE)) {
        Ok(bytes) => {
            if let Some(copy) = w.copy.as_ref()
                && copy.put_hosted(&chat, &message, &hosted, &bytes).is_err()
            {
                log::warn!("teams: a picture couldn't be kept in the copy");
            }
            say(w, picture, bytes);
        }
        Err(e) => failed(w, picture, tries, &e, now),
    }
    true
}

/// Whether a hosted image is its message's own as the copy holds the message: the message there,
/// not deleted, and the image one of the first [`HOSTED_PER_MESSAGE`] it shows. `None` without a
/// copy.
fn own(w: &mut Worker, chat: &str, message: &str, hosted: &str) -> Option<bool> {
    w.copy.as_ref()?;
    let Some(m) = message_in_copy(w, chat, message) else {
        log::info!("teams: a picture of a message the copy doesn't hold passed over");
        return Some(false);
    };
    let own = m.deleted.is_none() && first_hosted(&m).contains(&hosted);
    if !own {
        log::info!("teams: a picture that isn't one of the first {HOSTED_PER_MESSAGE} of a message kept passed over");
    }
    Some(own)
}

/// Someone's photo from Graph, unless Graph said less than a day ago that they have none; kept,
/// then said. Whether a request was made.
fn fetch_photo(w: &mut Worker, user: String, tries: u8, now: Instant) -> bool {
    let picture = Picture::Photo { user: user.clone() };
    let Some(copy) = w.copy.as_ref() else { return false };
    let (kept, missing) = copy.photo(&user);
    if let Some(bytes) = kept {
        say(w, picture, bytes);
        return false;
    }
    // A mark further than a day ahead isn't one this worker wrote: Graph's clock went back, or
    // the copy is damaged. Asked again.
    let today = graph_ms(w);
    if missing.is_some_and(|until| today < until && until <= today.saturating_add(DAY_MS)) {
        return false;
    }
    match w.request(Route::Photo, now, |c| c.photo(&user, MAX_PICTURE)) {
        Ok(Some(bytes)) => {
            if let Some(copy) = w.copy.as_ref()
                && copy.put_photo(&user, &bytes).is_err()
            {
                log::warn!("teams: a photo couldn't be kept in the copy");
            }
            say(w, picture, bytes);
        }
        Ok(None) => {
            let until = graph_ms(w).saturating_add(DAY_MS);
            if let Some(copy) = w.copy.as_ref()
                && copy.photo_missing(&user, until).is_err()
            {
                log::warn!("teams: that someone has no photo couldn't be kept in the copy");
            }
        }
        Err(e) => failed(w, picture, tries, &e, now),
    }
    true
}

/// A picture's request failed; the next turn is the cadences'. Busy (429, 503): nothing at all
/// is asked of Teams while its `Retry-After` runs. The network: "Offline", nothing asked for a
/// while. Either way the picture goes to the back of the queue, [`TRIES`] times in all. A refused
/// token was dealt with where it was met. Anything else (refused, not found, too big): not asked
/// again in this run.
fn failed(w: &mut Worker, picture: Picture, tries: u8, e: &NetError, now: Instant) {
    log::warn!("teams: a picture failed: {}", kind(e));
    w.pictures.failed = true;
    let again = busy(e) || of_the_network(e);
    if busy(e) {
        let wait = w.client.as_ref().and_then(TeamsClient::retry_after);
        if let Some(until) = now.checked_add(retry_wait(wait)) {
            w.limiter.pause_all(until);
        }
    } else if of_the_network(e) {
        w.pause(e, now);
    } else if matches!(e, NetError::Auth(_)) {
        return;
    }
    let tries = tries.saturating_add(1);
    if again && tries < TRIES {
        w.pictures.pending.push_back((picture, tries));
    } else {
        refuse(w, picture);
    }
}

/// `picture` isn't to be had in this run: remembered (at most [`MAX_REFUSED`], then all forgotten:
/// asked again, it's looked into again) and said. No request was made: `false`.
fn refuse(w: &mut Worker, picture: Picture) -> bool {
    if w.pictures.refused.len() >= MAX_REFUSED {
        w.pictures.refused.clear();
    }
    w.pictures.refused.insert(picture.clone());
    w.say(teams::Event::NoPicture { picture });
    false
}

/// A message as the copy holds it, looked for from the page where one of its chat was last found,
/// then from the newest pages back.
fn message_in_copy(w: &mut Worker, chat: &str, message: &str) -> Option<ChatMessage> {
    let hint = w.pictures.found.as_ref().filter(|(c, _)| c == chat).map(|(_, page)| *page);
    let (m, page) = w.copy.as_ref()?.message(chat, message, hint, LOOKUP_PAGES)?;
    w.pictures.found = Some((chat.to_string(), page));
    Some(m)
}

/// The first [`HOSTED_PER_MESSAGE`] hosted images a message shows, each once: those in its text in
/// their order, then those it carries.
fn first_hosted(m: &ChatMessage) -> Vec<&str> {
    let shown = m.body.blocks.iter().flat_map(|b| &b.runs).filter_map(|r| r.hosted.as_deref());
    let carried = m.attachments.iter().filter_map(|a| if let Attachment::Hosted { id } = a { Some(id.as_str()) } else { None });
    let mut ids: Vec<&str> = Vec::with_capacity(HOSTED_PER_MESSAGE);
    for id in shown.chain(carried) {
        if ids.len() >= HOSTED_PER_MESSAGE {
            break;
        }
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// The time on Graph's clock (milliseconds since 1970), by the newest `Date` it sent.
fn graph_ms(w: &Worker) -> i64 {
    w.client.as_ref().and_then(TeamsClient::server_time).and_then(|s| s.checked_mul(1000)).unwrap_or_default()
}

/// An outside picture the user clicked: while Teams is on, and when its address is `https` to a
/// site on the internet, handed to the thread outside pictures are fetched on (never this one:
/// a server that answers slowly holds that thread only), at most [`OUTSIDE_QUEUE`] waiting.
fn outside(w: &mut Worker, url: &str) {
    let none = |w: &Worker| w.say(teams::Event::NoPicture { picture: Picture::Outside { url: url.to_string() } });
    if !w.polling() || w.offline() {
        log::info!("teams: an outside picture refused: Teams isn't on, or works offline");
        return none(w);
    }
    if !public_https(url) {
        log::info!("teams: an outside picture refused: not an https address on the internet");
        return none(w);
    }
    let (fetch, deadline) = fetcher(w);
    let Some(tx) = outside_thread(w) else { return none(w) };
    match tx.try_send((url.to_string(), fetch, deadline)) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) => {
            log::info!("teams: an outside picture refused: {OUTSIDE_QUEUE} are waiting already");
            none(w);
        }
        Err(TrySendError::Disconnected(_)) => {
            log::warn!("teams: the outside pictures' thread is gone");
            w.pictures.outside = None;
            none(w);
        }
    }
}

/// Where outside pictures go: their thread, started the first time (`teams-outside`), for as long
/// as the worker lives.
fn outside_thread(w: &mut Worker) -> Option<SyncSender<(String, Fetch, Duration)>> {
    if w.pictures.outside.is_none() {
        let (tx, rx) = mpsc::sync_channel(OUTSIDE_QUEUE);
        let emit = w.emit.clone();
        let spawned = std::thread::Builder::new().name("teams-outside".into()).spawn(move || {
            let stalled = Arc::new(AtomicUsize::new(0));
            for (url, fetch, deadline) in rx {
                fetch_outside(&emit, &stalled, url, fetch, deadline);
            }
        });
        match spawned {
            Ok(_) => w.pictures.outside = Some(tx),
            Err(_) => log::warn!("teams: the outside pictures' thread couldn't be started"),
        }
    }
    w.pictures.outside.clone()
}

/// One outside picture, on its thread: fetched on a thread of its own within `deadline` (the
/// fetch's own: it ends then, whatever the server does), waited for that long, said when it came
/// in time as it came (the window decodes it); never kept. While [`MAX_STALLED`] fetches still
/// run, it's refused.
fn fetch_outside(emit: &Emit, stalled: &Arc<AtomicUsize>, url: String, fetch: Fetch, deadline: Duration) {
    let none = |url: String| emit(quatrelle_model::Event::Teams { event: teams::Event::NoPicture { picture: Picture::Outside { url } } });
    if stalled.load(Ordering::SeqCst) >= MAX_STALLED {
        log::warn!("teams: an outside picture refused: earlier ones are still being fetched");
        return none(url);
    }
    stalled.fetch_add(1, Ordering::SeqCst);
    let (done, came) = mpsc::channel();
    let (address, running) = (url.clone(), stalled.clone());
    let spawned = std::thread::Builder::new().name("teams-outside-fetch".into()).spawn(move || {
        let got = fenced(|| fetch(&address, MAX_PICTURE, deadline));
        running.fetch_sub(1, Ordering::SeqCst);
        let _ = done.send(got);
    });
    if spawned.is_err() {
        stalled.fetch_sub(1, Ordering::SeqCst);
        log::warn!("teams: an outside picture couldn't be fetched: no thread for it");
        return none(url);
    }
    match came.recv_timeout(deadline) {
        Ok(Some(Ok(r))) if r.status == 200 && r.body.len() <= MAX_PICTURE => {
            emit(quatrelle_model::Event::Teams { event: teams::Event::Picture { picture: Picture::Outside { url }, bytes: r.body } });
        }
        Ok(Some(Ok(r))) => {
            log::info!("teams: an outside picture wasn't given (HTTP {})", r.status);
            none(url);
        }
        Ok(Some(Err(e))) => {
            log::info!("teams: an outside picture couldn't be fetched: {}", kind(&e));
            none(url);
        }
        Ok(None) => {
            log::error!("teams: internal error: an outside picture's fetch was given up");
            none(url);
        }
        Err(_) => {
            log::info!("teams: an outside picture took longer than {} s: given up", deadline.as_secs());
            none(url);
        }
    }
}

/// Whether an outside picture's address may be fetched: `https`, plain, and not an address of this
/// computer or its network written as one (a name is judged by `http::get_public` on the addresses
/// it resolves to).
fn public_https(url: &str) -> bool {
    if url.len() > MAX_ADDRESS || url.chars().any(char::is_control) {
        return false;
    }
    let Ok(u) = Url::parse(url) else { return false };
    if !u.https {
        return false;
    }
    match u.host.parse::<IpAddr>() {
        Ok(ip) => is_public(ip),
        Err(_) => !u.host.is_empty(),
    }
}

/// What fetches outside pictures and how long one may take: `http::get_public_within` and
/// [`OUTSIDE_DEADLINE`], or a test's.
#[cfg(not(test))]
fn fetcher(_w: &Worker) -> (Fetch, Duration) {
    (http::get_public_within, OUTSIDE_DEADLINE)
}

#[cfg(test)]
fn fetcher(w: &Worker) -> (Fetch, Duration) {
    (w.hooks.outside.unwrap_or(http::get_public_within), w.hooks.outside_deadline.unwrap_or(OUTSIDE_DEADLINE))
}
