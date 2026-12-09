// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed on Gmail (issue #392): its copy is given the message's labels
//! (`X-GM-LABELS`) before the message goes to Trash, which takes it off them all; labels that
//! can't be given keep the message. No folder seen as Trash, nothing is changed.

use super::*;

/// A Gmail server whose `Invoice` is in the Inbox and under the labels `Clients` and `Factures`.
fn labelled() -> Arc<Mutex<State>> {
    let st = server();
    {
        let mut s = st.lock().unwrap();
        s.gmail();
        for (name, validity) in [("Clients", 700), ("Factures", 800)] {
            s.boxes.push(Mailbox { name: name.into(), attr: "", validity, uid_next: 1, msgs: Vec::new(), expunged: Vec::new() });
        }
        let raw = s.mailbox("INBOX").unwrap().msgs[0].raw.clone();
        s.add_raw("Clients", raw.clone());
        s.add_raw("Factures", raw);
    }
    st
}

/// Whether the folder of label `name` lists the copy (subject `Paid`).
fn listed_under(st: &Arc<Mutex<State>>, name: &str) -> bool {
    held_in(st, name).iter().any(|(_, s, _)| s == "Paid")
}

/// The copy is under the message's labels as the message was, then the message goes.
#[test]
fn gmail_the_copy_is_given_the_messages_labels() {
    let st = labelled();
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-gmail-labels"), &inbox(1), "Paid", Some("[Gmail]/Trash"), 0).unwrap().unwrap();
    assert_eq!((r.to, r.kept), (inbox(3), None));
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())]);
    for label in ["Clients", "Factures"] {
        assert!(listed_under(&st, label), "{label}: {:?}", held_in(&st, label));
    }
}

/// Labels the server refuses, or says it gave and didn't: the message stays beside its copy,
/// and it's said.
#[test]
fn gmail_labels_not_given_keep_the_message() {
    for refuse in [true, false] {
        let st = labelled();
        if refuse {
            st.lock().unwrap().refuse_command("UID STORE 3 +X-GM-LABELS", "[CANNOT] no", 1);
        } else {
            st.lock().unwrap().ignore_command("UID STORE 3 +X-GM-LABELS", 1);
        }
        let mut c = login(&st);
        let r = imap_set_subject(&mut c, &store("subject-gmail-labels-refused"), &inbox(1), "Paid", Some("[Gmail]/Trash"), 0).unwrap().unwrap();
        assert_eq!(r.to, inbox(3));
        assert!(r.kept.as_deref().is_some_and(|k| k.contains("labels")), "refused: {refuse}: {:?}", r.kept);
        assert_eq!(subjects(&st), [(1, "Invoice".to_string()), (2, "Other".to_string()), (3, "Paid".to_string())], "refused: {refuse}");
        assert!(!is_marked(&st, 1), "refused: {refuse}: {:?}", held(&st));
    }
}

/// A label that can't be sent back as it was read (not plain text): refused before anything is
/// put, nothing changed.
#[test]
fn gmail_a_label_that_cant_be_given_changes_nothing() {
    let st = labelled();
    st.lock().unwrap().boxes.push(Mailbox { name: "Caf\u{e9}".into(), attr: "", validity: 900, uid_next: 1, msgs: Vec::new(), expunged: Vec::new() });
    let raw = st.lock().unwrap().mailbox("INBOX").unwrap().msgs[0].raw.clone();
    st.lock().unwrap().add_raw("Caf\u{e9}", raw);
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-gmail-label-unsent"), &inbox(1), "Paid", Some("[Gmail]/Trash"), 0);
    assert!(matches!(&r, Err(NetError::No(m)) if m.contains("labels")), "{r:?}");
    assert_eq!(subjects(&st), untouched());
    assert!(!st.lock().unwrap().log.iter().any(|l| l.contains("APPEND")), "nothing put");
}

/// Found in the review: Gmail's Trash hidden from IMAP (its settings), no folder is Trash, and
/// the delete after the copy only took the message off the Inbox: it stayed in All Mail and
/// under its other labels beside its copy, and nothing said so. Refused before anything is put.
#[test]
fn gmail_without_a_trash_folder_changes_nothing() {
    let st = labelled();
    st.lock().unwrap().boxes.retain(|b| b.name != "[Gmail]/Trash");
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-gmail-no-trash"), &inbox(1), "Paid", None, 0);
    assert!(matches!(&r, Err(NetError::No(m)) if m.contains("Trash")), "{r:?}");
    assert_eq!(subjects(&st), untouched());
    for label in ["Clients", "Factures"] {
        assert!(!listed_under(&st, label), "{label}: {:?}", held_in(&st, label));
    }
    assert!(!st.lock().unwrap().log.iter().any(|l| l.contains("APPEND")), "nothing put");
}
