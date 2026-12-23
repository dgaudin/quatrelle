// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The list: what moved, what is gone, what is damaged, and where it stops.

use super::*;

/// A message of someone else, here and elsewhere.
#[test]
fn a_message_is_announced_once_and_mine_reads_the_space() {
    let mut h = harness(account(3));
    h.read_first();
    h.write("s2", "new", "karim", 5, true);
    h.during(20);
    let told = h.told();
    let n = news(&told);
    assert_eq!(n.len(), 1, "{told:?}");
    assert_eq!((n[0].sender.as_str(), n[0].external, n[0].mentions_me, n[0].text.as_str()), ("Karim Exemple", true, false, "Said new"));
    assert_eq!((n[0].chat_name.as_deref(), n[0].direct, n[0].message.clone()), (Some("Space s2"), false, message_id("new")));
    let r = row(&told, "s2").unwrap();
    assert_eq!((r.unread, r.last_line.as_str(), r.last_external), (1, "Karim: Said new", true));
    // From the user's phone: read so far.
    h.write("s2", "more", "bruno", 2, true);
    h.write("s2", "mine", "ana", 0, true);
    h.during(20);
    let told = h.told();
    assert_eq!((news(&told), row(&told, "s2").unwrap().unread), (vec![], 0));
    h.during(1_800);
    assert_eq!(news(&h.told()), []);
}

/// What moves without a message (an edit) is no unread message.
#[test]
fn an_activity_alone_makes_nothing_unread() {
    let mut h = harness(account(3));
    h.read_first();
    let now = h.ms();
    h.fake(|c| {
        c.spaces[1].at = now;
        c.spaces[1].messages[0]["text"] = json!("Forty percent");
        c.spaces[1].messages[0]["updated"] = json!(rfc3339(now));
    });
    h.during(20);
    let told = h.told();
    let r = row(&told, "s1").unwrap();
    assert_eq!((news(&told), r.unread, r.last_line.as_str()), (vec![], 0, "Bruno: Forty percent"));
}

/// A space that comes later: what was said in it since the list was last read is new, and no more.
#[test]
fn a_space_just_made_is_announced() {
    let mut h = harness(account(3));
    h.read_first();
    let now = h.ms();
    let mut direct = Space::new("d", "direct", "Bruno Lemaire", now);
    direct.members = everyone().iter().take(2).map(member).collect();
    direct.messages = vec![message("hello", "bruno", now, "Hello"), message("old", "bruno", T0, "Long ago")];
    h.fake(|c| c.spaces.push(direct));
    h.during(20);
    let told = h.told();
    let n = news(&told);
    assert_eq!((n.len(), n[0].direct, n[0].external, n[0].sender.as_str()), (1, true, false, "Bruno Lemaire"));
    let r = row(&told, "d").unwrap();
    assert_eq!((r.unread, r.name.as_str(), r.person), (1, "Bruno Lemaire", Some(id("PEOPLE", "bruno"))));
    assert_eq!(r.link.as_deref(), Some("webexteams://im?email=bruno@studio.example"));
}

/// The whole list, ten minutes later: one that isn't in it is gone, with its copy.
#[test]
fn a_space_left_goes_by_a_whole_list_alone() {
    let mut h = harness(account(8));
    h.read_first();
    h.open("s3", true);
    h.during(5);
    h.fake(|c| c.spaces.retain(|s| s.id != space_id("s3") && s.id != space_id("s7")));
    // The open one isn't there any more: the whole list is asked for at once, and says which are gone.
    h.during(10);
    let mut out = gone(&h.told());
    out.sort();
    assert_eq!(out, [space_id("s3"), space_id("s7")]);
    assert_eq!(h.w.open, None);
    let h = h.again();
    let rows = h.told().into_iter().find_map(|e| if let Event::Chats { rows, whole: true } = e { Some(rows.len()) } else { None });
    assert_eq!(rows, Some(6));
}

