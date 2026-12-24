// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of what is written here and goes to Webex, over the fake server. Here, what they share, and what
//! goes well or is refused; the rest by what it is about.

use quatrelle_model::pim::teams::{Block, ChatText, Mention, OUTBOX_CHAT_MAX, OutKind, OutState, Outgoing, Part, Run, Unsent};
use serde_json::Value;

use super::reading::*;
use super::*;
use crate::fake_webex::chat::Space;
use crate::webex::chat::outbox::{going_up, turn, uploaded};
use crate::webex::chat::worker::Turn;

mod changes;
mod direct;
mod kept;
mod lost;

pub(super) fn text(words: &str) -> NewText {
    NewText {
        body: ChatText { blocks: vec![Block { runs: vec![Run { text: words.into(), ..Run::default() }], ..Block::default() }] },
        mentions: Vec::new(),
    }
}

/// An account of three spaces, read, whose clock is the test's.
fn ready() -> Harness {
    ready_on(Store::memory())
}

fn ready_on(store: Store) -> Harness {
    let mut h = harness_on(store, serving(account(3)), Moved::new());
    let clock = h.clock.clone();
    h.fake(|c| c.dated = Some(Box::new(move || clock.unix())));
    h.read_first();
    h.on_time();
    h
}

impl Harness {
    /// The fake's clock is the test's.
    fn on_time(&self) {
        let now = self.ms();
        self.fake(|c| c.clock = now);
    }

    fn send(&mut self, name: &str, local: &str, words: &str) {
        self.job(Job::Send { chat: space_id(name), local: local.into(), text: text(words), reply_to: None, file: None });
    }

    /// What the user's messages of the space say, the oldest first, since the account's own.
    fn posted(&self, name: &str) -> Vec<String> {
        self.fake(|c| {
            let s = c.spaces.iter().find(|s| s.id == space_id(name)).unwrap();
            let mine = s.messages.iter().rev().filter(|m| m["personId"] == me().id && m["text"] != "Thank you");
            mine.map(|m| m["markdown"].as_str().or(m["text"].as_str()).unwrap_or_default().to_string()).collect()
        })
    }

    /// How many requests began so.
    fn count(&self, start: &str) -> usize {
        self.calls().iter().filter(|c| c.starts_with(start)).count()
    }

    pub(super) fn posts(&self) -> usize {
        self.count("POST /v1/messages")
    }
}

/// Everything going out, as it was last told; none: nothing was.
fn last(told: &[Event]) -> Option<Vec<Outgoing>> {
    told.iter().rev().find_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing.clone()) } else { None })
}

/// Where each stands, as it was last told.
fn stand(told: &[Event]) -> Vec<(String, OutState)> {
    last(told).expect("nothing told of the outbox").into_iter().map(|o| (o.local, o.state)).collect()
}

fn not_sent(local: &str, reason: Unsent, code: Option<&str>) -> (String, OutState) {
    (local.into(), OutState::NotSent { reason, code: code.map(str::to_string) })
}

/// The messages told of the open space, by their words.
fn shown(told: &[Event]) -> Vec<String> {
    let of = |e: &Event| if let Event::Messages { messages, .. } = e { messages.clone() } else { Vec::new() };
    told.iter().flat_map(of).map(|m| m.body.plain()).collect()
}

#[test]
fn a_message_goes_once_and_is_shown() {
    let mut h = ready();
    h.open("s1", true);
    h.settle();
    h.told();
    h.send("s1", "webex-1", "Thirty-five percent");
    assert_eq!(stand(&h.told()), [("webex-1".to_string(), OutState::Waiting)], "told as soon as it is taken");
    h.settle();
    let told = h.told();
    let states: Vec<usize> = told.iter().filter_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing.len()) } else { None }).collect();
    assert_eq!((states, stand(&told), shown(&told)), (vec![1, 0], vec![], vec!["Thirty-five percent".to_string()]));
    assert_eq!((h.posted("s1"), h.posts()), (vec!["Thirty-five percent".to_string()], 1));
    // It is read so far, and never announced.
    assert_eq!((row(&told, "s1").unwrap().unread, news(&told)), (0, vec![]));
    h.during(120);
    assert_eq!((h.posts(), last(&h.told())), (1, None));
}

