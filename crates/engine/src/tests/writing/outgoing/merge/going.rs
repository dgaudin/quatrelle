// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a mail merge's messages made and put in the Outbox, all of them or none; then on
//! their way, counted, stopped, and said once how it ended.

use quatrelle_store::Left;

use super::*;
use crate::OutboxMerge;

fn people(n: usize) -> String {
    (0..n).map(|i| format!("p{i}@studio.example; ")).collect()
}

/// The only merge in the Outbox.
fn going(s: &Session) -> OutboxMerge {
    match s.outbox_merges() {
        [m] => m.clone(),
        all => panic!("{all:?}"),
    }
}

/// The server took the `n` first messages waiting.
fn sent(s: &mut Session, n: usize) {
    for (account, item) in s.outbox.iter().take(n).cloned().collect::<Vec<_>>() {
        s.store.as_ref().unwrap().outbox_left(&account, item.id, Left::Sent).unwrap();
        s.apply(Event::Sent { account, id: item.id });
    }
}

fn said(s: &Session) -> Vec<String> {
    s.notices.iter().map(|n| n.text.clone()).collect()
}

/// Quatrelle stops as the messages go into the Outbox, wherever that is: none of them is ever
/// sent, and that's said as it starts again; the message is still in Drafts. Once they're all
/// there, they all go.
#[test]
fn stopped_as_they_go_in_none_goes() {
    let mut whole = 0;
    for writes in 0..40 {
        let store = Store::failing();
        let clock = quatrelle_model::dates::Clock::new(NOW, 0);
        let mut s = Session::open(Some(store.clone()), clock);
        let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
        merge(&mut s, &people(5), "Hello", "Hi");
        let accept = summary(&mut s).accept;
        store.cut_after(Some(writes));
        let _ = s.run("compose.send", &json!({"merge": accept}));
        let cut = store.is_cut();
        store.cut_after(None);
        drop(s);
        // Started again.
        let mut s = Session::open(Some(store.clone()), clock);
        s.drop_unfinished_merges();
        let there = store.outbox(&id).len();
        assert!(there == 0 || there == 5, "after {writes} writes: {there}");
        assert_eq!(s.outbox.len(), there);
        whole += usize::from(there == 5);
        if there == 0 && cut && writes > 0 {
            assert!(store.outbox_mailings(&id).is_empty(), "after {writes} writes");
        }
        assert_eq!(s.outbox_merges().len(), usize::from(there == 5));
    }
    assert!((1..40).contains(&whole), "{whole}");
}

/// A disk that's full: said, none is left there, and the message is as it was, to be sent again.
#[test]
fn an_outbox_that_cant_keep_them_leaves_the_message_open() {
    let store = Store::failing();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    merge(&mut s, &people(60), "Hello", "Hi");
    // The second write of many messages at once.
    let last = store.outbox(&id).len();
    assert_eq!(last, 0);
    store.fail(None, Some("9.eml"));
    send(&mut s);
    let c = s.compose.clone().expect("still open");
    assert!(!c.sending && c.merge.is_some() && c.error.as_deref().is_some_and(|e| e.contains("the Outbox couldn't keep it")), "{:?}", c.error);
    store.fail(None, None);
    assert!(s.outbox.is_empty() && store.outbox(&id).is_empty() && s.outbox_merges().is_empty());
    send(&mut s);
    assert_eq!(s.outbox.len(), 60);
    assert!(s.compose.is_none());
}

