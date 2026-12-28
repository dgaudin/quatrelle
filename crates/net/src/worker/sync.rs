// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: syncing folders, and waiting for new mail; listing the folders and the
//! full sync are in `sync/listing.rs`, what a listing that missed a zone keeps in
//! `sync/zones.rs`, searching the server in `sync/searching.rs`.

use super::*;

mod listing;
#[cfg(test)]
pub(super) use listing::BEFORE_FOLDERS_SAVED;
pub(super) mod numbers;
mod searching;
mod subscriptions;
pub(super) mod zones;

impl Worker {
    /// How often the Inbox is looked at, on a server that can't say when mail comes.
    pub(super) fn poll_every(&self) -> Duration {
        #[cfg(test)]
        if let Some(d) = super::POLL_FOR.lock().unwrap().iter().find(|(id, _)| *id == self.acc.id).map(|(_, d)| *d) {
            return d;
        }
        if self.listen.on() {
            listening::LISTEN_POLL_EVERY
        } else if self.acc.ews.is_some() {
            EWS_POLL_EVERY
        } else {
            POLL_EVERY
        }
    }

    /// A full sync's pass read the Inbox: the next look counts from now, not from the pass's
    /// end (issue #145).
    pub(super) fn inbox_read_in_full_sync(&mut self, read: &mut bool) {
        *read = true;
        self.next_poll = Instant::now() + self.poll_every();
    }

    /// Between two folders of a full sync that has read the Inbox: a look at it when its time
    /// comes, on an Exchange account whose server doesn't tell of changes (one that does is left
    /// to listening). A pass over a big mailbox takes a minute and more, and new mail waited for
    /// its end, then the calendars' (issue #145).
    pub(super) fn look_during_full_sync(&mut self) {
        // Exchange and Graph: a pass over a big mailbox takes long, and new mail doesn't wait
        // for its end (issue #460 on Graph, where each folder was listed whole until now).
        if self.listen.on() || !matches!(self.conn, Some(Conn::Ews(_) | Conn::Graph(_))) || Instant::now() < self.next_poll {
            return;
        }
        self.next_poll = Instant::now() + self.poll_every();
        if let Some(f) = self.inbox() {
            self.sync_one(&f);
        }
    }

