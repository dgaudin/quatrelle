// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A POP account's changes: carried out on this computer, whose copy is the only one, by the
//! account's own thread when it has one (it keeps the record of what was downloaded). That thread
//! can be held by a server that says nothing: what still waits for it as the account stops, or as
//! Quatrelle closes, is made by the edit writer instead, each change once and in order. Without a
//! thread (working offline, its password awaited), the edit writer makes them all, and a thread that starts
//! waits for those it has.

use std::collections::VecDeque;
use std::sync::PoisonError;

use super::super::pool::Edit;
use super::*;

/// The changes handed to a POP account's thread and not made yet, each with how many times the
/// account had been removed by then ([`Store::while_kept`]).
#[derive(Default)]
pub(in crate::worker) struct PopEdits {
    waiting: Mutex<VecDeque<(Op, u64)>>,
    /// Held while one is made.
    making: Mutex<()>,
}

impl PopEdits {
    fn add(&self, op: Op, seen: u64) {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).push_back((op, seen));
    }

    fn any(&self) -> bool {
        !self.waiting.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    /// The next change made: `None` when none waits any more.
    fn make_next(&self, store: &Store, account: &str) -> Option<Made> {
        let _one = self.making.lock().unwrap_or_else(PoisonError::into_inner);
        let (op, seen) = self.waiting.lock().unwrap_or_else(PoisonError::into_inner).pop_front()?;
        Some(make_here(store, account, seen, op))
    }
}

/// What a change came to: the folders it changed, whether their list did, and what went wrong.
#[derive(Default)]
struct Made {
    changed: Vec<String>,
    folders: bool,
    errors: Vec<String>,
}

