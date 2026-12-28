// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: changing mail (flags, moves, deletions, undo).

use super::*;

mod emptying;
mod marks;
mod subject;
pub use emptying::DeletedItems;
pub(crate) use marks::LocalMarks;
pub use marks::MarkWork;
pub(crate) use subject::Subjects;

/// A change the user made that Undo can put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undo {
    /// Messages moved (deleted to Deleted Items, archived, moved): found again in `to` by their
    /// Message-ID (a move gives them new keys) and moved back where each came from.
    Move { account: String, to: String, back: Vec<(String, String)> },
    /// IMAP mail archived on this computer (the worker said where each went): the copies in
    /// Archives, each with the folder of the server it came from, to put back there.
    Archive { account: String, back: Vec<(MessageKey, String)> },
    /// Archived mail put back on the server, into `to` of `account`: found there again by Message-ID
    /// (the server gave each a new number) and archived once more.
    PutBack { account: String, to: String, ids: Vec<String> },
    /// Mail sent to another account (`gesture`: what [`mailboxes::Transfers`] keeps of it), and
    /// what the same gesture did in the account it went to (`also`).
    Transfer { gesture: u64, also: Vec<Undo> },
    /// Mail copied to the folder `to` of its own account: each message, and the ones of its
    /// Message-ID that folder had already.
    Copy { account: String, to: String, made: Vec<(Arc<Summary>, Vec<MessageKey>)> },
    /// Flags or keywords changed: the changes that put them back.
    Ops { account: String, ops: Vec<Op> },
    /// Follow-ups changed (flagged, cleared, marked complete): the flag and keyword changes that
    /// put them back, by account, and each message's due and done days as they were, by its
    /// follow-up id.
    FollowUp { ops: Vec<(String, Vec<Op>)>, days: super::mailboxes::FollowUpDays },
    /// An appointment moved (or one occurrence of it, `occurrence`) in `account`'s `calendar`:
    /// where it was, and whether its guests were told (they're told of its return the same way).
    EventMove { account: String, calendar: String, uid: String, occurrence: Option<i64>, start: i64, end: i64, send: bool },
    /// A message's subject changed (adapted from upstream 8b0e7fa): the message, and the subject
    /// it had.
    Subject { key: MessageKey, subject: String },
}

/// Changes Undo remembers.
pub(super) const UNDO_DEPTH: usize = 20;

impl Session {
    /// Apply a change: to the in-memory list at once, then to the cache and server (through a
    /// job), or straight to the cache for local accounts.
    pub fn apply_op(&mut self, account: &str, op: Op) {
        // What would cross from one Microsoft 365 mailbox into another stays, and isn't noted.
        let op = self.without_graph_crossings(account, op);
        // A move or expunge by the user is remembered, so the sync that reports the message gone
        // isn't read as a vanishing (the fraud watch).
        match &op {
            Op::Move { keys, .. } | Op::Expunge { keys, .. } | Op::MoveToDeletedItems { keys } => {
                for k in keys {
                    if k.account == account {
                        self.note_local_removal(account, &k.folder, k.uid);
                    }
                }
            }
            _ => {}
        }
        // Only an op that touches messages or folders moves the To-Do stamp: an empty one (all
        // its keys in the Outbox, or none) changes nothing.
        if op.is_folder_op() || op.keys().iter().any(|k| k.folder != OUTBOX) {
            self.mail_stamp = self.mail_stamp.wrapping_add(1);
        }
        let folders: std::collections::HashSet<String> = op.keys().iter().map(|k| k.folder.clone()).collect();
        if let Err(e) = self.apply_op_checked(account, op) {
            self.notice_with("Your mail couldn't be moved, so it stays where it was: {error}", &[("error", &e.to_string())], true);
        }
        // The change touches these folders: their disk-read lists for the To-Do List are stale.
        for f in folders {
            self.disk_folder_changed(account, &f);
        }
    }

    /// [`Session::apply_op`], saying when a local move didn't happen (the mail stays where it
    /// was) rather than putting it in a notice: a move command fails with it.
    pub(super) fn apply_op_checked(&mut self, account: &str, op: Op) -> Result<(), quatrelle_store::StoreError> {
        // In Microsoft 365, with the categories kept here only that go with it (`microsoft365.rs`).
        let mut done = Ok(());
        for op in self.with_categories_kept_here(account, op) {
            done = done.and(self.apply_op_alone(account, op));
        }
        done
    }

