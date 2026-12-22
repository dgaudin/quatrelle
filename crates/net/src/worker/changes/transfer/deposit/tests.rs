// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use super::*;
use quatrelle_model::Summary;
use quatrelle_model::job::transfer::{JMAP_ONE_PER_MESSAGE_ID, TRANSFER_MAYBE_TWICE};

/// A target that does as a test says, and what its folder holds.
struct Fake<'a> {
    holds: Vec<(String, u64)>,
    next_id: u32,
    /// Its list is behind: it says nothing of what it had before a message.
    behind: bool,
    /// What each message handed over gets.
    does: Box<dyn FnMut(&mut Vec<(String, u64)>, &str) -> Result<Handed> + 'a>,
}

impl Target for Fake<'_> {
    fn stands(&mut self, _: &str, _: &TransferEntry) -> Result<Stands> {
        let had = self.holds.iter().filter(|_| !self.behind);
        Ok(Stands { uid_next: None, before: had.map(|(id, _)| id.clone()).collect() })
    }

    fn file(&mut self, _: &str, _: &TransferEntry, _: &[u8]) -> Result<Handed> {
        self.next_id += 1;
        (self.does)(&mut self.holds, &format!("c{}", self.next_id))
    }

    fn holds(&mut self, _: &str, id: &str, _: &TransferEntry, _: &[u8]) -> Result<bool> {
        Ok(self.holds.iter().any(|(i, _)| i == id && i != "wrong"))
    }

    fn copies(&mut self, _: &str, _: &TransferEntry, _: Option<u32>, _: Option<&[u8]>) -> Result<Option<Vec<String>>> {
        Ok(Some(self.holds.iter().map(|(id, _)| id.clone()).collect()))
    }
}

const RAW: &[u8] = b"From: zoe@example.com\r\nMessage-ID: <one@example.com>\r\n\r\nHello.\r\n";

fn key(uid: u32) -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }
}

fn target() -> AccountConfig {
    AccountConfig { id: "a2".into(), ..Default::default() }
}

/// A lot of `n` messages set aside.
fn staged(n: u32) -> Store {
    let store = Store::memory();
    let entries = (1..=n).map(|uid| TransferEntry::waiting(&Summary { key: key(uid), ..Default::default() })).collect();
    let lot = TransferLot {
        lot: 1,
        source: "a1".into(),
        to_account: "a2".into(),
        to_folder: "Work".into(),
        target_server: target_server(&target()),
        entries,
        ..Default::default()
    };
    store.add_transfer_lot(&lot).unwrap();
    for uid in 1..=n {
        assert!(store.stage_transfer("a1", 1, &key(uid), RAW, Some("one@example.com".into())).unwrap());
    }
    store
}

fn state(store: &Store, i: usize) -> TransferState {
    store.transfer_lot("a1", 1).unwrap().unwrap().entries[i].state.clone()
}

fn size() -> u64 {
    u64::try_from(RAW.len()).unwrap()
}

/// What the folder had is on the disk before the message is handed over.
#[test]
fn sending_is_written_before_the_deposit() {
    let store = staged(1);
    let mut seen = Vec::new();
    let mut t = Fake {
        holds: vec![("old".into(), size())],
        next_id: 0,
        behind: false,
        does: Box::new(|held, id| {
            seen.push(state(&store, 0));
            held.push((id.into(), size()));
            Ok(Handed::Made(id.into()))
        }),
    };
    let (event, stopped) = file_step(&store, &target(), "a1", 1, &mut t);
    drop(t);
    assert_eq!(seen, [TransferState::Sending { before: vec!["old".into()], uid_next: None, tries: 1 }]);
    assert!(
        stopped.is_none() && matches!(&event, Event::Filed { filed, more: false, halt: None, .. } if *filed == [(key(1), "c1".to_string())]),
        "{event:?}"
    );
    assert_eq!(state(&store, 0), TransferState::Filed { id: "c1".into() });
}

/// An answer lost with the connection: nothing more is said or done, and the next step finds the
/// copy, without filing it again.
#[test]
fn a_lost_answer_waits_and_its_copy_is_found() {
    let store = staged(2);
    let mut t = Fake {
        holds: Vec::new(),
        next_id: 0,
        behind: false,
        does: Box::new(|held, id| {
            held.push((id.into(), size()));
            Err(NetError::Closed("cut".into()))
        }),
    };
    let (event, stopped) = file_step(&store, &target(), "a1", 1, &mut t);
    assert!(matches!(stopped, Some(NetError::Closed(_))));
    assert!(
        matches!(&event, Event::Filed { filed, kept, more: true, halt: Some(Halt::Wait { .. }), .. } if filed.is_empty() && kept.is_empty()),
        "{event:?}"
    );
    assert!(matches!(state(&store, 0), TransferState::Sending { tries: 1, .. }));
    assert_eq!(state(&store, 1), TransferState::Staged, "the one after isn't tried");
    t.does = Box::new(|held, id| {
        held.push((id.into(), size()));
        Ok(Handed::Made(id.into()))
    });
    let (event, _) = file_step(&store, &target(), "a1", 1, &mut t);
    let ids = [(key(1), "c1".to_string()), (key(2), "c2".to_string())];
    assert!(matches!(&event, Event::Filed { filed, more: false, halt: None, .. } if *filed == ids), "{event:?}");
    assert_eq!(t.holds.len(), 2);
}

