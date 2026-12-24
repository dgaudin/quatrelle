// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is concluded of what isn't in a page: nothing, unless its messages came newest first, each older
//! than the one before it.

use super::*;

/// Twenty messages of Bruno's in the space `s0`, a minute apart, `m1` the oldest, all in the copy, their
/// space on screen.
fn twenty() -> Harness {
    let mut chat = account(2);
    let s = &mut chat.spaces[0];
    s.messages = (1..=20).rev().map(|i| message(&format!("m{i}"), "bruno", s.at - (20 - i) * 60_000, &format!("Text {i}"))).collect();
    let mut h = harness(chat);
    h.read_first();
    h
}

fn deleted(told: &[Event]) -> Vec<String> {
    changed(told).into_iter().filter(|m| m.deleted.is_some()).map(|m| m.id).collect()
}

/// The space is on screen and read again; what is said gone then.
fn gone_from(h: &mut Harness) -> Vec<String> {
    h.open("s0", true);
    h.during(20);
    deleted(&h.told())
}

/// Listed under the message they answer, or by anything but when they were made: a page that holds an old
/// message and its new answer says nothing of the weeks between them. In order again, it does.
#[test]
fn a_page_out_of_order_deletes_nothing() {
    let mut h = twenty();
    let sorted = h.fake(|c| c.spaces[0].messages.clone());
    h.fake(|c| {
        c.messages_cap = 5;
        let old = c.spaces[0].messages.remove(17);
        c.spaces[0].messages.insert(1, old);
    });
    assert_eq!(gone_from(&mut h), [""; 0]);
    let r = h.w.sync.spaces.get(&space_id("s0")).unwrap().clone();
    assert!(h.w.copy.last_pages(&r, 50).iter().all(|m| m.deleted.is_none()));
    // Nor for what the outbox looks for: a page that isn't in order may hide it.
    crate::webex::chat::sync::fresh_page(&mut h.w, &space_id("s0"), 1).unwrap();
    assert!(!crate::webex::chat::sync::sound(&h.w));
    h.fake(|c| {
        c.spaces[0].messages = sorted.into_iter().filter(|m| m["id"] != message_id("m18")).collect();
    });
    assert_eq!(gone_from(&mut h), [message_id("m18")]);
    crate::webex::chat::sync::fresh_page(&mut h.w, &space_id("s0"), 1).unwrap();
    assert!(crate::webex::chat::sync::sound(&h.w));
}

/// Two messages of the same moment, one of them left out by the end of a page: it isn't gone, whichever of
/// the two ids comes first.
#[test]
fn a_message_of_the_same_moment_as_a_pages_end_isnt_gone() {
    for swapped in [false, true] {
        let h = twenty();
        h.fake(|c| {
            let all = &mut c.spaces[0].messages;
            // m16 and m15, the fifth and the sixth.
            let at = all[4]["created"].clone();
            all[5]["created"] = at;
            if swapped {
                all.swap(4, 5);
            }
        });
        // The copy has both.
        let mut h = h.again();
        h.open("s0", true);
        h.during(20);
        h.told();
        h.fake(|c| c.messages_cap = 5);
        assert_eq!(gone_from(&mut h), [""; 0], "{swapped}");
        // One gone from between is told still, by a page that ends between the same two.
        h.fake(|c| {
            c.spaces[0].messages.remove(2);
            c.messages_cap = 4;
        });
        assert_eq!(gone_from(&mut h), [message_id("m18")]);
    }
}

/// Two of the same moment in a page: their order says nothing, and nothing is said gone by that page.
#[test]
fn a_page_with_two_of_the_same_moment_deletes_nothing() {
    let mut h = twenty();
    h.fake(|c| {
        let all = &mut c.spaces[0].messages;
        all[8]["created"] = all[7]["created"].clone();
        all.remove(3);
    });
    assert_eq!(gone_from(&mut h), [""; 0]);
    // What was sent may be looked for in it all the same.
    crate::webex::chat::sync::fresh_page(&mut h.w, &space_id("s0"), 1).unwrap();
    assert!(crate::webex::chat::sync::sound(&h.w));
}
