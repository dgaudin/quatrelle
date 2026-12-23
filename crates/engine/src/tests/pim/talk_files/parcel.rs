// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: files shared together in the open conversation, with their words
//! (`talk.sendFiles`): what the command takes, how far they are, and what wasn't shared given back.

use quatrelle_model::pim::talk::{FILE_MAX_UPLOAD, NewParcel, PARCEL_NOT_SHARED, PARCEL_UNREAD, ParcelLeft, Place, TALK_AWAY};

use super::*;
use crate::CmdError;

/// A folder of a test's own with the files `names`; their full paths.
fn written(test: &str, names: &[&str]) -> Vec<String> {
    let dir = temp(test);
    let one = |n: &&str| {
        std::fs::write(dir.join(n), "a few bytes").unwrap();
        dir.join(n).to_string_lossy().into_owned()
    };
    names.iter().map(one).collect()
}

fn r2() -> String {
    row_id("sample", "r2")
}

/// The files `paths` sent to the open conversation with these params more: the ask.
fn sent(s: &mut Session, paths: &[String], more: Value) -> u64 {
    let mut params = json!({"chat": r2(), "paths": paths});
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    s.run("talk.sendFiles", &params).unwrap()["ask"].as_u64().unwrap()
}

/// The worker says the parcel `ask` of `account` went but for the files `left`, and its words when
/// `words`.
fn went(s: &mut Session, account: &str, ask: u64, left: &[(u32, &str)], words: bool) {
    let left = left.iter().map(|(file, why)| ParcelLeft { file: *file, why: why.to_string() }).collect();
    s.apply(event(talk::Event::ParcelDone { account: account.into(), ask, left, caption_left: words }));
}

/// What is given back next: the params it can be sent again with, and why.
fn given_back(s: &mut Session) -> Option<(Value, Vec<(u32, String)>)> {
    let left = s.take_talk_parcel_left()?;
    assert_eq!(left.params["chat"], json!(left.chat));
    Some((left.params, left.why.into_iter().map(|l| (l.file, l.why)).collect()))
}

/// The server takes words with a file, and files that notify no one; message 7 can be answered.
fn captions(s: &mut Session) {
    let caps = quatrelle_model::NextcloudCaps { talk: true, chat: true, max_length: 1_000, captions: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let sender = Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None };
    let m = ChatMessage { id: "7".into(), chat: "r2".into(), sender, created: 1_763_200_000_007, replyable: true, ..Default::default() };
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r2".into(), messages: vec![m], older: false, more_before: false }));
    s.take_jobs();
}

#[test]
fn the_files_the_words_and_where_they_go_are_checked_before_anything_is_asked() {
    let mut s = with_files("talk-parcel-params", vec![]);
    let chat = row_id("sample", "r2");
    let good = json!({"chat": chat, "paths": ["/home/ana/plan.pdf", "/home/ana/roof.jpg"], "text": "The plan"});
    let with = |k: &str, v: serde_json::Value| {
        let mut p = good.clone();
        p[k] = v;
        p
    };
    for (what, bad) in [
        ("no file", with("paths", json!([]))),
        ("eleven files", with("paths", (0..11).map(|n| format!("/home/ana/{n}")).collect())),
        ("a file twice", with("paths", json!(["/home/ana/a", "/home/ana/a"]))),
        ("something else than a path", with("paths", json!(["/home/ana/a", 7]))),
        ("a path on two lines", with("paths", json!(["/home/ana/a\nb"]))),
        ("a text that isn't one", with("text", json!(3))),
        ("an answer to a message that isn't there", with("replyTo", json!("99"))),
        ("`silent` that says nothing", with("silent", json!("yes"))),
        ("a mention outside the text", with("mentions", json!([[0, 900, "bob"]]))),
        ("a file sent again that isn't one of them", with("again", json!(["/home/ana/other.pdf"]))),
        ("files sent again that aren't a list", with("again", json!("/home/ana/plan.pdf"))),
    ] {
        let said = s.run("talk.sendFiles", &bad);
        assert!(matches!(said, Err(CmdError::Params(_))), "{what}: {said:?}");
    }
    let elsewhere = with("chat", json!(row_id("sample", "r1")));
    assert!(matches!(s.run("talk.sendFiles", &elsewhere), Err(CmdError::Disabled(_))), "another conversation is open");
    // The server says nothing of `media-caption`: they would be notified all the same.
    assert!(matches!(s.run("talk.sendFiles", &with("silent", json!(true))), Err(CmdError::Disabled(_))));
    // Files that aren't there: nothing goes. (Full paths, as this system writes them.)
    let gone: Vec<String> =
        ["plan.pdf", "roof.jpg"].iter().map(|n| std::env::temp_dir().join("quatrelle-none").join(n).to_string_lossy().into()).collect();
    assert!(matches!(s.run("talk.sendFiles", &with("paths", json!(gone))), Err(CmdError::Failed(_))));
    assert!(s.talk_can_send_files(&chat) && s.talk_parcel(&chat, None).is_none() && s.take_talk_parcel_left().is_none());
    assert_eq!((s.talk_parcels_sending(), talk_jobs(&mut s)), (0, vec![]));
    done(s);
}

