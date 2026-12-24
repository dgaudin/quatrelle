// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's listings behind what was just done, one of them more than another: what they don't show yet is
//! neither read, nor gone.

use super::*;

/// The space `name` moved now, by its activity, and none of its messages shows what moved it.
fn moved(h: &Harness, name: &str) {
    let now = h.ms();
    h.fake(|c| c.spaces.iter_mut().find(|s| s.id == space_id(name)).unwrap().at = now);
}

/// How many times the space `name` was read since the first `n` requests.
fn reads(h: &Harness, n: usize, name: &str) -> usize {
    h.read_since(n).iter().filter(|s| *s == name).count()
}

/// Time goes on until the space `name` is read, by the second; how long it took.
fn until_read(h: &mut Harness, name: &str) -> i64 {
    let n = h.asked().len();
    for took in 1..=60 {
        h.during(1);
        if reads(h, n, name) > 0 {
            return took;
        }
    }
    panic!("never read");
}

/// The list says that a space moved, and the page read at once hasn't the message yet: it is read again
/// within the minute, the message is announced, and unread.
#[test]
fn a_message_shown_after_the_activity_is_announced_within_the_minute() {
    for late in [1, 20, 40] {
        let mut h = harness(account(30));
        h.read_first();
        moved(&h, "s17");
        let read = until_read(&mut h, "s17");
        h.during(late);
        h.told();
        let ago = read + i64::try_from(late).unwrap();
        h.write("s17", "late", "karim", ago, false);
        h.during(76 - u64::try_from(ago).unwrap());
        let told = h.told();
        assert_eq!(news(&told).iter().map(|n| n.message.clone()).collect::<Vec<_>>(), [message_id("late")], "shown {late} s after it was read");
        assert_eq!(row(&told, "s17").unwrap().unread, 1);
    }
}

/// What moved it may be no message (someone joined): it is read again twice, and left to its turn.
#[test]
fn an_activity_no_message_explains_is_asked_about_three_times() {
    let mut h = harness(account(30));
    h.read_first();
    let n = h.asked().len();
    moved(&h, "s17");
    h.during(90);
    assert_eq!(reads(&h, n, "s17"), 3, "{:?}", h.read_since(n));
    // Then as the others are: a quarter of an hour each.
    let n = h.asked().len();
    h.during(600);
    assert!(reads(&h, n, "s17") <= 1, "{:?}", h.read_since(n));
    let r = h.w.sync.spaces.get(&space_id("s17")).unwrap();
    assert_eq!(r.seen, r.space.activity);
    // One that moved long ago (the computer slept) shows all it has: once.
    h.fake(|c| c.spaces[20].at = h.ms() + 3_600_000);
    h.clock.sleep(7_200);
    let n = h.asked().len();
    h.during(90);
    assert_eq!(reads(&h, n, "s20"), 1, "{:?}", h.read_since(n));
}

/// On screen it is read every five seconds, which says no sooner that nothing more comes: left meanwhile,
/// it is read again.
#[test]
fn one_left_before_its_message_shows_is_read_again() {
    let mut h = harness(account(30));
    h.read_first();
    h.open("s17", true);
    h.during(5);
    moved(&h, "s17");
    h.during(20);
    h.open("s3", true);
    h.during(5);
    h.told();
    h.write("s17", "late", "karim", 25, false);
    h.during(50);
    assert_eq!(news(&h.told()).len(), 1);
}

/// Quatrelle ended in that minute: the next start reads it again.
#[test]
fn a_space_not_read_as_far_as_it_moved_is_read_at_the_next_start() {
    let mut h = harness(account(30));
    h.read_first();
    moved(&h, "s17");
    let read = until_read(&mut h, "s17");
    let mut h = h.again();
    h.write("s17", "late", "karim", read, false);
    let n = h.asked().len();
    h.during(20);
    assert!(reads(&h, n, "s17") >= 1);
    assert_eq!(news(&h.told()).len(), 1);
}

/// Hostile, or a world where the activity never matches: ten spaces that move without end keep the readings
/// within what they may cost, and hold back no message of another.
#[test]
fn activities_without_messages_cost_no_more_than_the_rest() {
    let mut h = harness(account(40));
    h.read_first();
    h.open("s0", true);
    h.during(60);
    h.told();
    let mut made = vec![h.asked().len()];
    for n in 0..600 {
        if n % 10 == 0 {
            moved(&h, &format!("s{}", 1 + n / 10 % 10));
        }
        if n == 300 {
            h.write("s30", "theirs", "karim", 0, true);
        }
        h.during(1);
        made.push(h.asked().len());
        if n == 420 {
            assert_eq!(news(&h.told()).len(), 1, "within two minutes");
        }
    }
    let busiest = made.iter().enumerate().map(|(i, n)| n - made[i.saturating_sub(60)]).max().unwrap();
    assert!(busiest <= 21, "{busiest} in a minute");
}

/// A conversation begun by someone else, that the list had later than it was read last: its first message
/// is unread and announced, by the row the list gives or by the space asked for on its own. One the user
/// is added to is read as far as it went before.
#[test]
fn the_first_message_of_a_conversation_the_list_had_late_is_new() {
    for on_its_own in [false, true] {
        let mut h = harness(account(3));
        h.read_first();
        let mut direct = Space::new("d", "direct", "Bruno Lemaire", h.ms());
        direct.members = everyone().iter().take(2).map(member).collect();
        direct.messages = vec![message("hello", "bruno", h.ms(), "Hello"), message("old", "bruno", h.ms() - 3_600_000, "Before")];
        let mut long_ago = group("g", h.ms() - 3_600_000, &[("karim", "Long ago")]);
        long_ago.title = "Terrace".into();
        // The list is read twice without it.
        h.during(31);
        assert!(h.w.sync.list_at() > direct.at);
        h.fake(|c| c.spaces.extend([direct, long_ago]));
        if on_its_own {
            crate::webex::chat::sync::known_soon(&mut h.w, &space_id("d"));
        }
        h.during(20);
        let told = h.told();
        assert_eq!(news(&told).iter().map(|n| n.message.clone()).collect::<Vec<_>>(), [message_id("hello")], "on its own: {on_its_own}");
        assert_eq!((row(&told, "d").unwrap().unread, row(&told, "g").unwrap().unread), (1, 0));
    }
}

/// A conversation just made, met before any list had it: the whole list read next may not have it yet, and
/// doesn't close it. Left for good, it goes by a later one.
#[test]
fn a_conversation_just_made_isnt_gone_by_a_list_that_is_behind() {
    let mut h = harness(account(6));
    h.read_first();
    let rows: Vec<Value> = (0..6).map(|n| json!({"id": space_id(&format!("s{n}")), "title": format!("Space s{n}"), "type": "group"})).collect();
    let whole = |h: &Harness| h.asked().iter().filter(|c| c.contains("max=1000")).count();
    // Just before the next whole list.
    h.during(460);
    let before = whole(&h);
    let mut made = group("made", h.ms(), &[("ana", "Hello")]);
    made.at = h.ms();
    h.fake(|c| {
        c.spaces.push(made);
        c.instead = vec![("GET /v1/rooms?", 200, json!({"items": rows}))];
    });
    h.open("made", true);
    h.during(20);
    assert_eq!(whole(&h), before + 1, "the whole list was read");
    let told = h.told();
    assert_eq!((gone(&told), h.w.open.clone()), (vec![], Some(space_id("made"))));
    h.during(620);
    assert_eq!(gone(&h.told()), [space_id("made")]);
}
