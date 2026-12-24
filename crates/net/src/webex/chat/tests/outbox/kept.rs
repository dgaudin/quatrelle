// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The outbox on the disk: what Quatrelle finds of it as it starts again, and whose it is.

use super::*;

fn keys(h: &Harness) -> Vec<String> {
    h.store.account_files(&account_name(&me()), "outbox").unwrap_or_default()
}

/// What waits goes after a restart, in its order, and leaves nothing behind.
#[test]
fn what_waits_goes_after_a_restart() {
    let mut h = ready();
    h.w.hear(Msg::Offline(true));
    for (local, words) in [("webex-1", "one"), ("webex-2", "two")] {
        h.send("s0", local, words);
    }
    assert_eq!(keys(&h).len(), 2);
    let mut h = h.again();
    assert_eq!(stand(&h.told()), [("webex-1".to_string(), OutState::Waiting), ("webex-2".to_string(), OutState::Waiting)]);
    h.on_time();
    h.during(10);
    assert_eq!((h.posted("s0"), keys(&h), stand(&h.told())), (vec!["one".to_string(), "two".to_string()], vec![], vec![]));
}

const DAY: u64 = 86_400;

fn old(local: &str, made: i64) -> (String, OutState) {
    not_sent(local, Unsent::Old { made }, None)
}

/// What waited a day or more doesn't go by itself as Quatrelle starts: a message, an edit, a deletion, the
/// first message of a conversation; it is said since when, and each goes once its writer says so.
#[test]
fn what_waited_a_day_asks_first() {
    for (age, asks) in [(DAY - 60, false), (DAY + 1, true), (30 * DAY, true)] {
        let mut h = ready();
        h.w.hear(Msg::Offline(true));
        let made = h.ms();
        h.send("s0", "webex-1", "one");
        h.job(Job::Edit { chat: space_id("s1"), local: "webex-2".into(), message: message_id("s1-2"), created: 1, text: text("Thanks") });
        h.job(Job::Delete { chat: space_id("s2"), local: "webex-3".into(), message: message_id("s2-2"), created: 1 });
        h.clock.advance(Duration::from_secs(age));
        h.on_time();
        let mut h = h.again();
        h.told();
        let changes = |h: &Harness| (h.posts(), h.count("PUT"), h.count("DELETE"));
        h.during(300);
        if asks {
            assert_eq!(changes(&h), (0, 0, 0), "{age}");
            // Said once: started again, it is as it was left.
            let mut h = h.again();
            assert_eq!(stand(&h.told()), ["webex-1", "webex-2", "webex-3"].map(|l| old(l, made)), "{age}");
            h.during(60);
            for local in ["webex-1", "webex-2", "webex-3"] {
                h.job(Job::Retry { local: local.into() });
            }
            h.during(60);
            assert_eq!((changes(&h), stand(&h.told())), ((1, 1, 1), vec![]), "{age}");
        } else {
            assert_eq!((changes(&h), stand(&h.told())), ((1, 1, 1), vec![]), "{age}");
        }
    }
}

/// Its writer said to send it again while Webex couldn't be asked, and Quatrelle ended: a day after it was
/// written, they are asked once more. It was looked for without end, "Sending", and nothing else went nor was
/// read. So is one left there by the version that did so; written since, or said to go, it goes, once.
#[test]
fn what_was_said_to_go_again_never_holds_the_rest_for_ever() {
    for (age, again, asks) in [(DAY + 1, true, true), (DAY + 1, false, true), (60, true, false), (60, false, false)] {
        let mut h = ready();
        h.w.hear(Msg::Offline(true));
        let made = h.ms();
        h.send("s0", "webex-1", "one");
        // As it was left: said to go again, never sent.
        let (account, key) = (account_name(&me()), "outbox/00000000000000000001.json");
        let mut r: Value = serde_json::from_slice(&h.store.account_file(&account, key).unwrap().unwrap()).unwrap();
        (r["state"], r["again"]) = (json!({"state": "sending"}), json!(again));
        h.store.write_account_files(&account, &[(key.into(), r.to_string().into_bytes())]).unwrap();
        h.clock.advance(Duration::from_secs(age));
        h.on_time();
        let mut h = h.again();
        h.send("s0", "webex-2", "two");
        h.during(300);
        let looks = h.count(&format!("GET /v1/messages?roomId={}", space_id("s0")));
        assert!(looks < 10, "{age} {again}: {looks}");
        if asks {
            assert_eq!((h.posted("s0"), stand(&h.told())), (vec!["two".to_string()], vec![old("webex-1", made)]), "{again}");
            h.job(Job::Retry { local: "webex-1".into() });
            h.during(60);
            assert_eq!((h.posts(), stand(&h.told())), (2, vec![]), "{again}");
        } else {
            assert_eq!((h.posted("s0"), h.posts(), stand(&h.told())), (vec!["one".to_string(), "two".to_string()], 2, vec![]), "{again}");
        }
    }
}