/// A thousand people: the window's thread neither makes the messages nor waits for them; it says
/// how far they are, and draws meanwhile.
#[test]
fn a_thousand_messages_are_made_off_the_windows_thread() {
    // As the app keeps its mail: an account a file.
    let root = temp("merge-thousand").root().to_path_buf();
    let store = Store::open_packed(&root, root.join("files")).unwrap();
    let (mut s, id) = session_in(store, "imap");
    s.defer_merges(true);
    merge(&mut s, &people(1000), "Hello «First name»", "Dear «Full name»");
    let cid = s.compose.as_ref().unwrap().id;
    let accept = summary(&mut s).accept;
    s.run("compose.send", &json!({"merge": accept})).unwrap();
    assert_eq!(s.merge_progress(cid), Some((0, 1000)), "none is made here");
    assert!(s.compose.as_ref().unwrap().sending && s.outbox.is_empty());
    assert_eq!(s.still_sending(), 1, "closing Quatrelle waits for it");
    // Nothing of it is changed or sent again meanwhile.
    assert!(s.run("compose.send", &json!({"merge": "x"})).is_err() && s.run("compose.mergeOff", &json!({})).is_err());
    let work = s.take_merge_work().unwrap();
    assert!(s.take_merge_work().is_none(), "once");
    let lane = std::thread::spawn(move || work.run());
    let mut frames = 0;
    while s.compose.is_some() {
        s.tick();
        let _ = s.merge_now();
        let listed = s.store.as_ref().unwrap().outbox(&id).len();
        assert!(listed == 0 || listed == 1000, "{listed} listed");
        frames += 1;
        assert!(frames < 100_000);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    lane.join().unwrap();
    assert_eq!((s.outbox.len(), going(&s).left), (1000, 1000));
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::FlushOutbox { .. })));
    done_with(s);
}

/// Cancelled as they're made, or once they're all made and not yet let go: none goes, and the
/// message is there to be written again.
#[test]
fn cancelled_none_goes() {
    for made_first in [false, true] {
        let (mut s, id) = session(&format!("merge-cancel-{made_first}"), "imap");
        s.defer_merges(true);
        merge(&mut s, &people(30), "Hello", "Hi");
        let accept = summary(&mut s).accept;
        s.run("compose.send", &json!({"merge": accept})).unwrap();
        let work = s.take_merge_work().unwrap();
        if made_first {
            work.run();
            s.run("compose.mergeCancel", &json!({})).unwrap();
        } else {
            s.run("compose.mergeCancel", &json!({})).unwrap();
            work.run();
        }
        s.tick();
        if let Some(w) = s.take_merge_work() {
            w.run();
        }
        let store = s.store.clone().unwrap();
        assert!(store.outbox(&id).is_empty() && store.outbox_mailings(&id).is_empty() && s.outbox.is_empty());
        let c = s.compose.as_ref().unwrap();
        assert!(!c.sending && c.error.is_none() && c.merge.is_some());
        assert_eq!(said(&s), ["The mail merge was cancelled: nothing of it was sent"]);
        assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::FlushOutbox { .. })));
        done_with(s);
    }
}

/// How many went, how many are left; how it ended, once, not a word for each message.
#[test]
fn how_it_ended_is_said_once() {
    let (mut s, id) = session("merge-ended", "imap");
    merge(&mut s, &people(42), "Hello «First name»", "Hi");
    send(&mut s);
    assert!(said(&s).is_empty(), "{:?}", said(&s));
    sent(&mut s, 12);
    let m = going(&s);
    assert_eq!((m.sent, m.of, m.left, m.subject.as_str()), (12, 42, 30, "Hello «First name»"));
    assert!(said(&s).is_empty(), "{:?}", said(&s));
    sent(&mut s, 30);
    assert_eq!(said(&s), ["Mail merge: all 42 messages were sent"]);
    assert!(s.outbox_merges().is_empty() && s.store.as_ref().unwrap().outbox_mailings(&id).is_empty());
    s.tick();
    assert_eq!(said(&s).len(), 1);
    done_with(s);
}

