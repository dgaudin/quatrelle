// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the changes made offline replayed on the server, oldest first, and the
//! edits still waiting made again on a folder's list.

use super::calling_off::CalledOff;
use super::*;

mod held;
mod lost;

impl Worker {
    /// The edits still waiting that touch `path`, on its freshly saved cache; `true` when there are
    /// any (the list shows them). A sync's save made them again on the list already
    /// (`Store::save_folder`, one pass), all but emptying the folder, made here. Each was made
    /// again here too, the list read and written whole for each move: five minutes after a
    /// burst of 1,000 changes on a folder of 50,000.
    /// Edits that can't be read (the disk failing) may touch it: `true`, none made again.
    pub(crate) fn reapply_waiting(&mut self, path: &str) -> bool {
        let ops = match self.store.load_ops(&self.acc.id) {
            Ok(ops) => ops,
            Err(e) => {
                log::warn!("{}: the edits waiting couldn't be read to be made again: {e}", self.acc.id);
                return true;
            }
        };
        let mut any = false;
        let lists = crate::pop::lists(&self.acc.id);
        for op in ops {
            if !touches(&op, path) {
                continue;
            }
            any = true;
            // Its mail is here alone when it's a POP account's: its lists are changed one at a time.
            let _turn = self.acc.pop.as_ref().map(|_| lists.hold());
            if matches!(op, Op::EmptyFolder { .. })
                && let Err(e) = self.store.apply_op(&self.acc.id, &op)
            {
                log::warn!("{}: a folder still to empty wasn't: {e}", self.acc.id);
            }
        }
        any
    }

    /// Whether an edit still waiting to go out touches the folder `path`; edits that can't be read
    /// (the disk failing) may, and aren't taken for none.
    pub(crate) fn waiting_in(&self, path: &str) -> bool {
        match self.store.load_ops(&self.acc.id) {
            Ok(ops) => ops.iter().any(|op| touches(op, path)),
            Err(e) => {
                log::warn!("{}: the edits waiting couldn't be read, taken as touching a folder read: {e}", self.acc.id);
                true
            }
        }
    }

    /// The account's folder list read again from disk (a folder made, renamed or deleted here);
    /// `false` when it can't be read (the disk failing), this worker's left as it was: left with
    /// none, the next list it kept (Sent Items made for a message sent, a POP account's change)
    /// was written over the one on disk, every other folder gone from it.
    pub(crate) fn reload_folders(&mut self) -> bool {
        match self.store.load_folders(&self.acc.id) {
            Ok(folders) => {
                self.folders = folders;
                true
            }
            Err(e) => {
                log::warn!("{}: the folder list wasn't read again, the one before is kept: {e}", self.acc.id);
                false
            }
        }
    }

    /// Whether a change refused for now is due to be tried again.
    pub(crate) fn retry_due(&self) -> bool {
        self.conn.is_some() && self.waiting.as_ref().is_some_and(|w| w.not_before <= Instant::now())
    }

    /// The server refused `op` for now. On IMAP it is tried again later (the refusal is returned
    /// as it came); the third time it is the server's final word. Elsewhere, a day of it is
    /// ([`Worker::held_a_day`]).
    fn refused_for_now(&mut self, op: &Op, e: NetError) -> (Result<()>, bool) {
        let NetError::Later(said) = e else { return (Err(e), false) };
        if !matches!(self.conn, Some(Conn::Imap(_))) {
            if self.held_a_day(op) {
                log::warn!("{}: a change given up after a day ({}): {said}", self.acc.id, op.summary());
                return (Err(NetError::Refused(held::HELD.into())), true);
            }
            return (Err(NetError::Later(said)), false);
        }
        let tries = self.waiting.as_ref().filter(|w| w.op == *op).map_or(0, |w| w.tries).saturating_add(1);
        if tries >= LATER_TRIES {
            self.waiting = None;
            return (Err(NetError::No(said)), true);
        }
        self.waiting = Some(Waiting { op: op.clone(), tries, not_before: Instant::now() + LATER_EVERY });
        (Err(NetError::Later(said)), false)
    }

