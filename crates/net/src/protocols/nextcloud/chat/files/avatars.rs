// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The avatars of conversations ([`Job::Avatar`]): asked of the user's own server for the rows the
//! window shows, an image by its first bytes, or the emoji an SVG is made of. The SVG itself is
//! never drawn, and never handed on.
//!
//! What is hostile here: the answer (a moderator chose it, maybe on another server), and the copy's
//! files, which someone else may have written.
//! * The request goes to the account's own server with its sign-in, no redirect followed, at most
//!   [`AVATAR_MAX`] bytes within the time a preview has ([`Nextcloud::picture_at`]), and only for a
//!   conversation listed here. [`AVATARS_AT_ONCE`] run at a time, each on a thread of its own; at
//!   most [`QUEUE_MAX`] wait.
//! * What came is told by its first bytes ([`preview_kind`]) and never decoded here: the window
//!   does, off its own thread. An SVG is read by [`avatar_emoji_of`].
//! * The copy keeps an image under the SHA-256 of its content (`avatars/<sha256>.bin`), read back
//!   only if it still is that content; `avatars.json` says which conversation has which, of what
//!   version and since when: at most [`AVATARS_KEPT`] of them and [`AVATARS_BYTES`] of images, the
//!   oldest going first, and none of a conversation no longer listed.
//!
//! One in the copy is answered without a request while its version holds, a day at most
//! ([`AVATAR_FOR`]) in a conversation of two, whose version may not follow the other person's
//! photo. With the server out of reach the copy's is told, whatever its age, after the engine is
//! told to ask again later. A server failing on one keeps the one there was, and isn't asked for it
//! again in this run.
//!
//! [`Job::Avatar`]: quatrelle_model::pim::talk::Job::Avatar

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use quatrelle_model::pim::talk::{
    AVATAR_FOR, AVATAR_MAX, AVATAR_SVG, AVATARS_AT_ONCE, AVATARS_BYTES, AVATARS_KEPT, AvatarLook, avatar_hash_ok, avatar_version_ok, emoji_alone,
    valid_token,
};
use quatrelle_model::pim::teams::ChatKind;
use quick_xml::Reader;
use quick_xml::events::Event as X;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::*;

/// Which conversation has which avatar.
const INDEX: &str = "avatars.json";
/// Where the images are.
const FOLDER: &str = "avatars";
/// The most avatars waiting for a place: past it, one asked for is answered "later".
const QUEUE_MAX: usize = 64;
/// The longest text of a drawing looked at, in bytes: an emoji and the spaces around it.
const TEXT_MAX: usize = 1_024;
/// How deep the elements of a drawing go at most.
const DEPTH_MAX: usize = 32;
/// The most conversations remembered as failed.
const FAILED_MAX: usize = 2_000;
/// What the log calls the request.
const WHAT: &str = "talk avatar";

/// The avatar of a conversation, as the copy's index has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    version: String,
    #[serde(flatten)]
    look: AvatarLook,
    /// When it was read from the server (seconds).
    #[serde(default)]
    at: i64,
    /// How many bytes its image takes.
    #[serde(default)]
    size: usize,
}

impl Kept {
    fn hash(&self) -> Option<&str> {
        if let AvatarLook::Image { hash } = &self.look { Some(hash) } else { None }
    }

    fn sound(&self) -> bool {
        avatar_version_ok(&self.version) && self.look.sound() && self.size <= AVATAR_MAX
    }
}

/// One to fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    /// The conversation as the engine named it, and its token.
    room: String,
    token: String,
    version: String,
}

/// The avatars asked for, in memory only, and the copy's index once read.
#[derive(Default)]
pub(in super::super) struct Avatars {
    /// Waiting for a place, oldest first.
    queue: VecDeque<Wanted>,
    /// Being fetched: (room, version), as the engine named them.
    running: BTreeSet<(String, String)>,
    /// (token, version) the server failed on in this run.
    failed: BTreeSet<(String, String)>,
    /// The copy's, by token; none until it is read.
    kept: Option<BTreeMap<String, Kept>>,
}