    /// Wait for new mail: IDLE on the Inbox when the server supports it, else poll.
    pub(super) fn wait_for_mail(&mut self, rx: &Receiver<Job>) {
        if self.listening() {
            self.wait_for_changes(rx);
            return;
        }
        let inbox = self.inbox();
        if matches!(self.conn, Some(Conn::Jmap(_))) && !self.no_push && inbox.is_some() && self.wait_for_push(rx) {
            return;
        }
        let idle = matches!(&self.conn, Some(Conn::Imap(c)) if c.has("IDLE"));
        if !idle || inbox.is_none() {
            let next_soon = self.soon.iter().map(|(at, _)| *at).min();
            let poll_in = self.next_poll.saturating_duration_since(Instant::now());
            let mut wait = next_soon.map_or(poll_in, |at| at.saturating_duration_since(Instant::now()).min(poll_in));
            // A change refused for now is tried again at its time.
            if let Some(w) = &self.waiting {
                wait = wait.min(w.not_before.saturating_duration_since(Instant::now()).max(Duration::from_millis(10)));
            }
            // So is the step of a transfer it asked to wait for.
            let parked = self.parked_until();
            if let Some(at) = parked {
                wait = wait.min(at.saturating_duration_since(Instant::now()).max(Duration::from_millis(10)));
            }
            // Listening that stopped starts again at its time, not at the next look.
            if let Some(retry) = self.listen.retry_in().filter(|_| self.main.is_none() && matches!(self.conn, Some(Conn::Ews(_)))) {
                wait = wait.min(retry.max(Duration::from_millis(10)));
            }
            // A look whose time has come goes ahead of the next job (issue #145: an account in use
            // had its look put off by each thing asked); the looks count from the last one, so
            // what's done meanwhile never moves them.
            let got = if wait.is_zero() { Err(RecvTimeoutError::Timeout) } else { rx.recv_timeout(wait) };
            match got {
                Ok(j) => push_job(&mut self.queue, j),
                Err(RecvTimeoutError::Disconnected) => self.closed = true,
                Err(RecvTimeoutError::Timeout) if next_soon.is_some_and(|at| at <= Instant::now()) => self.sync_soon_due(),
                // Listening's time to start again (it looks at the Inboxes itself).
                Err(RecvTimeoutError::Timeout) if Instant::now() < self.next_poll => {}
                Err(RecvTimeoutError::Timeout) => {
                    self.next_poll = Instant::now() + self.poll_every();
                    if let Some(f) = inbox {
                        self.sync_one(&f);
                    }
                }
            }
            return;
        }
        let Some(inbox) = inbox else { return };
        let synced = self.inbox_synced;
        let waiting_since = Instant::now();
        let poll = self.poll_every();
        let mut notifying = false;
        let result = (|| -> Result<bool> {
            let Some(Conn::Imap(c)) = self.conn.as_mut() else { return Err(NetError::Closed("not connected".into())) };
            // Mail that came after the Inbox was synced and before IDLE starts is never pushed
            // during IDLE: the server already told this connection of it (a SELECT, a command's
            // answer) or will only tell it to a command. Look now: what this connection was told
            // of the Inbox isn't what the Inbox's last sync was told, or a command's answer has
            // said it grew since. That sync may have been on another connection (a full sync
            // reads the folders on connections of their own), and a change sent here meanwhile
            // selects the Inbox after it: this connection's own last SELECT says nothing of what
            // was read. After a sync that failed, that SELECT is all there is to go by: compared
            // with an older sync's, the same failing sync would be made over and over.
            let told = |s: &crate::imap::SelectInfo| (s.validity, s.uid_next, s.exists);
            let before = c.seen(&inbox).map(told);
            if c.selected() != Some(inbox.as_str()) {
                c.select(&inbox, false)?;
            }
            let now = c.seen(&inbox).map(told);
            if synced.or(before).is_some_and(|s| Some(s) != now) || c.take_news() {
                return Ok(true);
            }
            // Told of every folder where the server can (NOTIFY, issue #232): mail its own rules
            // filed elsewhere is read as it comes, not at the next look.
            notifying = c.notify()?;
            let queue = &mut self.queue;
            let closed = &mut self.closed;
            c.idle(if notifying { IDLE_FOR } else { poll.min(IDLE_FOR) }, || {
                loop {
                    match rx.try_recv() {
                        Ok(j) => push_job(queue, j),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            *closed = true;
                            break;
                        }
                    }
                }
                !queue.is_empty() || *closed
            })
        })();
        match result {
            // How soon new mail was told of, and read, as Exchange's is (the log had nothing
            // for an IMAP account: a Gmail message that seemed not to come couldn't be followed).
            Ok(changed) => {
                if changed {
                    let (began, heard_at) = (Instant::now(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok());
                    let newest = self.sync_one_newest(&inbox);
                    let late = match (newest, heard_at) {
                        (Some(came), Some(at)) => format!(
                            "; the newest the server had at {}, told of {:.1} s later (by this computer's clock, to the second)",
                            crate::ews_pim::utc(came).get(11..19).unwrap_or(""),
                            listening::told_after(came, 0, at.as_millis())
                        ),
                        _ => String::new(),
                    };
                    log::info!(
                        "{}: new mail in {}, read in {} ms{late}",
                        self.acc.id,
                        quatrelle_model::utf7::decode(&inbox),
                        began.elapsed().as_millis()
                    );
                }
                // Another folder the server told of (NOTIFY) is read now too.
                let mut others = match self.conn.as_mut() {
                    Some(Conn::Imap(c)) => c.take_notified(),
                    _ => Vec::new(),
                };
                // No NOTIFY (Zimbra, issue #232): the other folders looked at with STATUS at each
                // look's time, as a server's rules file mail there that IDLE on the Inbox never
                // tells of; they were read only at the next full sync, twenty minutes or more
                // apart. The account is said to be up to date as of that look.
                if !notifying && self.looked.is_none_or(|t| t.elapsed() >= poll) {
                    let (grown, whole) = self.grown_elsewhere(&inbox, rx);
                    others.extend(grown);
                    // A look stopped part way goes on at the next.
                    if whole {
                        self.looked = Some(Instant::now());
                        if self.last_full.is_some() {
                            self.status(SyncStatus::Online { at: super::now() });
                        }
                    }
                }
                let known: Vec<String> =
                    others.into_iter().filter(|f| *f != inbox && self.folders.iter().any(|k| k.path == *f && k.selectable)).collect();
                self.sync_told(known);
            }
            Err(e) => self.failed_waiting(e, waiting_since.elapsed()),
        }
    }

