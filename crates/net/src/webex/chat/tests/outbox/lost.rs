// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An answer lost: the message is there once, or its writer is told that nobody knows. Most are tried with a
//! Webex whose listings prove what isn't there ([`Harness::proving`]): the one in which something could go
//! twice by itself. What is supposed of the real one is in [`nothing_that_may_be_there_is_sent_again_unasked`].

use super::*;

const OK: [&str; 1] = ["ok"];

fn sending(local: &str) -> (String, OutState) {
    (local.into(), OutState::Sending)
}

fn unconfirmed(local: &str) -> (String, OutState) {
    not_sent(local, Unsent::Unconfirmed, None)
}

/// The answer cut, the message there: one alone, and it is known in seconds. The connection isn't said to
/// be lost for that.
#[test]
fn a_message_that_went_isnt_sent_again() {
    let mut h = ready().proving();
    h.open("s0", true);
    h.settle();
    h.told();
    h.fake(|c| c.lost = Some("send"));
    h.send("s0", "webex-1", "ok");
    h.settle();
    assert_eq!((stand(&h.told()), h.posts()), (vec![sending("webex-1")], 1));
    h.during(6);
    let told = h.told();
    assert_eq!((stand(&told), h.posted("s0"), status(&told)), (vec![], OK.map(str::to_string).to_vec(), vec![]));
    h.during(300);
    assert_eq!(h.posts(), 1);
}

/// Cut before it was there, and a listing proves it: sent again, once, and only when a listing can't be behind any more.
#[test]
fn a_message_that_didnt_go_is_sent_again_once() {
    for cut in [true, false] {
        let mut h = ready().proving();
        h.fake(|c| if cut { c.cut = 1 } else { c.instead = vec![("POST /v1/messages", 503, json!({}))] });
        h.send("s0", "webex-1", "ok");
        h.settle();
        h.fake(|c| c.instead.clear());
        h.during(50);
        assert_eq!((h.posts(), stand(&h.told())), (1, vec![sending("webex-1")]), "Webex may be behind what it was sent");
        h.during(20);
        assert_eq!((h.posted("s0"), h.posts(), stand(&h.told())), (OK.map(str::to_string).to_vec(), 2, vec![]));
        h.during(300);
        assert_eq!(h.posts(), 2);
    }
}

/// While a real Webex hasn't shown that what isn't listed isn't there, nothing whose answer was lost is sent
/// again unasked, whether it went or not, and an answer to a message like another: its writer is told that
/// nobody knows, once a listing can't be behind any more, and decides.
#[test]
fn nothing_that_may_be_there_is_sent_again_unasked() {
    for (cut, reply_to) in [(true, None), (true, Some(message_id("s0-1"))), (false, None)] {
        let mut h = ready();
        h.fake(|c| if cut { c.cut = 1 } else { c.instead = vec![("POST /v1/messages", 503, json!({}))] });
        h.job(Job::Send { chat: space_id("s0"), local: "webex-1".into(), text: text("ok"), reply_to, file: None });
        h.settle();
        h.fake(|c| c.instead.clear());
        h.during(50);
        assert_eq!((h.posts(), stand(&h.told())), (1, vec![sending("webex-1")]));
        h.during(3_600);
        assert_eq!((h.posts(), stand(&h.told())), (1, vec![unconfirmed("webex-1")]));
        h.on_time();
        h.job(Job::Retry { local: "webex-1".into() });
        h.during(300);
        assert_eq!((h.posted("s0"), h.posts(), stand(&h.told())), (OK.map(str::to_string).to_vec(), 2, vec![]));
    }
}

/// A listing that is behind: the message comes in it after the first look.
#[test]
fn a_listing_behind_what_was_sent_doubles_nothing() {
    let mut h = ready().proving();
    h.fake(|c| c.lost = Some("send"));
    h.send("s0", "webex-1", "ok");
    h.settle();
    let hidden = h.fake(|c| c.spaces[0].messages.remove(0));
    h.during(30);
    h.fake(|c| c.spaces[0].messages.insert(0, hidden));
    h.during(120);
    assert_eq!((h.posts(), h.posted("s0").len(), stand(&h.told())), (1, 1, vec![]));
}

/// Three times and no more: then its writer is told, and says.
#[test]
fn three_times_at_most() {
    let mut h = ready().proving();
    h.fake(|c| c.cut = 4);
    h.send("s0", "webex-1", "ok");
    h.during(900);
    assert_eq!((h.posts(), stand(&h.told())), (3, vec![unconfirmed("webex-1")]));
    h.during(3_600);
    assert_eq!(h.posts(), 3);
    h.fake(|c| c.cut = 0);
    h.on_time();
    h.job(Job::Retry { local: "webex-1".into() });
    h.settle();
    assert_eq!((h.posted("s0"), h.posts(), stand(&h.told())), (OK.map(str::to_string).to_vec(), 4, vec![]));
}