/// Quatrelle closed after two of five: three are left as it starts again, and they're five in all.
#[test]
fn it_goes_on_after_a_restart() {
    let (mut s, id) = session("merge-restart", "imap");
    merge(&mut s, &people(5), "Hello", "Hi");
    send(&mut s);
    sent(&mut s, 2);
    let store = s.store.clone().unwrap();
    drop(s);
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW + 60, 0));
    s.drop_unfinished_merges();
    assert_eq!((going(&s).sent, going(&s).left, s.outbox.len()), (2, 3, 3));
    // Two went as it closed again, before it was told: counted all the same, and the end is said.
    for (a, i) in s.outbox.clone() {
        store.outbox_left(&a, i.id, Left::Sent).unwrap();
    }
    drop(s);
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW + 120, 0));
    s.notices.clear();
    s.tick();
    assert_eq!(said(&s), ["Mail merge: all 5 messages were sent"]);
    assert!(store.outbox_mailings(&id).is_empty());
    done_with(s);
}

/// One refused: the others go, it stays with why, and the end says so. Deleted since, nothing more
/// is kept of the merge.
#[test]
fn one_refused_stays_with_why() {
    let (mut s, id) = session("merge-one-refused", "imap");
    merge(&mut s, &people(3), "Hello", "Hi");
    send(&mut s);
    let store = s.store.clone().unwrap();
    let bad = s.outbox[0].1.id;
    let why = "refused: sending failed: 550 no such user";
    store
        .outbox_change(&id, bad, |i| {
            i.error = Some(why.into());
            true
        })
        .unwrap();
    s.apply(Event::SendFailed { account: id.clone(), id: bad, error: "sending failed: 550 no such user".into(), unconfirmed: false });
    assert_eq!((going(&s).refused, going(&s).left), (1, 2));
    assert!(said(&s).is_empty());
    for (a, i) in s.outbox.clone().into_iter().skip(1) {
        store.outbox_left(&a, i.id, Left::Sent).unwrap();
        s.apply(Event::Sent { account: a, id: i.id });
    }
    assert_eq!(said(&s), ["Mail merge: 2 of 3 messages were sent, the others are in the Outbox, each with why"]);
    assert_eq!(Session::outbox_trouble(&s.outbox[0].1), Some((false, "sending failed: 550 no such user")));
    s.run("folder.outbox", &json!({})).unwrap();
    s.run("list.selectAll", &json!({})).unwrap();
    s.run("mail.delete", &json!({})).unwrap();
    s.tick();
    assert!(s.outbox_merges().is_empty() && store.outbox_mailings(&id).is_empty());
    assert_eq!(said(&s).iter().filter(|n| n.starts_with("Mail merge")).count(), 1);
    done_with(s);
}

/// Stopped: what hasn't gone never does, what went is counted, and so is the one being sent just
/// then, whatever becomes of it.
#[test]
fn stopped_the_rest_never_goes() {
    for goes in [true, false] {
        let (mut s, id) = session(&format!("merge-stop-{goes}"), "imap");
        merge(&mut s, &people(42), "Hello", "Hi");
        send(&mut s);
        sent(&mut s, 11);
        let store = s.store.clone().unwrap();
        let now = s.outbox[0].1.id;
        assert!(store.outbox_mailing_go(&id, now).unwrap());
        let mid = going(&s).id;
        assert_eq!(s.run("outbox.stopMerge", &json!({"id": mid})).unwrap()["notSent"], 30);
        assert_eq!((s.outbox.len(), going(&s).left, going(&s).stopped), (1, 1, true));
        assert!(said(&s).is_empty(), "one is going still");
        assert!(s.run("outbox.stopMerge", &json!({})).is_err(), "stopped already");
        // A round started before the stop finds nothing it may send.
        assert!(store.outbox(&id).iter().all(|i| i.id == now));
        if goes {
            store.outbox_left(&id, now, Left::Sent).unwrap();
            s.apply(Event::Sent { account: id.clone(), id: now });
            assert_eq!(said(&s), ["Mail merge: 12 of 42 messages were sent, the others were taken out of the Outbox"]);
        } else {
            // The server asked it to wait: it didn't go, and won't.
            let put_off = |i: &mut quatrelle_store::OutboxItem| {
                i.error = Some("busy".into());
                true
            };
            store.outbox_change(&id, now, put_off).unwrap();
            store.outbox_mailing_tidy(&id, mid).unwrap();
            s.apply(Event::MailingWaits { account: id.clone(), mailing: mid, error: "busy".into(), again: true });
            assert_eq!(said(&s), ["Mail merge: 11 of 42 messages were sent, the others were taken out of the Outbox"]);
        }
        assert!(s.outbox.is_empty() && s.outbox_merges().is_empty());
        done_with(s);
    }
}