/// Hostile: a list cut short, empty, with a row nobody can name, or that stops at a link elsewhere: nobody
/// is gone.
#[test]
fn a_list_that_isnt_whole_takes_nothing_away() {
    let elsewhere = Some("<https://evil.example/v1/rooms?cursor=2>; rel=\"next\"".to_string());
    let around = Some("<{base}/rooms?sortBy=lastactivity&max=1000>; rel=\"next\"".to_string());
    // Six of the twelve, and one whose id isn't one.
    let mut some: Vec<Value> = (0..6).map(|n| json!({"id": space_id(&format!("s{n}")), "title": format!("Space s{n}"), "type": "group"})).collect();
    some.push(json!({"id": "a/b", "title": "x"}));
    for (what, link, instead) in [
        ("empty", None, Some((200, json!({"items": []})))),
        ("not a list", None, Some((200, json!({"items": {}})))),
        ("elsewhere", elsewhere, None),
        ("in a loop", around, None),
        ("a row without an id", None, Some((200, json!({"items": some})))),
    ] {
        let mut h = harness(account(12));
        h.read_first();
        let base = h.server.base.clone();
        h.fake(|c| {
            c.link = link.map(|l| l.replace("{base}", &base));
            c.instead = instead.into_iter().map(|(code, body)| ("GET /v1/rooms", code, body)).collect();
            c.spaces.truncate(6);
        });
        let before = h.asked().len();
        h.during(1_300);
        assert_eq!(gone(&h.told()), [""; 0], "{what}");
        let lists = h.asked().iter().skip(before).filter(|c| c.contains("/rooms?")).count();
        assert!(lists <= 130, "{what}: {lists}");
        assert!(h.calls().iter().all(|c| !c.contains("evil")));
        // Whole again: more than half at once are gone when a second list says so.
        h.fake(|c| (c.link, c.instead) = (None, Vec::new()));
        h.during(1_300);
        assert_eq!(gone(&h.told()).len(), 6, "{what}");
    }
}

/// A list of several pages: a space missing from one reading isn't gone, one missing from two is.
#[test]
fn a_list_in_pages_is_believed_the_second_time() {
    let mut h = harness(Chat { rooms_cap: 5, ..account(12) });
    h.read_first();
    // Skipped, as one that moves from a page to another may be: it answers all the same.
    let page = format!("GET /v1/messages?roomId={}", space_id("s6"));
    h.fake(|c| {
        c.instead = vec![(Box::leak(page.into_boxed_str()), 200, json!({"items": []}))];
        c.spaces.retain(|s| s.id != space_id("s6"));
    });
    h.during(590);
    assert_eq!(gone(&h.told()), [""; 0]);
    h.during(620);
    assert_eq!(gone(&h.told()), [space_id("s6")]);
}

/// Half of the spaces gone at once: by two lists in a row, not by one.
#[test]
fn half_of_the_spaces_arent_gone_by_one_list() {
    let mut h = harness(account(12));
    h.read_first();
    h.fake(|c| {
        c.instead = vec![("GET /v1/messages", 200, json!({"items": []}))];
        c.spaces.truncate(6);
    });
    h.during(590);
    assert_eq!(gone(&h.told()), [""; 0]);
    h.during(620);
    assert_eq!(gone(&h.told()).len(), 6);
}

/// Hostile: a member whose organisation isn't said, named as a colleague is: from outside.
#[test]
fn a_member_of_no_organisation_is_from_outside() {
    let mut chat = account(2);
    let mut other = member(&person("other", "Bruno Lemaire", "studio"));
    other.as_object_mut().unwrap().remove("personOrgId");
    chat.spaces[0].members = vec![member(&everyone()[0]), other];
    let mut h = harness(chat);
    h.read_first();
    assert!(h.w.sync.spaces.get(&space_id("s0")).unwrap().known.external);
    h.write("s0", "x", "other", 0, true);
    h.during(20);
    let told = h.told();
    assert_eq!(news(&told).iter().map(|n| (n.sender.as_str(), n.external)).collect::<Vec<_>>(), [("Bruno Lemaire", true)]);
    assert!(row(&told, "s0").unwrap().last_external);
}

/// The list goes on past its first page as far as what moved.
#[test]
fn everything_that_moved_is_listed_however_much() {
    let mut h = harness(Chat { rooms_cap: 5, ..account(25) });
    h.read_first();
    for n in 0..12 {
        h.write(&format!("s{n}"), &format!("n{n}"), "karim", 0, true);
    }
    let before = h.asked().len();
    h.during(60);
    assert_eq!(news(&h.told()).len(), 12, "{:?}", h.asked().split_off(before));
}

/// A row Webex couldn't open: its last title stays, or none is given; the others are read.
#[test]
fn a_damaged_row_leaves_the_others() {
    let sealed = json!({"title": "eyJhbGciOiJkaXIi", "type": null, "errors": {"title": {"code": "kms_failure"}}});
    let mut h = harness(account(3));
    h.fake(|c| c.spaces[2].odd = sealed.clone());
    h.read_first();
    h.fake(|c| (c.spaces[1].odd, c.spaces[2].at) = (sealed.clone(), h.ms()));
    h.write("s0", "good", "karim", 0, true);
    h.write("s1", "sealed", "karim", 0, true);
    h.during(30);
    let told = h.told();
    assert_eq!(news(&told).len(), 2);
    assert_eq!((row(&told, "s1").unwrap().name.as_str(), row(&told, "s0").unwrap().unread), ("Space s1", 1));
    let h = h.again();
    let told = h.told();
    assert_eq!((row(&told, "s2").unwrap().name.as_str(), row(&told, "s1").unwrap().name.as_str()), ("", "Space s1"));
}