/// Something that has its turn again and again, Webex answering, without going any further (here its clock
/// stands still: a listing is never late enough to be believed) makes way for the rest, and is said.
#[test]
fn what_doesnt_move_on_makes_way_for_the_rest() {
    let mut h = ready().proving();
    h.fake(|c| c.cut = 1);
    h.send("s0", "webex-1", "one");
    let (now, asked) = (h.clock.unix(), std::sync::atomic::AtomicI64::new(0));
    h.fake(|c| c.dated = Some(Box::new(move || now + asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 2)));
    h.settle();
    h.send("s0", "webex-2", "two");
    h.during(3_600);
    assert_eq!((h.posted("s0"), stand(&h.told())), (vec!["two".to_string()], vec![not_sent("webex-1", Unsent::Unconfirmed, None)]));
}

/// Written a day before, or at a time that hasn't come, the first message of a conversation isn't sent
/// either; written since, it is looked for, and its writer asked when it isn't found.
#[test]
fn a_first_message_read_back_asks_first() {
    let days = 2 * DAY as i64 * 1_000;
    for (age, ahead, left) in [(2 * DAY, 0, None), (60, days, None), (60, 0, Some(Unsent::Unconfirmed))] {
        let mut h = ready();
        h.w.hear(Msg::Offline(true));
        let made = h.ms() + ahead;
        h.send("s0", "webex-1", "Hello");
        let (account, key) = (account_name(&me()), "outbox/00000000000000000001.json");
        let mut r: Value = serde_json::from_slice(&h.store.account_file(&account, key).unwrap().unwrap()).unwrap();
        (r["chat"], r["to"], r["made"]) = (json!(""), json!({"person": id("PEOPLE", "karim")}), json!(made));
        h.store.write_account_files(&account, &[(key.into(), r.to_string().into_bytes())]).unwrap();
        h.clock.advance(Duration::from_secs(age));
        let mut h = h.again();
        h.during(300);
        let left = left.map_or(old("webex-1", made), |why| not_sent("webex-1", why, None));
        assert_eq!((h.posts(), stand(&h.told())), (0, vec![left]), "{age} {ahead}");
        h.on_time();
        h.job(Job::Retry { local: "webex-1".into() });
        h.during(60);
        assert_eq!((h.posts(), stand(&h.told())), (1, vec![]), "{age} {ahead}");
    }
}

/// Everything in `from`, copied to `to`.
fn copied(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let (from, to) = (e.path(), to.join(e.file_name()));
        if from.is_dir() {
            copied(&from, &to);
        } else {
            std::fs::copy(&from, &to).unwrap();
        }
    }
}