/// The server asks to wait: said on the merge's line, and asked again in a minute, then in two; a
/// refused sign-in isn't tried again by itself.
#[test]
fn a_merge_that_waits_is_tried_again() {
    let (mut s, id) = session("merge-waits", "imap");
    merge(&mut s, &people(5), "Hello", "Hi");
    send(&mut s);
    s.take_jobs();
    let mailing = going(&s).id;
    let waits = |s: &mut Session, again| {
        s.apply(Event::MailingWaits { account: id.clone(), mailing, error: "the server asked to try again later: slow down".into(), again });
    };
    let asked = |s: &mut Session, at: i64| {
        s.set_clock(NOW + at, 0);
        s.tick();
        s.take_jobs().iter().filter(|j| matches!(j, Job::FlushOutbox { .. })).count()
    };
    waits(&mut s, true);
    assert_eq!(going(&s).waits.as_deref(), Some("the server asked to try again later: slow down"));
    assert!(said(&s).is_empty());
    assert_eq!((asked(&mut s, 59), asked(&mut s, 60), asked(&mut s, 61)), (0, 1, 0));
    waits(&mut s, true);
    assert_eq!((asked(&mut s, 180), asked(&mut s, 181)), (0, 1));
    sent(&mut s, 1);
    assert_eq!(going(&s).waits, None);
    waits(&mut s, false);
    assert_eq!(asked(&mut s, 100_000), 0);
    done_with(s);
}

/// Sent later: all at the same time, which is said once; on Exchange, handed to the server now.
#[test]
fn sent_later_they_all_wait_for_the_same_time() {
    for kind in ["imap", "ews"] {
        let (mut s, _) = session(&format!("merge-later-{kind}"), kind);
        merge(&mut s, &people(3), "Hello", "Hi");
        s.run("compose.update", &json!({"sendAfter": NOW + 3600})).unwrap();
        assert_eq!(summary(&mut s).send_after, Some(NOW + 3600));
        send(&mut s);
        assert!(s.outbox.iter().all(|(_, i)| i.not_before == NOW + 3600));
        assert_eq!(said(&s).len(), 1, "{:?}", said(&s));
        assert!(said(&s)[0].starts_with("Mail merge: its 3 messages will be sent"));
        let flushed = s.take_jobs().iter().any(|j| matches!(j, Job::FlushOutbox { .. }));
        assert_eq!(flushed, kind == "ews");
        done_with(s);
    }
}

/// The Outbox shown: what's selected and open follows its message as those before it go; a
/// message taken back to be changed is an ordinary one, counted as taken out.
#[test]
fn the_outbox_shown_follows_its_messages() {
    let (mut s, _) = session("merge-outbox-shown", "imap");
    merge(&mut s, &people(4), "Hello", "Hi");
    send(&mut s);
    s.run("folder.outbox", &json!({})).unwrap();
    assert_eq!(s.list.len(), 4);
    let third = s.list.iter().find(|m| m.to[0].email == "p2@studio.example").unwrap().key.clone();
    s.run("list.open", &json!({"key": third.to_id()})).unwrap();
    sent(&mut s, 2);
    assert_eq!(s.list.len(), 2);
    let open = s.reading.as_ref().unwrap().key.clone();
    assert_eq!(s.summary(&open).unwrap().to[0].email, "p2@studio.example");
    s.edit_outbox(&open).unwrap();
    let c = s.compose.as_ref().unwrap();
    assert!(c.merge.is_none() && c.to.contains("p2@studio.example") && c.bcc.is_empty());
    assert_eq!((going(&s).sent, going(&s).left), (2, 1));
    done_with(s);
}