    /// The other folders the server told of while waiting on the Inbox, read one after another,
    /// till the connection is lost: each one read on no connection doubled the wait before
    /// connecting again (5 min after six folders), as a full sync's pass stops there too.
    pub(super) fn sync_told(&mut self, folders: Vec<String>) {
        for f in folders {
            if self.closed || self.conn.is_none() {
                break;
            }
            self.sync_one(&f);
        }
    }

    /// JMAP push: hold the server's event stream open (as IMAP holds IDLE), checking for jobs
    /// between short reads; a `state` event means something changed. `false` when the server
    /// can't push (the caller polls instead).
    pub(super) fn wait_for_push(&mut self, rx: &Receiver<Job>) -> bool {
        let Some(Conn::Jmap(c)) = &self.conn else { return false };
        let mut es = match c.events() {
            Ok(Some(es)) => es,
            Ok(None) => {
                self.no_push = true;
                return false;
            }
            Err(e @ NetError::Auth(_)) => {
                self.failed(e);
                return true;
            }
            Err(e) => {
                // Push not working (a proxy, an old server): poll from now on.
                log::info!("{}: no JMAP push: {e}", self.acc.id);
                self.no_push = true;
                return false;
            }
        };
        // Mail that came between the last sync and this stream opening sends no event (unless
        // the server replays it, RFC 8620 §7.3): check once now that nothing will be missed.
        if !std::mem::take(&mut self.pushed)
            && let Some(f) = self.inbox()
        {
            self.sync_one(&f);
        }
        let end = Instant::now() + IDLE_FOR;
        let mut changed = false;
        while Instant::now() < end && !changed {
            self.drain(rx);
            if self.closed || !self.queue.is_empty() {
                return true;
            }
            match es.next(Duration::from_millis(500)) {
                Ok(Some(e)) => changed = e.event == "state",
                Ok(None) => {}
                Err(e) => {
                    // Dropped: reopened on the next wait.
                    log::info!("{}: JMAP push ended: {e}", self.acc.id);
                    break;
                }
            }
        }
        if changed && let Some(f) = self.inbox() {
            self.sync_one(&f);
            self.pushed = true;
        }
        true
    }

    pub(super) fn inbox(&self) -> Option<String> {
        self.folders.iter().find(|f| f.role == FolderRole::Inbox && self.acc.folder_owner(&f.path).is_none()).map(|f| f.path.clone())
    }

    pub(super) fn sync_one(&mut self, path: &str) {
        self.sync_one_newest(path);
    }

    /// [`Self::sync_one`]; whether the folder was read.
    pub(super) fn sync_one_read(&mut self, path: &str) -> bool {
        self.sync_one_told(path).is_some()
    }

    /// [`Self::sync_one`], and when the server received the newest message that came in, if one
    /// did (for the log).
    pub(super) fn sync_one_newest(&mut self, path: &str) -> Option<i64> {
        self.sync_one_told(path).flatten()
    }

