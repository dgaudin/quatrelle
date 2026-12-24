// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is of another organisation, and what is said while that isn't known: never that they aren't.

use super::*;

const MEMBERS: &str = "GET /v1/memberships";

fn asks(h: &Harness, n: usize) -> usize {
    h.asked().iter().skip(n).filter(|c| c.starts_with(MEMBERS)).count()
}

/// A conversation with `who`, who wrote last at `at`; its title is the name they chose.
fn direct(name: &str, who: usize, at: i64) -> Space {
    let all = everyone();
    let mut d = Space::new(name, "direct", all[who]["displayName"].as_str().unwrap(), at);
    d.members = vec![member(&all[0]), member(&all[who])];
    d.messages = vec![message(&format!("{name}-1"), ["ana", "bruno", "karim"][who], at, "Hello")];
    d
}

/// A conversation of two whose members aren't read isn't called by the name the other chose: by their
/// address once a message gives it, and until then it says that nobody checked. Read, it is their name, and
/// "External" if they are.
#[test]
fn a_conversation_of_two_is_an_address_until_its_members_are_read() {
    let mut chat = account(32);
    let old = T0 + 1_000;
    chat.spaces.extend([direct("b", 1, old), direct("k", 2, old - 1_000)]);
    let mut h = harness(chat);
    h.during(130);
    let told = h.told();
    let is = |told: &[Event], name: &str| {
        let r = row(told, name).unwrap();
        (r.name, r.external, r.unchecked, r.person, r.link)
    };
    assert_eq!(is(&told, "b"), ("Bruno Lemaire".into(), false, true, None, None));
    h.during(60);
    // Its messages come, not its members.
    h.fake(|c| c.instead = vec![(MEMBERS, 500, json!({}))]);
    for (name, who) in [("b", "bruno"), ("k", "karim")] {
        h.write(name, &format!("{name}-2"), who, 0, true);
    }
    h.during(20);
    let told = h.told();
    let n = news(&told);
    assert!(n.len() == 2 && n.iter().all(|n| n.external && n.sender.ends_with("@studio.example")), "{n:?}");
    for (name, who) in [("b", "bruno"), ("k", "karim")] {
        let link = Some(format!("webexteams://im?email={who}@studio.example"));
        assert_eq!(is(&told, name), (format!("{who}@studio.example"), false, true, Some(id("PEOPLE", who)), link));
    }
    // Mine last: the other's address still.
    h.write("b", "b-3", "ana", 0, true);
    h.during(20);
    assert_eq!(is(&h.told(), "b").0, "bruno@studio.example");
    h.fake(|c| c.instead.clear());
    h.open("b", true);
    h.during(300);
    h.open("k", true);
    h.during(300);
    let told = h.told();
    assert_eq!((is(&told, "b").0.as_str(), is(&told, "b").1, is(&told, "b").2), ("Bruno Lemaire", false, false));
    assert_eq!((is(&told, "k").0.as_str(), is(&told, "k").1, is(&told, "k").2), ("Karim Exemple", true, false));
    // Karim left: only the title Webex keeps says who it was with.
    h.fake(|c| c.spaces.iter_mut().find(|s| s.id == space_id("k")).unwrap().members.truncate(1));
    h.clock.advance(Duration::from_secs(3_600));
    h.during(20);
    assert_eq!((is(&h.told(), "k").1, is(&told, "k").0.as_str()), (false, "Karim Exemple"));
    assert!(h.w.sync.spaces.get(&space_id("k")).unwrap().unchecked());
}