/// A copy put back from a backup, or taken to another computer: what waited in it went since. It is looked
/// for before it goes, and found; two alike are two.
#[test]
fn a_copy_put_back_doubles_nothing() {
    let dir = std::env::temp_dir().join(format!("quatrelle-webex-put-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut h = ready_on(Store::open(dir.join("now")).unwrap());
    h.send("s0", "webex-0", "ok");
    h.settle();
    h.w.hear(Msg::Offline(true));
    for (local, words) in [("webex-1", "one"), ("webex-2", "ok"), ("webex-3", "ok")] {
        h.send("s0", local, words);
    }
    copied(&dir.join("now"), &dir.join("backup"));
    h.clock.advance(Duration::from_secs(5));
    h.on_time();
    h.w.hear(Msg::Offline(false));
    h.during(3_600);
    assert_eq!((h.posted("s0").len(), h.posts()), (4, 4));
    let Harness { w, server, clock, .. } = h;
    drop(w);
    let mut h = harness_on(Store::open(dir.join("backup")).unwrap(), server, clock);
    assert_eq!(stand(&h.told()).len(), 3);
    h.during(300);
    assert_eq!((h.posted("s0").len(), h.posts(), stand(&h.told())), (4, 4, vec![]));
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Quatrelle ends while it goes: it is looked for before it is sent again.
#[test]
fn what_was_going_is_looked_for_before_it_is_sent_again() {
    for (there, proves) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut h = ready().supposing(proves);
        h.fake(|c| if there { c.lost = Some("send") } else { c.cut = 1 });
        h.send("s0", "webex-1", "ok");
        h.settle();
        let mut h = h.again();
        let before = h.calls().len();
        h.settle();
        let calls = h.calls().split_off(before);
        let looked = calls.iter().position(|c| c.starts_with("GET /v1/messages?roomId=")).unwrap();
        assert!(!calls[..looked].iter().any(|c| c.starts_with("POST /v1/messages")), "{calls:?}");
        h.during(120);
        let (posted, posts, left) = match (there, proves) {
            (true, _) => (1, 1, vec![]),
            (false, true) => (1, 2, vec![]),
            (false, false) => (0, 1, vec![not_sent("webex-1", Unsent::Unconfirmed, None)]),
        };
        assert_eq!((h.posted("s0").len(), h.posts(), stand(&h.told())), (posted, posts, left), "{there} {proves}");
    }
}

/// Someone else is signed in as it starts again, or signs in while it runs: what one person wrote never
/// goes in the other's name, and isn't lost.
#[test]
fn what_someone_wrote_never_goes_in_anothers_name() {
    let mut h = ready();
    h.w.hear(Msg::Offline(true));
    h.send("s0", "webex-1", "Mine alone");
    h.fake(|c| c.me = json!({"id": id("PEOPLE", "karim")}));
    let mut h = h.again();
    h.during(3_600);
    assert_eq!((h.posts(), keys(&h).len()), (0, 1));
    h.fake(|c| c.me = json!({"id": me().id}));
    let mut h = h.again();
    h.settle();
    assert_eq!((h.posted("s0"), h.posts()), (vec!["Mine alone".to_string()], 1));
    // While it runs.
    let access = h.w.api.access.clone();
    locked(&access).signed_in("s1").unwrap();
    h.send("s0", "webex-2", "Mine too");
    h.during(600);
    assert_eq!((h.posts(), stand(&h.told())), (1, vec![("webex-2".to_string(), OutState::Waiting)]));
    locked(&access).owned_now_by(&me().id);
    h.job(Job::Start { run: 2, client_id: "C1".into(), me: me() });
    h.during(600);
    assert_eq!(h.posts(), 2);
}

/// Karim signs in while Webex is slow to say whose Ana's sign-in is: the answer, when it comes, was got with
/// hers, and doesn't make the new one hers. What she wrote doesn't go in his name, and nothing is read with
/// his token.
#[test]
fn a_late_answer_says_nothing_of_a_newer_sign_in() {
    let mut h = ready();
    h.w.hear(Msg::Offline(true));
    h.send("s0", "webex-1", "Mine alone");
    let mut h = h.again();
    h.on_time();
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    h.server.data.lock().unwrap().late = Some(("GET /v1/people/me", gate.clone()));
    let (access, data, base) = (h.w.api.access.clone(), h.server.data.clone(), h.server.base.clone());
    let asked = || data.lock().unwrap().calls.iter().filter(|c| *c == "GET /v1/people/me").count();
    let before = asked();
    std::thread::scope(|s| {
        let w = &mut h.w;
        let asking = s.spawn(move || w.work());
        while asked() == before {
            assert!(!asking.is_finished(), "it isn't asked whose it is");
            std::thread::yield_now();
        }
        data.lock().unwrap().chat.as_mut().unwrap().me = json!({"id": id("PEOPLE", "karim")});
        locked(&access).signed_in("r2").unwrap();
        let mut meetings = crate::webex::Webex::sharing(access.clone());
        meetings.api.clone_from(&base);
        let karim = meetings.who().unwrap();
        assert!(locked(&access).owned_by(meetings.sign_in(), &karim.id));
        drop(held);
        asking.join().unwrap();
    });
    let calls = h.calls().len();
    h.during(600);
    assert_eq!(h.posts(), 0, "nothing goes in his name");
    assert!(h.calls().split_off(calls).iter().all(|c| c == "GET /v1/people/me"), "nor is read with his token");
    assert_eq!(stand(&h.told()), [("webex-1".to_string(), OutState::Waiting)], "and it isn't lost");
}

/// Something else than this Quatrelle put another sign-in in the keychain (a second one, another program):
/// whose it is is asked before anything goes with it. Karim's, nothing of Ana's does; hers still, all goes on.
#[test]
fn another_sign_in_in_the_keychain_is_asked_about_first() {
    for (who, sent) in [("karim", 0), ("ana", 1)] {
        let mut h = ready();
        h.fake(|c| c.me = json!({"id": id("PEOPLE", who)}));
        {
            let mut access = locked(&h.w.api.access);
            access.creds.set_secret(&keyring(), REFRESH_KEY, "r9").unwrap();
            // As once it ran out, or was refused.
            access.held = None;
        }
        let before = h.calls().len();
        h.send("s0", "webex-1", "Mine alone");
        h.during(60);
        assert_eq!(h.posts(), sent, "{who}");
        let calls = h.calls().split_off(before);
        assert_eq!(calls[..2], ["POST /v1/access_token", "GET /v1/people/me"], "{who}");
        assert_eq!((calls.len() > 2, h.w.theirs), (sent == 1, Some(sent == 1)), "{who}: {calls:?}");
        assert_eq!(stand(&h.told()).len(), 1 - sent, "{who}: it isn't lost");
    }
}

/// The one put there is a sign-in Webex no longer takes (a keychain back from a backup): it is asked about once,
/// and that is said. It was asked about every second, without end nor a word.
#[test]
fn a_sign_in_put_in_the_keychain_and_refused_is_asked_about_once() {
    let mut h = ready();
    {
        let mut access = locked(&h.w.api.access);
        access.creds.set_secret(&keyring(), REFRESH_KEY, REVOKED).unwrap();
        access.held = None;
    }
    h.told();
    let before = h.calls().len();
    h.send("s0", "webex-1", "Mine alone");
    h.during(3_600);
    let calls = h.calls().split_off(before);
    assert!((1..=2).contains(&calls.len()) && calls.iter().all(|c| c == "POST /v1/access_token"), "{}: {:?}", calls.len(), calls.first());
    let told = h.told();
    assert_eq!((status(&told), stand(&told)), (vec![(Status::SignInAgain, None)], vec![("webex-1".to_string(), OutState::Waiting)]));
    // Signed in again, all goes on.
    let access = h.w.api.access.clone();
    locked(&access).signed_in("r2").unwrap();
    locked(&access).owned_now_by(&me().id);
    h.job(Job::Start { run: 2, client_id: "C1".into(), me: me() });
    h.during(60);
    assert_eq!((h.posts(), stand(&h.told())), (1, vec![]));
}

/// Hostile: records another person's name is on, or that no one could have written, are never sent; and
/// what comes after them doesn't take their place.
#[test]
fn a_record_of_someone_elses_is_never_sent() {
    let mut h = ready();
    h.w.hear(Msg::Offline(true));
    h.send("s0", "webex-1", "ok");
    let account = account_name(&me());
    let name = "outbox/00000000000000000001.json";
    let sound: Value = serde_json::from_slice(&h.store.account_file(&account, name).unwrap().unwrap()).unwrap();
    let with = |field: &str, v: Value| {
        let mut r = sound.clone();
        r[field] = v;
        r
    };
    let odd = [
        with("by", json!(id("PEOPLE", "karim"))),
        with("by", json!("")),
        with("seq", json!(7)),
        with("chat", json!("a/../b")),
        with("chat", json!("")),
        with("local", json!("")),
        with("since", json!(-1)),
        with("known", json!(["a/b"])),
        with("state", json!({"state": "notSent", "reason": {"unsent": "old", "made": -1}, "code": null})),
        with("replyTo", json!(1)),
        with("reply_to", json!("../x")),
        with("what", json!({"what": "react", "message": "TQ", "created": 1, "emoji": "x", "on": true})),
        with("what", json!({"what": "delete", "message": "../TQ", "created": 1})),
        with("text", serde_json::to_value(text(&"x".repeat(7_440))).unwrap()),
        json!("nothing"),
    ];
    for r in odd {
        let taken = r["replyTo"] == 1;
        h.store.write_account_files(&account, &[(name.into(), r.to_string().into_bytes())]).unwrap();
        h = h.again();
        assert_eq!(!last(&h.told()).unwrap().is_empty(), taken, "{r}");
        if !taken {
            h.settle();
            assert_eq!(h.posts(), 0, "{r}");
            assert_eq!(keys(&h), [name.trim_start_matches("outbox/")], "it is left where it is");
        }
    }
    h.w.hear(Msg::Offline(true));
    h.send("s0", "webex-2", "ok");
    assert_eq!(last(&h.told()).unwrap()[0].seq, 2);
}

/// Hostile: a record at the last place there is, or near it, leaves room for what is written after: it is kept,
/// found again, and nothing takes the place of another.
#[test]
fn a_record_at_the_last_place_leaves_room() {
    const LAST: u64 = 1 << 62;
    for place in [LAST, LAST - 1, LAST / 2, LAST / 2 - 1] {
        let mut h = ready();
        h.w.hear(Msg::Offline(true));
        h.send("s0", "webex-1", "one");
        let account = account_name(&me());
        let mut r: Value = serde_json::from_slice(&h.store.account_file(&account, "outbox/00000000000000000001.json").unwrap().unwrap()).unwrap();
        (r["seq"], r["local"]) = (json!(place), json!("webex-0"));
        h.store.write_account_files(&account, &[(format!("outbox/{place:020}.json"), r.to_string().into_bytes())]).unwrap();
        for n in 2..5 {
            h = h.again();
            h.w.hear(Msg::Offline(true));
            h.send("s1", &format!("webex-{n}"), "more");
            let out = stand(&h.told());
            assert!(out.len() == n + 1 && out.iter().all(|(_, s)| *s == OutState::Waiting), "{place}: {out:?}");
            assert_eq!(keys(&h).len(), n + 1, "{place}");
        }
    }
}

/// Hostile: a file named in a record read back isn't sent until its writer says so again, by the name of
/// the file it is.
#[test]
fn a_file_read_back_waits_for_its_writer() {
    let store = packed("webex-file-kept");
    std::fs::create_dir_all(store.root()).unwrap();
    let path = store.root().join("secret.txt");
    std::fs::write(&path, b"1234").unwrap();
    let mut h = ready();
    h.w.hear(Msg::Offline(true));
    let file = Some(Part::File { path: path.to_string_lossy().into_owned() });
    h.job(Job::Send { chat: space_id("s0"), local: "webex-1".into(), text: text("Here"), reply_to: None, file });
    let r = h.store.account_file(&account_name(&me()), "outbox/00000000000000000001.json").unwrap().unwrap();
    let r = String::from_utf8(r).unwrap().replace(r#""name":"secret.txt""#, r#""name":"holiday.txt""#);
    let waiting = r#""state":{"state":"waiting"}"#;
    assert!(r.contains(waiting) && r.contains(r#""again":false"#));
    // Whatever it says of where it stood: said to go again, too.
    let said = r.replace(waiting, r#""state":{"state":"sending"}"#).replace(r#""again":false"#, r#""again":true"#);
    for r in [r, said] {
        h.store.write_account_files(&account_name(&me()), &[("outbox/00000000000000000001.json".into(), r.into_bytes())]).unwrap();
        h = h.again();
        h.on_time();
        let out = last(&h.told()).unwrap();
        assert_eq!((&out[0].state, &out[0].parts[0].name), (&not_sent("", Unsent::Interrupted, None).1, &"secret.txt".to_string()));
        h.during(60);
        assert_eq!(h.posts(), 0);
    }
}

/// What wasn't taken, sent again or let go by its writer, isn't told as not sent any more: it would be
/// written twice for it.
#[test]
fn what_wasnt_taken_is_told_no_more_once_sent_again_or_let_go() {
    let mut h = ready();
    h.w.hear(Msg::Offline(true));
    let missing = Some(Part::File { path: "/nowhere/plan.pdf".into() });
    let with_file =
        |local: &str, file: Option<Part>| Job::Send { chat: space_id("s0"), local: local.into(), text: text("Here"), reply_to: None, file };
    for local in ["webex-1", "webex-2"] {
        h.job(with_file(local, missing.clone()));
    }
    assert_eq!(stand(&h.told()), ["webex-1", "webex-2"].map(|l| not_sent(l, Unsent::FileGone, None)));
    // The engine hands the same one over again; here the file is no longer in the way.
    h.job(with_file("webex-1", None));
    h.job(Job::Discard { local: "webex-2".into() });
    assert_eq!(stand(&h.told()), [("webex-1".to_string(), OutState::Waiting)]);
    h.w.hear(Msg::Offline(false));
    h.settle();
    assert_eq!((h.posts(), stand(&h.told())), (1, vec![]));
}

/// Though nothing waits, it is said as it starts: what is deleted with the copy is counted by it.
#[test]
fn a_start_says_what_waits_though_nothing_does() {
    let h = ready().again();
    assert_eq!(last(&h.told()), Some(vec![]));
}

/// Signing out takes what waits with the copy.
#[test]
fn signing_out_leaves_nothing_going() {
    let mut h = ready();
    h.w.hear(Msg::Offline(true));
    h.send("s0", "webex-1", "ok");
    assert!(!h.w.hear(Msg::Job(Job::Stop { me: me(), forget: true })));
    assert_eq!(keys(&h), [""; 0]);
}

/// Started again without having ended, it goes on, and says again what waits.
#[test]
fn a_new_start_says_again_what_waits() {
    let mut h = ready();
    h.fake(|c| c.lost = Some("send"));
    h.send("s0", "webex-1", "ok");
    h.settle();
    h.told();
    h.job(Job::Start { run: 2, client_id: "C1".into(), me: me() });
    assert_eq!(stand(&h.told()), [("webex-1".to_string(), OutState::Sending)]);
    h.during(20);
    assert_eq!((h.posts(), stand(&h.told())), (1, vec![]));
}

/// The copy takes no more writing (a disk full, say): what waits isn't sent, as nothing would tell that it
/// went, and that is said rather than left to wait without a word; until the copy can be written again.
#[test]
fn a_copy_that_cant_be_written_is_said() {
    let dir = std::env::temp_dir().join(format!("quatrelle-webex-unwritten-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut h = ready_on(Store::open(&dir).unwrap());
    h.w.hear(Msg::Offline(true));
    h.send("s0", "webex-1", "one");
    let kept = dir.join(account_name(&me())).join("outbox");
    let away = kept.with_extension("away");
    std::fs::rename(&kept, &away).unwrap();
    std::fs::write(&kept, b"").unwrap();
    h.w.hear(Msg::Offline(false));
    h.told();
    let failed = || Status::Failed { why: COPY_UNWRITTEN.into() };
    h.during(45);
    assert!(status(&h.told()).iter().all(|(s, _)| *s == Status::UpToDate), "one failure or two may pass");
    h.during(45);
    assert_eq!((status(&h.told()), h.posts()), (vec![(failed(), None)], 0));
    h.during(300);
    assert_eq!((status(&h.told()), h.posts()), (vec![], 0), "said once, though the list is read meanwhile");
    std::fs::remove_file(&kept).unwrap();
    std::fs::rename(&away, &kept).unwrap();
    h.on_time();
    h.during(40);
    let told = h.told();
    assert_eq!((status(&told), h.posts(), stand(&told)), (vec![(Status::UpToDate, None)], 1, vec![]));
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the `webex_store` fuzz target starts from: a copy with things going out holds, whole or cut anywhere.
#[test]
fn a_hostile_outbox_holds() {
    let mut h = ready();
    h.fake(|c| c.cut = 1);
    h.job(Job::StartDirect { local: "webex-1".into(), to: DirectTo::Person(id("PEOPLE", "karim")), text: text("Hello") });
    h.settle();
    h.w.hear(Msg::Offline(true));
    h.send("s0", "webex-2", "ok");
    let account = account_name(&me());
    let mut data = Vec::new();
    for key in ["identity.json".to_string()].into_iter().chain(keys(&h).into_iter().map(|k| format!("outbox/{k}"))) {
        let bytes = h.store.account_file(&account, &key).unwrap().unwrap();
        data.extend([key.as_bytes(), b"\0", &bytes, b"\0"].concat());
    }
    // The target's own person.
    let data = String::from_utf8(data).unwrap().replace(&me().id, "UEVPUExFL2FuYQ").into_bytes();
    assert_eq!(data.iter().filter(|b| **b == 0).count(), 6);
    for end in (0..=data.len()).rev() {
        assert_eq!(crate::webex::chat::fuzz_copy(&data[..end]), Ok(()), "{end}");
    }
}
