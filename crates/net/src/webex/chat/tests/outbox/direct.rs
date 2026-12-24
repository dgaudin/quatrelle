// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! New one-to-one conversations.

use super::*;

impl Harness {
    fn start(&mut self, local: &str, to: DirectTo, words: &str) {
        self.job(Job::StartDirect { local: local.into(), to, text: text(words) });
    }

    /// What the conversations of two say.
    fn directs(&self) -> Vec<(String, usize)> {
        self.fake(|c| c.spaces.iter().filter(|s| s.kind == "direct").map(|s| (s.id.clone(), s.messages.len())).collect())
    }
}

fn karim() -> DirectTo {
    DirectTo::Person(id("PEOPLE", "karim"))
}

fn started(told: &[Event]) -> Vec<(String, Result<String, NotCreated>)> {
    told.iter().filter_map(|e| if let Event::Started { local, result } = e { Some((local.clone(), result.clone())) } else { None }).collect()
}

fn made() -> String {
    space_id("direct-3")
}

#[test]
fn a_first_message_makes_the_conversation() {
    for to in [karim(), DirectTo::Address("karim@fabrikam.example".into())] {
        let mut h = ready();
        h.start("webex-1", to, "Hello");
        h.settle();
        let told = h.told();
        assert_eq!((started(&told), stand(&told)), (vec![("webex-1".into(), Ok(made()))], vec![]));
        assert_eq!((h.directs(), h.posts()), (vec![(made(), 1)], 1));
        h.job(Job::Open { chat: Some(made()), focused: true });
        h.during(10);
        assert_eq!(shown(&h.told()), ["Hello", "Hello"], "from the copy, then from Webex");
    }
}

/// The answer lost: the conversation it made is found, though another says the same to someone else.
#[test]
fn a_lost_one_is_found_with_the_right_person() {
    let mut h = ready();
    let now = h.ms();
    h.fake(|c| {
        let mut other = Space::new("bruno", "direct", "Bruno Lemaire", now + 9_000);
        other.members = [&c.people[0], &c.people[1]].map(member).to_vec();
        other.messages = vec![message("same", "ana", now + 1, "Hello")];
        c.spaces.push(other);
        c.lost = Some("send");
    });
    h.start("webex-1", karim(), "Hello");
    h.settle();
    assert_eq!(started(&h.told()), []);
    h.during(8);
    let told = h.told();
    assert_eq!((started(&told), stand(&told)), (vec![("webex-1".into(), Ok(space_id("direct-4")))], vec![]));
    h.during(600);
    assert_eq!((h.directs().len(), h.posts()), (2, 1));
}

/// The same words said to someone else aren't it.
#[test]
fn one_said_to_someone_else_isnt_it() {
    let mut h = ready();
    let now = h.ms();
    h.fake(|c| {
        let mut other = Space::new("bruno", "direct", "Bruno Lemaire", now + 9_000);
        other.members = [&c.people[0], &c.people[1]].map(member).to_vec();
        other.messages = vec![message("same", "ana", now + 2_000, "Hello")];
        c.spaces.push(other);
        c.cut = 1;
    });
    h.start("webex-1", karim(), "Hello");
    h.during(60);
    assert_eq!((started(&h.told()), h.posts()), (vec![("webex-1".into(), Err(NotCreated::Unconfirmed))], 1));
}

/// Not found: never sent again unasked, and the window is told so.
#[test]
fn one_that_isnt_found_isnt_sent_again() {
    let mut h = ready();
    h.fake(|c| c.cut = 1);
    h.start("webex-1", karim(), "Hello");
    h.during(600);
    let told = h.told();
    assert_eq!((started(&told), stand(&told)), (vec![("webex-1".into(), Err(NotCreated::Unconfirmed))], vec![]));
    assert_eq!((h.directs().len(), h.posts()), (0, 1));
}

/// Quatrelle ends before the answer: looked for as it starts again; not found, it is kept and told, as no
/// window waits for it.
#[test]
fn one_going_as_quatrelle_ended_is_looked_for() {
    for there in [true, false] {
        let mut h = ready();
        h.fake(|c| if there { c.lost = Some("send") } else { c.cut = 1 });
        h.start("webex-1", karim(), "Hello");
        h.settle();
        let mut h = h.again();
        h.during(60);
        let left = if there { vec![] } else { vec![not_sent("webex-1", Unsent::Unconfirmed, None)] };
        assert_eq!((stand(&h.told()), h.posts(), h.directs().len()), (left, 1, usize::from(there)));
        if !there {
            h.on_time();
            h.job(Job::Retry { local: "webex-1".into() });
            h.during(10);
            assert_eq!((stand(&h.told()), h.posts(), h.directs().len()), (vec![], 2, 1));
        }
    }
}

/// It goes now or the window is told: nothing of it is kept to go later.
#[test]
fn one_that_cant_go_now_is_said() {
    let mut h = ready();
    for (status, why) in [(400, NotCreated::Refused), (404, NotCreated::Refused), (403, NotCreated::Refused)] {
        h.fake(|c| c.instead = vec![("POST /v1/messages", status, json!({}))]);
        h.start("webex-1", karim(), "Hello");
        h.settle();
        let told = h.told();
        assert_eq!((started(&told), stand(&told)), (vec![("webex-1".into(), Err(why))], vec![]), "{status}");
    }
    let before = h.posts();
    for to in [DirectTo::Address("karim".into()), DirectTo::Person("a/b".into())] {
        h.start("webex-1", to, "Hello");
        assert_eq!(started(&h.told()), [("webex-1".into(), Err(NotCreated::Refused))]);
    }
    h.fake(|c| (c.limited, c.limited_times) = (Some((c.asked, Some("60".into()))), 1));
    h.fake(|c| c.instead.clear());
    h.start("webex-1", karim(), "Hello");
    h.settle();
    assert_eq!(started(&h.told()), [("webex-1".into(), Err(NotCreated::TooMany))]);
    h.start("webex-2", karim(), "Hello");
    assert_eq!(started(&h.told()), [("webex-2".into(), Err(NotCreated::Offline))]);
    h.during(300);
    assert_eq!((h.posts(), h.directs()), (before + 1, vec![]));
}
