// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: conditional formatting, the rules and what they give a message.

use super::*;
use crate::session::{FORMATTING_MAX, FormatLook, RowStyle};

fn set(s: &mut Session, rules: Value) {
    s.run("view.formatting", &json!({"rules": rules})).unwrap();
}

fn style(s: &Session, i: usize) -> RowStyle {
    let m = s.list[i].clone();
    s.row_style(&m, !m.flags.seen)
}

/// Nothing at first; every rule that holds counts, the first to give a colour keeping it; one off
/// gives nothing; all of a rule's tests must hold.
#[test]
fn every_rule_that_holds_counts_in_order() {
    let mut s = sample_session("formatting-order");
    assert!(!s.formats_rows() && s.prefs.unread_look && s.prefs.expired_look);
    assert_eq!(style(&s, 0), RowStyle::default());
    let from = s.list[0].from.email.clone();
    let subject = s.list[0].subject.clone();
    let rules = json!([
        {"name": "Off", "enabled": false, "states": ["unread"], "look": {"color": 9}},
        {"name": "Sender", "conditions": [{"if": "from", "value": from}], "look": {"color": 3, "italic": true}},
        {"name": "Both", "states": ["unread"], "conditions": [{"if": "subject", "value": subject}], "look": {"color": 0, "fill": 5}},
        {"name": "One of two", "conditions": [{"if": "from", "value": from}, {"if": "subject", "value": "no such words"}], "look": {"strike": true}},
    ]);
    set(&mut s, rules);
    assert!(s.formats_rows());
    std::sync::Arc::make_mut(&mut s.list[0]).flags.seen = false;
    let st = style(&s, 0);
    assert_eq!(st.look, FormatLook { color: Some(3), fill: Some(5), italic: true, ..Default::default() });
    assert_eq!(st.names, ["Sender", "Both"], "said to whoever doesn't see it");
    std::sync::Arc::make_mut(&mut s.list[0]).flags.seen = true;
    assert_eq!(style(&s, 0).names, ["Sender"]);
    done(s);
}

/// Sent only to me, by the account's own addresses; a category; overdue from the day after it was
/// due; expired from the moment it says.
#[test]
fn rules_look_at_what_the_message_is() {
    let mut s = sample_session("formatting-tests");
    let me = s.accounts[0].config.email.clone();
    let category = s.prefs.categories[0].name.clone();
    let one =
        |name: &str, states: Value, conditions: Value| json!({"name": name, "states": states, "conditions": conditions, "look": {"bold": true}});
    let rules = json!([
        one("me", json!([]), json!([{"if": "onlyToMe"}])),
        one("tagged", json!([]), json!([{"if": "category", "value": category}])),
        one("overdue", json!(["overdue"]), json!([])),
        one("expired", json!(["expired"]), json!([])),
        one("high", json!([]), json!([{"if": "importance", "value": 1}])),
        one("files", json!([]), json!([{"if": "hasAttachment"}])),
    ]);
    set(&mut s, rules);
    let mut m = (*s.list[0]).clone();
    (m.to, m.cc, m.importance, m.has_attachments, m.expires) = (vec![quatrelle_model::EmailAddress::new("", me.as_str())], vec![], 0, false, 0);
    let names = |s: &Session, m: &quatrelle_model::Summary| s.row_style(m, false).names;
    assert_eq!(names(&s, &m), ["me"]);
    m.to.push(quatrelle_model::EmailAddress::new("", "bo@studio.example"));
    (m.importance, m.has_attachments, m.expires) = (1, true, s.clock.now + 1);
    assert_eq!(names(&s, &m), ["high", "files"]);
    m.expires = s.clock.now - 1;
    assert_eq!(names(&s, &m), ["expired", "high", "files"]);
    (m.importance, m.has_attachments, m.expires) = (0, false, 0);
    // Due today isn't late; yesterday is.
    let key = s.list[1].clone();
    let today = quatrelle_model::dates::today(&s.clock);
    for (day, late) in [(today, false), (today - 1, true)] {
        let revision = s.revision;
        s.follow_up_set_for(std::slice::from_ref(&key), None, Some(Some(day)), None, None).unwrap();
        assert_ne!(s.revision, revision, "the rows are looked at again");
        let now = s.summary(&key.key).unwrap().clone();
        assert_eq!(names(&s, &now).contains(&"overdue".to_string()), late, "{day}");
    }
    done(s);
}

/// Refused whole, changing nothing: a rule that would need the message's text, one that isn't
/// one, too many; kept with the preferences and read back; Quatrelle's own turned off.
#[test]
fn what_isnt_a_rule_is_refused() {
    let mut s = Session::blank();
    let good = json!({"name": "Late", "states": ["overdue"], "look": {"color": 0}});
    set(&mut s, json!([good]));
    let before = s.prefs.formatting.clone();
    for bad in [
        json!({"rules": [good, {"name": "x", "conditions": [{"if": "body", "value": ["x"]}], "look": {"bold": true}}]}),
        json!({"rules": [{"name": "x", "look": {"bold": true}}]}),
        json!({"rules": "all"}),
        json!({"rules": vec![good.clone(); FORMATTING_MAX + 1]}),
    ] {
        assert!(s.run("view.formatting", &bad).is_err(), "{bad}");
        assert_eq!(s.prefs.formatting, before, "nothing changed");
    }
    let said = s.run("view.formatting", &json!({"unread": false, "expired": false})).unwrap();
    assert_eq!((&said["unread"], &said["expired"], said["rules"].as_array().unwrap().len()), (&json!(false), &json!(false), 1));
    let (back, unread) = crate::session::Prefs::from_saved(&s.prefs.to_saved()).unwrap();
    assert!(unread.is_empty() && back.formatting == before && !back.unread_look && !back.expired_look, "{unread:?}");
}