/// Nothing kept, three times: the original stays. Two new copies: they can't be told apart, and
/// it stays too.
#[test]
fn what_cannot_be_told_stays() {
    let store = staged(2);
    let mut n = 0;
    let mut t = Fake {
        holds: Vec::new(),
        next_id: 0,
        behind: false,
        does: Box::new(|held, id| {
            n += 1;
            if n > 3 {
                held.extend([(id.to_string(), size()), ("another".to_string(), size())]);
            }
            Ok(Handed::Unsaid)
        }),
    };
    let (event, _) = file_step(&store, &target(), "a1", 1, &mut t);
    let Event::Filed { filed, kept, more: false, halt: None, .. } = event else { panic!("{event:?}") };
    assert!(filed.is_empty());
    assert_eq!(kept, [(key(1), TRANSFER_UNCONFIRMED.to_string()), (key(2), TRANSFER_MAYBE_TWICE.to_string())]);
    drop(t);
    assert_eq!(n, 4, "three tries, then one");
}

/// For later: not counted as tried, and nothing after it is sent.
#[test]
fn a_busy_server_leaves_it_as_it_was() {
    let store = staged(2);
    let mut t = Fake { holds: Vec::new(), next_id: 0, behind: false, does: Box::new(|_, _| Err(NetError::Later("busy".into()))) };
    let (event, _) = file_step(&store, &target(), "a1", 1, &mut t);
    assert!(matches!(&event, Event::Filed { more: true, halt: Some(Halt::Wait { .. }), .. }), "{event:?}");
    assert_eq!((state(&store, 0), state(&store, 1), t.next_id), (TransferState::Staged, TransferState::Staged, 1));
}

/// Its source set aside gone or damaged: read again, never filed as it is.
#[test]
fn a_source_no_longer_whole_is_read_again() {
    let store = staged(1);
    let sha = store.transfer_lot("a1", 1).unwrap().unwrap().entries[0].sha256.clone().unwrap();
    store.update_transfer_lot("a1", 1, |l| l.entries[0].sha256 = Some("0".repeat(64))).unwrap();
    assert_ne!(sha, "0".repeat(64));
    let mut t = Fake { holds: Vec::new(), next_id: 0, behind: false, does: Box::new(|_, _| panic!("nothing to file")) };
    let (event, _) = file_step(&store, &target(), "a1", 1, &mut t);
    assert!(matches!(&event, Event::Filed { filed, kept, more: false, halt: None, .. } if filed.is_empty() && kept.is_empty()), "{event:?}");
    assert_eq!(state(&store, 0), TransferState::Waiting);
}

/// Two messages alike in one lot, the folder's list a moment behind: the first one's copy is its
/// own, never the second's, whose answer is lost and which never got there.
#[test]
fn a_copy_is_one_messages_only() {
    let store = staged(2);
    let mut n = 0;
    let mut t = Fake {
        holds: Vec::new(),
        next_id: 0,
        behind: true,
        does: Box::new(|held, id| {
            n += 1;
            if n == 2 {
                return Err(NetError::Unconfirmed("lost".into()));
            }
            held.push((id.into(), size()));
            Ok(Handed::Made(id.into()))
        }),
    };
    let (event, _) = file_step(&store, &target(), "a1", 1, &mut t);
    let ids = [(key(1), "c1".to_string()), (key(2), "c3".to_string())];
    assert!(matches!(&event, Event::Filed { filed, .. } if *filed == ids), "{event:?}");
    assert_eq!(t.holds.len(), 2);
}

/// The one new copy found after a lost answer is looked at like any other: not this message, the
/// original stays.
#[test]
fn a_copy_found_again_is_checked_too() {
    let store = staged(1);
    let mut t = Fake {
        holds: Vec::new(),
        next_id: 0,
        behind: false,
        does: Box::new(|held, _| {
            held.push(("wrong".into(), size()));
            Err(NetError::Unconfirmed("lost".into()))
        }),
    };
    let (event, _) = file_step(&store, &target(), "a1", 1, &mut t);
    assert!(matches!(&event, Event::Filed { filed, kept, .. } if filed.is_empty() && kept[0].1 == TRANSFER_MAYBE_TWICE), "{event:?}");
}

/// "I have it already", of a copy another message was given: the original stays, and it's said.
#[test]
fn one_kept_for_two_leaves_the_second_original() {
    let store = staged(2);
    let mut t = Fake {
        holds: Vec::new(),
        next_id: 0,
        behind: true,
        does: Box::new(|held, _| {
            if held.is_empty() {
                held.push(("only".into(), size()));
                return Ok(Handed::Made("only".into()));
            }
            Ok(Handed::There("only".into()))
        }),
    };
    let (event, _) = file_step(&store, &target(), "a1", 1, &mut t);
    let Event::Filed { filed, kept, .. } = event else { panic!("{event:?}") };
    assert_eq!(filed, [(key(1), "only".to_string())]);
    assert_eq!(kept, [(key(2), JMAP_ONE_PER_MESSAGE_ID.to_string())]);
}