    /// The change waiting at `path`, that can't be read, and every change made after it, kept
    /// aside (never sent, nor passed over), and said; `false` when they couldn't be: none is sent.
    /// What the ones after it did in the cache (a message moved or deleted here) the server never
    /// had: the folders they name are marked to be read in full, and returned to be read.
    fn set_aside_from(&mut self, path: &str, to_read: &mut Vec<String>) -> bool {
        match self.store.set_ops_aside_from(&self.acc.id, std::path::Path::new(path)) {
            Ok((0, _)) => false,
            Ok((count, folders)) => {
                self.waiting = None;
                self.mark_to_read_in_full(&folders);
                to_read.extend(folders);
                self.sink.emit(Event::OpsSetAside { account: self.id(), count });
                true
            }
            Err(e) => {
                log::warn!("{}: changes waiting that can't be read weren't kept aside: {e}", self.acc.id);
                false
            }
        }
    }

    /// `folders` are read in full at the next sync, not only for what changed on the server since:
    /// the cache holds what a change that isn't sent made. On IMAP no change count nor next UID is
    /// kept (and so no "nothing changed" is taken), over Exchange the folder's last read and its
    /// sync state are let go, over Graph its link.
    pub(in crate::worker) fn mark_to_read_in_full(&mut self, folders: &[String]) {
        for f in folders {
            self.jstate.marks.remove(f);
            if let Some(id) = self.jstate.mailboxes.get(f).cloned() {
                self.jstate.drop_delta(&id);
                self.jstate.drop_round(&id);
            }
            // Not once the account was removed: its files would come back.
            let marked = self.store.while_kept(&self.acc.id, self.removals, || {
                let mut st = self.store.load_folder(&self.acc.id, f).ok()?;
                st.highest_modseq = 0;
                st.uid_next = 0;
                Some(self.store.save_folder(&self.acc.id, f, &st))
            });
            if let Some(Some(Err(e))) = marked {
                log::warn!("{}: a folder isn't marked to be read in full again: {e}", self.acc.id);
            }
        }
    }