    /// One change made here, and sent to the account's server when it has one.
    fn apply_op_alone(&mut self, account: &str, op: Op) -> Result<(), quatrelle_store::StoreError> {
        // Outbox entries aren't on a server: mail commands leave them alone.
        let op = match op {
            Op::SetFlag { keys, flag, on, all } => Op::SetFlag { keys: keys.into_iter().filter(|k| k.folder != OUTBOX).collect(), flag, on, all },
            Op::SetKeyword { keys, keyword, on, name } => {
                Op::SetKeyword { keys: keys.into_iter().filter(|k| k.folder != OUTBOX).collect(), keyword, on, name }
            }
            Op::SetFollowUp { keys, start, due, reminder, title } => {
                Op::SetFollowUp { keys: keys.into_iter().filter(|k| k.folder != OUTBOX).collect(), start, due, reminder, title }
            }
            // Never from one Microsoft 365 mailbox into another (`moved_across.rs`).
            Op::Move { keys, to } => {
                let op = Op::Move { keys: keys.into_iter().filter(|k| k.folder != OUTBOX).collect(), to };
                self.without_graph_crossings(account, op)
            }
            Op::Expunge { keys, tidy } => Op::Expunge { keys: keys.into_iter().filter(|k| k.folder != OUTBOX).collect(), tidy },
            Op::MoveToDeletedItems { keys } => Op::MoveToDeletedItems { keys: keys.into_iter().filter(|k| k.folder != OUTBOX).collect() },
            Op::Copy { keys, to, ahead } => Op::Copy { keys: keys.into_iter().filter(|k| k.folder != OUTBOX).collect(), to, ahead },
            other => other,
        };
        if !op.is_folder_op() && !matches!(op, Op::EmptyFolder { .. }) && op.keys().is_empty() {
            return Ok(());
        }
        self.note_moved_across(account, &op);
        self.note_moved_in(account, &op);
        let local = self.account(account).is_none_or(AccountState::is_local);
        // Marking mail read or filing it in a category leaves the words where they were; moving
        // or deleting messages changes what the folders hold. Either way the search index stays:
        // it adds what came into a folder, and its answer looks again at what it found there.
        let words_change = !matches!(op, Op::SetFlag { .. } | Op::SetKeyword { .. } | Op::SetFollowUp { .. });
        let folder_op = op.is_folder_op();
        let mut touched: Vec<String> = op.keys().iter().map(|k| k.folder.clone()).collect();
        match &op {
            Op::Move { to, .. } | Op::Copy { to, .. } => touched.push(to.clone()),
            Op::EmptyFolder { path } => touched.push(path.clone()),
            _ => {}
        }
        touched.sort();
        touched.dedup();
        let keys: Vec<MessageKey> = op.keys().to_vec();
        self.apply_op_memory(account, &op);
        let done = if local { self.apply_op_local(account, &op) } else { Ok(()) };
        let patched = !folder_op && self.patch_list(&op);
        if !local {
            self.expect_echo(account, &op);
            self.jobs.push(Job::Apply { account: account.to_string(), op });
        }
        if folder_op {
            self.rescope_index();
        } else {
            for ix in self.index.iter_mut().chain(self.summary_index.iter_mut()) {
                for f in &touched {
                    ix.changed(account, f, words_change, Some(&keys));
                }
            }
        }
        if words_change {
            touched.iter().for_each(|f| self.files_folder_moved(account, f));
        }
        // A flag or category is changed in the list as it stands, where that gives the same list.
        if !patched {
            self.refresh_list();
        }
        done
    }