/// The words as they were typed, a look and a mention as Webex takes them, and what it answers.
#[test]
fn a_message_says_its_looks_whom_it_mentions_and_what_it_answers() {
    let mut h = ready();
    let mut t = text("Yes ");
    t.body.blocks[0].runs.push(Run { text: "Karim".into(), mention: Some(0), ..Run::default() });
    t.mentions.push(Mention { id: 0, text: "Karim".into(), user_id: Some(id("PEOPLE", "karim")) });
    h.job(Job::Send { chat: space_id("s0"), local: "webex-1".into(), text: t, reply_to: Some(message_id("s0-1")), file: None });
    h.send("s0", "webex-2", "<@all> **no**");
    h.settle();
    let (first, second) = h.fake(|c| (c.spaces[0].messages[1].clone(), c.spaces[0].messages[0].clone()));
    assert_eq!(
        (&first["markdown"], &first["parentId"]),
        (&json!(format!("Yes <@personId:{}|Karim>", id("PEOPLE", "karim"))), &json!(message_id("s0-1")))
    );
    assert_eq!((&second["text"], &second["markdown"], &second["parentId"]), (&json!("<@all> **no**"), &Value::Null, &Value::Null));
}

/// Each space has its order; one that waits doesn't hold another, nor does one that wasn't sent hold the
/// next.
#[test]
fn each_space_has_its_own_order() {
    let mut h = ready().proving();
    h.fake(|c| c.cut = 1);
    for (space, local, words) in [("s0", "webex-1", "one"), ("s0", "webex-2", "two"), ("s1", "webex-3", "three")] {
        h.send(space, local, words);
    }
    h.settle();
    assert_eq!((h.posted("s0"), h.posted("s1")), (vec![], vec!["three".to_string()]));
    h.during(70);
    assert_eq!(h.posted("s0"), ["one", "two"]);
    // Refused: the next goes on.
    h.fake(|c| c.instead = vec![("POST /v1/messages", 400, json!({"message": "Secret words of Webex"}))]);
    h.send("s0", "webex-4", "four");
    h.settle();
    h.fake(|c| c.instead.clear());
    h.send("s0", "webex-5", "five");
    h.settle();
    assert_eq!(stand(&h.told()), [not_sent("webex-4", Unsent::Refused, Some("HTTP 400"))]);
    assert_eq!(h.posted("s0"), ["one", "two", "five"]);
    // Sent again as its writer says, or let go.
    h.job(Job::Retry { local: "webex-4".into() });
    h.settle();
    assert_eq!((stand(&h.told()), h.posted("s0").len(), h.posts()), (vec![], 4, 7));
}

/// Webex asks to wait: nothing went, it is waited out, then it goes, once.
#[test]
fn webex_asking_to_wait_puts_it_off() {
    let mut h = ready();
    h.fake(|c| (c.limited, c.limited_times) = (Some((c.asked, Some("120".into()))), 1));
    h.send("s0", "webex-1", "ok");
    h.settle();
    let told = h.told();
    assert_eq!((stand(&told), h.posts()), (vec![("webex-1".to_string(), OutState::Waiting)], 1));
    assert_eq!(status(&told), [(Status::UpToDate, Some(h.clock.unix() + 120))]);
    h.during(110);
    assert_eq!(h.posts(), 1);
    h.on_time();
    h.during(20);
    assert_eq!((h.posted("s0"), h.posts(), stand(&h.told())), (vec!["ok".to_string()], 2, vec![]));
}

/// Nobody is there: it never went, and waits for as long as it takes, whatever the tries.
#[test]
fn a_message_waits_for_webex_to_be_there() {
    let mut h = ready();
    // A port nothing answers at: that of a server gone may be another test's by now.
    h.w.api = Api::new("http://127.0.0.1:1/v1", h.w.api.access.clone(), &me().id);
    h.send("s0", "webex-1", "ok");
    h.during(3_600);
    let told = h.told();
    assert_eq!(stand(&told), [("webex-1".to_string(), OutState::Waiting)]);
    assert!(matches!(status(&told).first(), Some((Status::Offline, Some(_)))));
    // Not sent yet: it can still be let go.
    h.job(Job::Discard { local: "webex-1".into() });
    assert_eq!(stand(&h.told()), []);
}