    /// Replay offline changes on the server, oldest first.
    pub(crate) fn replay(&mut self) {
        let mut destinations: Vec<String> = Vec::new();
        let mut relist = false;
        // A calendar made, renamed or deleted (or refused): the calendars are read again after.
        let mut calendars = false;
        let trash = self.folders.iter().find(|f| f.role == FolderRole::Trash).map(|f| f.path.clone());
        // A change refused once is tried again after the folders are listed anew (see below).
        let mut retried = false;
        // The queue is the journal's: bounded, in case taking an entry out keeps failing.
        for _ in 0..100_000 {
            let op = match self.store.first_op(&self.acc.id) {
                Ok(Some(op)) => op,
                // A change that can't be read is never passed over: it and every change made
                // after it are kept aside and said (those before it went already).
                Err(quatrelle_store::StoreError::Damaged { path }) if self.set_aside_from(&path, &mut destinations) => continue,
                other => {
                    if let Err(e) = other {
                        log::warn!("{}: the changes waiting can't be read, none is sent for now: {e}", self.acc.id);
                    }
                    self.waiting = None;
                    break;
                }
            };
            // The change refused for now waits for its time; the ones after it wait with it.
            match &self.waiting {
                Some(w) if w.op == op && w.not_before > Instant::now() => break,
                Some(w) if w.op != op => self.waiting = None,
                _ => {}
            }
            // As queued (what's taken off the queue), and as made: one named as a message was
            // before the server replaced it by a copy is made on the copy (issue #392).
            let mut stored = op.clone();
            let mut op = op;
            for (from, to) in &self.replaced {
                op.rekey(from, to);
            }
            // A connection lost on a change counts toward giving it up only when it was there.
            let connected = self.conn.is_some();
            // A message the server replaced by a checked copy with its new subject.
            let mut replaced: Option<subject::Replacement> = None;
            // Messages the server was to send at their time, leaving its Outbox by this change.
            let mut called_off = CalledOff::default();
            let ready = self.check_old_numbers(op.keys()).and_then(|()| self.call_off_first(&op)).map(|off| called_off = off);
            // Messages the server can't be told of: their ids are lost here.
            let mut lost: Option<lost::Lost> = None;
            let ready = ready.and_then(|()| self.set_apart_lost(&mut op)).and_then(|l| {
                let none_left = l.as_ref().is_some_and(lost::Lost::all);
                lost = l;
                if none_left { Err(NetError::Refused(lost::LOST.into())) } else { self.leave_what_was_put_back(&mut op, &mut destinations) }
            });
            let r = if let Err(e) = ready {
                Err(e)
            } else if matches!(&op, Op::Expunge { keys, .. } if keys.is_empty()) {
                // All of them put back: nothing is left to delete.
                Ok(())
            } else if let Op::SetSubject { key, subject, .. } = &op {
                self.set_subject(key, subject, trash.as_deref()).map(|r| replaced = r)
            } else if matches!(op, Op::Copy { .. }) && !matches!(self.conn, Some(Conn::Pop) | None) {
                self.copy_mail(&mut stored)
            } else {
                match self.conn.as_mut() {
                    Some(Conn::Imap(c)) => {
                        let drafts = self.folders.iter().find(|f| f.role == FolderRole::Drafts).map(|f| f.path.clone());
                        copies::apply_leaving_drafts(c, &op, trash.as_deref(), drafts.as_deref())
                    }
                    Some(Conn::Jmap(c)) => jmap::apply_remote(c, &self.jstate, &op),
                    Some(Conn::Graph(c)) => crate::graph::apply_remote(c, &self.jstate, &op),
                    // Messages the numbering lost are looked for first: left out, the change was
                    // made here only.
                    Some(Conn::Ews(c)) => crate::ews::find_lost(c, &mut self.jstate, &self.store, op.keys())
                        .and_then(|()| crate::ews::apply_remote(c, &self.jstate, &op)),
                    // POP: changes are made here only (the cache has them already).
                    Some(Conn::Pop) => Ok(()),
                    None => Err(NetError::Closed("not connected".into())),
                }
            };
            let (r, gave_up) = match r {
                Err(e) => self.refused_for_now(&stored, e),
                ok => (ok, false),
            };
            // A change given up on isn't tried once more after the folders are listed anew.
            retried |= gave_up;
            match r {
                Ok(()) => {
                    self.waiting = None;
                    self.broken = None;
                    self.no_longer_held();
                    retried = false;
                    self.told_of_called_off(&called_off);
                    if let (Some(Conn::Graph(_)), Op::Move { keys, to }) = (&self.conn, &op) {
                        self.jstate.moved(keys, to);
                    }
                    match &op {
                        Op::Move { to, .. } | Op::Copy { to, .. } => destinations.push(to.clone()),
                        Op::RenameFolder { from, to } => {
                            let delimiter = self.folders.iter().find_map(|f| f.delimiter);
                            self.acc.hidden_folders_follow(from, to, delimiter);
                            relist = true;
                            destinations.push(to.clone());
                        }
                        Op::CreateFolder { .. } | Op::DeleteFolder { .. } => relist = true,
                        Op::EmptyFolder { path } => destinations.push(path.clone()),
                        // Read again: changed in place, or replaced by its copy.
                        Op::SetSubject { key, .. } => destinations.push(key.folder.clone()),
                        Op::SetFlag { .. }
                        | Op::SetKeyword { .. }
                        | Op::SetFollowUp { .. }
                        | Op::Expunge { .. }
                        | Op::MoveToDeletedItems { .. }
                        | Op::SetArchiveTag { .. } => {}
                        Op::CreateCalendar { .. } | Op::RenameCalendar { .. } | Op::DeleteCalendar { .. } => calendars = true,
                        Op::CreateCalendarGroup { .. }
                        | Op::RenameCalendarGroup { .. }
                        | Op::DeleteCalendarGroup { .. }
                        | Op::MoveCalendarGroup { .. }
                        | Op::MoveCalendarToGroup { .. } => calendars = true,
                    }
                    let taken = match &replaced {
                        // The changes after it that name the message name its copy, in the same go;
                        // not when the message stayed too (its delete refused): they name it still.
                        Some(r) if r.kept.is_none() => {
                            let named: Vec<MessageKey> = stored.keys().iter().chain(op.keys()).cloned().collect();
                            self.store.remove_op_then(&self.acc.id, &stored, |later| named.iter().for_each(|from| later.rekey(from, &r.to)))
                        }
                        _ => self.store.remove_op(&self.acc.id, &stored),
                    };
                    if let Err(e) = taken {
                        self.notice(e.to_string());
                        break;
                    }
                    if let Some(lost) = lost.take() {
                        destinations.extend(self.say_lost(lost));
                    }
                    if let Some(r) = replaced.take()
                        && let Some(from) = op.keys().first().cloned()
                    {
                        self.followed(from, r);
                    } else if let Op::SetSubject { key, .. } = &op
                        && matches!(self.conn, Some(Conn::Imap(_) | Conn::Jmap(_)))
                    {
                        // Made with no copy (the message gone, or its subject the one asked
                        // already): the window stops looking for one ([`Event::Replaced`]).
                        self.sink.emit(Event::Replaced { from: key.clone(), to: key.clone(), kept: None });
                    }
                    // The next edit may name this folder (or its new name): refresh the ids now
                    // rather than after the pass.
                    if op.is_folder_op() && relist {
                        relist = !self.relist();
                    }
                }
                Err(e) if e.is_fatal() => {
                    // A connection lost never drops a change, as in Outlook: it waits on this
                    // computer and goes once the server answers, after the wait that grows. Only
                    // a subject change lost each time it's sent (its copy's source breaking the
                    // server) is given up as refused, so those after it go.
                    if connected && matches!(stored, Op::SetSubject { .. }) && self.broke_again(&stored) {
                        let said = format!("{} ({e})", quatrelle_model::job::GIVEN_UP);
                        self.refused(&stored, &op, said);
                    }
                    self.failed(e);
                    return;
                }
                // The account's sign-in refused (its password changed meanwhile, a proxy
                // splitting the sign-in): the account's trouble, not the change's. It waits, and
                // the account asks for the password (or says the proxy).
                Err(e) if e.is_refused_sign_in() => {
                    self.failed(e);
                    return;
                }
                // Busy: the change stays queued for the next pass.
                Err(e @ NetError::Later(_)) => {
                    log::warn!("{}: a change waits ({}): {e}", self.acc.id, op.summary());
                    // On IMAP it is tried again soon; the folders it moved to are still read.
                    if self.waiting.is_some() {
                        break;
                    }
                    return;
                }
                // A folder the change names may be one the last listing missed (one just renamed
                // or made, after a listing that failed): listed again, the change is tried once
                // more before it counts as refused, rather than dropped for want of its id. Not one
                // that said it's final (a move between mailboxes that filed a copy already), nor a
                // rights refusal (ErrorAccessDenied): tried again, those never clear. Only a folder
                // gone, or one the listing didn't have (JMAP's and Graph's id lookup), is.
                Err(e)
                    if !matches!(e, NetError::Refused(_))
                        && !retried
                        && (crate::gone(&e) || unlisted(&e))
                        && op_names_folder(&op)
                        && self.relist() =>
                {
                    retried = true
                }
                Err(e) => {
                    retried = false;
                    self.waiting = None;
                    let whole = lost.map_or(op, |l| l.whole);
                    let Some(folders) = self.refused(&stored, &whole, e.to_string()) else { break };
                    relist |= whole.is_folder_op();
                    calendars |= whole.is_calendar_op();
                    destinations.extend(folders);
                }
            }
        }
        if relist {
            self.relist();
        }
        // The calendars alone, as when the calendar opens: not the contacts, notes and tasks.
        if calendars && self.conn.is_some() {
            self.sync_calendars(&[]);
        }
        destinations.sort();
        destinations.dedup();
        // Only the folders the server has: one renamed again after (the folder in between,
        // gone, said "no such mailbox").
        for d in destinations {
            if self.conn.is_some() && self.folders.iter().any(|f| f.path == d) {
                self.sync_one(&d);
            }
        }
    }
}

