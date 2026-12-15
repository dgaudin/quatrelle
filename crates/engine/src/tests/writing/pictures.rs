// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
//! Pictures in the message being written: put in at the width asked (a page's, for a wide one),
//! on a line of their own, and resized (from upstream 865a712).

use super::*;
use quatrelle_mime::rich::PICTURE;

#[test]
fn a_picture_goes_in_at_its_width_and_is_resized() {
    let mut s = sample_session("picture-width");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@x.example", "subject": "Poster", "body": "See this one"})).unwrap();
    let png = crate::sample::sample_png();
    // A screenshot mid-sentence, on a line of its own, at a page's width.
    let r = s.run("compose.insertPicture", &json!({"name": "shot.png", "data": png, "at": 3, "width": 624, "line": true})).unwrap();
    let cid = r["cid"].as_str().unwrap().to_string();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body, format!("See\n{PICTURE}\n this one"));
    assert_eq!(r["end"], json!(5));
    let at = c.body.chars().position(|ch| ch == PICTURE).unwrap();
    assert_eq!(c.styles.style(at).picture_width, Some(624));
    assert!(quatrelle_mime::rich::to_html(&c.body, &c.styles).contains("width=\"624\""));
    // Made smaller, then back to its own width; nothing below the narrowest.
    s.run("compose.resizePicture", &json!({"cid": cid, "width": 300})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().styles.style(at).picture_width, Some(300));
    s.run("compose.resizePicture", &json!({"cid": cid, "width": 3})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().styles.style(at).picture_width, Some(16));
    s.run("compose.resizePicture", &json!({"cid": cid})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().styles.style(at).picture_width, None);
    assert!(s.run("compose.resizePicture", &json!({"cid": "nothing@here"})).is_err());
    // Typed right after it: plain text, no width carried on.
    let before = s.compose.as_ref().unwrap().styles.style(at).for_typing();
    assert_eq!(before.picture_width, None);
    done(s);
}

/// Issue #440: switched to a signature whose logo differs, the words changed and the logo
/// didn't: the new logo went in under the same `cid:` as the old one's (`signature-1@…`), and
/// the window, which draws a picture once by its `cid:`, kept the first. A different picture
/// now takes a `cid:` of its own; the same one put in again keeps it.
#[test]
fn switching_to_another_signature_switches_its_picture() {
    let mut s = sample_session("signature-switch-picture");
    let logo_a = "https://cdn.example/logo-a.png";
    let logo_b = "https://cdn.example/logo-b.png";
    let set_logo = |s: &mut Session, url: &str| {
        let html = format!(r#"<p><img src="{url}"></p><p>Riley Moreno</p>"#);
        s.run("account.setSignature", &json!({"account": "sample", "signature": "Riley Moreno", "rawHtml": html})).unwrap();
        s.take_jobs();
    };
    let png_a = sample::sample_png();
    let mut png_b = sample::sample_png();
    png_b[20] ^= 0xff;
    set_logo(&mut s, logo_a);
    s.apply(Event::Fetched { url: logo_a.into(), data: Some(png_a.clone()), error: None });
    // A new message shows it, and carries it under its `cid:`.
    s.run("mail.new", &json!({})).unwrap();
    let shown = |s: &Session| {
        let c = s.compose.as_ref().unwrap();
        let cid = c.signature_html.split("cid:").nth(1).and_then(|r| r.split('"').next()).expect("a cid: in the signature's HTML").to_string();
        let data = c.inline.iter().find(|p| p.cid == cid).map(|p| p.data.clone()).expect("its data");
        (cid, data)
    };
    let (first, data) = shown(&s);
    assert_eq!(data, png_a, "the logo shown");
    // The signature changed to another logo (same `cid:`, other data), and is put in again.
    set_logo(&mut s, logo_b);
    s.apply(Event::Fetched { url: logo_b.into(), data: Some(png_b.clone()), error: None });
    s.run("compose.insertSignature", &json!({})).unwrap();
    let (second, data) = shown(&s);
    assert_eq!(data, png_b, "the other logo, under a cid: of its own");
    assert_ne!(second, first, "so the window draws it, not the one before");
    assert_eq!(s.compose.as_ref().unwrap().inline.len(), 1, "the one switched from goes");
    // The same one again: its picture keeps its cid:.
    s.run("compose.insertSignature", &json!({})).unwrap();
    assert_eq!(shown(&s), (second.clone(), png_b));
    done(s);
}

/// A signature made in the editor, with a logo, put in with Insert › Signature: its text named
/// the logo by the account's `cid:` while the picture went in under the message's own, so the
/// window didn't draw it and the message went without it (unless a stray copy under the
/// account's `cid:` happened to be there). Put in where the signature already stood, or again,
/// the logo is there once: a copy no text shows isn't carried (it counts in the message's size).
#[test]
fn a_signature_of_the_editor_put_in_keeps_its_picture() {
    let logo = json!({"cid": "logo@mc", "name": "logo.gif", "mime": "image/gif", "data": [71, 73, 70, 56, 57, 97]});
    let html = "<p><img src=\"cid:logo@mc\"></p><p><b>Riley MORENO</b></p>";
    let set = |s: &mut Session, new_messages: bool| {
        s.run("account.setSignature", &json!({"account": "sample", "signature": "x", "html": html, "pictures": [logo], "newMessages": new_messages}))
            .unwrap();
    };
    let named_and_kept = |s: &Session, case: &str| {
        let c = s.compose.as_ref().unwrap();
        let named = quatrelle_mime::rich::pictures(&c.body, &c.styles);
        let kept: Vec<&String> = c.inline.iter().map(|p| &p.cid).collect();
        assert_eq!(named.len(), 1, "{case}: {named:?}");
        assert!(kept.contains(&&named[0]), "{case}: named {named:?}, kept {kept:?}");
        assert_eq!(kept.len(), 1, "{case}: one copy, {kept:?}");
        let (_, html, pictures) = c.bodies();
        assert!(html.unwrap_or_default().contains(&format!("cid:{}", named[0])), "{case}");
        assert_eq!(pictures.len(), 1, "{case}: it goes with the message");
    };
    // Made while the message was being written, then put in.
    let mut s = sample_session("signature-editor-picture-later");
    s.run("mail.new", &json!({})).unwrap();
    set(&mut s, false);
    s.run("compose.insertSignature", &json!({})).unwrap();
    named_and_kept(&s, "made later");
    s.run("compose.insertSignature", &json!({})).unwrap();
    named_and_kept(&s, "made later, put in again");
    done(s);
    // Not added to new messages, put in; added to them, put in where it stands.
    for new_messages in [false, true] {
        let mut s = sample_session(&format!("signature-editor-picture-{new_messages}"));
        set(&mut s, new_messages);
        s.run("mail.new", &json!({})).unwrap();
        if new_messages {
            named_and_kept(&s, "added to a new message");
        } else {
            assert!(s.compose.as_ref().unwrap().inline.is_empty(), "nothing carried for a signature not there");
        }
        s.run("compose.insertSignature", &json!({})).unwrap();
        named_and_kept(&s, &format!("added to new messages: {new_messages}"));
        s.run("compose.insertSignature", &json!({})).unwrap();
        named_and_kept(&s, &format!("added to new messages: {new_messages}, put in again"));
        done(s);
    }
}