    pub(super) fn apply_op_memory(&mut self, account: &str, op: &Op) {
        self.note_window_removals(op);
        self.change_elsewhere(op);
        if op.is_folder_op() {
            self.apply_folder_op_memory(account, op);
            return;
        }
        if let Op::EmptyFolder { path } = op {
            if let Some(st) = self.cache.get_mut(&(account.to_string(), path.clone())) {
                st.messages.clear();
            }
            if let Some(f) = self.account_mut(account).and_then(|a| a.folders.iter_mut().find(|f| &f.path == path)) {
                f.unread = 0;
                f.total = 0;
            }
            self.selection.retain(|k| !(k.account == account && &k.folder == path));
            if self.reading.as_ref().is_some_and(|r| r.key.account == account && &r.key.folder == path) {
                self.reading = None;
            }
            return;
        }
        let mut unread_delta: HashMap<String, i64> = HashMap::new();
        let mut gone: HashMap<String, usize> = HashMap::new();
        for ((a, f), st) in self.cache.iter_mut() {
            if a != account {
                continue;
            }
            // A set: every message of a big folder may change at once.
            let mine: HashSet<u32> = op.keys().iter().filter(|k| &k.folder == f && k.validity == st.validity).map(|k| k.uid).collect();
            if mine.is_empty() {
                continue;
            }
            match op {
                Op::SetFlag { flag, on, all, .. } => {
                    for m in st.messages.iter_mut().filter(|m| mine.contains(&m.key.uid)) {
                        let m = Arc::make_mut(m);
                        if *flag == Flag::Seen && m.flags.seen != *on {
                            *unread_delta.entry(f.clone()).or_default() += if *on { -1 } else { 1 };
                        }
                        flag.apply(&mut m.flags, *on, *all);
                    }
                }
                Op::SetKeyword { keyword, on, name, .. } => {
                    for m in st.messages.iter_mut().filter(|m| mine.contains(&m.key.uid)) {
                        Arc::make_mut(m).flags.set_category(keyword, name.as_deref(), *on);
                    }
                }
                Op::SetFollowUp { start, due, reminder, title, .. } => {
                    for m in st.messages.iter_mut().filter(|m| mine.contains(&m.key.uid)) {
                        let m = Arc::make_mut(m);
                        // Only the fields the change names: an unnamed one keeps what it had.
                        if let Some(c) = start {
                            m.flags.follow_up.start = c.value().unwrap_or(0);
                        }
                        if let Some(c) = due {
                            m.flags.follow_up.due = c.value().unwrap_or(0);
                        }
                        if let Some(c) = reminder {
                            m.flags.follow_up.reminder = c.value().unwrap_or(0);
                        }
                        if let Some(t) = title {
                            m.flags.follow_up.title = t.clone().unwrap_or_default();
                        }
                    }
                }
                Op::SetSubject { subject, .. } => {
                    for m in st.messages.iter_mut().filter(|m| mine.contains(&m.key.uid) && m.subject != *subject) {
                        Arc::make_mut(m).subject = subject.clone();
                    }
                }
                Op::Move { to, .. } if to == f => {}
                // What is copied stays; the copies come with the folder's next sync.
                Op::Copy { .. } => {}
                Op::Move { .. } | Op::Expunge { .. } | Op::MoveToDeletedItems { .. } => {
                    let unread = st.messages.iter().filter(|m| mine.contains(&m.key.uid) && !m.flags.seen).count();
                    *unread_delta.entry(f.clone()).or_default() -= i64::try_from(unread).unwrap_or(0);
                    let before = st.messages.len();
                    st.messages.retain(|m| !mine.contains(&m.key.uid));
                    *gone.entry(f.clone()).or_default() += before.saturating_sub(st.messages.len());
                }
                Op::CreateFolder { .. }
                | Op::RenameFolder { .. }
                | Op::DeleteFolder { .. }
                | Op::EmptyFolder { .. }
                | Op::SetArchiveTag { .. }
                | Op::CreateCalendar { .. }
                | Op::RenameCalendar { .. }
                | Op::DeleteCalendar { .. }
                | Op::CreateCalendarGroup { .. }
                | Op::RenameCalendarGroup { .. }
                | Op::DeleteCalendarGroup { .. }
                | Op::MoveCalendarGroup { .. }
                | Op::MoveCalendarToGroup { .. } => {}
            }
        }
        // What left its folder is in the one it went to: counted there too, before its next sync.
        let came = match op {
            Op::Move { to, .. } => Some((to.clone(), gone.values().sum::<usize>())),
            _ => None,
        };
        if let Some(a) = self.account_mut(account) {
            if let Some((to, n)) = came
                && let Some(folder) = a.folders.iter_mut().find(|x| x.path == to)
            {
                folder.total = folder.total.saturating_add(u32::try_from(n).unwrap_or(u32::MAX));
            }
            for (f, d) in unread_delta {
                if let Some(folder) = a.folders.iter_mut().find(|x| x.path == f) {
                    folder.unread = u32::try_from((i64::from(folder.unread) + d).max(0)).unwrap_or(0);
                }
            }
            for (f, n) in gone {
                if let Some(folder) = a.folders.iter_mut().find(|x| x.path == f) {
                    folder.total = folder.total.saturating_sub(u32::try_from(n).unwrap_or(u32::MAX));
                }
            }
        }
    }

