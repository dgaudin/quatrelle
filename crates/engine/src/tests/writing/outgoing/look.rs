// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the typeface and colour messages are written in, and replies' own look (File ›
//! Options › Mail).

use super::*;
use quatrelle_mime::rich::Style;

const BLUE: [u8; 3] = [0x00, 0x20, 0x60];

/// What a stretch of the message being written looks like.
pub(super) fn look_of(s: &Session, words: &str) -> (Option<String>, Option<[u8; 3]>) {
    let c = s.compose.as_ref().unwrap();
    let b = c.body.find(words).unwrap_or_else(|| panic!("no {words:?} in {:?}", c.body));
    let st = c.styles.style(c.body[..b].chars().count());
    (st.font, st.color)
}

fn sign(s: &mut Session, text: &str) {
    s.run("account.setSignature", &json!({"account": "sample", "signature": text})).unwrap();
}

/// New messages are written in the typeface and colour chosen: the words typed, never the
/// signature, which keeps its own look; and they go out so.
#[test]
fn new_messages_are_written_in_the_look_chosen() {
    let mut s = sample_session("look-new");
    sign(&mut s, "Sam Rivers\nGreen Lantern");
    let out = s.run("options.writingLook", &json!({"font": "Georgia", "color": "#002060", "size": 12})).unwrap();
    assert_eq!(out["new"], json!({"size": 12, "font": "Georgia", "color": "#002060"}));
    assert_eq!((&out["reply"], &out["same"]), (&out["new"], &json!(true)), "replies follow until they have their own");
    s.run("mail.new", &json!({})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.typed, Style { font: Some("Georgia".into()), color: Some(BLUE), ..Default::default() });
    assert_eq!(c.styles.style(0).font.as_deref(), Some("Georgia"), "the empty line to write on has it");
    assert_eq!(look_of(&s, "Sam Rivers"), (None, None));
    // The text given by a command (the command line, an agent, a mailto: link) is the writer's.
    let body = c.body.replacen("\n\n", "Hello Ann,\n\n", 1);
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Plan", "body": body})).unwrap();
    assert_eq!(look_of(&s, "Hello Ann"), (Some("Georgia".into()), Some(BLUE)));
    assert_eq!(look_of(&s, "Green Lantern"), (None, None));
    let html = s.compose.as_ref().unwrap().bodies().1.unwrap();
    assert!(html.contains("font-size: 12pt"), "{html}");
    assert!(html.contains("<span style=\"font-family:'Georgia',sans-serif; color:#002060\">Hello Ann,</span>"), "{html}");
    assert!(html.contains("<div>Sam Rivers</div>"), "the signature as it was: {html}");
    // Marked text: what it says of its look stays, a link keeps its colour, code its face.
    s.run("compose.update", &json!({"body": "a **bold** [link](https://x.example/) `code`", "marks": true})).unwrap();
    assert_eq!(look_of(&s, "bold"), (Some("Georgia".into()), Some(BLUE)));
    assert_eq!(look_of(&s, "link"), (Some("Georgia".into()), None));
    assert_eq!(look_of(&s, "code").0, None);
    done(s);
}

/// A reply's look is its own once chosen, its size too; the original and its header keep theirs.
/// Taken back, replies are written as new messages again.
#[test]
fn replies_have_a_look_of_their_own() {
    let mut s = sample_session("look-reply");
    sign(&mut s, "Sam Rivers");
    s.run("options.writingLook", &json!({"font": "Georgia", "size": 14})).unwrap();
    let out = s.run("options.writingLook", &json!({"for": "reply", "color": "#002060", "size": 10})).unwrap();
    assert_eq!(out["reply"], json!({"size": 10, "font": "Georgia", "color": "#002060"}), "from the look replies had");
    assert_eq!(out["new"], json!({"size": 14, "font": "Georgia", "color": null}), "new messages' stays");
    assert_eq!(out["same"], json!(false));
    let key = s.list.first().map(|m| m.key.to_id()).unwrap();
    for answer in ["mail.reply", "mail.forward"] {
        s.run("list.open", &json!({"key": key})).unwrap();
        s.run(answer, &json!({})).unwrap();
        let c = s.compose.clone().unwrap();
        assert_eq!((c.size, c.styles.style(0).color), (Some(10), Some(BLUE)), "{answer}");
        assert_eq!(look_of(&s, "Sam Rivers"), (None, None), "{answer}");
        assert_eq!(look_of(&s, "From:"), (None, None), "{answer}");
        assert_eq!(look_of(&s, "Subject:"), (None, None), "{answer}");
        s.run("compose.discard", &json!({})).unwrap();
    }
    s.run("mail.new", &json!({})).unwrap();
    assert_eq!(s.compose.as_ref().map(|c| (c.size, c.typed.color)), Some((Some(14), None)));
    s.run("compose.discard", &json!({})).unwrap();
    let out = s.run("options.writingLook", &json!({"for": "reply", "same": true})).unwrap();
    assert_eq!((&out["reply"], &out["same"]), (&out["new"], &json!(true)));
    done(s);
}

