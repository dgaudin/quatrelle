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
fn make_here(store: &Store, account: &str, seen: u64, op: Op) -> Made {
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
                // Queued after: a list saved meanwhile by the account's thread has it made again.
                made.errors.extend(store.add_op(account, op).err().map(|e| e.to_string()));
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
}