/// The path of an image of the copy.
fn image_key(hash: &str) -> String {
    format!("{FOLDER}/{hash}.bin")
}

fn hash_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The emoji an avatar drawn as an SVG shows, when that is all its first text is; none for anything
/// else (a word, two emojis, a script anywhere, a document type or an entity, an element inside the
/// text that isn't text, one longer than [`AVATAR_SVG`]). A fuzz target.
pub fn avatar_emoji_of(svg: &[u8]) -> Option<String> {
    if svg.len() > AVATAR_SVG || preview_kind(svg).is_some() {
        return None;
    }
    let drawing = std::str::from_utf8(svg).ok()?;
    let drawing = drawing.strip_prefix('\u{FEFF}').unwrap_or(drawing);
    let plain = drawing.to_ascii_lowercase();
    if ["<!doctype", "<!entity", "<script", ":script"].iter().any(|bad| plain.contains(bad)) {
        return None;
    }
    let text = first_text(drawing)?;
    emoji_alone(&text).map(str::to_string)
}

/// The characters of the first `text` of a drawing whose root is an `svg`.
fn first_text(drawing: &str) -> Option<String> {
    let mut reader = Reader::from_str(drawing);
    let mut depth = 0_usize;
    // How deep the text stands, once in it.
    let mut inside: Option<usize> = None;
    let mut text = String::new();
    loop {
        let event = reader.read_event().ok()?;
        match &event {
            X::Start(e) => {
                let name = e.local_name();
                let name: &str = name.as_ref();
                let expected = match (depth, inside) {
                    (0, _) => name == "svg",
                    (_, Some(_)) => name == "tspan",
                    _ => true,
                };
                if !expected || depth >= DEPTH_MAX {
                    return None;
                }
                depth += 1;
                if inside.is_none() && name == "text" {
                    inside = Some(depth);
                }
            }
            X::End(_) if inside == Some(depth) => return Some(text),
            X::End(_) => depth = depth.checked_sub(1)?,
            X::Text(t) if inside.is_some() => text.push_str(t),
            X::CData(t) if inside.is_some() => text.push_str(t),
            X::GeneralRef(r) if inside.is_some() => text.push(char_of(r)?),
            X::DocType(_) | X::Eof => return None,
            // Nothing shown: a comment, an empty element, what is outside the text.
            _ => {}
        }
        if text.len() > TEXT_MAX {
            return None;
        }
    }
}

/// The character `reference` stands for, by its number alone (an emoji has no name).
fn char_of(reference: &str) -> Option<char> {
    let digits = reference.strip_prefix('#')?;
    let number = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => digits.parse().ok()?,
    };
    char::from_u32(number)
}

/// What the bytes of an avatar are, and those to keep: an image's, never a drawing's.
fn look_of(bytes: Vec<u8>) -> (AvatarLook, Vec<u8>) {
    if preview_kind(&bytes).is_some() {
        return (AvatarLook::Image { hash: hash_of(&bytes) }, bytes);
    }
    (avatar_emoji_of(&bytes).map_or(AvatarLook::None, |emoji| AvatarLook::Emoji { emoji }), Vec::new())
}

impl Nextcloud {
    /// The avatar of the conversation `token`, looked at: an image and its bytes, an emoji, or
    /// nothing that can be shown. From this server only, no redirect followed; one too big is
    /// nothing that can be shown.
    fn talk_avatar(&self, token: &str) -> Result<(AvatarLook, Vec<u8>), NextcloudError> {
        if !valid_token(token) {
            return Err(NextcloudError::Failed("That conversation can't be used".into()));
        }
        let address = format!("{}/ocs/v2.php/apps/spreed/api/v1/room/{token}/avatar", self.base);
        match self.picture_at(&address, &[("OCS-APIRequest", "true"), ("Accept", "*/*")], AVATAR_MAX, WHAT) {
            Ok(bytes) => Ok(look_of(bytes)),
            Err(NextcloudError::TooBig) => Ok((AvatarLook::None, Vec::new())),
            Err(e) => Err(e),
        }
    }
}

