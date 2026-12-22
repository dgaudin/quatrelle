// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages numbered before a number was given only once (`quatrelle_jmap::State::number`): what
//! each is, asked of the server before anything is done with it.

use super::*;

/// How many of a folder's other messages from before are checked when one is found wrong, the
/// nearest by number: numbers were given again in runs. The rest are, as each is acted on.
const AROUND: usize = 1_000;

/// A look at the sources kept under numbers from before: how long a step may take, and how often
/// where it got to is noted.
const LOOK: Duration = Duration::from_millis(50);
const NOTED_EVERY: Duration = Duration::from_secs(2);
/// The largest source read for it.
const SOURCE_MAX: u64 = 64 << 20;
/// Where that look got to in a folder ([`Looked`]), kept with the folder.
const LOOKED_DOC: &str = "sources-looked-at.json";

/// [`LOOKED_DOC`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Looked {
    /// The numbers from before were those up to this one then: it starts over when that changed.
    before: u32,
    /// The sources of those from this one up were looked at (0: all of them).
    down_to: u32,
}

/// What's done of the numbers from before while nothing is asked.
#[derive(Debug, Default)]
pub(in crate::worker) struct Old {
    /// The folders whose sources are still to be looked at; none: not begun on this run.
    folders: Option<VecDeque<String>>,
    /// The first one's: each message with a source here, by number and Message-ID, the highest
    /// number last.
    sources: Option<Vec<(u32, String)>>,
    noted: Option<Instant>,
    /// The folder being downloaded ahead: its messages with no source here whose number is still
    /// to be confirmed, the newest last; and whether one was found wrong.
    ahead: Option<(String, Vec<MessageKey>, bool)>,
}

impl Old {
    /// The messages to download ahead are worked out again.
    pub(in crate::worker) fn ahead_again(&mut self) {
        self.ahead = None;
    }
}

/// How far a folder is from being downloaded ahead ([`Worker::confirm_ahead`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::worker) enum Confirmed {
    /// Its numbers are all confirmed, or won't be this time: what's sure is downloaded.
    Ready,
    /// A few more were asked about.
    Asked,
    /// The server says nothing for now: the folder is left for the next time.
    Not,
}

impl Worker {
    /// Before a change to these messages, or a download: those numbered by a version that could
    /// give a number again are checked with the server, once and for all. When one isn't the
    /// message listed, nothing is done with any of them: refused, and its folder is listed whole
    /// at its next sync, each message there under a number of its own. When the server doesn't
    /// say what one is (busy, an answer that leaves it out), nothing is done with any either, and
    /// the error says so: a change waits and is tried again. Only its clear word that it no longer
    /// has a message lets that one through (there's nothing of it to touch).
    pub(in crate::worker) fn check_old_numbers(&mut self, keys: &[MessageKey]) -> Result<()> {
        let asked = self.jstate.to_check(keys);
        if asked.is_empty() {
            return Ok(());
        }
        let (said, why) = self.marks_of(&asked)?;
        let found = self.jstate.checked(&self.store, &self.acc.id, &asked, &said)?;
        if found.wrong.is_empty() {
            return if found.unsaid { Err(why.unwrap_or_else(|| NetError::Later(jmap::UNSAID.into()))) } else { Ok(()) };
        }
        // Not to hold up what is refused anyway: one not checked now is before it's acted on.
        if let Err(e) = self.check_around(&asked, &found.wrong) {
            log::warn!("{}: the messages around those weren't checked: {e}", self.acc.id);
        }
        self.mark_to_read_in_full(&found.wrong);
        self.save_jstate();
        Err(NetError::No("the message is no longer on the server".into()))
    }

    /// The messages listed in the folders `wrong` whose numbers are near those of `asked`.
    fn check_around(&mut self, asked: &[(MessageKey, String)], wrong: &[String]) -> Result<()> {
        for folder in wrong {
            let Some(near) = asked.iter().find(|(k, _)| k.folder == *folder).map(|(k, _)| k.uid) else { continue };
            let mut keys: Vec<MessageKey> = self.store.load_folder(&self.acc.id, folder)?.messages.into_iter().map(|m| m.key).collect();
            keys.sort_unstable_by_key(|k| k.uid.abs_diff(near));
            keys.truncate(AROUND);
            let others = self.jstate.to_check(&keys);
            if others.is_empty() {
                continue;
            }
            let (said, _) = self.marks_of(&others)?;
            self.jstate.checked(&self.store, &self.acc.id, &others, &said)?;
        }
        Ok(())
    }

