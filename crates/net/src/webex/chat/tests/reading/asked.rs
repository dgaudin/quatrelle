// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How often Webex is asked: how many requests in any minute, and when nothing is.

use super::*;

/// How many requests were made by the end of each second of the next `secs`.
fn second_by_second(h: &mut Harness, secs: usize, mut each: impl FnMut(&mut Harness, usize)) -> Vec<usize> {
    let mut made = vec![h.asked().len()];
    for n in 0..secs {
        each(h, n);
        h.during(1);
        made.push(h.asked().len());
    }
    made
}

/// The most in any sixty seconds.
fn busiest(made: &[usize]) -> usize {
    made.iter().enumerate().map(|(i, n)| n - made[i.saturating_sub(60)]).max().unwrap()
}

/// Ten minutes with a conversation on screen, people writing in it and in ten others: 21 a minute at
/// most, whether the activity of the spaces says so or not, and every message arrives.
#[test]
fn ten_busy_minutes_stay_under_twenty_one_a_minute() {
    for moves in [true, false] {
        let mut h = harness(account(40));
        h.read_first();
        h.during(60);
        h.open("s0", true);
        h.during(60);
        h.told();
        let mut sent = 0;
        let made = second_by_second(&mut h, 600, |h, n| {
            if n % 20 == 0 && n < 400 {
                h.write(&format!("s{}", n / 20 % 11), &format!("b{n}"), "karim", 0, moves);
                sent += 1;
            }
        });
        let (total, most) = (made.last().unwrap() - made[0], busiest(&made));
        assert!(most <= 21, "activity follows {moves}: {most} in a minute");
        assert!(total <= 210, "{total}");
        assert!(moves || made.len() == 601);
        if moves {
            assert_eq!(news(&h.told()).len(), sent);
        }
    }
}

/// Nobody looks: the open space isn't read as it comes round, and Webex is asked 5 to 9 times a minute.
#[test]
fn in_the_background_the_open_space_isnt_polled() {
    let mut h = harness(account(5));
    h.read_first();
    h.open("s0", false);
    h.settle();
    let before = h.asked().len();
    assert_eq!(h.read_since(before - 1), ["s0"], "read once, as it was opened");
    let made = second_by_second(&mut h, 300, |_, _| {});
    assert!(busiest(&made) <= 9, "{}", busiest(&made));
    let polled = h.read_since(before).iter().filter(|s| *s == "s0").count();
    assert!(polled <= 3, "{polled} times in five minutes");
    // Back in front: every five seconds.
    h.open("s0", true);
    let before = h.asked().len();
    h.during(59);
    assert_eq!(h.read_since(before).iter().filter(|s| *s == "s0").count(), 12);
}

/// `Retry-After: 120`: nothing for two minutes, then the list and the open space half as often.
#[test]
fn asked_to_wait_then_twice_as_slow() {
    let mut h = harness(account(3));
    h.read_first();
    h.open("s0", true);
    h.during(20);
    h.told();
    h.fake(|c| (c.limited, c.limited_times) = (Some((0, Some("120".into()))), 1));
    h.during(5);
    let (before, said) = (h.asked().len(), status(&h.told()));
    let until = said[0].1.unwrap();
    assert!(said[0].0 == Status::UpToDate && (115..=120).contains(&(until - h.clock.unix())), "{said:?}");
    let left = u64::try_from(until - h.clock.unix()).unwrap();
    h.during(left - 1);
    assert_eq!(h.asked().len(), before, "nothing before");
    h.during(1);
    assert!(h.asked().len() > before);
    assert_eq!(status(&h.told()), [(Status::UpToDate, None)]);
    let before = h.asked().len();
    h.during(120);
    let asked = h.asked().split_off(before);
    let (lists, opens) = (asked.iter().filter(|c| c.contains("/rooms?")).count(), h.read_since(before).iter().filter(|s| *s == "s0").count());
    assert!((4..=5).contains(&lists) && (11..=13).contains(&opens), "{lists} {opens}");
}