impl Worker {
    /// [`Job::Avatar`](quatrelle_model::pim::talk::Job::Avatar): the avatar of `room` (a token or a
    /// row's id) at `version`, from the copy while it holds, else asked of the server when a place
    /// is free.
    pub(in super::super) fn avatar_job(&mut self, room: &str, version: String) {
        let listed = token_of(room).filter(|t| self.rooms.contains_key(t) && avatar_version_ok(&version));
        let Some(token) = listed else { return self.avatar_told(room, &version, Some(AvatarLook::None), Vec::new()) };
        let want = Wanted { room: room.to_string(), token, version };
        if self.avatars.queue.contains(&want) || self.avatars.running.contains(&(want.room.clone(), want.version.clone())) {
            return;
        }
        if self.avatar_holds(&want)
            && let Some((_, look, bytes)) = self.avatar_kept(&want.token)
        {
            return self.avatar_told(&want.room, &want.version, Some(look), bytes);
        }
        if self.avatars.failed.contains(&(want.token.clone(), want.version.clone())) {
            return self.avatar_as_it_was(&want);
        }
        if self.offline || self.blocked() || self.avatars.queue.len() >= QUEUE_MAX {
            return self.avatar_later(&want);
        }
        self.avatars.queue.push_back(want);
        self.pump_avatars();
    }

    fn avatar_told(&self, room: &str, version: &str, look: Option<AvatarLook>, bytes: Vec<u8>) {
        self.emit(Event::Avatar { account: self.account.clone(), room: room.into(), version: version.into(), look, bytes });
    }

    /// `want` couldn't be asked for: to be asked again, and the copy's shown meanwhile, under the
    /// version it is of.
    fn avatar_later(&mut self, want: &Wanted) {
        self.avatar_told(&want.room, &want.version, None, Vec::new());
        if let Some((version, look, bytes)) = self.avatar_kept(&want.token) {
            self.avatar_told(&want.room, &version, Some(look), bytes);
        }
    }

    /// The server failed on `want`: what there was stays, else nothing.
    fn avatar_as_it_was(&mut self, want: &Wanted) {
        let (look, bytes) = self.avatar_kept(&want.token).map(|(_, look, bytes)| (look, bytes)).unwrap_or_default();
        self.avatar_told(&want.room, &want.version, Some(look), bytes);
    }

    /// Avatars started while a place is free.
    fn pump_avatars(&mut self) {
        while self.avatars.running.len() < AVATARS_AT_ONCE {
            let Some(want) = self.avatars.queue.pop_front() else { return };
            let n = match self.asking() {
                Ok(n) => n,
                Err(_) => {
                    // Nothing is asked of a server out of reach: the whole queue is told so.
                    self.avatar_later(&want);
                    for want in std::mem::take(&mut self.avatars.queue) {
                        self.avatar_later(&want);
                    }
                    return;
                }
            };
            let key = (want.room.clone(), want.version.clone());
            self.avatars.running.insert(key.clone());
            let (tx, asked) = (self.tx.clone(), want.clone());
            let started = std::thread::Builder::new().name("talk-avatar".into()).spawn(move || {
                // A panic of a parser is the avatar's failure, never the worker's.
                let result =
                    fenced(|| n.talk_avatar(&asked.token)).unwrap_or_else(|| Err(NextcloudError::Failed("an avatar stopped unexpectedly".into())));
                let _ = tx.send(Msg::Avatar { room: asked.room, version: asked.version, result });
            });
            if let Err(e) = started {
                log::warn!("{}: talk: no thread for an avatar: {e}", self.account);
                self.avatars.running.remove(&key);
                self.avatar_later(&want);
            }
        }
    }