impl Worker {
    /// The server refused `op` (or it was given up): taken off the queue (`stored`, as queued),
    /// and the cache read again so it matches the server (a full flag check); a subject changed
    /// again after it is changed from the one the server has, and its own put back here. Said.
    /// The folders it touched; `None` when the queue couldn't be written.
    fn refused(&mut self, stored: &Op, op: &Op, error: String) -> Option<Vec<String>> {
        self.broken = None;
        self.no_longer_held();
        if let Err(e) = self.store.remove_op_then(&self.acc.id, stored, |later| later.after_refused(op)) {
            self.notice(e.to_string());
            return None;
        }
        self.subject_refused(op);
        self.category_refused(op);
        let mut folders: Vec<String> = op.keys().iter().map(|k| k.folder.clone()).collect();
        folders.dedup();
        self.mark_to_read_in_full(&folders);
        self.sink.emit(Event::OpFailed { account: self.id(), op: op.clone(), error });
        Some(folders)
    }

    /// A category the server refused is kept on this computer only, not taken off with the next
    /// reading of its folder as one the mailbox had and has no more. (One it has already is said
    /// again by that reading.)
    fn category_refused(&mut self, op: &Op) {
        let Op::SetKeyword { keys, on: true, name: Some(name), keyword } = op else { return };
        if keyword.eq_ignore_ascii_case(quatrelle_model::OTHER) {
            return;
        }
        let mut by: HashMap<&str, Vec<&MessageKey>> = HashMap::new();
        for k in keys {
            by.entry(k.folder.as_str()).or_default().push(k);
        }
        for (folder, keys) in by {
            let kept = self.store.while_kept(&self.acc.id, self.removals, || {
                let mut st = self.store.load_folder(&self.acc.id, folder).ok()?;
                let validity = st.validity;
                for k in keys.iter().filter(|k| k.validity == validity) {
                    if let Some(m) = st.find_mut(k.uid) {
                        m.flags.category_refused(name);
                    }
                }
                Some(self.store.save_folder(&self.acc.id, folder, &st))
            });
            if let Some(Some(Err(e))) = kept {
                log::warn!("{}: a refused category isn't kept as this computer's: {e}", self.acc.id);
            }
        }
    }

