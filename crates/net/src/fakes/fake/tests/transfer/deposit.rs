// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The target's half of a transfer: messages filed and checked on each server, and what becomes
//! of them when it cuts the connection, lies, or has no room.

use super::*;
use quatrelle_model::Flags;
use quatrelle_model::job::transfer::{
    Halt, JMAP_ONE_PER_MESSAGE_ID, TRANSFER_GRAPH_PROTECTED, TRANSFER_GRAPH_TOO_BIG, TRANSFER_QUOTA, TRANSFER_TARGET_CHANGED, TRANSFER_UNCONFIRMED,
    TransferState,
};

/// Mail of the local account "a1", set aside for the folder Work of `to`, online.
struct Rig {
    store: Store,
    pool: crate::worker::Pool,
    to: Peer,
    keys: Vec<MessageKey>,
}

impl Rig {
    fn new(name: &str, to: Peer, raws: &[Vec<u8>]) -> Rig {
        Rig::marked(name, to, raws, &Flags::default())
    }

    fn marked(name: &str, to: Peer, raws: &[Vec<u8>], flags: &Flags) -> Rig {
        let store = store(&format!("transfer-file-{name}-{:?}", to.kind));
        let from = Peer::new(Kind::Local, "a1");
        for raw in raws {
            from.deliver(&store, "INBOX", raw, false);
        }
        let mut list = store.load_folder("a1", "INBOX").unwrap();
        list.messages.iter_mut().for_each(|m| m.flags = flags.clone());
        store.save_folder("a1", "INBOX", &list).unwrap();
        let mut pool = online(&store, &[&from, &to]);
        let keys = keys(&store, "a1", "INBOX");
        lot_of(&store, "a1", &keys, &to.account(), "Work", false);
        store
            .update_transfer_lot("a1", 1, |l| {
                l.entries.iter_mut().flat_map(|e| &mut e.marks.categories).for_each(|(k, n)| *n = format!("{k} by name"));
            })
            .unwrap();
        let said = step(&mut pool, transfer::Job::Read { account: "a1".into(), lot: 1 });
        assert!(matches!(&said, transfer::Event::Staged { staged, .. } if staged.len() == raws.len()), "{said:?}");
        Rig { store, pool, to, keys }
    }

    fn file(&mut self) -> transfer::Event {
        let local = self.to.kind == Kind::Local;
        step(&mut self.pool, transfer::Job::File { account: "a2".into(), from: "a1".into(), lot: 1, local })
    }

    /// Steps until none is left to file, the account online again after each that waits.
    fn file_all(&mut self) {
        for _ in 0..10 {
            let transfer::Event::Filed { more, halt, .. } = self.file() else { panic!("filed") };
            match halt {
                None if !more => return,
                None => {}
                Some(Halt::Wait { .. }) => {
                    until(
                        &self.pool,
                        "online again",
                        |e| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if account == "a2"),
                    );
                }
                Some(refused) => panic!("{refused:?}"),
            }
        }
        panic!("never done");
    }

    fn states(&self) -> Vec<TransferState> {
        self.store.transfer_lot("a1", 1).unwrap().unwrap().entries.into_iter().map(|e| e.state).collect()
    }

    fn all_filed(&self) -> bool {
        self.states().iter().all(|s| matches!(s, TransferState::Filed { .. }))
    }

    fn there(&self) -> Vec<Held> {
        self.to.held(&self.store, "Work")
    }

    fn end(self) {
        assert_eq!(keys(&self.store, "a1", "INBOX").len(), self.keys.len(), "the source is never touched here");
        drop(self.pool);
        let _ = std::fs::remove_dir_all(self.store.root());
    }
}

const ALL: [Kind; 5] = [Kind::Imap, Kind::Jmap, Kind::Ews, Kind::Graph, Kind::Local];

fn kept(why: &str) -> TransferState {
    TransferState::Kept { why: why.into() }
}

/// The message on its server is the one sent, as far as that server keeps it (Graph: made again
/// from its fields).
fn same(kind: Kind, held: &Held, raw: &[u8]) -> bool {
    if kind != Kind::Graph {
        return held.raw == raw;
    }
    let (a, b) = (quatrelle_mime::parse(&held.raw).unwrap(), quatrelle_mime::parse(raw).unwrap());
    (a.subject, a.message_id, a.text.trim().to_string()) == (b.subject, b.message_id, b.text.trim().to_string())
}

