// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message with big files saved on its own (#327) — never sent again behind its
//! save still on its way.

use super::*;

/// Twenty megabytes of files, as a message the owner writes may carry.
const BIG: usize = 20_000_000;

/// A message to ann on `s`'s server account, with [`BIG`] attached, saved on its own from now.
fn write_big(s: &mut Session) {
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@example.org", "subject": "Film", "body": "One"})).unwrap();
    s.compose.as_mut().unwrap().attachments.push(quatrelle_mime::OutAttachment {
        name: "film.mov".into(),
        mime: "video/quicktime".into(),
        data: vec![7; BIG],
        content_id: String::new(),
    });
    s.tick();
}

/// The saves handed on since the last frame, as the window hands the jobs on at each.
fn saves(s: &mut Session) -> usize {
    s.take_jobs().iter().filter(|j| matches!(j, Job::SaveDraft { .. })).count()
}

/// Saved on its own, then changed: while that save is on its way (nothing said back yet, the
/// window having handed the job on), the next look doesn't send the 20 MB again behind it; once
/// Drafts is read again, or a while has passed with no word, it does.
#[test]
fn a_big_message_is_not_sent_again_while_its_save_is_on_its_way() {
    let (mut s, id) = server_session("autosave-on-its-way");
    write_big(&mut s);
    later(&mut s, 180);
    assert_eq!(saves(&mut s), 1, "saved after three minutes");
    s.run("compose.update", &json!({"body": "One two"})).unwrap();
    later(&mut s, 180);
    assert_eq!(saves(&mut s), 0, "not sent again behind the save still on its way");
    // Drafts read again, the new copy in it: the next look saves what changed.
    s.apply(Event::FolderSynced { account: id.clone(), folder: "Drafts".into(), change: Box::new(quatrelle_model::ListChange::default()) });
    later(&mut s, 180);
    assert_eq!(saves(&mut s), 1, "saved once the first was back");
    // No word at all (a server that never lists it): saved again after a while all the same.
    s.run("compose.update", &json!({"body": "One two three"})).unwrap();
    later(&mut s, 180);
    later(&mut s, 180);
    assert_eq!(saves(&mut s), 0, "still on its way");
    later(&mut s, 600);
    assert_eq!(saves(&mut s), 1, "not held for ever");
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

/// With a lane for it, as the window has: at its time, the message's copy isn't built on the
/// window's thread (a 20 MB message took that thread a frame and more); the work handed out
/// builds it elsewhere, and the next frame files it. A copy built for a message sent meanwhile
/// isn't filed.
#[test]
fn a_message_saved_on_its_own_is_built_off_the_windows_thread() {
    let (mut s, _) = server_session("autosave-lane");
    s.defer_draft_building(true);
    write_big(&mut s);
    later(&mut s, 180);
    assert_eq!(saves(&mut s), 0, "nothing built on the window's thread");
    let work = s.take_draft_work().expect("handed to the lane");
    assert!(s.take_draft_work().is_none(), "handed once");
    std::thread::spawn(move || work.run()).join().unwrap();
    later(&mut s, 1);
    let jobs = s.take_jobs();
    let c = s.compose.as_ref().unwrap();
    assert!(
        matches!(jobs.as_slice(), [Job::SaveDraft { raw, .. }] if raw.len() > BIG && String::from_utf8_lossy(raw).contains(&format!("Message-ID: <{}>", c.saved_id))),
        "filed: {}",
        jobs.len()
    );
    assert_eq!(c.saved_at, Some(NOW + 181), "said saved once filed");
    // Changed, its copy built, but sent before that copy was filed: not filed.
    s.apply(Event::FolderChanged { account: c.account.clone(), folder: "Drafts".into() });
    s.run("compose.update", &json!({"body": "One two"})).unwrap();
    later(&mut s, 180);
    let work = s.take_draft_work().expect("handed to the lane");
    work.run();
    s.run("compose.send", &json!({})).unwrap();
    s.take_jobs();
    later(&mut s, 1);
    assert_eq!(saves(&mut s), 0, "a message sent isn't saved after");
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

/// The draft a save on its own handed on, back unkept (the browser offline has nowhere to keep
/// it): the message, still being written, doesn't say a time of saving nothing vouches for, its
/// next look saves it again, and the failure is said once for two looks; the time of the save
/// before, kept, is said again after one comes back unkept.
#[test]
fn a_draft_saved_on_its_own_back_unkept_is_not_said_saved() {
    let (mut s, id) = server_session("autosave-returned");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@example.org", "subject": "Plans", "body": "One"})).unwrap();
    s.tick();
    let windows = s.all_composes().count();
    let back = |s: &mut Session| {
        let jobs = s.take_jobs();
        let Some(Job::SaveDraft { raw, .. }) = jobs.into_iter().find(|j| matches!(j, Job::SaveDraft { .. })) else { panic!("no save") };
        s.apply(Event::DraftReturned { account: id.clone(), raw, error: "the account is offline".into(), encrypt: false });
    };
    later(&mut s, 180);
    back(&mut s);
    assert_eq!(s.compose.as_ref().unwrap().saved_at, None, "not said saved");
    assert_eq!(s.all_composes().count(), windows, "no second copy opened");
    later(&mut s, 180);
    back(&mut s);
    assert_eq!(s.compose.as_ref().unwrap().saved_at, None);
    assert_eq!(s.notices.iter().filter(|n| n.error).count(), 1, "said once: {:?}", said(&s));
    // Back online: saved, and kept (Drafts read again).
    later(&mut s, 180);
    assert_eq!(saves(&mut s), 1, "saved again, unchanged");
    s.apply(Event::FolderSynced { account: id.clone(), folder: "Drafts".into(), change: Box::new(quatrelle_model::ListChange::default()) });
    let kept = s.compose.as_ref().unwrap().saved_at;
    assert_eq!(kept, Some(NOW + 540));
    // Offline again: the time of the copy kept stays said.
    s.run("compose.update", &json!({"body": "One two"})).unwrap();
    later(&mut s, 180);
    back(&mut s);
    assert_eq!(s.compose.as_ref().unwrap().saved_at, kept, "the copy kept before");
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}