    /// What the server says these messages are, by id ([`jmap::mark_of`]), and why it didn't say of
    /// the first it said nothing sure of.
    fn marks_of(&self, asked: &[(MessageKey, String)]) -> Result<(jmap::Said, Option<NetError>)> {
        // By mailbox: Graph reads another one's messages under its address.
        let mut boxes: std::collections::BTreeMap<Option<String>, Vec<String>> = std::collections::BTreeMap::new();
        for (key, id) in asked {
            boxes.entry(self.jstate.owner(&key.folder).map(str::to_string)).or_default().push(id.clone());
        }
        let (mut said, mut why) = (jmap::Said::new(), None);
        for (owner, ids) in &boxes {
            let (more, unsaid) = match self.conn.as_ref() {
                Some(Conn::Ews(c)) => crate::ews::marks(c, ids)?,
                Some(Conn::Graph(c)) => crate::graph::marks(c, ids, owner.as_deref())?,
                Some(Conn::Jmap(c)) => (jmap::marks(c, ids)?, None),
                _ => return Err(NetError::Closed("not connected".into())),
            };
            said.extend(more);
            why = why.or(unsaid);
        }
        Ok((said, why))
    }

    /// Before a folder is downloaded ahead: its messages numbered before, with no source here,
    /// are confirmed first, a few at each step, or another message's source would come under one's
    /// number. Any found wrong, the folder is listed again before its download goes on.
    pub(in crate::worker) fn confirm_ahead(&mut self, path: &str, opts: &SyncOptions, step: usize) -> Confirmed {
        if self.jstate.old_up_to() == 0 {
            return Confirmed::Ready;
        }
        let id = self.id();
        if self.old.ahead.as_ref().is_none_or(|(p, ..)| p != path) {
            let list = match self.store.load_folder(&id, path) {
                Ok(list) => list,
                Err(e) => {
                    log::info!("{id}: {}: not downloaded ahead: {e}", quatrelle_model::utf7::decode(path));
                    return Confirmed::Not;
                }
            };
            let have: std::collections::HashSet<u32> = self.store.cached_bodies(&id, path, jmap::VALIDITY).into_iter().collect();
            let wanted = list.messages.into_iter().filter(|m| (opts.full || m.size <= opts.prefetch_max_bytes) && !have.contains(&m.key.uid));
            let keys: Vec<MessageKey> = wanted.map(|m| m.key).collect();
            let mut unsure: Vec<MessageKey> = self.jstate.to_check(&keys).into_iter().map(|(k, _)| k).collect();
            unsure.reverse();
            self.old.ahead = Some((path.to_string(), unsure, false));
        }
        let Some((_, unsure, wrong)) = &mut self.old.ahead else { return Confirmed::Ready };
        if unsure.is_empty() {
            if !std::mem::take(wrong) {
                return Confirmed::Ready;
            }
            self.sync_one(path);
            return if self.conn.is_some() { Confirmed::Asked } else { Confirmed::Not };
        }
        let batch = unsure.split_off(unsure.len().saturating_sub(step));
        let asked = self.jstate.to_check(&batch);
        let found = self.marks_of(&asked).and_then(|(said, why)| match why {
            // Busy: nothing said of any of them.
            Some(e) if said.is_empty() => Err(e),
            _ => Ok(self.jstate.checked(&self.store, &id, &asked, &said)?),
        });
        match found {
            Ok(found) => {
                if !found.wrong.is_empty() {
                    if let Some((.., wrong)) = &mut self.old.ahead {
                        *wrong = true;
                    }
                    self.mark_to_read_in_full(&found.wrong);
                    self.save_jstate();
                }
                Confirmed::Asked
            }
            Err(e) => {
                log::info!("{id}: {}: not downloaded ahead for now, its messages aren't confirmed: {e}", quatrelle_model::utf7::decode(path));
                Confirmed::Not
            }
        }
    }