    /// Local accounts: change the cache directly, including filing moved messages in their
    /// destination with new UIDs.
    pub(super) fn apply_op_local(&mut self, account: &str, op: &Op) -> Result<(), quatrelle_store::StoreError> {
        let Some(store) = self.store.clone() else { return Ok(()) };
        // The folders it touches (counted again after; all of them for a folder change).
        let mut touched: Vec<String> = op.keys().iter().map(|k| k.folder.clone()).collect();
        match op {
            Op::Move { to, .. } | Op::Copy { to, .. } => touched.push(to.clone()),
            Op::EmptyFolder { path } => touched.push(path.clone()),
            _ => {}
        }
        touched.sort();
        touched.dedup();
        // A flag or category: the lists in memory have it already (`apply_op_memory`), so their
        // counts are known; the mark and the counts are written in one transaction, away from
        // the window's thread where it has one (`changing/marks.rs`). One not in memory is
        // changed on disk, here.
        if matches!(op, Op::SetFlag { .. } | Op::SetKeyword { .. })
            && touched.iter().all(|f| self.cache.contains_key(&(account.to_string(), f.clone())))
        {
            self.queue_local_mark(account, op, &touched);
            return Ok(());
        }
        // Anything else after the marks made before it.
        self.finish_local_marks();
        // At the account's turn: mail may be coming into its lists from a data file, or from another account.
        let lists = quatrelle_store::lists(account);
        let turn = lists.hold();
        // A subject changed here: its source too, as the list has it, all or nothing.
        if let Op::SetSubject { key, subject, was } = op {
            let made = store.apply_op(account, op).and_then(|changed| match store.rewrite_body(key, |raw| mime::with_subject(raw, subject)) {
                Ok(_) => Ok(changed),
                Err(e) => {
                    let back = Op::SetSubject { key: key.clone(), subject: was.clone(), was: subject.clone() };
                    if let Err(again) = store.apply_op(account, &back) {
                        log::warn!("{account}: the list keeps a subject its message's source hasn't: {again}");
                    }
                    Err(e)
                }
            });
            // Read again either way: the list in memory had it already.
            for f in &touched {
                self.reload_folder(account, f);
            }
            return made.map(|_| ());
        }
        if let Op::Move { keys, to } = op {
            // Not filed in the destination: the messages stay where they were (taken from the
            // sources after all, they were lost), and the lists in memory are read again.
            let going: Vec<MessageKey> = keys.iter().filter(|k| k.folder != *to).cloned().collect();
            if let Err(e) = store.copy_messages(account, &going, to) {
                for f in &touched {
                    self.reload_folder(account, f);
                }
                drop(turn);
                self.recount_local(account, Some(&touched));
                return Err(e);
            }
            self.reload_folder(account, to);
        }
        // Filed there too, under new numbers; the messages stay where they are.
        if let Op::Copy { keys, to, .. } = op {
            let made = store.copy_messages(account, keys, to);
            self.reload_folder(account, to);
            drop(turn);
            self.recount_local(account, Some(&touched));
            return made;
        }
        match store.apply_op(account, op) {
            Ok(changed) => {
                for f in changed {
                    self.reload_folder(account, &f);
                }
            }
            Err(e) => self.notice(e.to_string(), true),
        }
        if op.is_folder_op()
            && let Ok(mut folders) = store.load_folders(account)
        {
            let (root, imap) = self.account(account).map(|a| (a.config.root_folder.clone(), a.config.is_imap())).unwrap_or_default();
            quatrelle_model::arrange_folders(&mut folders, root.as_deref(), imap);
            if let Some(a) = self.account_mut(account) {
                a.folders = folders;
            }
        }
        drop(turn);
        self.recount_local(account, (!op.is_folder_op()).then_some(&touched));
        Ok(())
    }