/// The size older versions kept is read as it was, for replies too; nothing chosen, nothing of the
/// look is saved, and a message goes out as it did.
#[test]
fn the_size_kept_before_is_taken_up() {
    let mut s = sample_session("look-before");
    let mut saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved.get("defaults"), None);
    saved["composeSize"] = json!(16);
    s.prefs = crate::Prefs::from_saved(&saved).unwrap().0;
    assert_eq!((s.prefs.writing_look(false).size, s.prefs.writing_look(true).size), (Some(16), Some(16)));
    s.run("options.writingLook", &json!({"size": null})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"body": "Hello"})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.styles.is_plain());
    assert!(c.bodies().1.is_some_and(|h| h.contains("<div>Hello</div>")));
    done(s);
}

/// What the command and the settings file say that isn't a look: refused, or read as nothing
/// chosen, the rest kept.
#[test]
fn a_look_that_is_none_is_refused_or_read_as_none() {
    let mut s = sample_session("look-odd");
    let long = "x".repeat(crate::FONT_NAME_MAX + 1);
    for bad in [
        json!({"font": ""}),
        json!({"font": "a'; background:url(//x.example)"}),
        json!({"font": "a\nb"}),
        json!({"font": long}),
        json!({"font": 3}),
        json!({"color": "blue"}),
        json!({"color": "#12345"}),
        json!({"color": "#+12345"}),
        json!({"color": [1, 2, 3]}),
        json!({"size": 13}),
        json!({"for": "drafts", "size": 12}),
    ] {
        assert!(s.run("options.writingLook", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.prefs.writing_look(true), crate::WritingLook::default());
    let mut saved = serde_json::to_value(&s.prefs).unwrap();
    saved["defaults"] = json!({"font": "a\"><script>", "color": [0, 32, 96], "reply": {"size": 999, "font": "Georgia", "color": "red"}, "later": 1});
    let (p, unread) = crate::Prefs::from_saved(&saved).unwrap();
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!((p.defaults.font.clone(), p.defaults.color), (None, Some(BLUE)));
    assert_eq!(p.writing_look(true), crate::WritingLook { font: Some("Georgia".into()), ..Default::default() });
    for odd in [json!(null), json!(7), json!([1]), json!("x")] {
        saved["defaults"] = odd.clone();
        let (p, unread) = crate::Prefs::from_saved(&saved).unwrap();
        assert!(unread.is_empty() && p.defaults == Default::default(), "{odd}");
    }
    done(s);
}

/// A draft opened again has the look it was written in, whatever is chosen since; and what's typed
/// in it goes on in the look chosen now where the text says nothing.
#[test]
fn a_draft_opened_again_keeps_its_look() {
    let mut s = sample_session("look-draft");
    s.run("options.writingLook", &json!({"font": "Georgia", "color": "#002060"})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Kept so", "body": "Hello Ann"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("options.writingLook", &json!({"font": "Arial", "color": null})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let draft = key_of(&s, "Kept so");
    s.run("draft.edit", &draft).unwrap();
    assert_eq!(look_of(&s, "Hello"), (Some("Georgia".into()), Some(BLUE)));
    assert_eq!(s.compose.as_ref().and_then(|c| c.typed.font.clone()).as_deref(), Some("Arial"));
    done(s);
}