/// The sample mailbox, which has no server: they're all filed in its Sent folder at once.
#[test]
fn the_sample_mailbox_sends_them_too() {
    let mut s = sample_session("merge-sample");
    merge(&mut s, &people(5), "Merged", "Hi");
    send(&mut s);
    let there = s.folder_state("sample", "Sent").messages.iter().filter(|m| m.subject == "Merged").count();
    assert_eq!((there, s.outbox.len(), s.outbox_merges().len()), (5, 0, 0));
    assert_eq!(said(&s).last().map(String::as_str), Some("Mail merge: all 5 messages were sent"));
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::FlushOutbox { .. })));
    done_with(s);
}

/// Flagged to follow up: a reply to each is looked for, and none watched before is let go of.
#[test]
fn a_reply_to_each_is_looked_for() {
    let (mut s, _) = session("merge-follow-up", "imap");
    merge(&mut s, &people(3), "Hello", "Hi");
    s.run("compose.update", &json!({"followUp": {"due": "tomorrow"}})).unwrap();
    send(&mut s);
    assert_eq!(s.reply_watches.len(), 3);
    let watched: std::collections::HashSet<String> = s.reply_watches.iter().map(|w| w.message_id.clone()).collect();
    assert!(waiting(&s).iter().all(|(_, raw)| watched.contains(&read(raw).message_id)));
    merge(&mut s, &people(998), "Hello", "Hi");
    s.run("compose.update", &json!({"followUp": {"due": "tomorrow"}})).unwrap();
    let accept = summary(&mut s).accept;
    assert!(matches!(s.run("compose.send", &json!({"merge": accept})), Err(CmdError::Failed(_))));
    assert_eq!(s.reply_watches.len(), 3);
    done_with(s);
}

/// What's on the disk of the merge once it's stopped: none of `ids` is listed, nor may go.
fn none_may_go(s: &Session, account: &str, ids: &[u64]) {
    let store = s.store.as_ref().unwrap();
    assert!(store.outbox(account).iter().all(|i| !ids.contains(&i.id)), "{:?}", store.outbox(account));
    for id in ids {
        assert!(!store.outbox_mailing_go(account, *id).unwrap(), "{id} may go");
    }
}

fn numbers(s: &Session) -> Vec<u64> {
    s.outbox.iter().map(|(_, i)| i.id).collect()
}

/// Stopped while nothing of it is being sent (its server asked to wait, or its time hasn't come):
/// nothing is left on the disk that the next round could send.
#[test]
fn stopped_as_it_waits_nothing_is_left_to_go() {
    for later in [false, true] {
        let (mut s, id) = session(&format!("merge-stop-waiting-{later}"), "imap");
        merge(&mut s, &people(5), "Hello", "Hi");
        if later {
            s.run("compose.update", &json!({"sendAfter": NOW + 3600})).unwrap();
        }
        send(&mut s);
        let (ids, mailing) = (numbers(&s), going(&s).id);
        if !later {
            s.apply(Event::MailingWaits { account: id.clone(), mailing, error: "busy".into(), again: true });
        }
        s.notices.clear();
        assert_eq!(s.run("outbox.stopMerge", &json!({})).unwrap()["notSent"], 5);
        assert_eq!(said(&s), ["Mail merge: 0 of 5 messages were sent, the others were taken out of the Outbox"]);
        none_may_go(&s, &id, &ids);
        assert!(s.outbox.is_empty() && s.outbox_merges().is_empty());
        done_with(s);
    }
}