/// A change of `account`'s mail made in the cache, the only place it's in: a move files the message
/// in its new folder; what's deleted for good is noted, for removing the server's copy when the
/// account says. Nothing for an account removed since (its files would come back).
/// The account's lists are held for all of it: a download under way takes up what it did, the queue with it.
fn make_here(store: &Store, account: &str, seen: u64, op: Op) -> Made {
    let lists = crate::pop::lists(account);
    let _turn = lists.hold();
    let made = store.while_kept(account, seen, || {
        let gone: Vec<MessageKey> = match &op {
            Op::Expunge { keys, .. } => keys.clone(),
            Op::EmptyFolder { path } => store.load_folder(account, path).map(|f| f.messages.into_iter().map(|m| m.key).collect()).unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut made = Made { folders: op.is_folder_op(), ..Default::default() };
        made.errors.extend(crate::pop::deleted_for_good(store, account, &gone).err().map(|e| e.to_string()));
        let applied = match &op {
            Op::Move { keys, to } => crate::pop::move_locally(store, account, keys, to),
            Op::Copy { keys, to, .. } => store.copy_messages(account, keys, to).map(|()| vec![to.clone()]).map_err(NetError::from),
            Op::SetSubject { .. } => subject::subject_locally(store, account, &op),
            _ => store.apply_op(account, &op).map_err(NetError::from),
        };
        match applied {
            Ok(changed) => {
                made.changed = changed;
                // Queued after: a list saved since by a download under way has it made again. A folder
                // emptied, for the messages it had: what came into it since isn't theirs to go.
                let queued = match op {
                    Op::EmptyFolder { .. } => Op::Expunge { keys: gone, tidy: false },
                    op => op,
                };
                if !matches!(&queued, Op::Expunge { keys, .. } if keys.is_empty()) {
                    made.errors.extend(store.add_op(account, queued).err().map(|e| e.to_string()));
                }
            }
            // Not made (the disk full, say), and not queued: the next list saved would make half of it,
            // the message out of its folder and filed in none. The window reads its folders again.
            Err(e) => {
                made.folders = false;
                made.errors.push(e.to_string());
                made.changed = op.keys().iter().map(|k| k.folder.clone()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            }
        }
        made
    });
    made.unwrap_or_else(|| {
        log::info!("{account}: a change to mail dropped, the account removed");
        Made::default()
    })
}

/// A change to `account`'s mail made at once on the caller's thread, as the edit writer makes it, when it's a
/// POP account: for the command line, which ends with nothing left running to make it. `false`, and nothing
/// done, for another kind of account, whose change waits for its server; why, for one that couldn't be made.
pub fn pop_change_here(store: &Store, account: &str, op: &Op) -> std::result::Result<bool, String> {
    if !kept_as_pop(store, account).map_err(|e| e.to_string())? {
        return Ok(false);
    }
    let made = make_here(store, account, store.removals(account), op.clone());
    if made.errors.is_empty() { Ok(true) } else { Err(made.errors.join("; ")) }
}

/// Whether `account` is a POP one, by the accounts kept.
fn kept_as_pop(store: &Store, account: &str) -> Result<bool> {
    Ok(store.load_accounts()?.iter().any(|a| a.id == account && a.pop.is_some()))
}

/// The edit writer's part: `op`, or what still waits in `edits`, made and told.
pub(in crate::worker) fn pop_edits_here(store: &Store, sink: &Sink, account: &str, edits: &PopEdits) {
    while let Some(made) = edits.make_next(store, account) {
        if made.folders {
            match store.load_folders(account) {
                Ok(folders) => sink.emit(Event::Folders { account: account.into(), folders }),
                Err(e) => log::warn!("{account}: the folder list wasn't read back: {e}"),
            }
        }
        tell(sink, account, made);
    }
}

fn tell(sink: &Sink, account: &str, made: Made) {
    for folder in made.changed {
        sink.emit(Event::FolderChanged { account: account.into(), folder });
    }
    for message in made.errors {
        sink.emit(Event::Notice { account: account.into(), message });
    }
}

/// The account's thread starts once the edit writer has made the changes it was handed before (`handed_over`:
/// [`Pool::edits_so_far`]), or the account stops.
pub(in crate::worker) fn made_first(handed_over: Option<Receiver<()>>, stopped: &AtomicBool) {
    let Some(made) = handed_over else { return };
    while let Err(RecvTimeoutError::Timeout) = made.recv_timeout(Duration::from_millis(100)) {
        if stopped.load(Ordering::SeqCst) {
            return;
        }
    }
}

impl Worker {
    /// `op`, a POP account's, made here if nobody made it yet.
    pub(super) fn pop_edit(&mut self, op: Op) {
        let made = match &self.pop_edits {
            Some(edits) => edits.make_next(&self.store, &self.acc.id),
            None => Some(make_here(&self.store, &self.acc.id, self.removals, op)),
        };
        let Some(made) = made else { return };
        if made.folders && self.reload_folders() {
            self.publish_folders();
        }
        tell(&self.sink, &self.acc.id, made);
        if self.conn.is_some() {
            self.replay();
        }
    }
}

impl Pool {
    /// Whether `account` is a POP one: one this pool never started is known by the accounts kept (the command
    /// line starts one account, and what comes for it can change another's mail).
    pub(in crate::worker) fn is_pop(&self, account: &str) -> bool {
        match self.configs.get(account) {
            Some(c) => c.pop.is_some(),
            None => kept_as_pop(&self.store, account).unwrap_or_else(|e| {
                log::warn!("{account}: the accounts weren't read: {e}");
                false
            }),
        }
    }

    /// A POP account's change handed to its thread, or to the edit writer when it has none.
    pub(in crate::worker) fn submit_pop(&mut self, account: String, op: Op) {
        let seen = self.store.removals(&account);
        match self.workers.get(&account) {
            Some(h) => {
                h.pop_edits.add(op.clone(), seen);
                let _ = h.tx.send(Job::Apply { account, op });
            }
            None => {
                let edits = Arc::new(PopEdits::default());
                edits.add(op, seen);
                self.pop_edits_to_writer(account, edits);
            }
        }
    }

    /// Answered once the edit writer has made what it was handed until now.
    pub(in crate::worker) fn edits_so_far(&self) -> Option<Receiver<()>> {
        let (done, made) = mpsc::channel();
        self.edits.as_ref()?.send(Edit::Flush(done)).ok().map(|()| made)
    }

    /// What still waits for the thread of `account`, which stops: the edit writer makes it.
    pub(in crate::worker) fn leave_pop_edits(&self, account: &str) {
        if let Some(edits) = self.workers.get(account).map(|h| Arc::clone(&h.pop_edits)).filter(|e| e.any()) {
            self.pop_edits_to_writer(account.to_string(), edits);
        }
    }

    fn pop_edits_to_writer(&self, account: String, edits: Arc<PopEdits>) {
        let unsent = match &self.edits {
            Some(tx) => tx.send(Edit::Pop(account, edits)).err().map(|mpsc::SendError(e)| e),
            None => Some(Edit::Pop(account, edits)),
        };
        if let Some(Edit::Pop(account, edits)) = unsent {
            pop_edits_here(&self.store, &self.sink, &account, &edits);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A move the disk refuses leaves the message where it was, now and when its folder is saved again: the
    /// computer's copy is the only one there is.
    #[test]
    fn a_move_the_disk_refuses_loses_nothing() {
        let store = Store::failing();
        crate::pop::folders(&store, "p1").unwrap();
        let raw = b"From: a@x.example\r\nSubject: One\r\nMessage-ID: <one@x>\r\n\r\nx\r\n";
        let key = crate::pop::file_locally(&store, "p1", "INBOX", raw, Default::default(), 1).unwrap();
        store.fail(None, Some(".eml"));
        let made = make_here(&store, "p1", store.removals("p1"), Op::Move { keys: vec![key.clone()], to: "Deleted Items".into() });
        assert!(!made.errors.is_empty() && made.changed == ["INBOX"], "said, and its folder read again: {:?} {:?}", made.errors, made.changed);
        store.fail(None, None);
        assert!(store.load_ops("p1").unwrap().is_empty(), "nothing to make again");
        store.save_folder("p1", "INBOX", &store.load_folder("p1", "INBOX").unwrap()).unwrap();
        let inbox = store.load_folder("p1", "INBOX").unwrap();
        assert_eq!(inbox.messages.iter().map(|m| &m.key).collect::<Vec<_>>(), [&key]);
        assert!(store.load_body(&key).unwrap().is_some());
    }

    /// A POP server whose answers are known, `then` run (with how many were asked for) as each message is.
    struct WhileAsked<F: FnMut(usize)>(std::io::Cursor<Vec<u8>>, usize, F);
    impl<F: FnMut(usize)> std::io::Read for WhileAsked<F> {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(b)
        }
    }
    impl<F: FnMut(usize)> std::io::Write for WhileAsked<F> {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if b.starts_with(b"RETR") {
                self.1 += 1;
                (self.2)(self.1);
            }
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn mail(subject: &str) -> Vec<u8> {
        format!("From: a@x.example\r\nSubject: {subject}\r\nMessage-ID: <{subject}@x>\r\n\r\nThis is {subject}\r\n").into_bytes()
    }

    /// `count` new messages (New 1, New 2…) come down into the Inbox of `store`'s `p1`, `then` run as each is
    /// asked for.
    fn download(store: &Store, count: usize, then: impl FnMut(usize)) -> crate::sync::SyncReport {
        let mut answers = b"+OK ready\r\n+OK\r\n".to_vec();
        (1..=count).for_each(|n| answers.extend(format!("{n} u{n}\r\n").into_bytes()));
        answers.extend(b".\r\n");
        (1..=count).for_each(|n| answers.extend([b"+OK\r\n".as_slice(), &mail(&format!("New {n}")), b".\r\n"].concat()));
        let mut c = crate::pop::Client::greet(WhileAsked(std::io::Cursor::new(answers), 0, then)).unwrap();
        crate::pop::fetch_new(&mut c, store, "p1", "INBOX", &Default::default(), 9).unwrap()
    }

    /// The subjects in a folder, sorted, each message's source checked to be its own and no number given twice.
    fn listed(store: &Store, folder: &str) -> Vec<String> {
        let list = store.load_folder("p1", folder).unwrap().messages;
        let numbers: HashSet<u32> = list.iter().map(|m| m.key.uid).collect();
        assert_eq!(numbers.len(), list.len(), "a number given twice in {folder}");
        for m in &list {
            assert_eq!(store.load_body(&m.key).unwrap(), Some(mail(&m.subject)), "{folder}: {} has another's source", m.subject);
        }
        let mut subjects: Vec<String> = list.into_iter().map(|m| m.subject).collect();
        subjects.sort();
        subjects
    }

    /// Put back in the Inbox by the edit writer while a slow server sends the next message there, a message was
    /// given the number that one got too: written over, and left out of the list. Both are there, and one that
    /// left the Inbox meanwhile stays out of it.
    #[test]
    fn what_is_filed_as_mail_comes_down_is_kept() {
        let store = Store::memory();
        crate::pop::folders(&store, "p1").unwrap();
        let file = |folder: &str, subject: &str| crate::pop::file_locally(&store, "p1", folder, &mail(subject), Default::default(), 1).unwrap();
        let (wanted, old, copied) = (file("Deleted Items", "Wanted"), file("INBOX", "Old"), file("Sent Items", "Copied"));
        let make = |op: Op| {
            let made = make_here(&store, "p1", store.removals("p1"), op);
            assert!(made.errors.is_empty(), "{:?}", made.errors);
        };
        let report = download(&store, 4, |asked| match asked {
            1 => make(Op::Move { keys: vec![wanted.clone()], to: "INBOX".into() }),
            2 => make(Op::Move { keys: vec![old.clone()], to: "Deleted Items".into() }),
            3 => make(Op::Copy { keys: vec![copied.clone()], to: "INBOX".into(), ahead: None }),
            // A message file, a draft or a sent copy filed there: by the account's own thread or another.
            _ => drop(file("INBOX", "Filed")),
        });
        assert_eq!(listed(&store, "INBOX"), ["Copied", "Filed", "New 1", "New 2", "New 3", "New 4", "Wanted"]);
        assert_eq!((report.new, report.total), (4, 7));
        assert_eq!(listed(&store, "Deleted Items"), ["Old"]);
    }

    /// A message taken out of the Inbox while mail comes down, the change's note refused by the disk: the download
    /// had it still in its own copy of the list, and put its row back, with no source behind it.
    #[test]
    fn what_left_the_inbox_as_mail_comes_down_isnt_put_back() {
        let store = Store::failing();
        crate::pop::folders(&store, "p1").unwrap();
        let old = crate::pop::file_locally(&store, "p1", "INBOX", &mail("Old"), Default::default(), 1).unwrap();
        download(&store, 3, |asked| {
            if asked == 2 {
                store.fail(None, Some("0000001.json|0000000.json"));
                let made = make_here(&store, "p1", store.removals("p1"), Op::Expunge { keys: vec![old.clone()], tidy: false });
                assert!(!made.errors.is_empty(), "its note refused");
                store.fail(None, None);
            }
        });
        assert_eq!(listed(&store, "INBOX"), ["New 1", "New 2", "New 3"]);
    }

    /// The Inbox emptied while mail comes down: what was in it goes, not what comes after, now and when its list
    /// is made again from the changes queued.
    #[test]
    fn mail_that_comes_after_the_inbox_was_emptied_stays() {
        let store = Store::memory();
        crate::pop::folders(&store, "p1").unwrap();
        crate::pop::file_locally(&store, "p1", "INBOX", &mail("Old"), Default::default(), 1).unwrap();
        download(&store, 3, |asked| {
            if asked == 2 {
                let made = make_here(&store, "p1", store.removals("p1"), Op::EmptyFolder { path: "INBOX".into() });
                assert!(made.errors.is_empty(), "{:?}", made.errors);
            }
        });
        assert_eq!(listed(&store, "INBOX"), ["New 2", "New 3"]);
        let queued = store.load_ops("p1").unwrap();
        assert!(!queued.iter().any(|op| matches!(op, Op::EmptyFolder { .. })), "made again, it would empty it of these: {queued:?}");
    }
}