/// The same words twice, the first answer lost: two messages, not three, nor one.
#[test]
fn two_messages_alike_are_two() {
    let mut h = ready().proving();
    h.fake(|c| c.lost = Some("send"));
    h.send("s0", "webex-1", "ok");
    h.send("s0", "webex-2", "ok");
    h.during(300);
    assert_eq!((h.posted("s0").len(), h.posts(), stand(&h.told())), (2, 2, vec![]));
    // The second one's answer lost, and it isn't there: the first isn't taken for it.
    h.send("s0", "webex-3", "ok");
    h.settle();
    h.fake(|c| c.cut = 1);
    h.send("s0", "webex-4", "ok");
    h.during(300);
    assert_eq!((h.posted("s0").len(), h.posts(), stand(&h.told())), (4, 5, vec![]));
}

/// One not confirmed, then the same words sent: sent again, the first isn't taken for the second.
#[test]
fn one_sent_since_isnt_the_one_before() {
    let mut h = ready().proving();
    h.fake(|c| c.cut = 3);
    h.send("s0", "webex-1", "ok");
    h.during(300);
    assert_eq!(stand(&h.told()), [unconfirmed("webex-1")]);
    h.on_time();
    h.send("s0", "webex-2", "ok");
    h.settle();
    h.job(Job::Retry { local: "webex-1".into() });
    h.settle();
    assert_eq!((h.posted("s0").len(), stand(&h.told())), (2, vec![]));
}

/// The same words written before it was sent, and known: they aren't it.
#[test]
fn the_same_words_from_before_arent_it() {
    let mut h = ready().proving();
    h.write("s0", "phone", "ana", 20, true);
    h.during(20);
    h.fake(|c| c.cut = 1);
    h.send("s0", "webex-1", "Said phone");
    h.during(120);
    assert_eq!((h.posted("s0").len(), h.posts(), stand(&h.told())), (2, 2, vec![]));
}

/// The same words from another device a few seconds before, which nothing had read yet: nobody can say, and
/// it isn't lost as if it had gone.
#[test]
fn the_same_words_a_moment_before_are_a_doubt() {
    let mut h = ready().proving();
    h.write("s0", "phone", "ana", 3, false);
    h.fake(|c| c.cut = 1);
    h.send("s0", "webex-1", "Said phone");
    h.during(120);
    assert_eq!((h.posts(), stand(&h.told())), (1, vec![unconfirmed("webex-1")]));
}

/// Webex gives the words back otherwise: it may well be that one, and it isn't sent again.
#[test]
fn words_given_back_otherwise_are_a_doubt() {
    let mut h = ready().proving();
    h.fake(|c| c.lost = Some("send"));
    h.send("s0", "webex-1", "ok :)");
    h.settle();
    h.fake(|c| c.spaces[0].messages[0]["text"] = json!("ok 🙂"));
    h.during(120);
    assert_eq!((h.posts(), stand(&h.told())), (1, vec![unconfirmed("webex-1")]));
}

/// Someone else's same words are theirs.
#[test]
fn someone_elses_same_words_arent_it() {
    let mut h = ready().proving();
    h.fake(|c| c.cut = 1);
    h.send("s0", "webex-1", "Said b");
    h.settle();
    h.clock.advance(Duration::from_secs(1));
    h.write("s0", "b", "bruno", 0, true);
    h.during(120);
    assert_eq!((h.posted("s0"), h.posts(), stand(&h.told())), (vec!["Said b".to_string()], 2, vec![]));
}

/// More came since than the two pages looked through.
#[test]
fn past_two_pages_nobody_knows() {
    let mut h = ready().proving();
    h.fake(|c| c.lost = Some("send"));
    h.send("s0", "webex-1", "ok");
    // Its answer is lost, and nothing has read the space since.
    while h.posts() == 0 {
        h.w.work();
    }
    let now = h.ms();
    h.fake(|c| {
        for n in 0..600 {
            let m = message(&format!("many{n}"), "bruno", now + 1 + n, "And");
            c.spaces[0].messages.insert(0, m);
        }
    });
    h.during(7);
    assert_eq!((h.posts(), stand(&h.told())), (1, vec![unconfirmed("webex-1")]));
}

/// Not confirmed, and there all the same: sent again by its writer, it is found, and not doubled.
#[test]
fn one_there_all_the_same_isnt_doubled_by_its_writer() {
    let mut h = ready().proving();
    h.fake(|c| c.lost = Some("send"));
    h.send("s0", "webex-1", "ok");
    h.settle();
    let m = h.fake(|c| c.spaces[0].messages.remove(0));
    h.fake(|c| c.cut = 2);
    h.during(300);
    assert_eq!((h.posts(), stand(&h.told())), (3, vec![unconfirmed("webex-1")]));
    h.fake(|c| c.spaces[0].messages.insert(0, m));
    h.job(Job::Retry { local: "webex-1".into() });
    h.during(10);
    assert_eq!((h.posts(), h.posted("s0").len(), stand(&h.told())), (3, 1, vec![]));
}