/// Stopped as one is being sent, which goes: the others are out of the disk by then too.
#[test]
fn stopped_as_one_goes_the_others_are_out() {
    let (mut s, id) = session("merge-stop-one-goes", "imap");
    merge(&mut s, &people(42), "Hello", "Hi");
    send(&mut s);
    sent(&mut s, 11);
    let ids = numbers(&s);
    let store = s.store.clone().unwrap();
    assert!(store.outbox_mailing_go(&id, ids[0]).unwrap());
    s.run("outbox.stopMerge", &json!({})).unwrap();
    none_may_go(&s, &id, &ids[1..]);
    sent(&mut s, 1);
    assert_eq!(said(&s), ["Mail merge: 12 of 42 messages were sent, the others were taken out of the Outbox"]);
    none_may_go(&s, &id, &ids);
    done_with(s);
}

/// A message that isn't in the Outbox any more without having been said to go (another program
/// took it out, its file is lost) isn't counted as sent.
#[test]
fn what_nobody_said_went_isnt_counted_as_sent() {
    let (mut s, id) = session("merge-unexplained", "imap");
    merge(&mut s, &people(5), "Hello", "Hi");
    send(&mut s);
    sent(&mut s, 2);
    let store = s.store.clone().unwrap();
    for n in numbers(&s) {
        store.outbox_remove(&id, n).unwrap();
    }
    drop(s);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW + 60, 0));
    s.notices.clear();
    s.tick();
    assert_eq!(said(&s), ["Mail merge: 2 of 5 messages were sent, the others were taken out of the Outbox"]);
    done_with(s);
}

/// Sent later on a server that keeps them until then: in its hands, they haven't gone, and can
/// all be stopped until their time.
#[test]
fn in_the_servers_hands_they_havent_gone() {
    let (mut s, id) = session("merge-server-holds", "ews");
    merge(&mut s, &people(3), "Hello", "Hi");
    s.run("compose.update", &json!({"sendAfter": NOW + 3600})).unwrap();
    send(&mut s);
    s.notices.clear();
    for (a, i) in s.outbox.clone() {
        s.store.as_ref().unwrap().outbox_hand(&a, &i).unwrap();
        s.apply(Event::ServerHolds { account: id.clone(), id: i.id, at: NOW + 3600 });
    }
    assert!(said(&s).is_empty(), "{:?}", said(&s));
    assert_eq!((going(&s).sent, going(&s).not_before), (0, NOW + 3600));
    s.take_jobs();
    s.run("outbox.stopMerge", &json!({})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::FlushOutbox { .. })), "its worker takes them back");
    let store = s.store.clone().unwrap();
    assert_eq!((going(&s).held, going(&s).asked_back), (0, 3));
    assert!(s.run("outbox.stopMerge", &json!({})).is_err(), "stopped already");
    assert!(said(&s).is_empty(), "not over yet: {:?}", said(&s));
    // Not to be asked for now: said once, and asked again.
    let mailing = going(&s).id;
    let asked = Event::MailingWaits { account: id.clone(), mailing, error: "busy".into(), again: true };
    s.apply(asked.clone());
    s.apply(asked);
    assert_eq!(
        said(&s),
        ["Mail merge: the server hasn't given back 3 of its messages yet, which may still be sent; it's asked again as soon as it answers"]
    );
    s.notices.clear();
    // One came back, one had gone, one wasn't given back: each is said for what it is.
    let mut back = store.outbox_mailings_left(&id, Left::AskedBack).into_iter();
    let became = [None, Some(Left::Sent), Some(Left::MayGo)].map(|left| (back.next().unwrap(), left));
    store.outbox_mailing_note(&id, &became).unwrap();
    s.apply(Event::MailingsChanged { account: id.clone() });
    assert_eq!(said(&s), ["Mail merge: 1 of 3 messages were sent, and the server may still send 1 more; check the account's Outbox and Sent Items"]);
    assert!(s.outbox_merges().is_empty() && store.outbox_mailings(&id).is_empty());
    done_with(s);
}

