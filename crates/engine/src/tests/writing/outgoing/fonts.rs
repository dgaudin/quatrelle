// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the size new messages are written in (issue #267), and their going as HTML with
//! nothing formatted (upstream issue #305).

use super::*;

/// The size new messages are written in (issue #267): kept with the preferences, and sent as
/// the message's own size.
#[test]
fn the_size_for_new_messages_is_kept_and_sent() {
    let mut s = sample_session("compose-size");
    assert_eq!(s.prefs.compose_size, None, "Quatrelle's own unless chosen");
    assert_eq!(s.run("options.composeSize", &json!({"size": 14})).unwrap()["size"], 14);
    // Not one the size box offers: refused, the size kept.
    for bad in [json!({"size": 13}), json!({"size": 0}), json!({"size": 300}), json!({"size": -1}), json!({"size": "14"}), json!({"size": 14.5})] {
        assert!(s.run("options.composeSize", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.prefs.compose_size, Some(14));

    // A new message is written in it: sent as HTML in it, though nothing in it is formatted.
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Plan", "body": "Hello"})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!((c.size, c.base_size()), (Some(14), 14));
    let html = c.bodies().1.unwrap_or_default();
    assert!(html.contains("font-size: 14pt\">"), "{html}");
    let mut plain = c.clone();
    plain.plain = true;
    assert_eq!(plain.bodies().1, None, "plain text stays plain");
    s.run("compose.discard", &json!({})).unwrap();

    // A reply too.
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    let r = s.compose.clone().unwrap();
    assert_eq!(r.size, Some(14));
    assert!(r.bodies().1.is_some_and(|h| h.contains("font-size: 14pt")));
    s.run("compose.discard", &json!({})).unwrap();

    // Quatrelle's own size, chosen, is no size of its own: a message with nothing formatted
    // goes as text again, when messages aren't always sent as HTML (upstream issue #305).
    s.run("options.composeHtml", &json!({"on": false})).unwrap();
    assert_eq!(s.run("options.composeSize", &json!({"size": 11})).unwrap()["size"], json!(null));
    s.run("options.composeSize", &json!({"size": 18})).unwrap();
    assert_eq!(s.run("options.composeSize", &json!({"size": null})).unwrap()["size"], json!(null));
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Plan", "body": "Hello"})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!((c.size, c.bodies().1), (None, None));

    // Kept with the preferences; read back from disk only as a size the box offers.
    s.run("options.composeSize", &json!({"size": 9})).unwrap();
    let saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved["composeSize"], 9);
    for (on_disk, read) in [(json!(9), Some(9)), (json!(13), None), (json!(999), None), (json!("big"), None), (json!(-4), None)] {
        let mut p = saved.clone();
        p["composeSize"] = on_disk.clone();
        assert_eq!(serde_json::from_value::<crate::Prefs>(p).unwrap().compose_size, read, "{on_disk}");
    }
    done(s);
}

/// Always send messages as HTML (upstream issue #305), on unless turned off, as Outlook writes
/// mail in HTML: a message with nothing formatted goes as HTML with its plain-text version, so
/// what the mail server adds on the way out (an Exchange signature written in HTML) is added as
/// HTML. It went as plain text alone, and the server's signature flattened to text with it. A
/// message set to Plain text stays text; off, one with nothing formatted goes as text again.
#[test]
fn messages_go_as_html_with_nothing_formatted() {
    let mut s = sample_session("compose-html");
    assert!(s.prefs.compose_html, "on, as Outlook writes in HTML");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Plan", "body": "Hello Ann,\nNothing formatted here."})).unwrap();
    let c = s.compose.clone().unwrap();
    let (text, html, _) = c.bodies();
    assert!(text.contains("Nothing formatted here."), "{text}");
    assert!(html.as_deref().is_some_and(|h| h.contains("Nothing formatted here.")), "{html:?}");
    let mut plain = c.clone();
    plain.plain = true;
    assert_eq!(plain.bodies().1, None, "plain text stays plain text");
    // What goes out: its text and its HTML.
    s.run("compose.send", &json!({})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    let k = key_of(&s, "Plan");
    s.run("list.open", &k).unwrap();
    let p = s.reading.as_ref().unwrap().parsed.clone().unwrap();
    assert!(p.had_html && p.text.contains("Nothing formatted here."), "{}", p.text);

    // A reply and a forward are written so too.
    for answer in ["mail.reply", "mail.forward"] {
        s.run(answer, &json!({})).unwrap();
        assert!(s.compose.as_ref().is_some_and(|c| c.html), "{answer}");
        s.run("compose.discard", &json!({})).unwrap();
    }

    // A draft saved as HTML opens again as HTML, the option turned off since.
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Kept", "body": "Plain words"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    // Off: as text alone, as before; kept with the preferences, and on when read from before.
    assert_eq!(s.run("options.composeHtml", &json!({"on": false})).unwrap()["on"], false);
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let draft = key_of(&s, "Kept");
    s.run("draft.edit", &draft).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.html && c.bodies().1.is_some_and(|h| h.contains("Plain words")), "{:?}", c.bodies().1);
    s.run("compose.discard", &json!({})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Plan", "body": "Hello"})).unwrap();
    assert_eq!(s.compose.clone().unwrap().bodies().1, None);
    s.run("compose.discard", &json!({})).unwrap();
    let mut saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved["composeHtml"], false);
    assert!(!serde_json::from_value::<crate::Prefs>(saved.clone()).unwrap().compose_html);
    saved.as_object_mut().map(|o| o.remove("composeHtml"));
    assert!(serde_json::from_value::<crate::Prefs>(saved).unwrap().compose_html, "on for preferences kept before it");
}