    /// `None` when the folder couldn't be read, else what [`Self::sync_one_newest`] says.
    fn sync_one_told(&mut self, path: &str) -> Option<Option<i64>> {
        // Nothing is read while the numbering couldn't be (the account is set aside).
        if self.numbering_unread.is_some() {
            return None;
        }
        let _at_work = self.at_work();
        self.status(SyncStatus::Syncing { folder: path.to_string() });
        let (store, opts, id) = (self.store.clone(), self.options_for(path), self.id());
        // What its saves change in the list, told the window as it is (see `tell_noted`).
        let noting = store.note_changes(&id, path);
        // An edit still waiting is put back on the list once it's read (`apply_report`): the
        // list isn't shown before then, or it would show the server's old state a moment.
        let early = matches!(self.conn, Some(Conn::Ews(_) | Conn::Graph(_))) && !self.waiting_in(path);
        let result = match self.conn.as_mut() {
            Some(Conn::Imap(_)) => self.sync_imap_folder(path, &store, &opts),
            Some(Conn::Jmap(c)) => {
                let r = jmap::sync_folder(c, &mut self.jstate, &store, &id, path, &opts);
                self.save_jstate();
                r
            }
            Some(Conn::Graph(c)) => {
                // A whole folder shows as it comes in, its numbers kept first.
                let sink = &self.sink;
                let mut on_the_way = |st: &mut jmap::State| {
                    if let Err(e) = st.save(&store, &id) {
                        log::warn!("{id}: {e}");
                    }
                    if early {
                        tell_noted(sink, &id, path, noting.so_far());
                    }
                    true
                };
                let r = crate::graph::sync_folder_then(c, &mut self.jstate, &store, &id, path, &opts, &mut on_the_way);
                self.save_jstate();
                r
            }
            Some(Conn::Ews(c)) => {
                // New mail shows once its header is in, while it's downloaded whole.
                let sink = &self.sink;
                let mut listed = || {
                    if early {
                        tell_noted(sink, &id, path, noting.so_far());
                    }
                };
                let r = crate::ews::sync_folder_then(c, &mut self.jstate, &store, &id, path, &opts, &mut listed);
                self.save_jstate();
                r
            }
            // POP: the Inbox is downloaded; every other folder is here only.
            Some(Conn::Pop) if self.folders.iter().any(|f| f.path == path && f.role == FolderRole::Inbox) => {
                let secret = self.secret();
                (|| {
                    let mut c = crate::pop::open(&self.acc, &secret?)?;
                    let r = crate::pop::fetch_new(&mut c, &store, &id, path, &crate::pop::Keep::of(&self.acc), now())?;
                    let _ = c.quit();
                    Ok(r)
                })()
            }
            Some(Conn::Pop) => crate::pop::local_counts(&store, &id, path),
            None => Err(NetError::Closed("not connected".into())),
        };
        let newest = result.as_ref().ok().map(|r| r.newest);
        self.apply_report(path, result, noting);
        newest
    }

    /// An IMAP folder synced, its list shown as soon as it's saved, with the changes waiting here
    /// put back over it (issue #357): then its newest messages are downloaded and its mail
    /// counted, which took seconds more, or minutes for a first sync's newest of each folder.
    fn sync_imap_folder(&mut self, path: &str, store: &Store, opts: &SyncOptions) -> Result<SyncReport> {
        let id = self.id();
        let listed = match self.conn.as_mut() {
            Some(Conn::Imap(c)) => crate::sync::list_folder(c, store, &id, path, opts)?,
            _ => return Err(NetError::Closed("not connected".into())),
        };
        let r = &listed.report;
        if r.new + r.changed + r.removed > 0 || r.reset {
            self.reapply_waiting(path);
            self.sink.emit(Event::FolderChanged { account: id.clone(), folder: path.to_string() });
        }
        match self.conn.as_mut() {
            Some(Conn::Imap(c)) => crate::sync::finish_folder(c, store, &id, path, listed, opts),
            _ => Err(NetError::Closed("not connected".into())),
        }
    }

