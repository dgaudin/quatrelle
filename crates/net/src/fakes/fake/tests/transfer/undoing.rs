// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Ctrl+Z after mail moved or copied between accounts, the session and the network layer playing
//! together: a move goes back where it was, a copy to the target's Deleted Items, whatever the
//! two servers are, and nothing that changed since is touched.

use super::session::Played;
use super::*;

/// The folder deleted mail goes to, for those servers that aren't made with one.
fn with_trash(p: Peer) -> Peer {
    match &p.server {
        Server::Imap(st, _) => {
            let trash = Mailbox { name: "Trash".into(), attr: "\\Trash", validity: 900, uid_next: 1, msgs: Vec::new(), expunged: Vec::new() };
            st.lock().unwrap().boxes.push(trash);
        }
        Server::Jmap(s) => drop(s.data.lock().unwrap().mailbox("Trash", None, Some("trash"))),
        _ => {}
    }
    p
}

fn trash(p: &Peer) -> &'static str {
    if matches!(p.kind, Kind::Ews | Kind::Graph) { "Deleted Items" } else { "Trash" }
}

/// Whether the copies made are known, and nothing of the gesture is left to do.
fn settled(p: &mut Played, store: &Store, n: usize) {
    p.until("all of it there", |p, _| {
        ["a1", "a2"].iter().all(|a| store.transfer_lots(a).unwrap().0.is_empty())
            && p.session.notices.iter().any(|x| x.text.starts_with(&format!("{n} messages ")))
    });
}

fn undo(p: &mut Played) {
    p.session.notices.clear();
    p.session.run("edit.undo", &serde_json::json!({})).unwrap();
}