/// In the server's hands until their time, then gone: only then are they said to be sent.
#[test]
fn the_server_sent_them_at_their_time() {
    let (mut s, id) = session("merge-server-sent", "ews");
    merge(&mut s, &people(3), "Hello", "Hi");
    s.run("compose.update", &json!({"sendAfter": NOW + 3600})).unwrap();
    send(&mut s);
    s.notices.clear();
    let ids = numbers(&s);
    let store = s.store.clone().unwrap();
    for (a, i) in s.outbox.clone() {
        store.outbox_hand(&a, &i).unwrap();
        s.apply(Event::ServerHolds { account: id.clone(), id: i.id, at: NOW + 3600 });
    }
    // Closed meanwhile, and opened after: the server is asked what became of them.
    drop(s);
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW + 7200, 0));
    s.tick();
    assert_eq!((going(&s).held, said(&s)), (3, vec![]));
    store.outbox_mailing_note(&id, &ids.into_iter().map(|n| (n, Some(Left::Sent))).collect::<Vec<_>>()).unwrap();
    s.apply(Event::MailingsChanged { account: id });
    assert_eq!(said(&s), ["Mail merge: all 3 messages were sent"]);
    done_with(s);
}

/// A sender the server takes nothing from: it isn't tried over and over, and that's said, once;
/// Send/Receive tries again.
#[test]
fn a_merge_that_wont_go_by_itself_says_so() {
    let (mut s, id) = session("merge-sender-refused", "imap");
    merge(&mut s, &people(5), "Hello", "Hi");
    send(&mut s);
    let mailing = going(&s).id;
    let refused = |s: &mut Session| {
        s.apply(Event::MailingWaits { account: id.clone(), mailing, error: "sending failed: 550 5.7.1 not allowed".into(), again: false });
    };
    refused(&mut s);
    assert_eq!((going(&s).left, going(&s).given_up), (5, true));
    s.take_jobs();
    s.set_clock(NOW + 100_000, 0);
    s.tick();
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::FlushOutbox { .. })), "not by itself");
    s.send_outbox().unwrap();
    refused(&mut s);
    assert_eq!(said(&s), ["Mail merge waiting, 5 of its messages in the Outbox; it doesn't go on by itself: sending failed: 550 5.7.1 not allowed"]);
    done_with(s);
}

/// One that may have gone, left of a merge that was stopped, goes again at the user's word, on its
/// own.
#[test]
fn one_left_of_a_merge_stopped_is_sent_again_alone() {
    let (mut s, id) = session("merge-left-alone", "imap");
    merge(&mut s, &people(3), "Hello", "Hi");
    send(&mut s);
    let store = s.store.clone().unwrap();
    let one = numbers(&s)[0];
    assert!(store.outbox_mailing_go(&id, one).unwrap());
    s.run("outbox.stopMerge", &json!({})).unwrap();
    let lost = |i: &mut quatrelle_store::OutboxItem| {
        i.error = Some("unconfirmed: no answer".into());
        true
    };
    store.outbox_change(&id, one, lost).unwrap();
    s.apply(Event::SendFailed { account: id.clone(), id: one, error: "no answer".into(), unconfirmed: true });
    assert_eq!(said(&s), ["Mail merge: 0 of 3 messages were sent, the others are in the Outbox, each with why"]);
    s.run("folder.outbox", &json!({})).unwrap();
    let key = s.list[0].key.clone();
    assert!(s.list[0].to[0].email.starts_with("p0@"), "its row, from its bookkeeping: {:?}", s.list[0]);
    s.send_outbox_now(&key).unwrap();
    let there = store.outbox(&id);
    assert_eq!((there.len(), there[0].error.as_deref(), there[0].batch.is_none()), (1, None, true));
    s.tick();
    assert!(s.outbox_merges().is_empty(), "nothing of it is left");
    done_with(s);
}