/// Read, flagged, replied to, its category, when it came in; and the unread one unread.
#[test]
fn each_target_files_with_its_marks() {
    for kind in ALL {
        let flags = Flags { seen: true, flagged: true, answered: true, keywords: vec!["work".into()], ..Default::default() };
        let mut r = Rig::marked("marks", Peer::new(kind, "a2"), &[mail("one", "one")], &flags);
        assert!(
            matches!(&r.file(), transfer::Event::Filed { filed, kept, more: false, halt: None, .. } if filed.len() == 1 && kept.is_empty()),
            "{kind:?}: {:?}",
            r.states()
        );
        let there = r.there();
        assert_eq!(there.len(), 1, "{kind:?}");
        assert!(same(kind, &there[0], &mail("one", "one")), "{kind:?}: {}", String::from_utf8_lossy(&there[0].raw));
        assert_eq!((there[0].seen, there[0].flagged, there[0].received), (true, true, quatrelle_jmap::utc_date(CAME).unwrap()), "{kind:?}");
        // The folder's list has it, with what the server gave back.
        eventually(&format!("{kind:?}: listed"), || r.store.load_folder("a2", "Work").is_ok_and(|f| f.messages.len() == 1));
        let m = r.store.load_folder("a2", "Work").unwrap().messages.remove(0);
        assert!(m.flags.answered, "{kind:?}: replied to: {:?}", m.flags);
        match &r.to.server {
            Server::Ews(s) => assert_eq!(
                s.data.lock().unwrap().items.iter().find(|i| i.categories.len() == 1).map(|i| i.categories[0].clone()),
                Some("work by name".into())
            ),
            Server::Graph(_) => {}
            _ => assert_eq!(m.flags.keywords, ["work"], "{kind:?}"),
        }
        r.end();

        let mut r = Rig::new("unread", Peer::new(kind, "a2"), &[mail("one", "one")]);
        r.file();
        assert_eq!(r.there().iter().map(|m| (m.seen, m.flagged)).collect::<Vec<_>>(), [(false, false)], "{kind:?}");
        r.end();
    }
}

/// A POP account's folders are on this computer: its mail goes there, its server or not.
#[test]
fn a_pop_target_is_filed_here() {
    let store = store("transfer-file-pop");
    let from = Peer::new(Kind::Local, "a1");
    from.deliver(&store, "INBOX", &mail("one", "one"), true);
    let pop = AccountConfig {
        id: "a2".into(),
        username: "me@studio.example".into(),
        pop: Some(ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None }),
        ..Default::default()
    };
    let mut pool = online(&store, &[&from]);
    store.save_accounts(&[from.account(), pop.clone()]).unwrap();
    lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &pop, "INBOX", false);
    step(&mut pool, transfer::Job::Read { account: "a1".into(), lot: 1 });
    let said = step(&mut pool, transfer::Job::File { account: "a2".into(), from: "a1".into(), lot: 1, local: false });
    assert!(matches!(&said, transfer::Event::Filed { filed, .. } if filed.len() == 1), "{said:?}");
    let there = keys(&store, "a2", "INBOX");
    assert_eq!(store.load_body(&there[0]).unwrap().unwrap(), mail("one", "one"));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The answer lost once the message is in: one copy at the end, whatever its Message-ID is made
/// of, and with the same message there before.
#[test]
fn a_cut_deposit_is_found_again_not_redone() {
    for kind in SERVERS {
        let to = Peer::new(kind, "a2");
        to.deliver(&Store::memory(), "Work", &mail("two", "two"), false);
        let mut r = Rig::new("cut", to, &[mail("one", "one"), mail("two", "two"), mail("three", "three")]);
        r.to.cut_after_deposit();
        r.file_all();
        assert!(r.all_filed(), "{kind:?}: {:?}", r.states());
        assert_eq!(subjects(&r.there()), ["one", "three", "two", "two"], "{kind:?}: one more of each");
        r.end();
    }
}