/// Webex asking to wait is no try: one lost after three of those is sent again still.
#[test]
fn being_asked_to_wait_is_no_try() {
    let mut h = ready().proving();
    h.fake(|c| c.instead = vec![("POST /v1/messages", 429, json!({}))]);
    h.send("s0", "webex-1", "ok");
    for _ in 0..200 {
        if h.posts() < 3 {
            h.during(10);
        }
    }
    assert_eq!(h.posts(), 3);
    h.fake(|c| c.instead.clear());
    h.on_time();
    h.fake(|c| c.cut = 1);
    h.during(900);
    assert_eq!((h.posts(), h.posted("s0").len(), stand(&h.told())), (5, 1, vec![]));
}

/// A page with a row that doesn't say which message it is wasn't read whole.
#[test]
fn a_damaged_row_proves_nothing() {
    let mut h = ready().proving();
    h.fake(|c| c.cut = 1);
    h.send("s0", "webex-1", "ok");
    h.settle();
    let now = h.ms();
    h.fake(|c| c.spaces[0].messages.insert(0, json!({"created": crate::teams::sync::rfc3339(now)})));
    h.during(120);
    assert_eq!((h.posts(), stand(&h.told())), (1, vec![unconfirmed("webex-1")]));
}

/// An answer that says nothing of the message: it went, and is found; never sent again for that.
#[test]
fn an_answer_that_says_nothing_is_a_lost_one() {
    for body in [json!({}), json!("<html>"), json!({"id": "../x", "roomId": space_id("s0")}), json!({"id": "TQ", "roomId": space_id("s1")})] {
        let mut h = ready().proving();
        let now = h.ms();
        h.fake(|c| {
            c.instead = vec![("POST /v1/messages", 200, body.clone())];
            c.spaces[0].messages.insert(0, message("there", "ana", now, "ok"));
        });
        h.send("s0", "webex-1", "ok");
        h.during(7);
        assert_eq!((h.posts(), stand(&h.told())), (1, vec![]), "{body}");
    }
}

/// A status that doesn't say that nothing was taken (a step on the way, a redirect, a relay that gave up
/// once it had passed it on) isn't said "Not sent": it is looked for, and found.
#[test]
fn a_status_that_proves_nothing_is_a_lost_answer() {
    for status in [102, 103, 302, 405, 408, 409, 422, 451, 500, 502] {
        let mut h = ready();
        let now = h.ms();
        h.fake(|c| {
            c.instead = vec![("POST /v1/messages", status, json!({}))];
            c.spaces[0].messages.insert(0, message("there", "ana", now, "ok"));
        });
        h.send("s0", "webex-1", "ok");
        h.settle();
        assert_eq!(stand(&h.told()), [sending("webex-1")], "{status}");
        h.during(7);
        assert_eq!((h.posts(), stand(&h.told())), (1, vec![]), "{status}");
    }
}

/// The space can't be read any more: nobody knows, and nothing is asked without end.
#[test]
fn a_space_that_cant_be_read_is_a_doubt() {
    for status in [403, 404] {
        let mut h = ready();
        h.fake(|c| c.lost = Some("send"));
        h.send("s0", "webex-1", "ok");
        h.settle();
        h.fake(|c| c.instead = vec![("GET /v1/messages", status, json!({}))]);
        h.during(60);
        assert_eq!((h.posts(), stand(&h.told())), (1, vec![unconfirmed("webex-1")]), "{status}");
    }
}

/// A file is never sent again unasked: found, it went; else its writer says.
#[test]
fn a_file_without_an_answer_isnt_sent_again() {
    let store = packed("webex-file-lost");
    let path = store.root().join("plan.txt");
    std::fs::create_dir_all(store.root()).unwrap();
    std::fs::write(&path, b"The plan").unwrap();
    for there in [true, false] {
        let mut h = ready().proving();
        let file = Some(Part::File { path: path.to_string_lossy().into_owned() });
        h.job(Job::Send { chat: space_id("s0"), local: "webex-1".into(), text: text("Here"), reply_to: None, file });
        let out = last(&h.told()).unwrap();
        assert_eq!((&out[0].parts[0].name, out[0].parts[0].size), (&"plan.txt".to_string(), 8));
        going_up(&mut h.w, out[0].seq);
        assert_eq!(stand(&h.told()), [("webex-1".to_string(), OutState::Uploading)]);
        // While it goes, it can't be let go of, and nothing is looked for.
        h.job(Job::Discard { local: "webex-1".into() });
        h.settle();
        let now = h.ms();
        if there {
            let mut m = message("there", "ana", now, "Here");
            m["files"] = json!([format!("{}/contents/F1", h.server.base)]);
            h.fake(|c| c.spaces[0].messages.insert(0, m));
        }
        uploaded(&mut h.w, out[0].seq, Err(ApiError::Unconfirmed));
        assert_eq!(stand(&h.told()), [sending("webex-1")]);
        h.during(120);
        assert_eq!((h.posts(), stand(&h.told())), (0, if there { vec![] } else { vec![unconfirmed("webex-1")] }));
    }
}