/// One file that can't be shared keeps them all: nothing is seen in the conversation yet. An
/// attached one is looked at the same way.
#[test]
fn nothing_goes_when_a_file_can_not() {
    let mut s = with_files("talk-parcel-bad-file", vec![]);
    let paths = written("files-bad", &["plan.pdf", "empty.txt", "huge.bin"]);
    std::fs::write(&paths[1], "").unwrap();
    std::fs::File::options().write(true).open(&paths[2]).unwrap().set_len(FILE_MAX_UPLOAD + 1).unwrap();
    let folder = std::path::Path::new(&paths[0]).parent().unwrap().to_string_lossy().into_owned();
    for bad in [paths[1].clone(), paths[2].clone(), folder, "plan.pdf".into(), format!("{}-none", paths[0])] {
        assert!(s.run("talk.sendFiles", &json!({"chat": r2(), "paths": [paths[0], bad]})).is_err(), "{bad}");
        assert!(s.run("talk.attach", &json!({"chat": r2(), "path": bad})).is_err(), "{bad}");
    }
    assert_eq!((s.talk_parcels_sending(), talk_jobs(&mut s)), (0, vec![]));
    done(s);
}

/// Files on a share that doesn't answer hold nobody, the window least of all: past a moment they are the
/// worker's to look at, which says what it can't read as it says the rest.
#[test]
fn files_slow_to_answer_are_left_to_the_worker() {
    let mut s = with_files("talk-parcel-slow", vec![]);
    let paths = written("files-slow", &["slow-share-a.txt", "slow-share-b.txt"]);
    let before = std::time::Instant::now();
    sent(&mut s, &paths, json!({}));
    s.run("talk.attach", &json!({"chat": r2(), "path": paths[0]})).unwrap();
    assert!(before.elapsed() < std::time::Duration::from_secs(2), "{:?}", before.elapsed());
    assert!(matches!(talk_jobs(&mut s)[..], [talk::Job::Parcel { .. }, talk::Job::Attach { .. }]));
    done(s);
}