#[test]
fn a_message_id_with_quotes_and_backslashes_is_searched_escaped() {
    for kind in SERVERS {
        let odd = mail("odd", r#"a"b\c'd&e<f"#);
        let mut r = Rig::new("odd", Peer::new(kind, "a2"), std::slice::from_ref(&odd));
        r.to.cut_after_deposit();
        r.file_all();
        assert!(r.all_filed(), "{kind:?}: {:?}", r.states());
        assert_eq!(r.there().len(), 1, "{kind:?}");
        r.end();
    }
}

/// The same message there before the gesture is another one: a copy of ours is made, and if the
/// server keeps none, that one isn't taken for it.
#[test]
fn a_copy_there_before_the_gesture_is_not_taken_for_ours() {
    for kind in SERVERS {
        let to = Peer::new(kind, "a2");
        to.deliver(&Store::memory(), "Work", &mail("one", "one"), false);
        let mut r = Rig::new("before", to, &[mail("one", "one")]);
        if kind == Kind::Graph {
            r.to.cut_after_deposit();
            r.file_all();
            assert!(r.all_filed() && r.there().len() == 2, "{kind:?}: {:?}", r.states());
        } else {
            r.to.keeps_nothing();
            r.file_all();
            assert_eq!(r.states(), [kept(TRANSFER_UNCONFIRMED)], "{kind:?}");
            assert_eq!(r.there().len(), 1, "{kind:?}");
        }
        r.end();
    }
}

/// "Done", and nothing there: tried three times, then the original stays and it's said.
#[test]
fn a_server_that_keeps_nothing_leaves_the_original() {
    for kind in [Kind::Imap, Kind::Jmap, Kind::Ews] {
        let mut r = Rig::new("nothing", Peer::new(kind, "a2"), &[mail("one", "one")]);
        r.to.keeps_nothing();
        let said = r.file();
        assert!(
            matches!(&said, transfer::Event::Filed { filed, kept, more: false, halt: None, .. } if filed.is_empty() && kept.len() == 1),
            "{kind:?}: {said:?}"
        );
        assert_eq!(r.states(), [kept(TRANSFER_UNCONFIRMED)], "{kind:?}");
        if let Server::Imap(st, _) = &r.to.server {
            assert_eq!(st.lock().unwrap().appends, 3);
        }
        r.end();
    }
}

/// The answer names another message: that one is left alone, and ours is found.
#[test]
fn an_appenduid_naming_another_message_touches_neither() {
    let to = Peer::new(Kind::Imap, "a2");
    to.deliver(&Store::memory(), "Work", &mail("other", "other"), false);
    let mut r = Rig::new("lies", to, &[mail("one", "one")]);
    let Server::Imap(st, _) = &r.to.server else { panic!("IMAP") };
    let st = st.clone();
    st.lock().unwrap().append_lies = Some(1);
    r.file();
    assert_eq!(r.states(), [TransferState::Filed { id: "2".into() }]);
    let mut held = st.lock().unwrap();
    let msgs: Vec<(u32, bool)> = held.mailbox("Work").unwrap().msgs.iter().map(|m| (m.uid, m.flags.is_empty())).collect();
    assert_eq!(msgs, [(1, true), (2, true)], "neither marked nor deleted");
    drop(held);
    r.end();
}

#[test]
fn an_item_id_naming_another_message_is_not_ours() {
    let to = Peer::new(Kind::Ews, "a2");
    to.deliver(&Store::memory(), "Work", &mail("other", "other"), false);
    let mut r = Rig::new("lies", to, &[mail("one", "one")]);
    let Server::Ews(s) = &r.to.server else { panic!("EWS") };
    let data = s.data.clone();
    let other = data.lock().unwrap().items[0].id.clone();
    data.lock().unwrap().between.create_lies = Some(other.clone());
    r.file();
    let ours = data.lock().unwrap().items.iter().find(|i| i.id != other).unwrap().id.clone();
    assert_eq!(r.states(), [TransferState::Filed { id: ours }]);
    assert_eq!(r.there().len(), 2);
    r.end();
}

/// Two messages with one Message-ID (a list's copy and a direct one): each filed once.
#[test]
fn two_messages_with_one_message_id_are_each_filed_once() {
    for kind in ALL {
        let mut r = Rig::new("twins", Peer::new(kind, "a2"), &[mail("one", "same"), mail("two", "same")]);
        r.to.cut_after_deposit();
        r.file_all();
        assert!(r.all_filed(), "{kind:?}: {:?}", r.states());
        assert_eq!(subjects(&r.there()), ["one", "two"], "{kind:?}");
        r.end();
    }
}

/// Without a Message-ID: found by its content on IMAP; elsewhere, an answer lost leaves the
/// original, and never files another.
#[test]
fn a_message_without_an_id_is_never_filed_twice() {
    for kind in SERVERS {
        let raw = b"From: Zoe Park <zoe@studio.example>\r\nTo: me@studio.example\r\nSubject: bare\r\n\r\nHello.\r\n".to_vec();
        let mut r = Rig::new("bare", Peer::new(kind, "a2"), &[raw]);
        r.to.cut_after_deposit();
        r.file_all();
        if kind == Kind::Imap {
            assert!(r.all_filed(), "{:?}", r.states());
        } else {
            assert_eq!(r.states(), [kept(TRANSFER_UNCONFIRMED)], "{kind:?}");
        }
        assert_eq!(r.there().len(), 1, "{kind:?}");
        r.end();
    }
}

/// Full after the first: the lot stops there, once, and says so.
#[test]
fn a_full_mailbox_stops_the_lot_once() {
    for kind in SERVERS {
        let mut r = Rig::new("full", Peer::new(kind, "a2"), &[mail("one", "one"), mail("two", "two"), mail("three", "three")]);
        r.to.full_after(1);
        let said = r.file();
        assert!(
            matches!(&said, transfer::Event::Filed { filed, kept, more: false, halt: Some(Halt::Refuse { why }), .. } if filed.len() == 1 && kept.len() == 2 && why == TRANSFER_QUOTA),
            "{kind:?}: {said:?}"
        );
        assert_eq!(r.states()[1..], [kept(TRANSFER_QUOTA), kept(TRANSFER_QUOTA)], "{kind:?}");
        assert_eq!(r.there().len(), 1, "{kind:?}");
        if let Server::Imap(st, _) = &r.to.server {
            assert_eq!(st.lock().unwrap().appends, 2, "not asked for each of the rest");
        }
        r.end();
    }
}

/// What Graph can't carry whole stays, and the rest goes on.
#[test]
fn graph_refuses_over_3_mb_and_signed_mail() {
    let line = "QUJD".repeat(18) + "\r\n";
    let big = format!(
        "From: zoe@studio.example\r\nMessage-ID: <big@studio.example>\r\nSubject: big\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n\
         --b\r\nContent-Type: text/plain\r\n\r\nSee.\r\n--b\r\nContent-Type: application/pdf; name=\"a.pdf\"\r\nContent-Disposition: attachment; filename=\"a.pdf\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{}--b--\r\n",
        line.repeat(60_000)
    );
    let signed = "From: zoe@studio.example\r\nMessage-ID: <signed@studio.example>\r\nSubject: signed\r\nMIME-Version: 1.0\r\n\
                  Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; micalg=sha-256; boundary=s\r\n\r\n\
                  --s\r\nContent-Type: text/plain\r\n\r\nHello.\r\n--s\r\nContent-Type: application/pkcs7-signature; name=\"smime.p7s\"\r\n\
                  Content-Transfer-Encoding: base64\r\n\r\nMIIB\r\n--s--\r\n";
    let mut r = Rig::new("refuses", Peer::new(Kind::Graph, "a2"), &[big.into_bytes(), signed.into(), mail("one", "one")]);
    r.file_all();
    assert_eq!(r.states()[..2], [kept(TRANSFER_GRAPH_TOO_BIG), kept(TRANSFER_GRAPH_PROTECTED)]);
    assert_eq!(subjects(&r.there()), ["one"], "never as a draft");
    r.end();
}

/// The account's server is another one since the user asked, or the account is gone: nothing is
/// filed anywhere.
#[test]
fn a_changed_target_server_files_nothing() {
    let mut r = Rig::new("changed", Peer::new(Kind::Imap, "a2"), &[mail("one", "one"), mail("two", "two")]);
    r.store.update_transfer_lot("a1", 1, |l| l.target_server = "imap mail.example.org:993 me".into()).unwrap();
    let said = r.file();
    assert!(
        matches!(&said, transfer::Event::Filed { filed, kept, more: false, halt: Some(Halt::Refuse { why }), .. } if filed.is_empty() && kept.len() == 2 && why == TRANSFER_TARGET_CHANGED),
        "{said:?}"
    );
    assert!(r.there().is_empty());
    r.end();

    let mut r = Rig::new("gone", Peer::new(Kind::Local, "a2"), &[mail("one", "one")]);
    r.store.save_accounts(&[Peer::new(Kind::Local, "a1").account()]).unwrap();
    r.file();
    assert_eq!(r.states(), [kept(TRANSFER_TARGET_CHANGED)]);
    assert!(keys(&r.store, "a2", "Work").is_empty());
    r.end();
}

/// A server that keeps one message of each Message-ID: the one in the target folder is this one;
/// the one elsewhere isn't there, and the original stays.
#[test]
fn a_jmap_already_exists_in_the_target_folder_is_ours() {
    for (folder, state) in [("Work", None), ("Inbox", Some(kept(JMAP_ONE_PER_MESSAGE_ID)))] {
        let to = Peer::new(Kind::Jmap, "a2");
        to.deliver(&Store::memory(), folder, &mail("one", "one"), false);
        let Server::Jmap(s) = &to.server else { panic!("JMAP") };
        s.data.lock().unwrap().one_per_message_id = true;
        let mut r = Rig::new(folder, to, &[mail("one", "one")]);
        r.file();
        match state {
            Some(state) => assert_eq!(r.states(), [state], "{folder}"),
            None => assert!(r.all_filed(), "{folder}: {:?}", r.states()),
        }
        assert_eq!(r.there().len(), usize::from(folder == "Work"));
        r.end();
    }
}

/// An account that isn't connected: nothing changes.
#[test]
fn an_offline_target_waits() {
    let mut r = Rig::new("offline", Peer::new(Kind::Imap, "a2"), &[mail("one", "one")]);
    r.pool.submit(Job::WorkOffline { on: true });
    let said = r.file();
    assert!(matches!(&said, transfer::Event::Filed { halt: Some(Halt::Wait { .. }), .. }), "{said:?}");
    assert_eq!(r.states(), [TransferState::Staged]);
    r.end();
}