/// Hostile, or broken: a space that fails for ever is asked for less and less, and the others are read.
#[test]
fn a_space_that_fails_holds_nothing_back() {
    for (code, body) in [(503, json!({})), (400, json!({})), (200, json!("<html>")), (200, json!({"items": 3}))] {
        let mut h = harness(account(4));
        h.read_first();
        let bad = format!("GET /v1/messages?roomId={}", space_id("s1"));
        h.fake(|c| c.instead = vec![(Box::leak(bad.clone().into_boxed_str()), code, body.clone())]);
        h.write("s1", "x", "karim", 0, true);
        let before = h.asked().len();
        h.during(1_800);
        let tried = h.asked().iter().skip(before).filter(|c| c.starts_with(&bad)).count();
        assert!((2..=8).contains(&tried), "{code}: {tried}");
        h.told();
        h.write("s2", "y", "karim", 0, true);
        h.during(60);
        assert_eq!(news(&h.told()).len(), 1, "{code}");
    }
}

/// The messages of a space refused (403): said, and tried again the next day.
#[test]
fn a_space_refused_is_said_and_tried_the_next_day() {
    let mut h = harness(account(4));
    let bad = format!("GET /v1/messages?roomId={}", space_id("s1"));
    h.fake(|c| c.instead = vec![(Box::leak(bad.clone().into_boxed_str()), 403, json!({}))]);
    h.during(130);
    assert!(row(&h.told(), "s1").unwrap().unreadable);
    h.open("s1", true);
    h.during(600);
    let told = h.told();
    assert!(told.iter().any(|e| matches!(e, Event::Opened { may_write: MayWrite::Unreadable, .. })), "{told:?}");
    let tried = |h: &Harness| h.asked().iter().filter(|c| c.starts_with(&bad)).count();
    assert_eq!(tried(&h), 1);
    h.fake(|c| c.instead.clear());
    h.clock.sleep(86_400);
    h.during(60);
    assert!(tried(&h) > 1 && !row(&h.told(), "s1").unwrap().unreadable);
}

/// The list refused: the permission is missing, which is said, and nothing is asked again soon.
#[test]
fn a_list_refused_is_a_permission_missing() {
    let mut h = harness(Chat { instead: vec![("GET /v1/rooms", 403, json!({}))], ..account(4) });
    h.during(500);
    assert_eq!(status(&h.told()), [(Status::PermissionMissing { scope: "spark:rooms_read".into() }, None)]);
    assert_eq!(h.asked().len(), 2);
    h.fake(|c| c.instead.clear());
    h.during(200);
    assert_eq!(status(&h.told()), [(Status::UpToDate, None)]);
}

/// Every kind of answer that isn't one, to everything, for an hour: it is asked seldom, and it rests.
#[test]
fn no_answer_makes_it_ask_without_end() {
    for start in ["GET /v1/rooms", "GET /v1/messages", "GET /v1/memberships", "GET /v1/people?"] {
        for (code, body) in
            [(400, json!({})), (404, json!({})), (500, json!({})), (302, json!({})), (200, json!({})), (200, json!("")), (200, json!({"items": []}))]
        {
            let mut h = harness(Chat { instead: vec![(start, code, body.clone())], ..account(12) });
            h.write("s1", "x", "stranger", 0, true);
            h.during(30);
            h.open("s0", true);
            h.job(Job::Older { chat: space_id("s0"), before: h.ms() });
            h.job(Job::People { ask: 1, query: "bru".into() });
            let made = second_by_second(&mut h, 200, |_, _| {});
            assert!(busiest(&made) <= 60, "{start} {code} {body}: {}", busiest(&made));
            let made = second_by_second(&mut h, 200, |_, _| {});
            assert!(busiest(&made) <= 21, "{start} {code} {body}: {}", busiest(&made));
        }
    }
}