/// Asked of the worker whole, in order; how far they are is said while they go, and nothing is
/// given back once they went.
#[test]
fn files_are_asked_together_and_followed() {
    let mut s = with_files("talk-parcel-goes", vec![]);
    captions(&mut s);
    let paths = written("files-goes", &["plan.pdf", "roof.jpg"]);
    let ask = sent(&mut s, &paths, json!({"text": "The @Bob plan", "mentions": [[4, 8, "bob"]], "replyTo": "7", "silent": true}));
    let parcel = NewParcel {
        files: paths.clone(),
        caption: "The @\"bob\" plan".into(),
        place: Place { silent: true, ..Place::answering(Some(7)) },
        ..NewParcel::default()
    };
    assert_eq!(talk_jobs(&mut s), [talk::Job::Parcel { account: "sample".into(), room: "r2".into(), ask, parcel }]);
    let far = |s: &Session| s.talk_parcel(&r2(), None).map(|p| (p.done, p.of));
    assert_eq!((far(&s), s.talk_parcels_sending()), (Some((0, 2)), 1));
    // What the worker says out of turn, too much or for another changes nothing it shouldn't.
    for (account, ask, done, of, now) in
        [("sample", ask, 1, 2, 1), ("sample", ask, 0, 2, 1), ("other", ask, 2, 2, 1), ("sample", ask + 9, 2, 2, 1), ("sample", ask, 900, 7, 2)]
    {
        s.apply(event(talk::Event::ParcelStep { account: account.into(), ask, done, of }));
        assert_eq!(far(&s), Some((now, 2)), "{account} {done}/{of}");
    }
    went(&mut s, "other", ask, &[], false);
    went(&mut s, "sample", ask + 9, &[(0, "never asked")], true);
    assert_eq!(s.talk_parcels_sending(), 1);
    went(&mut s, "sample", ask, &[], false);
    assert_eq!((far(&s), s.talk_parcels_sending(), given_back(&mut s)), (None, 0, None));
    went(&mut s, "sample", ask, &[(0, "again")], true);
    assert_eq!(given_back(&mut s), None, "answered once");
    done(s);
}

/// What wasn't shared comes back as the command that would send it: its files, and the words with
/// their mentions and the answer they are, unless they went.
#[test]
fn what_was_not_shared_comes_back_with_its_words() {
    let mut s = with_files("talk-parcel-back", vec![]);
    captions(&mut s);
    let paths = written("files-back", &["a.txt", "b.txt", "c.txt"]);
    let words = json!({"text": "The @Bob plan", "mentions": [[4, 8, "bob"]], "replyTo": "7", "silent": true});
    // The last left, and the words with it.
    let ask = sent(&mut s, &paths, words.clone());
    went(&mut s, "sample", ask, &[(2, PARCEL_NOT_SHARED)], true);
    let back = json!({"chat": r2(), "paths": [paths[2]], "text": "The @Bob plan", "mentions": [[4, 8, "bob"]], "replyTo": "7", "silent": true});
    assert_eq!(given_back(&mut s), Some((back.clone(), vec![(0, PARCEL_NOT_SHARED.into())])));
    assert!(s.run("talk.sendFiles", &back).is_ok(), "it can be sent as it is");
    // The words went with another: they don't come back, nor the answer they were.
    let ask = sent(&mut s, &paths, words.clone());
    went(&mut s, "sample", ask, &[(0, PARCEL_UNREAD), (1, &format!("It\nfailed {}", "x".repeat(900))), (7, "no such file")], false);
    let (params, why) = given_back(&mut s).unwrap();
    assert_eq!(params, json!({"chat": r2(), "paths": [paths[0], paths[1]], "silent": true}));
    assert_eq!((why.len(), &why[0]), (2, &(0, PARCEL_UNREAD.to_string())));
    assert!(why[1].0 == 1 && !why[1].1.contains('\n') && why[1].1.chars().count() <= 300);
    // The words alone.
    let ask = sent(&mut s, &paths, words);
    went(&mut s, "sample", ask, &[], true);
    let (params, why) = given_back(&mut s).unwrap();
    assert_eq!((&params["paths"], &params["text"], &params["replyTo"], why.len()), (&json!([]), &json!("The @Bob plan"), &json!("7"), 0));
    // Without words, the answer stays with what is left.
    let ask = sent(&mut s, &paths, json!({"replyTo": "7"}));
    went(&mut s, "sample", ask, &[(2, PARCEL_NOT_SHARED)], false);
    assert_eq!(given_back(&mut s).unwrap().0, json!({"chat": r2(), "paths": [paths[2]], "replyTo": "7"}));
    assert!(given_back(&mut s).is_none());
    done(s);
}