#[test]
fn a_refusal_says_why() {
    let mut h = ready();
    for (status, reason) in [(403, Unsent::Refused), (404, Unsent::Left), (413, Unsent::TooLong), (400, Unsent::Refused), (415, Unsent::Refused)] {
        h.fake(|c| c.instead = vec![("POST /v1/messages", status, json!({}))]);
        h.send("s0", "webex-1", "ok");
        h.settle();
        assert_eq!(stand(&h.told()), [not_sent("webex-1", reason, Some(&format!("HTTP {status}")))]);
        h.job(Job::Discard { local: "webex-1".into() });
        assert_eq!(stand(&h.told()), []);
    }
    assert_eq!(h.posts(), 5, "none was tried again");
}

/// The space was left: it is said, and nothing of it is lost.
#[test]
fn a_message_to_a_space_that_was_left_stays() {
    let mut h = ready();
    h.fake(|c| c.spaces.retain(|s| s.id != space_id("s1")));
    h.send("s1", "webex-1", "Anyone?");
    h.during(700);
    let out = last(&h.told()).unwrap();
    assert_eq!((out[0].body.plain(), out[0].state.clone()), ("Anyone?".to_string(), not_sent("", Unsent::Left, Some("HTTP 404")).1));
}

/// What can't be taken is told, with its words, and asks nothing of Webex. It isn't kept on the disk; sent
/// again, it is looked at anew.
#[test]
fn what_cant_be_taken_is_told() {
    let mut h = ready();
    let long = "x".repeat(7_440);
    let dir = packed("webex-not-taken").root().join("nothing.txt").to_string_lossy().into_owned();
    let file = |path: &str| Some(Part::File { path: path.into() });
    for (chat, words, file, why) in [
        (space_id("s0"), long.as_str(), None, Unsent::TooLong),
        (space_id("s0"), "  ", None, Unsent::Refused),
        ("a/../b".into(), "ok", None, Unsent::Refused),
        (space_id("s0"), "ok", file(&dir), Unsent::FileGone),
        (space_id("s0"), "ok", file("/"), Unsent::FileGone),
    ] {
        h.job(Job::Send { chat, local: "webex-1".into(), text: text(words), reply_to: None, file });
        h.settle();
        let out = last(&h.told()).unwrap();
        assert_eq!((out.len(), out[0].seq, &out[0].state), (1, 0, &not_sent("", why, None).1), "{words:.9}");
        assert_eq!(out[0].body.plain(), words);
    }
    h.job(Job::Retry { local: "webex-1".into() });
    assert_eq!(stand(&h.told()), [not_sent("webex-1", Unsent::FileGone, None)]);
    h.job(Job::Discard { local: "webex-1".into() });
    assert_eq!((stand(&h.told()), h.posts()), (vec![], 0));
    // Exactly as long as Webex takes.
    h.send("s0", "webex-2", &"x".repeat(7_439));
    h.settle();
    assert_eq!((stand(&h.told()), h.posts()), (vec![], 1));
}

#[test]
fn a_space_takes_fifty_at_a_time() {
    let mut h = ready();
    h.w.hear(Msg::Offline(true));
    for n in 0..=OUTBOX_CHAT_MAX {
        h.send("s0", &format!("webex-{n}"), &format!("n{n}"));
    }
    h.send("s1", "webex-x", "another space");
    let out = stand(&h.told());
    let refused: Vec<_> = out.iter().filter(|(_, s)| *s != OutState::Waiting).cloned().collect();
    assert_eq!((out.len(), refused), (OUTBOX_CHAT_MAX + 2, vec![not_sent("webex-50", Unsent::TooMany, None)]));
    assert_eq!(h.posts(), 0);
    h.w.hear(Msg::Offline(false));
    h.on_time();
    h.during(180);
    let sent: Vec<String> = (0..50).map(|n| format!("n{n}")).collect();
    assert_eq!((h.posted("s0"), h.posted("s1").len()), (sent, 1));
}