    /// A short look at the sources kept here under numbers from before, a folder after the other,
    /// once for each: one that another message's Message-ID says isn't the message listed goes,
    /// and comes again when it's opened or downloaded ahead. Nothing is asked of the server.
    /// `false`: nothing left to look at.
    pub(in crate::worker) fn recheck_step(&mut self) -> bool {
        let before = self.jstate.old_up_to();
        if before == 0 {
            return false;
        }
        let id = self.id();
        let folders = &self.folders;
        let todo = self.old.folders.get_or_insert_with(|| folders.iter().map(|f| f.path.clone()).collect());
        let Some(path) = todo.front().cloned() else { return false };
        if self.old.sources.is_none() {
            match self.sources_to_look_at(&path, before) {
                Ok(sources) => self.old.sources = Some(sources),
                Err(e) => {
                    log::info!("{id}: {}: its messages' sources aren't looked at: {e}", quatrelle_model::utf7::decode(&path));
                    self.old.sources = None;
                    self.old.folders.as_mut().and_then(VecDeque::pop_front);
                    return true;
                }
            }
            self.old.noted = Some(Instant::now());
        }
        let (until, mut last, mut others) = (Instant::now() + LOOK, None, 0usize);
        let sources = self.old.sources.get_or_insert_default();
        while Instant::now() < until
            && let Some((uid, listed)) = sources.pop()
        {
            let key = MessageKey { account: id.clone(), folder: path.clone(), validity: jmap::VALIDITY, uid };
            // One that doesn't say (Exchange may have given it one of its own) is left.
            let written = self.store.read_body_within(&key, SOURCE_MAX).map(|raw| quatrelle_mime::written_message_id(&raw)).unwrap_or_default();
            if !written.is_empty() && written != listed {
                self.store.remove_body(&key);
                others += 1;
            }
            last = Some(uid);
        }
        let done = sources.is_empty();
        if others > 0 {
            log::warn!("{id}: {}: {others} sources kept were another message's: they come again", quatrelle_model::utf7::decode(&path));
            self.ahead_todo = crate::ews::AheadTodo::default();
            self.old.ahead_again();
            if self.opts.full && !self.ahead.contains(&path) {
                self.ahead.push_back(path.clone());
            }
        }
        if done || self.old.noted.is_none_or(|at| at.elapsed() >= NOTED_EVERY) {
            self.old.noted = Some(Instant::now());
            let looked = Looked { before, down_to: if done { 0 } else { last.unwrap_or(before) } };
            let kept = self.store.while_kept(&id, self.removals, || self.store.save_folder_doc(&id, &path, LOOKED_DOC, &looked));
            if let Some(Err(e)) = kept {
                log::info!("{id}: how far its sources were looked at isn't noted: {e}");
            }
        }
        if done {
            self.old.sources = None;
            self.old.folders.as_mut().and_then(VecDeque::pop_front);
        }
        true
    }

    /// Whether nothing is left to look at ([`Worker::recheck_step`]).
    pub(in crate::worker) fn old_seen_to(&self) -> bool {
        self.jstate.old_up_to() == 0 || self.old.folders.as_ref().is_some_and(VecDeque::is_empty)
    }

    /// A folder's messages numbered before with a source here not looked at yet, each with its
    /// Message-ID as listed, the highest number last; those listed without one can't be told.
    fn sources_to_look_at(&self, path: &str, before: u32) -> Result<Vec<(u32, String)>> {
        let id = self.id();
        let looked: Looked = self.store.load_folder_doc(&id, path, LOOKED_DOC).unwrap_or_default();
        let below = if looked.before == before { looked.down_to } else { before.saturating_add(1) };
        if below == 0 {
            return Ok(Vec::new());
        }
        let have: std::collections::HashSet<u32> = self.store.cached_bodies(&id, path, jmap::VALIDITY).into_iter().collect();
        let list = self.store.load_folder(&id, path)?;
        let mut sources: Vec<(u32, String)> = list
            .messages
            .iter()
            .filter(|m| m.key.uid < below && m.key.uid <= before && have.contains(&m.key.uid))
            .map(|m| (m.key.uid, quatrelle_model::thread::norm_id(&m.message_id)))
            .filter(|(_, listed)| !listed.is_empty())
            .collect();
        sources.sort_unstable();
        Ok(sources)
    }
}

#[cfg(test)]
mod tests;