/// The account stops while its files go: they come back at once, whole. Heard to have gone since,
/// they aren't given back any more, unless the window has them already.
#[test]
fn files_of_an_account_that_stops_come_back() {
    let paths = written("stopping-files", &["a.txt", "b.txt"]);
    for (heard, left) in [(None, Some(2)), (Some((vec![], false)), None), (Some((vec![(1, PARCEL_NOT_SHARED)], true)), Some(1))] {
        let mut s = with_files("talk-parcel-stops", vec![]);
        let ask = sent(&mut s, &paths, json!({"text": "The plan"}));
        s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(Default::default()), error: None, token_user: None });
        assert!(talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Stop { .. })), "the worker stops");
        assert_eq!((s.talk_parcels_sending(), s.talk_parcel(&r2(), None)), (0, None));
        if let Some((late, words)) = heard {
            went(&mut s, "sample", ask, &late, words);
        }
        let back = given_back(&mut s);
        assert_eq!(back.as_ref().map(|(p, why)| (p["paths"].as_array().unwrap().len(), why.len())), left.map(|n| (n, n)));
        if let Some((params, why)) = &back {
            assert_eq!((&params["text"], why[0].1.as_str()), (&json!("The plan"), if left == Some(2) { TALK_AWAY } else { PARCEL_NOT_SHARED }));
            // Nobody knows how those of a stopped account went: sent again, they say so.
            assert_eq!(params.get("again"), (left == Some(2)).then_some(&params["paths"]));
        }
        // Heard once the window has them: nothing more comes.
        went(&mut s, "sample", ask, &[(0, PARCEL_NOT_SHARED)], true);
        assert_eq!(given_back(&mut s), None);
        done(s);
    }
}

/// Given back as nobody knew how they went, and sent again as they were given: the worker is told
/// which, and one left once more says so still.
#[test]
fn files_sent_again_say_that_nobody_knows_how_they_went() {
    let mut s = with_files("talk-parcel-again", vec![]);
    captions(&mut s);
    let paths = written("files-again", &["a.txt", "b.txt"]);
    let ask = sent(&mut s, &paths, json!({"again": [paths[1]]}));
    let jobs = talk_jobs(&mut s);
    assert!(matches!(&jobs[..], [talk::Job::Parcel { parcel, .. }] if parcel.files == paths && parcel.again == paths[1..]), "{jobs:?}");
    went(&mut s, "sample", ask, &[(0, TALK_AWAY), (1, TALK_AWAY)], false);
    assert_eq!(given_back(&mut s).unwrap().0, json!({"chat": r2(), "paths": paths, "again": [paths[1]]}));
    let ask = sent(&mut s, &paths, json!({"again": [paths[1]]}));
    went(&mut s, "sample", ask, &[(0, PARCEL_NOT_SHARED)], false);
    assert_eq!(given_back(&mut s).unwrap().0, json!({"chat": r2(), "paths": [paths[0]]}));
    done(s);
}

/// What an agent's files couldn't do is for a notice: the user's box isn't written in by it, whether
/// some are refused or the account stops, and what the user sent themself still comes back in it.
#[test]
fn what_an_agent_could_not_share_never_comes_back_in_the_users_box() {
    let mut s = with_files("talk-parcel-agent", vec![]);
    captions(&mut s);
    let paths = written("files-agent", &["a.txt", "b.txt", "c.txt"]);
    let params = json!({"chat": r2(), "paths": paths, "text": "The agent's words"});
    let by_agent = |s: &mut Session| s.run_for_agent("talk.sendFiles", &params).unwrap()["ask"].as_u64().unwrap();
    let told = |s: &mut Session| s.take_talk_parcel_unshared().map(|l| (l.chat, l.params["paths"].clone(), l.why.len()));
    let ask = by_agent(&mut s);
    went(&mut s, "sample", ask, &[(1, PARCEL_NOT_SHARED), (2, PARCEL_NOT_SHARED)], true);
    assert_eq!(given_back(&mut s), None, "not in the user's box");
    assert_eq!(told(&mut s), Some((r2(), json!([paths[1], paths[2]]), 2)));
    assert_eq!(told(&mut s), None, "said once");
    let ask = by_agent(&mut s);
    went(&mut s, "sample", ask, &[], false);
    assert_eq!((given_back(&mut s), told(&mut s)), (None, None), "all went");
    // The account stops while the user's and an agent's go: each its way. Heard to have gone since,
    // the agent's aren't said.
    let (gone, _, _) = (by_agent(&mut s), by_agent(&mut s), sent(&mut s, &paths[..1], json!({})));
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(Default::default()), error: None, token_user: None });
    went(&mut s, "sample", gone, &[], false);
    assert_eq!(given_back(&mut s).map(|(p, _)| p["paths"].clone()), Some(json!([paths[0]])));
    assert_eq!((given_back(&mut s), told(&mut s).map(|(_, _, n)| n), told(&mut s)), (None, Some(3), None));
    done(s);
}

