// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is who: nothing one person wrote goes in another's name, whichever moment another signs in at, and
//! nothing of anyone stays on the disk once they signed out.

use super::*;

/// Karim signs in while messages of Ana's wait: none of them goes, in his name or in hers; her copy goes,
/// and it is said how many were lost with it.
#[test]
fn what_one_wrote_never_goes_in_anothers_name() {
    let mut w = Whole::begun("other", true);
    w.open("s0");
    w.offline(true);
    w.say("s0", "Mine alone");
    w.say("s1", "Mine too");
    w.settle();
    assert_eq!((w.copies().len(), w.s.webex_unsent()), (1, 2));
    let hers = w.copies();
    w.browser = everyone().remove(2);
    w.run("webex.signIn", json!({}));
    w.during(700);
    assert_eq!((w.posts(), w.posted_by("ana").len(), w.posted_by("karim").len()), (0, 0, 0));
    assert_eq!(w.s.prefs.webex_chat.me.address, "karim@fabrikam.example");
    assert!(w.s.notices.iter().any(|n| n.text.contains("2 messages ana@studio.example hadn't sent yet are deleted")), "{:?}", w.s.notices.last());
    let now = w.copies();
    assert!(now.len() == 1 && now != hers, "his alone: {now:?}");
    // What he writes is his.
    w.open("s0");
    w.say("s0", "From me");
    w.during(10);
    assert_eq!((w.posted_by("karim"), w.posted_by("ana").len()), (vec!["From me".to_string()], 0));
}

/// The same between the moment his sign-in is kept and the one the engine hears of it, and after a crash
/// between the two: the token is his already, and nothing of hers goes with it nor is read with it.
#[test]
fn a_token_of_someone_elses_serves_nobody_else() {
    let mut w = Whole::begun("between", true);
    w.open("s0");
    w.offline(true);
    w.say("s0", "Mine alone");
    w.settle();
    let karim = everyone().remove(2);
    w.fake(|c| c.me = karim);
    locked(&w.access).signed_in("r3").unwrap();
    w.offline(false);
    let before = w.calls().len();
    w.during(300);
    assert_eq!(w.calls().len(), before, "nothing at all is asked");
    assert_eq!(w.s.webex_chats.status, Status::SignInAgain);
    // Ended there: at the next start nobody knows whose the token is, until Webex says.
    let mut w = w.restarted();
    w.access = {
        let kept = signed_in(&w.server);
        locked(&kept).token_url = format!("{}/access_token", w.server.base);
        kept
    };
    w.during(300);
    assert_eq!((w.posts(), w.s.webex_unsent(), w.s.webex_chats.status.clone()), (0, 1, Status::SignInAgain));
    let asked: Vec<String> = w.calls().split_off(before).into_iter().filter(|c| !c.ends_with("access_token")).collect();
    assert_eq!(asked, ["GET /v1/people/me"]);
    // She signs in again: it goes, in her name.
    w.run("webex.signIn", json!({}));
    w.during(30);
    assert_eq!((w.posted_by("ana"), w.posted_by("karim").len()), (vec!["Mine alone".to_string()], 0));
}

/// Every file under `dir`, whole.
fn everything(dir: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.is_dir() {
            everything(&path, out);
        } else if let Ok(bytes) = std::fs::read(&path) {
            out.push((path.to_string_lossy().into_owned(), bytes));
        }
    }
}

/// Signed out: no copy, no name, no message is left on the disk, and nothing goes any more; switched off with
/// its copy kept, it stays, says how many wait, and goes on later without a new sign-in.
#[test]
fn signed_out_nothing_stays() {
    let mut w = Whole::begun("out", true);
    w.open("s0");
    w.offline(true);
    w.say("s0", "Never to go");
    w.settle();
    w.run("webex.chat", json!({"on": false}));
    w.settle();
    assert_eq!((w.copies().len(), w.s.webex_unsent(), w.worker.is_none()), (1, 1, true));
    w.during(600);
    assert_eq!(w.posts(), 0, "switched off, nothing goes");
    w.run("webex.signOut", json!({}));
    w.during(60);
    assert_eq!((w.copies(), w.s.webex_unsent(), w.s.webex_chats.rows.len()), (vec![], 0, 0));
    let mut kept = Vec::new();
    everything(w.store.root().parent().unwrap(), &mut kept);
    let id = me().id;
    for word in ["Never to go", "Space s0", "Here is the plan", "ana@studio.example", id.as_str()] {
        let found: Vec<&String> = kept.iter().filter(|(_, b)| b.windows(word.len()).any(|x| x == word.as_bytes())).map(|(p, _)| p).collect();
        assert_eq!(found, [""; 0], "{word}");
    }
    let prefs = serde_json::to_string(&w.s.prefs).unwrap();
    assert!(!prefs.contains("ana@studio.example") && !prefs.contains(&id), "{prefs}");
    assert_eq!(w.posts(), 0);
}

/// Switched off and on again: the same copy, what waited goes, no new sign-in.
#[test]
fn switched_on_again_it_goes_on() {
    let mut w = Whole::begun("again", true);
    w.open("s0");
    w.offline(true);
    w.say("s0", "Later");
    w.settle();
    w.run("webex.chat", json!({"on": false}));
    w.during(60);
    w.run("webex.chat", json!({"on": true}));
    w.during(60);
    assert_eq!((w.posted_by("ana"), w.s.webex_unsent(), w.s.webex_chats.rows.len()), (vec!["Later".to_string()], 0, 3));
}