    /// The connection lost once more on `op` at the head of the queue: whether that's
    /// [`BROKEN_TRIES`] times in a row, and it's to be given up.
    fn broke_again(&mut self, op: &Op) -> bool {
        let n = match &self.broken {
            Some((o, n)) if o == op => n.saturating_add(1),
            _ => 1,
        };
        self.broken = (n < BROKEN_TRIES).then(|| (op.clone(), n));
        n >= BROKEN_TRIES
    }
}

/// Whether `e` says the folder a change names isn't in the listing this connection holds (JMAP's
/// and Graph's lookup of a folder's id), rather than anything the server said.
fn unlisted(e: &NetError) -> bool {
    matches!(e, NetError::No(why) if why.starts_with(quatrelle_jmap::NO_FOLDER))
}

/// Whether a change names a folder by its path (one a listing may not know yet).
fn op_names_folder(op: &Op) -> bool {
    op.is_folder_op() || matches!(op, Op::Move { .. } | Op::Copy { .. } | Op::EmptyFolder { .. })
}

/// Whether `op` changes something in the folder `path`.
fn touches(op: &Op, path: &str) -> bool {
    match op {
        Op::EmptyFolder { path: p } => p == path,
        o if o.is_folder_op() => false,
        o => o.keys().iter().any(|k| k.folder == path),
    }
}