/// A file attached alone, or one fetched, as its account stops: said, and not waited for, so that
/// others can go once it is back.
#[test]
fn a_file_alone_of_an_account_that_stops_is_not_waited_for() {
    let mut s = with_files("talk-attach-stops", vec![shared("9", "plan.pdf", Some("/Talk/plan.pdf"))]);
    let paths = written("stopping-file", &["a.txt"]);
    for _ in 0..8 {
        s.run("talk.attach", &json!({"chat": r2(), "path": paths[0]})).unwrap();
    }
    assert!(s.run("talk.attach", &json!({"chat": r2(), "path": paths[0]})).is_err(), "eight at once");
    s.run("talk.download", &json!({"message": "7", "attachment": "9"})).unwrap();
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(Default::default()), error: None, token_user: None });
    assert_eq!((s.take_talk_file_error().as_deref(), s.talk_downloading("7", "9")), (Some(TALK_AWAY), false));
    captions(&mut s);
    s.apply(event(talk::Event::Rooms {
        account: "sample".into(),
        rooms: vec![TalkRoom { token: "r2".into(), name: "Budget".into(), kind: ChatKind::Group, last_activity: 200, ..Default::default() }],
        invitations: vec![],
        full: true,
    }));
    s.run("talk.open", &json!({"chat": r2()})).unwrap();
    assert!(s.run("talk.attach", &json!({"chat": r2(), "path": paths[0]})).is_ok());
    done(s);
}

/// Lots on their way are counted, and one too many is refused before anything is asked.
#[test]
fn a_few_lots_go_at_once() {
    let mut s = with_files("talk-parcel-many", vec![]);
    let paths = written("files-many", &["a.txt"]);
    let asks: Vec<u64> = (0..16).map(|_| sent(&mut s, &paths, json!({}))).collect();
    assert_eq!((s.talk_parcels_sending(), talk_jobs(&mut s).len()), (16, 16));
    assert!(matches!(s.run("talk.sendFiles", &json!({"chat": r2(), "paths": paths})), Err(CmdError::Disabled(_))));
    went(&mut s, "sample", asks[3], &[], false);
    sent(&mut s, &paths, json!({}));
    done(s);
}

/// Those sent in a thread are followed there, not in the conversation, and come back with it named.
#[test]
fn files_sent_in_a_thread_are_followed_there() {
    let mut s = with_files("talk-parcel-thread", vec![]);
    s.talk_chats.threads.apart = true;
    let caps = quatrelle_model::NextcloudCaps { talk: true, chat: true, max_length: 1_000, captions: true, threads: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let mut t = crate::OpenThread::default();
    t.root = 5;
    s.talk_chats.thread = Some(t);
    let paths = written("files-thread", &["plan.pdf"]);
    let there = sent(&mut s, &paths, json!({"thread": "5"}));
    let going =
        |s: &Session| (s.talk_parcel(&r2(), Some("5")).is_some(), s.talk_parcel(&r2(), Some("9")).is_some(), s.talk_parcel(&r2(), None).is_some());
    assert_eq!(going(&s), (true, false, false));
    let here = sent(&mut s, &paths, json!({}));
    assert_eq!(going(&s), (true, false, true));
    went(&mut s, "sample", there, &[(0, PARCEL_NOT_SHARED)], false);
    assert_eq!((going(&s), given_back(&mut s).unwrap().0["thread"].clone()), ((false, false, true), json!("5")));
    went(&mut s, "sample", here, &[(0, PARCEL_NOT_SHARED)], false);
    assert!(given_back(&mut s).unwrap().0.get("thread").is_none());
    done(s);
}