/// Asleep eight hours: the list at once, then what moved, the last first; what is old is counted and
/// not announced.
#[test]
fn back_from_sleep_the_last_that_moved_comes_first() {
    let mut h = harness(account(12));
    h.read_first();
    h.clock.sleep(8 * 3_600);
    for (n, ago) in [(7, 7_200), (9, 660), (4, 30), (5, 3_600)] {
        h.write(&format!("s{n}"), &format!("w{n}"), "bruno", ago, true);
    }
    let before = h.asked().len();
    h.settle();
    assert_eq!(h.read_since(before)[..4], ["s4", "s9", "s5", "s7"]);
    let told = h.told();
    assert_eq!(news(&told).iter().map(|n| n.message.clone()).collect::<Vec<_>>(), [message_id("w4")], "eleven minutes is too long ago");
    for n in [4, 5, 7, 9] {
        assert_eq!(row(&told, &format!("s{n}")).unwrap().unread, 1);
    }
}

/// A computer whose clock is two days behind: Webex's own time, which its answers give, says what is of
/// now and what can't be.
#[test]
fn the_time_is_webexs() {
    let mut h = harness(account(3));
    let ahead = 172_800;
    h.fake(|c| c.headers = vec![("Date".into(), "Wed, 28 Oct 2026 07:33:20 GMT".into())]);
    h.read_first();
    h.write("s1", "new", "karim", -ahead, true);
    // From before the first list, by the same clock: read.
    h.write("s1", "old", "karim", 1_000 - ahead, true);
    let later = h.ms() + (ahead + 7_200) * 1_000;
    h.fake(|c| c.spaces[2].at = later);
    h.during(20);
    let told = h.told();
    assert_eq!(news(&told).iter().map(|n| n.message.clone()).collect::<Vec<_>>(), [message_id("new")]);
    let r = row(&told, "s1").unwrap();
    assert_eq!((r.unread, r.at), (1, Some(h.w.sync.spaces.get(&space_id("s1")).unwrap().newest.at)));
    assert!(h.w.sync.spaces.get(&space_id("s2")).unwrap().space.activity < later, "two hours past Webex's time is no time");
}

/// Hostile: ten thousand rows, a date in the year 9999. The most recent thousand are kept, and a date that
/// can't be holds nothing up.
#[test]
fn ten_thousand_spaces_are_a_thousand() {
    let rows = |from: usize| -> Vec<Value> {
        (from..from + 1_000)
            .map(|n| {
                let at = if n == 3 { "9999-12-31T23:59:59.999Z".to_string() } else { rfc3339(T0 - i64::try_from(n).unwrap() * 1_000) };
                json!({"id": space_id(&format!("s{n}")), "title": "x", "type": "group", "lastActivity": at})
            })
            .collect()
    };
    let mut h = harness(empty());
    let base = h.server.base.clone();
    h.fake(|c| {
        c.link = Some(format!("<{base}/rooms?cursor=1>; rel=\"next\""));
        c.instead = vec![
            ("GET /v1/rooms?sortBy", 200, json!({"items": rows(0)})),
            ("GET /v1/rooms?cursor", 200, json!({"items": rows(1_000)})),
            ("GET /v1/messages", 200, json!({"items": []})),
        ];
        c.headers = vec![("Link".into(), format!("<{base}/rooms?cursor=1>; rel=\"next\""))];
    });
    h.during(300);
    assert_eq!(h.w.sync.spaces.len(), 1_000);
    // No known date: the first to make room, and never the one read first for ever.
    assert_eq!(gone(&h.told()), [space_id("s3")]);
    assert!(h.w.sync.spaces.contains_key(&space_id("s1000")));
}

/// What is set here stays here, and is told at the next start.
#[test]
fn a_spaces_settings_are_kept_on_this_computer() {
    use quatrelle_model::pim::teams::{ChatSetting, NotifyLevel};
    let mut h = harness(account(3));
    h.read_first();
    let mute = h.clock.unix() + 100;
    for setting in [ChatSetting::Favorite(true), ChatSetting::Notify(NotifyLevel::Mentions), ChatSetting::MuteUntil(mute), ChatSetting::Hidden(true)]
    {
        h.job(Job::Keep { chat: space_id("s1"), setting });
    }
    let told = h.told();
    let r = row(&told, "s1").unwrap();
    assert!(r.favorite && r.muted && !r.hidden);
    let kept = |told: &[Event]| told.iter().rev().find_map(|e| if let Event::Kept { chats } = e { Some(chats.clone()) } else { None }).unwrap();
    let all = kept(&told);
    assert_eq!((all.len(), all[0].level, all[0].muted_until, all[0].favorite), (1, NotifyLevel::Mentions, mute, true));
    h.during(120);
    assert!(!row(&h.told(), "s1").unwrap().muted, "the mute ended");
    let h = h.again();
    assert_eq!(kept(&h.told()), all);
}
