// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's own messages edited and deleted.

use super::*;

impl Harness {
    fn edit(&mut self, local: &str, message: &str, words: &str) {
        self.job(Job::Edit { chat: space_id("s0"), local: local.into(), message: message_id(message), created: 1, text: text(words) });
    }

    fn delete(&mut self, local: &str, message: &str) {
        self.job(Job::Delete { chat: space_id("s0"), local: local.into(), message: message_id(message), created: 1 });
    }

    /// The words of the message in the copy; none: it is deleted there.
    fn kept(&self, name: &str) -> Option<String> {
        let m = self.w.copy.message(&self.w.sync.spaces[&space_id("s0")], &message_id(name)).unwrap();
        m.deleted.is_none().then(|| m.body.plain())
    }
}

fn changed(told: &[Event]) -> Vec<(String, bool)> {
    let of = |e: &Event| if let Event::Changed { messages, .. } = e { messages.clone() } else { Vec::new() };
    told.iter().flat_map(of).map(|m| (m.body.plain(), m.deleted.is_some())).collect()
}

#[test]
fn an_edit_and_a_deletion_are_made_and_shown() {
    let mut h = ready();
    h.open("s0", true);
    h.settle();
    h.told();
    h.edit("webex-1", "s0-2", "Thank you all");
    assert_eq!(last(&h.told()).unwrap()[0].what, OutKind::Edit { message: message_id("s0-2"), created: 1 });
    h.settle();
    let told = h.told();
    assert_eq!((stand(&told), changed(&told), h.kept("s0-2")), (vec![], vec![("Thank you all".into(), false)], Some("Thank you all".into())));
    h.delete("webex-2", "s0-2");
    h.settle();
    let told = h.told();
    assert_eq!((stand(&told), changed(&told), h.kept("s0-2")), (vec![], vec![(String::new(), true)], None));
    assert_eq!(h.fake(|c| c.done.iter().map(|d| d.0).collect::<Vec<_>>()), ["edit", "delete"]);
}

/// Refused (the eleventh, say): it is said, and the old words are the message's still.
#[test]
fn an_edit_refused_leaves_the_old_words() {
    let mut h = ready();
    h.fake(|c| c.instead = vec![("PUT", 400, json!({}))]);
    h.edit("webex-1", "s0-2", "Thank you all");
    h.settle();
    let told = h.told();
    assert_eq!((stand(&told), changed(&told)), (vec![not_sent("webex-1", Unsent::Refused, Some("HTTP 400"))], vec![]));
    assert_eq!((h.kept("s0-2"), h.count("PUT")), (Some("Thank you".into()), 1));
    // Another edit takes its place.
    h.fake(|c| c.instead.clear());
    h.edit("webex-2", "s0-2", "Thanks");
    h.settle();
    assert_eq!((stand(&h.told()), h.kept("s0-2")), (vec![], Some("Thanks".into())));
}

/// Asked again when the answer is lost: it does no harm.
#[test]
fn a_change_without_an_answer_is_asked_again() {
    let mut h = ready();
    h.fake(|c| c.lost = Some("edit"));
    h.edit("webex-1", "s0-2", "Thank you all");
    h.during(90);
    assert_eq!((stand(&h.told()), h.kept("s0-2"), h.count("PUT")), (vec![], Some("Thank you all".into()), 2));
    h.fake(|c| c.lost = Some("delete"));
    h.delete("webex-2", "s0-2");
    h.during(90);
    assert_eq!((stand(&h.told()), h.kept("s0-2"), h.count("DELETE")), (vec![], None, 2), "gone the second time: that is what was asked");
}

/// One that Webex fails on each time ends, and holds back nothing else meanwhile.
#[test]
fn a_change_that_fails_without_end_ends() {
    let mut h = ready();
    h.fake(|c| c.instead = vec![("PUT", 500, json!({}))]);
    h.edit("webex-1", "s0-2", "Thank you all");
    h.settle();
    h.send("s1", "webex-2", "ok");
    h.settle();
    assert_eq!(h.posted("s1"), ["ok"]);
    let before = h.count("GET /v1/rooms?");
    h.during(600);
    assert_eq!((stand(&h.told()), h.count("PUT")), (vec![not_sent("webex-1", Unsent::Refused, Some("HTTP 500"))], 3));
    assert!(h.count("GET /v1/rooms?") - before > 30, "the list went on");
}

#[test]
fn deleting_what_is_gone_is_done() {
    let mut h = ready();
    h.fake(|c| c.spaces[0].messages.retain(|m| m["id"] != message_id("s0-2")));
    h.delete("webex-1", "s0-2");
    h.settle();
    assert_eq!((stand(&h.told()), h.kept("s0-2")), (vec![], None));
}

/// A message the copy doesn't have isn't put in it by its edit: what is around it isn't known.
#[test]
fn an_edit_of_an_old_message_makes_no_hole() {
    let mut h = ready();
    h.fake(|c| {
        let old = message("old", "ana", crate::fake_webex::chat::T0, "Long ago");
        c.spaces[0].messages.push(old);
    });
    h.edit("webex-1", "old", "Very long ago");
    h.settle();
    assert_eq!(stand(&h.told()), []);
    let r = &h.w.sync.spaces[&space_id("s0")];
    assert!(h.w.copy.message(r, &message_id("old")).is_none());
}

/// Hostile: an id that is another address.
#[test]
fn an_id_that_isnt_one_is_never_asked() {
    let mut h = ready();
    for message in ["../people/me", "", "a?b"] {
        h.job(Job::Delete { chat: space_id("s0"), local: "webex-1".into(), message: message.into(), created: 0 });
        h.settle();
        assert_eq!(stand(&h.told()), [not_sent("webex-1", Unsent::Refused, None)]);
    }
    assert_eq!(h.count("DELETE"), 0);
}
