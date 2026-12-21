// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message to be encrypted whose account has nothing to encrypt its draft with
//! (upstream GHSA-8cfv-w723-3rmf): its draft is never handed out as it is, to be saved on the
//! server in plain text.

use super::*;

/// The drafts handed to the network since the last look, as it is or to be encrypted.
fn drafts_out(s: &mut Session) -> Vec<Job> {
    s.take_jobs()
        .into_iter()
        .filter(|j| matches!(j, Job::SaveDraft { .. } | Job::KeepDraft { .. } | Job::SealDraft { .. } | Job::Pgp { .. }))
        .collect()
}

/// A message to ann being written on `s`'s server account, to be encrypted (as a reply from
/// another account, or a draft kept encrypted opened again, can be with no certificate here).
fn write_encrypted(s: &mut Session) {
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@example.org", "subject": "Figures", "body": "The figures, as agreed"})).unwrap();
    s.compose.as_mut().unwrap().encrypt = true;
    s.take_jobs();
}

/// Save draft, the save every few minutes, Close, a reply set aside and Quatrelle closing: none
/// hands the draft out as it is. Each says why and leaves the message open, nothing on the server
/// deleted; turned off, its encryption no longer holds the draft back.
#[test]
fn a_draft_to_be_encrypted_with_nothing_to_encrypt_it_is_never_saved_as_it_is() {
    let (mut s, _id) = server_session("sealed-no-key");
    write_encrypted(&mut s);
    // Save draft: refused, said why.
    let e = s.run("compose.saveDraft", &json!({})).unwrap_err().to_string();
    assert!(e.contains("no certificate or OpenPGP key"), "{e}");
    assert!(drafts_out(&mut s).is_empty(), "nothing handed out");
    assert!(s.compose.as_ref().is_some_and(|c| c.saved_id.is_empty()), "not taken for saved");
    // On its own: neither, said once.
    s.tick();
    later(&mut s, 180);
    later(&mut s, 180);
    assert!(drafts_out(&mut s).is_empty(), "nothing saved on its own");
    assert_eq!(failure_notices(&s), 1, "said once: {:?}", said(&s));
    // Close: refused, the message stays open.
    assert!(s.run("compose.close", &json!({})).is_err());
    assert!(s.compose.is_some(), "still open");
    assert!(drafts_out(&mut s).is_empty());
    // As Quatrelle closes: not kept as it is either.
    assert_eq!(s.keep_drafts(), 0);
    assert!(drafts_out(&mut s).is_empty(), "nothing kept to be filed at the next connection");
    // Encryption turned off: saved as any draft.
    s.compose.as_mut().unwrap().encrypt = false;
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(matches!(drafts_out(&mut s).as_slice(), [Job::SaveDraft { .. }]));
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

/// A reply written in the reading pane, to be encrypted, set aside for another message: it isn't
/// filed as it is; it goes to a window of its own, said, and nothing is lost.
#[test]
fn a_reply_to_be_encrypted_set_aside_goes_to_a_window_of_its_own() {
    let (mut s, _id) = server_session("sealed-aside");
    write_encrypted(&mut s);
    if let Some(c) = s.compose.as_mut() {
        c.window = false;
    }
    s.set_compose_aside(None);
    assert!(drafts_out(&mut s).is_empty(), "nothing handed out");
    assert!(s.set_aside.is_empty());
    assert!(s.composes.iter().any(|c| c.window && c.encrypt && c.body.contains("The figures")), "in a window, still to be encrypted");
    assert!(said(&s).iter().any(|n| n.contains("no certificate or OpenPGP key")), "{:?}", said(&s));
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

/// A draft whose encryption failed on its way (a smart card taken out, a key gone from the
/// keychain) comes back as one the server couldn't keep: the message closed meanwhile opens
/// again, still to be encrypted.
#[test]
fn a_draft_whose_encryption_failed_opens_again_to_be_encrypted() {
    let (mut s, id) = server_session("sealed-returned");
    let raw = b"From: zoe@example.org\r\nTo: ann@example.org\r\nSubject: Figures\r\nMessage-ID: <f1@example.org>\r\n\r\nThe figures\r\n".to_vec();
    let error = format!("{}: the card was taken out", quatrelle_model::job::DRAFT_NOT_ENCRYPTED);
    s.apply(Event::DraftReturned { account: id.clone(), raw, error, encrypt: true });
    let c = s.composes.iter().find(|c| c.body.contains("The figures")).expect("open again");
    assert!(c.encrypt && !c.encrypt_auto, "still to be encrypted");
    assert_eq!(s.drafts_returned, 1, "counted, for a close under way to stop");
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}