    /// What a folder's sync changed: its counts, its list if any, and the account's state.
    /// `noting`: what its saves changed in the list, told once an edit still waiting is made
    /// again on it.
    pub(super) fn apply_report(&mut self, path: &str, result: std::result::Result<SyncReport, NetError>, noting: NoteGuard) {
        if self.inbox().as_deref() == Some(path) {
            self.inbox_synced = result.as_ref().ok().map(|r| (r.validity, r.uid_next, r.total));
        }
        // What IMAP's SELECT said (the others leave it out), for the look at its STATUS.
        if let Ok(r) = &result
            && r.validity != 0
        {
            self.folders_told.insert(path.to_string(), (r.validity, r.uid_next, r.total));
        }
        match result {
            Ok(mut r) => {
                // The token worked: a later refusal gets a fresh one again.
                self.token_retried = false;
                // The listing predates an edit still waiting: re-apply it to what was just saved,
                // or the folder shows the server's old state until the edit goes out.
                if self.reapply_waiting(path) {
                    r.changed += 1;
                }
                let first = self.folders.iter().find(|f| f.path == path).is_some_and(|f| f.total == 0 && r.total > 0);
                if let Some(f) = self.folders.iter_mut().find(|f| f.path == path) {
                    let counts_changed = f.unread != r.unread || f.total != r.total;
                    f.unread = r.unread;
                    f.total = r.total;
                    if counts_changed {
                        self.publish_folders();
                    }
                }
                // A first list is read whole; otherwise what changed, as it is.
                if first {
                    drop(noting);
                    self.sink.emit(Event::FolderChanged { account: self.acc.id.clone(), folder: path.to_string() });
                } else {
                    tell_noted(&self.sink, &self.acc.id, path, noting.take());
                }
                if self.last_full.is_some() {
                    self.status(SyncStatus::Online { at: now() });
                }
            }
            Err(e) => {
                // What was saved before it failed is on the disk all the same.
                tell_noted(&self.sink, &self.acc.id, path, noting.take());
                self.failed(e);
            }
        }
    }