    /// A folder-list change, in memory: the account's folders, the open view, cached folder
    /// contents and Favorites follow a renamed folder; a deleted one disappears.
    pub(super) fn apply_folder_op_memory(&mut self, account: &str, op: &Op) {
        let delimiter = self.delimiter(account);
        if let Some(a) = self.account_mut(account) {
            match op {
                Op::CreateFolder { path } => {
                    if !a.folders.iter().any(|f| &f.path == path) {
                        // Made in another mailbox (a shared one), it's in that mailbox too.
                        let parent = delimiter.and_then(|d| path.rsplit_once(d)).map(|(p, _)| p);
                        let mailbox = a.folders.iter().find(|f| Some(f.path.as_str()) == parent).and_then(|f| f.mailbox.clone());
                        a.folders.push(Folder {
                            account: account.to_string(),
                            path: path.clone(),
                            delimiter,
                            role: FolderRole::Other,
                            selectable: true,
                            mailbox,
                            ..Default::default()
                        });
                    }
                }
                Op::RenameFolder { from, to } => {
                    for f in a.folders.iter_mut() {
                        if let Some(new) = quatrelle_model::rebase_path(&f.path, from, to, f.delimiter.or(delimiter)) {
                            f.path = new;
                        }
                    }
                }
                Op::DeleteFolder { path } => a.folders.retain(|f| !quatrelle_model::is_within(&f.path, path, f.delimiter.or(delimiter))),
                Op::SetFlag { .. }
                | Op::SetKeyword { .. }
                | Op::SetFollowUp { .. }
                | Op::SetSubject { .. }
                | Op::Move { .. }
                | Op::Copy { .. }
                | Op::Expunge { .. }
                | Op::MoveToDeletedItems { .. }
                | Op::EmptyFolder { .. }
                | Op::SetArchiveTag { .. }
                | Op::CreateCalendar { .. }
                | Op::RenameCalendar { .. }
                | Op::DeleteCalendar { .. }
                | Op::CreateCalendarGroup { .. }
                | Op::RenameCalendarGroup { .. }
                | Op::DeleteCalendarGroup { .. }
                | Op::MoveCalendarGroup { .. }
                | Op::MoveCalendarToGroup { .. } => {}
            }
            let (root, imap) = (a.config.root_folder.clone(), a.config.is_imap());
            quatrelle_model::arrange_folders(&mut a.folders, root.as_deref(), imap);
        }
        match op {
            Op::CreateFolder { .. } => {}
            Op::RenameFolder { from, to } => {
                // Those hidden inside it stay hidden under their new paths.
                if self.account_mut(account).is_some_and(|a| a.config.hidden_folders_follow(from, to, delimiter))
                    && let Err(e) = self.save_accounts()
                {
                    log::warn!("{account}: the folders hidden weren't kept under their new paths: {e}");
                }
                self.cache.retain(|(acc, f), _| acc != account || !quatrelle_model::is_within(f, from, delimiter));
                if let View::Folder { account: va, folder } = &mut self.view
                    && va == account
                    && let Some(new) = quatrelle_model::rebase_path(folder, from, to, delimiter)
                {
                    *folder = new;
                }
                if let Some(favs) = self.prefs.favorites.as_mut() {
                    for fav in favs.iter_mut().filter(|f| f.account == account) {
                        if let Some(new) = quatrelle_model::rebase_path(&fav.folder, from, to, delimiter) {
                            fav.folder = new;
                        }
                    }
                }
                // A folder's own kept-unread-in-the-reading-pane setting goes with it too (issue #203).
                // As does the one to count all its items.
                for f in self.prefs.unread_folders.iter_mut().chain(&mut self.prefs.total_folders).filter(|f| f.account == account) {
                    if let Some(new) = quatrelle_model::rebase_path(&f.folder, from, to, delimiter) {
                        f.folder = new;
                    }
                }
                self.organizing_follows_folder(account, from, to, delimiter);
                self.start_follows_folder(account, from, to, delimiter);
                self.lists_follow_folder(account, from, to, delimiter);
                // The folder on view may be one of them: what changes its columns now is still its own.
                self.list_place = self.place_of_view();
            }
            Op::DeleteFolder { path } => {
                self.cache.retain(|(acc, f), _| acc != account || !quatrelle_model::is_within(f, path, delimiter));
                if let Some(favs) = self.prefs.favorites.as_mut() {
                    favs.retain(|f| f.account != account || !quatrelle_model::is_within(&f.folder, path, delimiter));
                }
                for list in [&mut self.prefs.unread_folders, &mut self.prefs.total_folders] {
                    list.retain(|f| f.account != account || !quatrelle_model::is_within(&f.folder, path, delimiter));
                }
                if matches!(&self.view, View::Folder { account: va, folder } if va == account && quatrelle_model::is_within(folder, path, delimiter))
                {
                    self.set_view(self.default_view());
                    self.reading = None;
                    self.selection.clear();
                    self.focus = None;
                }
                self.lists_forget(account, Some(path), delimiter);
            }
            Op::SetFlag { .. }
            | Op::SetKeyword { .. }
            | Op::SetFollowUp { .. }
            | Op::SetSubject { .. }
            | Op::Move { .. }
            | Op::Copy { .. }
            | Op::Expunge { .. }
            | Op::MoveToDeletedItems { .. }
            | Op::EmptyFolder { .. }
            | Op::SetArchiveTag { .. }
            | Op::CreateCalendar { .. }
            | Op::RenameCalendar { .. }
            | Op::DeleteCalendar { .. }
            | Op::CreateCalendarGroup { .. }
            | Op::RenameCalendarGroup { .. }
            | Op::DeleteCalendarGroup { .. }
            | Op::MoveCalendarGroup { .. }
            | Op::MoveCalendarToGroup { .. } => {}
        }
        // A Favorite public folder renamed or deleted: its sync follows.
        if matches!(op, Op::RenameFolder { .. } | Op::DeleteFolder { .. }) {
            self.follow_public_favorites();
        }
    }
}