/// Moved from one to the other, and undone: the messages are where they were, once, as they were,
/// and none is left in the target.
fn there_and_back(from: Kind, to: Kind) {
    let what = format!("{from:?} to {to:?}");
    let store = store(&format!("undo-move-{from:?}-{to:?}"));
    let (from, to) = (Peer::new(from, "a1"), Peer::new(to, "a2"));
    from.deliver(&store, "INBOX", &mail("one", "one"), true);
    from.deliver(&store, "INBOX", &mail("two", "two"), false);
    // The same message there before: never the one taken.
    to.deliver(&store, "Work", &mail("one", "one"), false);
    let before = from.held(&store, "INBOX");
    let mut p = Played::open(&store, &[&from, &to]);
    p.send_all("a1", "mail.move");
    settled(&mut p, &store, 2);
    eventually(&format!("{what}: moved"), || from.held(&store, "INBOX").is_empty());
    assert_eq!(to.held(&store, "Work").len(), 3, "{what}");
    undo(&mut p);
    settled(&mut p, &store, 2);
    p.until(&format!("{what}: out of the target"), |_, _| to.held(&store, "Work").len() == 1);
    let after = from.held(&store, "INBOX");
    assert_eq!(subjects(&after), ["one", "two"], "{what}: {:?}", p.session.notices);
    for m in &before {
        let id = quatrelle_mime::parse(&m.raw).unwrap().subject;
        let back = after.iter().find(|b| quatrelle_mime::parse(&b.raw).unwrap().subject == id).unwrap();
        assert_eq!((back.seen, back.received), (m.seen, m.received), "{what}: {id}");
    }
    assert!(p.session.undo.is_empty(), "{what}");
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Copied, and undone: the originals never moved, the copies are in the target's Deleted Items
/// (gone, in an account on this computer that has none).
fn copied_and_undone(to: Kind) {
    let store = store(&format!("undo-copy-{to:?}"));
    let (from, to) = (Peer::new(Kind::Imap, "a1"), with_trash(Peer::new(to, "a2")));
    from.deliver(&store, "INBOX", &mail("one", "one"), true);
    to.deliver(&store, "Work", &mail("one", "one"), false);
    let mut p = Played::open(&store, &[&from, &to]);
    p.send_all("a1", "mail.copy");
    settled(&mut p, &store, 1);
    assert_eq!(to.held(&store, "Work").len(), 2, "{:?}", to.kind);
    undo(&mut p);
    p.until(&format!("{:?}: its copy gone", to.kind), |_, _| to.held(&store, "Work").len() == 1);
    if to.kind != Kind::Local {
        assert_eq!(to.held(&store, trash(&to)).len(), 1, "{:?}", to.kind);
    }
    assert_eq!(from.held(&store, "INBOX").len(), 1);
    assert!(p.session.notices.iter().all(|n| !n.error), "{:?}: {:?}", to.kind, p.session.notices);
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Deleted, and undone as soon as it can be: back in the folder it was in, on the server too, whatever
/// the server is, and nothing left in Deleted Items.
#[test]
fn a_message_deleted_and_undone_is_back_where_it_was() {
    for kind in SERVERS {
        let store = store(&format!("undo-delete-{kind:?}"));
        let at = with_trash(Peer::new(kind, "a1"));
        at.deliver(&store, "INBOX", &mail("one", "one"), true);
        at.deliver(&store, "INBOX", &mail("two", "two"), false);
        let mut p = Played::open(&store, &[&at]);
        p.session.run("folder.open", &serde_json::json!({"account": "a1", "folder": "INBOX"})).unwrap();
        let one = p.session.list.iter().find(|m| m.subject == "one").expect("listed").key.to_id();
        p.session.run("mail.delete", &serde_json::json!({"keys": [one]})).unwrap();
        p.until(&format!("{kind:?}: undone"), |p, _| p.session.run("edit.undo", &serde_json::json!({})).is_ok());
        p.until(&format!("{kind:?}: back"), |p, _| {
            subjects(&at.held(&store, "INBOX")) == ["one", "two"]
                && at.held(&store, trash(&at)).is_empty()
                && p.session.list.iter().filter(|m| m.subject == "one").count() == 1
        });
        assert!(p.session.undo.is_empty() && p.session.notices.iter().all(|n| !n.error), "{kind:?}: {:?}", p.session.notices);
        drop(p);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

#[test]
fn a_move_from_imap_undone_is_back_where_it_was() {
    for to in ALL {
        there_and_back(Kind::Imap, to);
    }
}

#[test]
fn a_move_to_imap_undone_is_back_where_it_was() {
    for from in [Kind::Jmap, Kind::Ews, Kind::Graph, Kind::Local] {
        there_and_back(from, Kind::Imap);
    }
}

#[test]
fn a_copy_undone_is_in_the_targets_deleted_items() {
    for to in ALL {
        copied_and_undone(to);
    }
}

/// Moved on by another client meanwhile: it stays there, nothing comes back, and it's said.
#[test]
fn one_moved_on_since_is_left_where_it_is() {
    let store = store("undo-moved-on");
    let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(Kind::Imap, "a2"));
    from.deliver(&store, "INBOX", &mail("one", "one"), true);
    let mut p = Played::open(&store, &[&from, &to]);
    p.send_all("a1", "mail.move");
    settled(&mut p, &store, 1);
    eventually("moved", || from.held(&store, "INBOX").is_empty());
    let Server::Imap(st, _) = &to.server else { panic!("IMAP") };
    {
        let mut st = st.lock().unwrap();
        let m = st.mailbox("Work").unwrap().msgs.remove(0);
        st.mailbox("Work").unwrap().expunged.push((m.uid, 1_000));
        st.modseq = 1_000;
        st.add_raw("Archive", m.raw);
    }
    undo(&mut p);
    p.until("it's said", |p, _| p.session.notices.iter().any(|n| n.error && n.text.contains("weren't taken back")));
    assert!(from.held(&store, "INBOX").is_empty() && to.held(&store, "Archive").len() == 1);
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Mail older than what the target's lists keep here: found all the same, by its id.
#[test]
fn one_older_than_the_mail_kept_here_goes_back_too() {
    for kind in SERVERS {
        let store = store(&format!("undo-old-{kind:?}"));
        let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(kind, "a2"));
        from.deliver(&store, "INBOX", &mail("one", "one"), true);
        for n in 0..4 {
            let raw = mail(&format!("newer {n}"), &format!("newer{n}"));
            to.deliver(&store, "Work", &raw, true);
        }
        let mut p = Played::open_within(&store, &[&from, &to], 2);
        p.send_all("a1", "mail.move");
        settled(&mut p, &store, 1);
        eventually("moved", || from.held(&store, "INBOX").is_empty());
        for n in 4..8 {
            to.deliver(&store, "Work", &mail(&format!("newer {n}"), &format!("newer{n}")), true);
        }
        undo(&mut p);
        p.until(&format!("{kind:?}: back"), |_, _| from.held(&store, "INBOX").len() == 1 && to.held(&store, "Work").len() == 8);
        drop(p);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// Copied into an account on this computer that has no Deleted Items, and its original deleted from
/// another device since, which the list here doesn't know yet: the copy is the only one left, and
/// stays.
#[test]
fn the_last_copy_of_a_message_deleted_elsewhere_stays() {
    for kind in SERVERS {
        let store = store(&format!("undo-last-copy-{kind:?}"));
        let (from, to) = (Peer::new(kind, "a1"), Peer::new(Kind::Local, "a2"));
        from.deliver(&store, "INBOX", &mail("one", "one"), true);
        let mut p = Played::open(&store, &[&from, &to]);
        p.send_all("a1", "mail.copy");
        settled(&mut p, &store, 1);
        match &from.server {
            Server::Imap(st, _) => {
                let mut st = st.lock().unwrap();
                let m = st.mailbox("INBOX").unwrap().msgs.remove(0);
                st.mailbox("INBOX").unwrap().expunged.push((m.uid, 1_000));
                st.modseq = 1_000;
            }
            Server::Jmap(s) => s.data.lock().unwrap().emails.clear(),
            Server::Ews(s) => s.data.lock().unwrap().items.clear(),
            Server::Graph(s) => s.data.lock().unwrap().messages.clear(),
            Server::Local => {}
        }
        assert!(from.held(&store, "INBOX").is_empty(), "{kind:?}: deleted elsewhere");
        undo(&mut p);
        p.until(&format!("{kind:?}: said"), |p, _| p.session.notices.iter().any(|n| n.error && n.text.contains("weren't taken back")));
        assert_eq!(to.held(&store, "Work").len(), 1, "{kind:?}: the only copy left was deleted");
        drop(p);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// The folder the messages went to deleted since: nothing of them is left there to take back, which
/// is said once, and Undo goes on to what was done before.
#[test]
fn a_target_folder_deleted_since_leaves_nothing_to_undo() {
    for kind in SERVERS {
        let store = store(&format!("undo-folder-gone-{kind:?}"));
        let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(kind, "a2"));
        from.deliver(&store, "INBOX", &mail("one", "one"), true);
        let mut p = Played::open(&store, &[&from, &to]);
        p.send_all("a1", "mail.move");
        settled(&mut p, &store, 1);
        match &to.server {
            Server::Imap(st, _) => st.lock().unwrap().boxes.retain(|b| b.name != "Work"),
            Server::Jmap(s) => {
                let mut d = s.data.lock().unwrap();
                d.mailboxes.retain(|m| m.name != "Work");
                d.emails.clear();
            }
            Server::Ews(s) => {
                let mut d = s.data.lock().unwrap();
                d.folders.retain(|f| f.name != "Work");
                d.items.clear();
            }
            Server::Graph(s) => {
                let mut d = s.data.lock().unwrap();
                d.folders.retain(|f| f.name != "Work");
                d.messages.clear();
            }
            Server::Local => {}
        }
        undo(&mut p);
        p.until(&format!("{kind:?}: said"), |p, _| p.session.notices.iter().any(|n| n.error && n.text.contains("weren't taken back")));
        let changed = p.session.notices.iter().any(|n| n.text.ends_with(transfer::TRANSFER_UNDO_CHANGED));
        assert!(changed, "{kind:?}: {:?}", p.session.notices);
        assert!(p.session.undo.is_empty(), "{kind:?}: offered again");
        drop(p);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