/// The members of the rows on screen are read, those of the others aren't, at the pace of the rest: with a
/// conversation on screen too.
#[test]
fn the_members_of_the_rows_on_screen_are_read() {
    for open in [false, true] {
        let mut h = harness(account(60));
        h.read_first();
        if open {
            h.open("s0", true);
        }
        h.during(60);
        h.told();
        let shown: Vec<String> = (40..50).map(|n| space_id(&format!("s{n}"))).chain([space_id("never"), space_id("s3")]).collect();
        let before = h.asked().len();
        h.job(Job::Shown { chats: shown.clone() });
        // Those of this very moment aren't of the minute that ends with it.
        h.settle();
        let mut made = vec![h.asked().len()];
        for _ in 0..if open { 180 } else { 60 } {
            h.during(1);
            made.push(h.asked().len());
        }
        let told = h.told();
        for n in 40..50 {
            let r = row(&told, &format!("s{n}")).unwrap_or_else(|| panic!("s{n}, a conversation open: {open}"));
            assert_eq!((r.members, r.external, r.unchecked), (3, true, false));
        }
        assert!(asks(&h, before) <= 13, "each once: {}", asks(&h, before));
        let busiest = made.iter().enumerate().map(|(i, n)| n - made[i.saturating_sub(60)]).max().unwrap();
        assert!(busiest <= 21, "{busiest} in a minute, a conversation open: {open}");
        // Told again, nothing is asked again; nor is a space the copy hasn't.
        let before = h.asked().len();
        h.job(Job::Shown { chats: shown.clone() });
        h.during(120);
        let asked = h.asked().split_off(before);
        assert!(!asked.iter().any(|c| c.starts_with(MEMBERS) && shown.iter().any(|id| c.contains(&format!("roomId={id}&")))), "{asked:?}");
        assert!(!h.asked().iter().any(|c| c.contains(&space_id("never"))));
    }
}

/// Members that can't be read are asked for again, less and less often, and within the hour; whether they
/// were read once or never. The messages come meanwhile.
#[test]
fn members_that_cant_be_read_are_asked_for_again_within_the_hour() {
    for (name, code) in [("s35", 500), ("s1", 403), ("s35", 200)] {
        let mut h = harness(account(40));
        h.read_first();
        h.fake(|c| c.instead = vec![(MEMBERS, code, json!({"items": []}))]);
        h.open(name, true);
        h.clock.advance(Duration::from_secs(3_600));
        h.during(1);
        let before = h.asked().len();
        h.during(3_500);
        let n = h.asked().iter().skip(before).filter(|c| c.starts_with(MEMBERS) && c.contains(&space_id(name))).count();
        assert!((4..=8).contains(&n), "{name}, {code}: {n} in an hour");
        h.write(name, "x", "karim", 0, true);
        h.told();
        h.during(20);
        assert_eq!(said(&h.told()).len(), 1);
        // Webex answers again.
        h.fake(|c| {
            c.instead.clear();
            c.spaces.iter_mut().find(|s| s.id == space_id(name)).unwrap().members.truncate(2);
        });
        h.during(1_900);
        let r = h.w.sync.spaces.get(&space_id(name)).unwrap();
        assert_eq!((r.known.count, r.known.external), (2, false), "{name}, {code}");
    }
}

/// More members than are read: "External" when one of those read is, else that not all of them were checked.
#[test]
fn a_space_with_more_members_than_are_read_says_so() {
    for outsider in [false, true] {
        let mut chat = account(1);
        let of = |n: usize| member(&person(&format!("p{n}"), &format!("Person {n}"), if n == 7 && outsider { "fabrikam" } else { "studio" }));
        chat.spaces[0].members = everyone().iter().take(1).map(member).chain((1..=500).map(of)).collect();
        let mut h = harness(chat);
        h.during(130);
        let r = row(&h.told(), "s0").unwrap();
        assert_eq!((r.members, r.external, r.unchecked), (500, outsider, !outsider));
    }
}

/// Scrolling up through what people who left wrote asks for the members no more than once; one who wrote
/// since they were read may have joined.
#[test]
fn who_wrote_before_the_members_were_read_asks_for_them_no_more() {
    let mut chat = account(1);
    let at = chat.spaces[0].at;
    chat.people.extend((0..500).map(|n| person(&format!("left{n}"), &format!("Left {n}"), "studio")));
    chat.spaces[0].messages = (0..500).map(|n| message(&format!("m{n}"), &format!("left{n}"), at - n * 60_000, &format!("Text {n}"))).collect();
    let mut h = harness(chat);
    h.read_first();
    h.open("s0", true);
    h.during(60);
    let before = h.asked().len();
    h.told();
    for page in 1..5 {
        h.job(Job::Older { chat: space_id("s0"), before: at - page * 99 * 60_000 });
        h.during(60);
    }
    assert_eq!(asks(&h, before), 0);
    let named = changed(&h.told());
    let left = |m: &ChatMessage| matches!(&m.sender, quatrelle_model::pim::teams::Sender::User { name, .. } if name.starts_with("Left "));
    assert!(named.len() > 300 && named.iter().all(left), "the directory names them: {}", named.len());
    h.write("s0", "new", "zoe", 0, true);
    h.during(60);
    assert_eq!(asks(&h, before), 1);
}