/// A file cut off on its way goes whole again: at first after 30 seconds, then twice as long, though the
/// rest of Webex answers meanwhile.
#[test]
fn a_file_cut_off_waits_longer_each_time() {
    let store = packed("webex-file-cut");
    let path = store.root().join("plan.txt");
    std::fs::create_dir_all(store.root()).unwrap();
    std::fs::write(&path, b"The plan").unwrap();
    let mut h = ready();
    let file = Some(Part::File { path: path.to_string_lossy().into_owned() });
    h.job(Job::Send { chat: space_id("s0"), local: "webex-1".into(), text: text("Here"), reply_to: None, file });
    let seq = last(&h.told()).unwrap()[0].seq;
    let mut waits = Vec::new();
    for _ in 0..6 {
        going_up(&mut h.w, seq);
        uploaded(&mut h.w, seq, Err(ApiError::Network));
        assert_eq!(stand(&h.told()), [("webex-1".to_string(), OutState::Waiting)]);
        let Turn::Idle(Some(wait)) = turn(&mut h.w) else { panic!("it goes at once") };
        waits.push(wait.as_secs());
        h.clock.advance(wait);
    }
    assert_eq!(waits, [30, 60, 120, 240, 300, 300]);
}

/// Webex never says the time, and this computer's clock may be wrong: what isn't there may be, at a time
/// taken for before it was sent. It isn't sent again.
#[test]
fn without_webexs_time_nothing_is_proven_absent() {
    for hours in [0, 2] {
        let mut h = harness(account(3)).proving();
        h.read_first();
        let now = h.ms() - hours * 3_600_000;
        h.fake(|c| (c.clock, c.lost) = (now, Some("send")));
        h.send("s0", "webex-1", "ok");
        h.during(300);
        let left = if hours == 0 { vec![] } else { vec![unconfirmed("webex-1")] };
        assert_eq!((h.posts(), stand(&h.told())), (1, left), "{hours}");
    }
}

/// This computer's clock was put forward by a minute and some since Webex last said the time: what is there
/// seems to be from before it was sent. Nothing is proven, and it isn't sent again.
#[test]
fn a_clock_put_forward_as_it_goes_is_a_doubt() {
    for jump in [30, 61, 64, 90] {
        let mut h = ready().proving();
        let (start, clock) = (h.clock.now(), h.clock.clone());
        let webex = h.clock.unix();
        let now = move || webex + i64::try_from((clock.now() - start).as_secs()).unwrap();
        let time = now.clone();
        h.fake(|c| c.dated = Some(Box::new(now)));
        h.during(16);
        h.clock.sleep(jump);
        h.fake(|c| (c.clock, c.lost) = (time() * 1_000, Some("send")));
        h.send("s0", "webex-1", "ok");
        h.during(300);
        assert_eq!((h.posts(), h.posted("s0").len()), (1, 1), "{jump}");
        assert_eq!(stand(&h.told()), [unconfirmed("webex-1")], "{jump}");
    }
}

/// This computer's clock is three days behind Webex's: when a message was sent is said by Webex's. One of
/// two hours before, which nothing had read, isn't taken for it, and the one that went is found.
#[test]
fn webexs_clock_says_when_it_was_sent() {
    const WEBEX: i64 = 1_793_273_424_000;
    for there in [true, false] {
        let mut h = ready().proving();
        h.fake(|c| {
            c.dated = None;
            c.headers = vec![("Date".into(), "Thu, 29 Oct 2026 11:30:24 GMT".into())];
            c.clock = WEBEX + 1_000;
            if there { c.lost = Some("send") } else { c.cut = 1 }
        });
        h.during(16);
        h.fake(|c| {
            c.clock = WEBEX + 20_000;
            c.spaces[0].messages.insert(0, message("before", "ana", WEBEX - 7_200_000, "ok"));
        });
        h.send("s0", "webex-1", "ok");
        h.during(120);
        assert_eq!((h.posts(), h.posted("s0").len(), stand(&h.told())), (if there { 1 } else { 2 }, 2, vec![]));
    }
}