    /// What an avatar's thread found: kept, told to the engine, and the next one started.
    pub(in super::super) fn avatar_came(&mut self, room: String, version: String, result: Result<(AvatarLook, Vec<u8>), NextcloudError>) {
        self.avatars.running.remove(&(room.clone(), version.clone()));
        if let Some(token) = token_of(&room) {
            let want = Wanted { room, token, version };
            match result {
                Ok((look, bytes)) => {
                    self.keep_avatar(&want, &look, &bytes);
                    self.avatar_told(&want.room, &want.version, Some(look), bytes);
                }
                // The connection, the sign-in or the server's load: slows the worker down like any
                // request, and the avatar is asked again later.
                Err(e @ (NextcloudError::Network(_) | NextcloudError::SignIn | NextcloudError::Busy { .. })) => {
                    self.trouble(&e);
                    self.avatar_later(&want);
                }
                // Whatever else the server refuses here (none, elsewhere, a failure of its own) is
                // this conversation's.
                Err(_) => {
                    if self.avatars.failed.len() >= FAILED_MAX {
                        self.avatars.failed.clear();
                    }
                    self.avatars.failed.insert((want.token.clone(), want.version.clone()));
                    self.avatar_as_it_was(&want);
                }
            }
        }
        self.pump_avatars();
    }

    // ---- the copy ----

    /// The copy's index, read the first time: what can't be read of it, or is of a conversation no
    /// longer listed, is passed over, and the images nothing names are let go.
    fn avatars_kept(&mut self) -> &mut BTreeMap<String, Kept> {
        if self.avatars.kept.is_none() {
            let index =
                self.copy.read(INDEX).and_then(|b| serde_json::from_slice::<BTreeMap<String, serde_json::Value>>(&b).ok()).unwrap_or_default();
            let sound = index.into_iter().filter(|(token, _)| self.rooms.contains_key(token));
            let mut kept: BTreeMap<String, Kept> =
                sound.filter_map(|(token, v)| serde_json::from_value::<Kept>(v).ok().filter(Kept::sound).map(|k| (token, k))).collect();
            bound(&mut kept, None);
            let named: BTreeSet<String> = kept.values().filter_map(|k| Some(format!("{}.bin", k.hash()?))).collect();
            let strays: Vec<String> = self.copy.names(FOLDER).into_iter().filter(|n| !named.contains(n)).collect();
            self.drop_images(strays.iter().filter_map(|n| n.strip_suffix(".bin")));
            self.avatars.kept = Some(kept);
        }
        self.avatars.kept.get_or_insert_default()
    }

    /// Whether the copy's is `want`, as it is now on the server as far as can be told.
    fn avatar_holds(&mut self, want: &Wanted) -> bool {
        let two = self.rooms.get(&want.token).is_some_and(|r| r.room.kind == ChatKind::OneOnOne);
        let now = self.d.clock.unix();
        self.avatars_kept().get(&want.token).is_some_and(|k| {
            // One dated after now was read with a clock that was wrong: not believed.
            k.version == want.version && (!two || (0..AVATAR_FOR).contains(&now.saturating_sub(k.at)))
        })
    }

    /// The copy's of `token`: its version, what it is, and an image's bytes. An image that isn't
    /// what its name says, or no longer there, is let go with all that names it.
    fn avatar_kept(&mut self, token: &str) -> Option<(String, AvatarLook, Vec<u8>)> {
        let k = self.avatars_kept().get(token).cloned()?;
        let Some(hash) = k.hash() else { return Some((k.version, k.look, Vec::new())) };
        if let Some(bytes) = self.copy.read(&image_key(hash)).filter(|b| b.len() <= AVATAR_MAX && preview_kind(b).is_some() && hash_of(b) == hash) {
            return Some((k.version, k.look, bytes));
        }
        log::warn!("{}: talk: an avatar of the copy isn't what it was, let go", self.account);
        self.avatars_kept().retain(|_, other| other.hash() != Some(hash));
        self.drop_images([hash]);
        None
    }