    /// Read folders on connections of their own (up to `opts.parallel`), each taking folders
    /// from a shared list, while this connection stays free for what someone is waiting on.
    /// Answers the folders no connection read (none unless one was refused): the caller reads
    /// them here.
    /// `inbox_read`: set once a reader has read the Inbox, which this connection then looks at
    /// when its time comes, as a pass on one connection does between its folders.
    pub(super) fn sync_parallel(&mut self, paths: Vec<String>, rx: &Receiver<Job>, inbox_read: &mut bool) -> Vec<String> {
        let n = self.opts.parallel.min(3).min(paths.len().saturating_sub(1));
        if n == 0 || matches!(self.conn, Some(Conn::Pop) | None) {
            return paths;
        }
        // Sealed once, and the clear copy let go at the end of the block: the readers each take
        // a sealed copy, and nothing in clear is kept for as long as they read.
        let Ok(sealed) = self.secret().map(|secret| {
            #[cfg(test)]
            super::CLEAR_BLOCKS.lock().unwrap().push((self.acc.id.clone(), secret.as_ptr() as usize, secret.len()));
            Sealed::new(secret.as_bytes())
        }) else {
            return paths;
        };
        // Each folder with how it's read: one asked to keep more keeps them on a reader too
        // (they read every folder with the account's window, and cut such a folder back to it).
        let queue = Arc::new(Mutex::new(
            paths
                .into_iter()
                .map(|p| {
                    let o = self.options_for(&p);
                    (p, o)
                })
                .collect::<VecDeque<(String, SyncOptions)>>(),
        ));
        let (tx, done) = mpsc::channel::<SyncDone>();
        let mut running = 0usize;
        // The numbers given so far, one copy for every reader: they must know the messages
        // they find (see `State::reserve`).
        let numbering = self.jstate.numbering();
        for _ in 0..n {
            // It takes its numbers where this connection does (see `State::reserve`).
            let state = self.jstate.reserve(&numbering);
            let (acc, store) = (self.acc.clone(), self.store.clone());
            let (secret, q, tx, seen) = (sealed.clone(), queue.clone(), tx.clone(), self.removals);
            if std::thread::Builder::new()
                .name(format!("{} sync", acc.id))
                .spawn(move || sync_folders(acc, store, secret, state, q, tx, seen))
                .is_err()
            {
                break;
            }
            running += 1;
        }
        drop(tx);
        drop(numbering);
        // This connection answers what someone waits on meanwhile, then takes a folder of its
        // own if the others are still at it.
        let mut refused = false;
        while running > 0 {
            self.drain(rx);
            // What someone waits on, and the edits just made: a read mark went to the server
            // only once every reader was done, a whole first sync later (the server kept the
            // messages unread meanwhile, and its counts said so).
            let now = |j: &Job| jumps_queue(j) || between_folders(j);
            let urgent: Vec<Job> = self.queue.iter().filter(|j| now(j)).cloned().collect();
            self.queue.retain(|j| !now(j));
            for j in urgent {
                self.handle(j);
            }
            if self.closed {
                break;
            }
            // A message the server couldn't be asked back for may go before the pass ends.
            self.ask_again_when_due();
            // A mail merge doesn't wait for the whole pass.
            if self.merges.left && self.conn.is_some() {
                self.merge_round();
            }
            // Free meanwhile: the Inbox looked at when its time comes, once a reader has read it.
            if *inbox_read {
                self.look_during_full_sync();
            }
            match done.recv_timeout(std::time::Duration::from_millis(25)) {
                Ok(SyncDone::Folder(path, result, given, noted)) => {
                    // Known here before the folder is shown: a message in it may be read (and
                    // the mark sent) at once.
                    self.jstate.learn(given);
                    self.status(SyncStatus::Syncing { folder: path.clone() });
                    match result {
                        // A reader that timed out, lost its connection or failed to sign in has
                        // stopped (the server doesn't want several of us right now: Exchange
                        // throttles a first full sync). Its folder is read again on this
                        // connection, after the others, and the rest goes on this connection
                        // too. It says nothing about this connection: taken as this
                        // connection's failure, a reader's dropped connection asked for the
                        // password while the password was fine.
                        Err(e) if reader_stops(&e) => {
                            log::warn!("{}: reading {path} on a connection of its own: {e}; read on the main one", self.acc.id);
                            tell_noted(&self.sink, &self.acc.id, &path, noted);
                            self.opts.parallel = 0;
                            let opts = self.options_for(&path);
                            if let Ok(mut q) = queue.lock() {
                                q.push_back((path, opts));
                            }
                        }
                        result => {
                            // Told as the reader noted it (and what's saved meanwhile here).
                            let noting = self.store.note_changes(&self.acc.id, &path);
                            tell_noted(&self.sink, &self.acc.id, &path, noted);
                            self.apply_report(&path, result, noting);
                            if self.inbox().as_deref() == Some(path.as_str()) {
                                self.inbox_read_in_full_sync(inbox_read);
                            }
                        }
                    }
                }
                // Part of a big folder: shown at once, its numbers known (and kept) here first.
                Ok(SyncDone::Part(path, given, noted)) => {
                    self.jstate.learn(given);
                    self.save_jstate();
                    if self.waiting_in(&path) {
                        self.reapply_waiting(&path);
                        self.sink.emit(Event::FolderChanged { account: self.acc.id.clone(), folder: path });
                    } else {
                        tell_noted(&self.sink, &self.acc.id, &path, noted);
                    }
                }
                Ok(SyncDone::State(state)) => {
                    self.jstate.absorb(*state);
                    running -= 1;
                }
                Ok(SyncDone::Refused) => {
                    // A server that takes only one connection (or says it's busy): the rest waits
                    // for this one, and this account syncs on one connection from now on.
                    refused = true;
                    self.opts.parallel = 0;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        self.save_jstate();
        // Whatever no connection took (a refusal, or a thread that couldn't start).
        let _ = refused;
        queue.lock().map(|q| q.iter().map(|(p, _)| p.clone()).collect()).unwrap_or_default()
    }

    /// Other people's calendars just ticked, read alone, or (none named) every calendar ticked
    /// as the calendar opens, without the address books (on-premises Exchange): seconds, where
    /// the calendars' and contacts' sync, which reads them elsewhere, takes half a minute. Each
    /// calendar ticked is shown as soon as it's read, not with the last of those ticked
    /// together (two ticked in a row showed after 15 s, 29/10).
    pub(super) fn sync_calendars(&mut self, calendars: &[String]) {
        let _at_work = self.at_work();
        // On the second connection (`main` names the first), connected as it's needed.
        if self.conn.is_none()
            && self.main.is_some()
            && let Err(e) = self.connect()
        {
            log::info!("{}: calendars: {e}", self.acc.id);
            return;
        }
        let Some(Conn::Ews(c)) = &self.conn else { return self.sync_dav() };
        let pim = self.load_pim();
        let each: Vec<&[String]> = if calendars.is_empty() { vec![calendars] } else { calendars.chunks(1).collect() };
        for ids in each {
            match crate::ews_pim::sync_calendars(c, &pim, ids, now()) {
                Ok(sync) => self.sink.emit(Event::DavSynced { account: self.id(), sync: Box::new(sync) }),
                Err(e) => log::info!("{}: calendars: {e}", self.acc.id),
            }
        }
    }

    /// The Tasks folder alone (on-premises Exchange), read as the server tells of a change in it:
    /// a tenth of a second, where the calendars' and contacts' sync takes seconds.
    pub(super) fn sync_tasks(&mut self) {
        self.tasks_synced();
        let Some(Conn::Ews(c)) = &self.conn else { return };
        let pim = self.load_pim();
        let sync = crate::ews_pim::sync_tasks(c, &pim, now());
        self.sink.emit(Event::DavSynced { account: self.id(), sync: Box::new(sync) });
    }

    /// Report the space used on the server (when it publishes a quota).
    pub(super) fn report_quota(&mut self) {
        let q = match self.conn.as_mut() {
            Some(Conn::Imap(c)) => c.quota(),
            Some(Conn::Jmap(c)) => c.quota(),
            Some(Conn::Ews(c)) => sizes::ews_quota(c),
            // Graph doesn't tell a mailbox's size to the mailbox's owner.
            Some(Conn::Graph(_) | Conn::Pop) | None => return,
        };
        match q {
            Ok(Some((used, limit))) => self.sink.emit(Event::Quota { account: self.id(), used, limit }),
            Ok(None) => {}
            Err(e) if e.is_fatal() => self.failed(e),
            Err(e) => log::info!("{}: quota: {e}", self.acc.id),
        }
    }

    /// The archive and retention policy tags a message carries and the days the server plans to
    /// move and to delete it, asked when it is opened (Exchange); told with [`Event::ArchiveTagRead`]. Nothing is asked of an
    /// account that is offline, and a message the server no longer has says nothing.
    pub(super) fn read_archive_tag(&mut self, key: MessageKey) {
        let Some(Conn::Ews(c)) = &self.conn else { return };
        match crate::ews::read_archive_tag(c, &mut self.jstate, &self.store, &key) {
            Ok(p) => self.sink.emit(Event::ArchiveTagRead {
                key,
                tag: p.archive,
                date: p.archive_day,
                retention_tag: p.retention,
                retention_date: p.retention_day,
            }),
            Err(e) if e.is_refused_sign_in() || e.is_fatal() => self.failed(e),
            Err(e) => log::info!("{}: the message's archive policy wasn't read: {e}", key.account),
        }
    }

    /// Answer a message's voting buttons; the choice is kept with the message once it's gone.
    pub(super) fn vote(&mut self, key: MessageKey, choice: String) {
        let r = (|| -> Result<()> {
            if self.conn.is_none() {
                self.connect()?;
            }
            let subject =
                self.store.load_folder(&key.account, &key.folder).ok().and_then(|f| f.find(key.uid).map(|m| m.subject.clone())).unwrap_or_default();
            self.check_old_numbers(std::slice::from_ref(&key))?;
            match self.conn.as_ref() {
                Some(Conn::Graph(c)) => crate::graph::vote(c, &self.jstate, &key, &choice, &subject),
                Some(Conn::Ews(c)) => crate::ews::vote(c, &self.jstate, &key, &choice, &subject),
                _ => Err(NetError::No("voting buttons can only be answered on Exchange and Microsoft 365 accounts".into())),
            }
        })();
        match r {
            Ok(()) => {
                if let Ok(mut fs) = self.store.load_folder(&key.account, &key.folder)
                    && let Some(m) = fs.find_mut(key.uid)
                {
                    m.voted = choice.clone();
                    if let Err(e) = self.store.save_folder(&key.account, &key.folder, &fs) {
                        self.notice(e.to_string());
                    }
                }
                self.sink.emit(Event::Voted { key: key.clone(), choice, error: None });
                self.sink.emit(Event::FolderChanged { account: key.account, folder: key.folder });
            }
            Err(e) => {
                self.sink.emit(Event::Voted { key, choice, error: Some(e.to_string()) });
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.failed(e);
                }
            }
        }
    }
}

/// What a sync's saves changed in a folder's list, told the window: as it is, so the folder it
/// holds and its list take it (`FolderSynced`); as a change to read again when it can't be told
/// so (`FolderChanged`); nothing when nothing changed.
pub(super) fn tell_noted(sink: &Sink, account: &str, folder: &str, noted: Noted) {
    match noted {
        Noted::Nothing => {}
        Noted::Changed(change) => sink.emit(Event::FolderSynced { account: account.to_string(), folder: folder.to_string(), change }),
        Noted::Unknown => sink.emit(Event::FolderChanged { account: account.to_string(), folder: folder.to_string() }),
    }
}

/// How long one look at the other folders' STATUS goes on before the rest waits for the next
/// look: the Inbox isn't watched meanwhile.
const LOOK_FOR: Duration = Duration::from_secs(15);

impl Worker {
    /// The folders but the Inbox whose STATUS differs from what their last sync was told, on
    /// whichever connection it ran (or, for one never synced, from what this connection's
    /// SELECT said): compared with this connection's SELECT alone, every folder the sync read on
    /// a connection of its own was read again at each connection's first look. A look stops
    /// when a job comes or after [`LOOK_FOR`], and the next goes on from there; `true` when it
    /// looked at every folder.
    fn grown_elsewhere(&mut self, inbox: &str, rx: &Receiver<Job>) -> (Vec<String>, bool) {
        let paths: Vec<String> = self.folders.iter().filter(|f| f.selectable && f.path != inbox).map(|f| f.path.clone()).collect();
        let Some(Conn::Imap(c)) = self.conn.as_mut() else { return (Vec::new(), true) };
        let deadline = Instant::now() + LOOK_FOR;
        let start = self.look_from.checked_rem(paths.len()).unwrap_or(0);
        let (mut grown, mut looked, mut whole) = (Vec::new(), 0, true);
        for f in paths.iter().cycle().skip(start).take(paths.len()) {
            if looked > 0 {
                loop {
                    match rx.try_recv() {
                        Ok(j) => push_job(&mut self.queue, j),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            self.closed = true;
                            break;
                        }
                    }
                }
                if self.closed || !self.queue.is_empty() || Instant::now() >= deadline {
                    whole = false;
                    break;
                }
            }
            looked += 1;
            match c.status_next(f) {
                Ok(Some(now)) => {
                    let told = self.folders_told.get(f).copied().or_else(|| c.seen(f).map(|s| (s.validity, s.uid_next, s.exists)));
                    if told != Some(now) {
                        grown.push(f.clone());
                    }
                }
                Ok(None) | Err(NetError::No(_) | NetError::Bad(_)) => {}
                Err(_) => {
                    whole = false;
                    break;
                }
            }
        }
        self.look_from = start.saturating_add(looked);
        (grown, whole)
    }
}