    /// `look` kept in the copy for `want`, with the image's `bytes`; what goes past the bounds, and
    /// what is of a conversation no longer listed, let go.
    fn keep_avatar(&mut self, want: &Wanted, look: &AvatarLook, bytes: &[u8]) {
        if !self.rooms.contains_key(&want.token) {
            return;
        }
        let new = Kept { version: want.version.clone(), look: look.clone(), at: self.d.clock.unix(), size: bytes.len() };
        let listed: BTreeSet<String> = self.rooms.keys().cloned().collect();
        let kept = self.avatars_kept();
        let hashes = |kept: &BTreeMap<String, Kept>| -> BTreeSet<String> { kept.values().filter_map(|k| k.hash().map(String::from)).collect() };
        let before = hashes(kept);
        kept.retain(|token, _| listed.contains(token));
        kept.insert(want.token.clone(), new);
        bound(kept, Some(&want.token));
        let after = hashes(kept);
        let Ok(index) = serde_json::to_vec(kept) else { return };
        let mut files = vec![(INDEX.to_string(), index)];
        if let AvatarLook::Image { hash } = look
            && !before.contains(hash)
        {
            files.push((image_key(hash), bytes.to_vec()));
        }
        if self.copy.write(&files).is_err() {
            log::warn!("{}: talk: an avatar couldn't be kept", self.account);
            return;
        }
        self.drop_images(before.difference(&after).map(String::as_str));
    }

    fn drop_images<'a>(&self, hashes: impl IntoIterator<Item = &'a str>) {
        for hash in hashes.into_iter().filter(|h| avatar_hash_ok(h)) {
            if self.copy.remove(&image_key(hash)).is_err() {
                log::warn!("{}: talk: an avatar's image couldn't be removed", self.account);
            }
        }
    }
}

/// The oldest of `kept` let go past the most kept and the most bytes of images (one shared by
/// several counted once), never `newest`'s.
fn bound(kept: &mut BTreeMap<String, Kept>, newest: Option<&str>) {
    let mut named: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for k in kept.values() {
        if let Some(hash) = k.hash() {
            let held = named.entry(hash.into()).or_default();
            *held = (held.0 + 1, held.1.max(k.size));
        }
    }
    let mut bytes: usize = named.values().map(|(_, size)| size).sum();
    let mut oldest: Vec<(i64, String)> = kept.iter().map(|(token, k)| (k.at, token.clone())).collect();
    oldest.sort();
    for (_, token) in oldest {
        if kept.len() <= AVATARS_KEPT && bytes <= AVATARS_BYTES {
            return;
        }
        if newest == Some(token.as_str()) {
            continue;
        }
        let Some(gone) = kept.remove(&token) else { continue };
        if let Some((count, size)) = gone.hash().and_then(|h| named.get_mut(h)) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                bytes = bytes.saturating_sub(*size);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// So many conversations' at most, whatever lists them: the oldest go, never the newest come.
    #[test]
    fn the_oldest_go_past_the_most_kept() {
        let one = |i: usize| Kept { version: "v1".into(), look: AvatarLook::None, at: i64::try_from(i).unwrap(), size: 0 };
        let mut kept: BTreeMap<String, Kept> = (0..AVATARS_KEPT + 3).map(|i| (format!("t{i}"), one(i))).collect();
        bound(&mut kept, Some("t0"));
        assert_eq!(kept.len(), AVATARS_KEPT);
        assert!(kept.contains_key("t0") && !["t1", "t2", "t3"].iter().any(|t| kept.contains_key(*t)) && kept.contains_key("t4"));
    }
}
