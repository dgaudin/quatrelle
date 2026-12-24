// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Named signatures: each account's own, kept before there was a list, is in it as the session
//! opens, whatever the way back and forth with a version without one; which one an account's
//! messages get; and one put in place of another in a message, the rest of it left alone.

use super::*;
use crate::CmdError;
use quatrelle_mime::InlinePicture;
use quatrelle_mime::rich::{Align, PICTURE, SIGNATURE, Style, Styles};

fn reopen(store: &quatrelle_store::Store) -> Session {
    Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0))
}

fn body(s: &Session) -> String {
    s.compose.as_ref().map(|c| c.body.clone()).unwrap_or_default()
}

/// The signatures' names, and what each account of `ids` uses: (new messages, replies).
fn names(s: &Session) -> Vec<String> {
    s.signatures().iter().map(|x| x.name.clone()).collect()
}

fn uses(s: &Session, account: &str) -> (Option<String>, Option<String>) {
    let of = |reply| s.account_signature(account, reply).map(|x| x.name.clone());
    (of(false), of(true))
}

fn save(s: &mut Session, name: &str, text: &str) {
    s.run("signatures.save", &json!({"name": name, "signature": text})).unwrap();
}

/// Two accounts as a version without the list kept them: one with a formatted signature only in
/// new messages, one with a signature in HTML and its logo. `accounts.json` is as it wrote it.
fn before_the_list(name: &str) -> (quatrelle_store::Store, [quatrelle_model::AccountConfig; 2]) {
    let text = format!("{PICTURE}\nRiley Moreno\nStudio");
    let mut styles = Styles::plain(&text);
    styles.restyle(&text, 0..1, |s| Style { picture: Some("logo@x".into()), ..s.clone() });
    styles.restyle(&text, 2..14, |s| Style { bold: true, size: Some(16), ..s.clone() });
    styles.relayout(&text, 2..3, |p| p.align = Align::Center);
    let logo = quatrelle_model::SignaturePicture { cid: "logo@x".into(), name: "logo.png".into(), mime: "image/png".into(), data: vec![1, 2, 3] };
    let mut work = quatrelle_model::AccountConfig::guess("riley@studio.example");
    work.id = "a1".into();
    work.signature = text.clone();
    work.signature_html = quatrelle_mime::rich::to_html(&text, &styles);
    work.signature_styles = serde_json::to_string(&styles).unwrap();
    work.signature_pictures = vec![logo.clone()];
    work.signature_not_replies = true;
    let mut home = quatrelle_model::AccountConfig::guess("riley@home.example");
    home.id = "a2".into();
    home.account_name = "Home".into();
    let raw = "<table><tr><td><img src=\"cid:logo@x\"></td><td><b>Riley</b><br>At home</td></tr></table>";
    home.signature_raw_html = quatrelle_mime::layout::clean_html(raw);
    home.signature = quatrelle_mime::signature_html(&home.signature_raw_html).0;
    home.signature_pictures = vec![logo];
    let store = temp(name);
    store.save_accounts(&[work.clone(), home.clone()]).unwrap();
    (store, [work, home])
}

#[test]
fn what_each_account_had_is_in_the_list_and_goes_out_as_it_did() {
    let (store, [work, home]) = before_the_list("signatures-adopted");
    let s = reopen(&store);
    assert_eq!(names(&s), ["riley@studio.example", "Home"]);
    assert_eq!(uses(&s, "a1"), (Some("riley@studio.example".into()), None), "in new messages only, as it was");
    assert_eq!(uses(&s, "a2"), (Some("Home".into()), Some("Home".into())));
    assert!(s.notices.is_empty(), "nothing asked nor said: {:?}", s.notices);
    // The accounts' settings say what they did, for a version that reads them alone.
    for was in [&work, &home] {
        let now = &s.account(&was.id).unwrap().config;
        assert_eq!((&now.signature, &now.signature_raw_html), (&was.signature, &was.signature_raw_html));
        assert_eq!((&now.signature_styles, &now.signature_pictures), (&was.signature_styles, &was.signature_pictures));
        assert_eq!((now.signature_not_new, now.signature_not_replies), (was.signature_not_new, was.signature_not_replies));
    }
    drop(s);
    let mut s = reopen(&store);
    assert_eq!(names(&s), ["riley@studio.example", "Home"], "once");
    // Its look, its logo and its layout, in a new message.
    s.run("mail.new", &json!({"account": "a1"})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body, format!("\n\n{PICTURE}\nRiley Moreno\nStudio"));
    assert!(c.styles.style(4).bold && c.styles.style(4).size == Some(16) && c.styles.para(3).align == Align::Center, "{:?}", c.styles);
    assert_eq!(c.inline.len(), 1);
    s.new_compose(Some("a2")).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.body.contains(SIGNATURE) && c.signature_html.contains("At home") && c.inline.len() == 1, "{c:?}");
    done(s);
}

/// Back to a version without the list, which writes the accounts without what it doesn't know,
/// then to this one: the same signatures, once each; the one changed meanwhile is the account's,
/// and what it had is still in the list.
#[test]
fn an_earlier_version_in_between_loses_nothing() {
    let (store, _) = before_the_list("signatures-back-and-forth");
    let mut s = reopen(&store);
    save(&mut s, "Short", "R.");
    drop(s);
    let mut kept = store.load_accounts().unwrap();
    for c in &mut kept {
        assert!(!c.signature_id.is_empty());
        (c.signature_id, c.signature_replies_id) = Default::default();
    }
    store.save_accounts(&kept).unwrap();
    let s = reopen(&store);
    assert_eq!(names(&s), ["riley@studio.example", "Home", "Short"]);
    assert_eq!(uses(&s, "a1"), (Some("riley@studio.example".into()), None));
    drop(s);
    for c in &mut kept {
        if c.id == "a1" {
            c.signature = "Riley, since March".into();
            (c.signature_html, c.signature_styles) = Default::default();
        }
    }
    store.save_accounts(&kept).unwrap();
    let s = reopen(&store);
    assert_eq!(names(&s), ["riley@studio.example", "Home", "Short", "riley@studio.example (2)"]);
    assert_eq!(s.account_signature("a1", false).unwrap().text, "Riley, since March");
    assert!(s.signature_named("riley@studio.example").unwrap().text.contains("Riley Moreno"));
    done(s);
}

/// Two accounts that share a signature still do after a version without the list wrote them; two
/// that had one each, alike, still have one each.
#[test]
fn a_shared_signature_is_still_shared_after_an_earlier_version() {
    let store = temp("signatures-shared");
    let accounts = ["one", "two"].map(|id| {
        let mut c = quatrelle_model::AccountConfig::guess(&format!("riley@{id}.example"));
        (c.id, c.signature) = (id.into(), "Riley".into());
        c
    });
    store.save_accounts(&accounts).unwrap();
    let forget = || {
        let mut kept = store.load_accounts().unwrap();
        kept.iter_mut().for_each(|c| (c.signature_id, c.signature_replies_id) = Default::default());
        store.save_accounts(&kept).unwrap();
    };
    let ids = |s: &Session| ["one", "two"].map(|a| s.account_signature(a, false).map(|x| x.id.clone()).unwrap());
    let s = reopen(&store);
    let each = ids(&s);
    assert_ne!(each[0], each[1], "one each");
    drop(s);
    forget();
    let mut s = reopen(&store);
    assert_eq!((ids(&s), s.signatures().len()), (each, 2), "still one each");
    save(&mut s, "Both", "Riley, for both");
    for account in ["one", "two"] {
        s.run("account.signatures", &json!({"account": account, "newMessages": "Both", "replies": "Both"})).unwrap();
    }
    let both = ids(&s);
    assert_eq!(both[0], both[1]);
    drop(s);
    forget();
    let s = reopen(&store);
    assert_eq!((ids(&s), s.signatures().len()), (both, 3), "shared again, no copy made");
    done(s);
}

/// The list's file damaged: it's set aside, and made again from what the accounts keep. One that
/// can't be read is never written over, and messages have their signature all the same.
#[test]
fn a_list_lost_is_made_again_from_the_accounts() {
    let (store, _) = before_the_list("signatures-damaged");
    let mut s = reopen(&store);
    save(&mut s, "Short", "R.");
    s.run("account.signatures", &json!({"account": "a1", "replies": "Short"})).unwrap();
    drop(s);
    let path = store.root().join("signatures.json");
    std::fs::write(&path, b"[{\"name\": \"Half").unwrap();
    let s = reopen(&store);
    assert!(path.with_extension("json.bad").exists(), "set aside");
    assert_eq!(names(&s), ["riley@studio.example", "Home"]);
    assert_eq!(uses(&s, "a1"), (Some("riley@studio.example".into()), Some("riley@studio.example".into())));
    drop(s);
    // Past its length: set aside too, unread.
    std::fs::File::create(&path).unwrap().set_len(crate::SIGNATURES_FILE_MAX + 1).unwrap();
    let s = reopen(&store);
    assert_eq!(names(&s), ["riley@studio.example", "Home"]);
    drop(s);
    // Can't be read (here, a folder where it should be).
    let _ = std::fs::remove_file(&path);
    std::fs::create_dir_all(&path).unwrap();
    let ids = |st: &quatrelle_store::Store| st.load_accounts().unwrap().into_iter().map(|c| c.signature_id).collect::<Vec<_>>();
    let before = ids(&store);
    let mut s = reopen(&store);
    s.run("mail.new", &json!({"account": "a1"})).unwrap();
    assert!(body(&s).contains("Riley Moreno"));
    let r = s.run("signatures.save", &json!({"name": "New", "signature": "x"}));
    assert!(matches!(&r, Err(CmdError::Failed(m)) if m.contains("couldn't be read")), "{r:?}");
    assert!(s.run("account.setSignature", &json!({"account": "a1", "signature": "x"})).is_err());
    assert!(path.is_dir() && ids(&store) == before, "left as they were");
    done(s);
}

/// `account.setSignature` changes the account's own, as it always did: not another account's,
/// even when both used the same one; none given, the account has none, and the next one goes
/// where the last one did.
#[test]
fn setting_an_accounts_signature_leaves_the_others_theirs() {
    let (store, _) = before_the_list("signatures-set");
    let mut s = reopen(&store);
    s.run("account.setSignature", &json!({"account": "a1", "signature": "Riley M."})).unwrap();
    assert_eq!(names(&s), ["riley@studio.example", "Home"], "changed where it is");
    assert_eq!(uses(&s, "a1"), (Some("riley@studio.example".into()), None), "added where it was");
    s.run("account.signatures", &json!({"account": "a2", "newMessages": "riley@studio.example"})).unwrap();
    assert_eq!(uses(&s, "a2"), (Some("riley@studio.example".into()), Some("Home".into())));
    let r = s.run("account.setSignature", &json!({"account": "a1", "signature": "Riley alone", "replies": true})).unwrap();
    assert_eq!(r["name"], "riley@studio.example (2)");
    assert_eq!(s.account_signature("a2", false).unwrap().text, "Riley M.");
    assert_eq!(uses(&s, "a1"), (Some("riley@studio.example (2)".into()), Some("riley@studio.example (2)".into())));
    s.run("account.setSignature", &json!({"account": "a1", "signature": "  "})).unwrap();
    assert_eq!(names(&s), ["riley@studio.example", "Home"]);
    assert_eq!(uses(&s, "a1"), (None, None));
    assert!(s.account("a1").unwrap().config.signature.is_empty());
    s.run("account.setSignature", &json!({"account": "a1", "signature": "Back"})).unwrap();
    assert!(uses(&s, "a1").0.is_some() && uses(&s, "a1").1.is_some());
    // HTML: where it's added is as asked, and its logo stays while its code names it.
    let code = s.account("a2").map(|a| a.config.signature_raw_html.clone()).unwrap();
    assert!(code.is_empty(), "its new messages have the other one");
    s.run("account.signatures", &json!({"account": "a2", "newMessages": "Home"})).unwrap();
    let code = s.account("a2").unwrap().config.signature_raw_html.replace("At home", "At home now");
    s.run("account.setSignature", &json!({"account": "a2", "signature": "", "rawHtml": code, "newMessages": false})).unwrap();
    let home = s.signature_named("home").unwrap().clone();
    assert!(home.text.contains("At home now") && home.pictures.len() == 1, "{home:?}");
    assert_eq!(uses(&s, "a2"), (None, Some("Home".into())));
    done(s);
}

/// Made, renamed, copied and deleted by command; an account that used the one deleted adds none
/// there, and who did is said. What can't be is refused, everything left as it was.
#[test]
fn the_list_is_kept_by_commands() {
    let (store, _) = before_the_list("signatures-commands");
    let mut s = reopen(&store);
    save(&mut s, " Short ", "R.");
    s.run("signatures.save", &json!({"name": "Shorter", "was": "short"})).unwrap();
    assert_eq!(s.signature_named("SHORTER").unwrap().text, "R.", "renamed, its words kept");
    s.run("account.signatures", &json!({"account": "a1", "newMessages": null, "replies": "Shorter"})).unwrap();
    assert_eq!(uses(&s, "a1"), (None, Some("Shorter".into())));
    let copy = s.run("signatures.duplicate", &json!({"name": "Shorter"})).unwrap();
    assert_eq!(copy["name"], "Shorter (2)");
    assert_eq!(names(&s), ["riley@studio.example", "Home", "Shorter", "Shorter (2)"]);
    // A formatted one, and its HTML twin.
    s.run("signatures.save", &json!({"name": "Bold", "signature": "x", "html": "<p><b>Riley</b></p>"})).unwrap();
    let list = s.run("signatures.list", &json!({})).unwrap();
    assert_eq!(
        list["signatures"][4],
        json!({"name": "Bold", "text": "Riley", "formatted": true, "writtenInHtml": false, "pictures": 0, "newMessages": [], "replies": []})
    );
    assert_eq!(list["signatures"][1]["writtenInHtml"], true);
    assert_eq!(list["signatures"][2]["replies"], json!(["a1"]));
    drop(s);
    let mut s = reopen(&store);
    assert_eq!(names(&s), ["riley@studio.example", "Home", "Shorter", "Shorter (2)", "Bold"], "kept");
    let r = s.run("signatures.remove", &json!({"name": "shorter"})).unwrap();
    assert_eq!(r, json!({"removed": "Shorter", "newMessages": [], "replies": ["a1"]}));
    assert_eq!(uses(&s, "a1"), (None, None));
    let before = (names(&s), uses(&s, "a2"));
    for (id, v) in [
        ("signatures.save", json!({"name": "\u{202e}\n", "signature": "x"})),
        ("signatures.save", json!({"name": "New", "signature": " \n "})),
        ("signatures.save", json!({"name": "New"})),
        ("signatures.save", json!({"name": "New", "rawHtml": "<img src=\"https://x.example/a.png\">"})),
        ("signatures.save", json!({"name": "Home", "was": "Bold"})),
        ("signatures.save", json!({"name": "New", "was": "Nobody"})),
        ("signatures.duplicate", json!({"name": "Bold", "as": "home"})),
        ("signatures.remove", json!({"name": "Nobody"})),
        ("account.signatures", json!({"account": "a2", "newMessages": "Nobody"})),
        ("account.signatures", json!({"account": "a2", "replies": 3})),
        ("account.signatures", json!({"account": "nobody", "replies": null})),
        ("compose.insertSignature", json!({"signature": "Bold"})),
    ] {
        assert!(s.run(id, &v).is_err(), "{id} {v}");
    }
    assert_eq!((names(&s), uses(&s, "a2")), before);
    done(s);
}

/// One for new messages, another for replies, chosen in the message: the one there goes, the
/// rest stays; the original under a reply too, though it has the same words.
#[test]
fn choosing_a_signature_changes_it_and_nothing_else() {
    let mut s = sample_session("signatures-choose");
    save(&mut s, "Work", "Riley Moreno\nStudio Lantern");
    save(&mut s, "Short", "R.");
    s.run("account.signatures", &json!({"account": "sample", "newMessages": "Work", "replies": "Short"})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    assert_eq!(body(&s), "\n\nRiley Moreno\nStudio Lantern");
    // Text around it, the signature's own words among it.
    let c = s.compose.as_mut().unwrap();
    c.body = "Hello,\nRiley Moreno wrote this.\n\nRiley Moreno\nStudio Lantern\n\nPS: R.".into();
    c.styles = Styles::plain(&c.body);
    c.styles.restyle(&c.body.clone(), 0..5, |s| Style { bold: true, ..s.clone() });
    // As the menu does.
    let choose = |s: &mut Session, name: Value, at: usize| s.change_signature(name.as_str(), at).unwrap().0;
    let r = choose(&mut s, json!("Short"), 3);
    assert_eq!(body(&s), "Hello,\nRiley Moreno wrote this.\n\nR.\n\nPS: R.");
    assert_eq!(r, json!({"inserted": 33, "end": 35, "cursor": 3}), "the cursor stays");
    let c = s.compose.clone().unwrap();
    assert!(c.styles.style(0).bold && !c.styles.style(33).bold);
    assert_eq!(c.signature_there(&s.quote_words), s.signature_named("Short").map(|x| x.id.as_str()));
    // With the cursor after it: it moves with the text.
    let n = body(&s).chars().count();
    let r = choose(&mut s, json!("Work"), n);
    assert_eq!(r["cursor"], body(&s).chars().count());
    // None: only the signature goes.
    choose(&mut s, Value::Null, 0);
    assert_eq!(body(&s), "Hello,\nRiley Moreno wrote this.\n\n\n\nPS: R.");
    assert_eq!(s.compose.as_ref().unwrap().signature_there(&s.quote_words), None);
    // None there: at the cursor, on a line of its own.
    choose(&mut s, json!("Work"), 6);
    assert_eq!(body(&s), "Hello,\nRiley Moreno\nStudio Lantern\n\nRiley Moreno wrote this.\n\n\n\nPS: R.");
    s.compose = None;

    // A message with nothing else: taken out, it's as one started without; put back, as one
    // started with it, the cursor above.
    s.run("mail.new", &json!({})).unwrap();
    choose(&mut s, Value::Null, 0);
    assert_eq!(body(&s), "");
    let r = choose(&mut s, json!("Short"), 0);
    assert_eq!((body(&s).as_str(), r["cursor"].as_u64()), ("\n\nR.", Some(0)));
    assert!(!s.compose_written(), "nothing written");
    s.compose = None;

    // A reply: the other one; the original quoted, which has both signatures' words, is left.
    let first = s.list.iter().find(|m| !m.subject.is_empty()).map(|m| m.key.clone()).unwrap();
    s.open_message(&first);
    s.run("mail.reply", &json!({})).unwrap();
    let c = s.compose.as_mut().unwrap();
    assert!(c.body.starts_with("\n\nR.\n\n"), "{:?}", c.body);
    c.body.push_str("\nRiley Moreno\nStudio Lantern\n\nR.\n");
    c.styles.fit(&c.body.clone());
    let quoted = c.body.strip_prefix("\n\nR.").unwrap().to_string();
    choose(&mut s, json!("Work"), 0);
    assert_eq!(body(&s), format!("\n\nRiley Moreno\nStudio Lantern{quoted}"));
    choose(&mut s, Value::Null, 0);
    assert_eq!(body(&s), quoted);
    let rule = |s: &Session| {
        let c = s.compose.as_ref().unwrap();
        (0..c.body.split('\n').count()).find(|n| c.styles.para(*n).rule).map(|n| c.body.split('\n').nth(n + 1).unwrap().to_string())
    };
    assert!(rule(&s).is_some_and(|l| l.starts_with("From: ")), "the line over the original is over it still");
    choose(&mut s, json!("Short"), 0);
    assert_eq!(body(&s), format!("\n\nR.{quoted}"));
    assert!(rule(&s).is_some_and(|l| l.starts_with("From: ")));
    done(s);
}

/// A command changes the signature where it stands as it was put in, alone: words of the person's
/// that are like it stay, and so does a message behind that's given another account to send from.
#[test]
fn what_the_person_wrote_isnt_taken_for_the_signature_unseen() {
    let mut s = sample_session("signatures-unseen");
    for (name, text) in [("Work", "Didier Gaudin"), ("Short", "D.")] {
        save(&mut s, name, text);
    }
    s.run("account.signatures", &json!({"account": "sample", "newMessages": "Work", "replies": "Work"})).unwrap();
    let write = |s: &mut Session, text: &str| {
        s.run("mail.new", &json!({})).unwrap();
        assert_eq!(body(s), "\n\nDidier Gaudin");
        s.compose.as_mut().unwrap().set_text(text.into());
    };
    for text in ["Bonjour,\n\nDidier Gaudin est absent", "Présents :\nAnne\nDidier Gaudin", "Bonjour,\n\nDidier Gaudon"] {
        write(&mut s, text);
        s.run("compose.insertSignature", &json!({"signature": null})).unwrap();
        assert_eq!(body(&s), text, "nothing taken out");
        write(&mut s, text);
        s.run("compose.insertSignature", &json!({"signature": "Short"})).unwrap();
        assert_eq!(body(&s), format!("{text}\nD.\n"), "put in besides");
    }
    write(&mut s, "Bonjour,\n\nDidier Gaudin");
    s.run("compose.insertSignature", &json!({"signature": "Short"})).unwrap();
    assert_eq!(body(&s), "Bonjour,\n\nD.");
    done(s);

    // Messages behind, written from an account that can't send, once one that can is added.
    let store = temp("signatures-moved");
    let mut file = quatrelle_model::AccountConfig::guess("didier@home.example");
    (file.id, file.smtp.host) = ("a1".into(), String::new());
    file.signature = "Didier Gaudin".into();
    store.save_accounts(&[file]).unwrap();
    let mut s = reopen(&store);
    let texts = ["Bonjour,\n\nDidier Gaudin est absent", "Bonjour,\n\nDidier Gaudin", "Bonjour,\n\nDidier G."];
    for text in texts {
        s.run("mail.new", &json!({})).unwrap();
        s.compose.as_mut().unwrap().set_text(text.into());
    }
    s.run("account.add", &json!({"email": "didier@studio.example", "password": "pw"})).unwrap();
    let mut now: Vec<String> = s.all_composes().map(|c| c.body.clone()).collect();
    assert!(s.all_composes().all(|c| c.account != "a1"), "they go from the one that can");
    now.sort();
    let mut want = vec![texts[0].to_string(), "Bonjour,".into(), texts[2].to_string()];
    want.sort();
    assert_eq!(now.iter().map(|t| t.trim_end().to_string()).collect::<Vec<_>>(), want);
    done(s);
}

/// A signature changed by hand is changed all the same, whole, and what it was can be put back:
/// its words, its look, its code and its pictures, as they were in the message.
#[test]
fn a_signature_changed_by_hand_goes_and_can_come_back() {
    let (store, _) = before_the_list("signatures-by-hand");
    let mut s = reopen(&store);
    save(&mut s, "Short", "R.");
    s.run("mail.new", &json!({"account": "a1"})).unwrap();
    let c = s.compose.as_mut().unwrap();
    for (at, with) in [("\n\n", "Hello Riley,\n\n"), ("Studio", "On leave until Monday\nStudio"), ("Studio", "Studio Lantern")] {
        let old = std::mem::take(&mut c.body);
        c.body = old.replacen(at, with, 1);
        c.styles.edit_at(&old, &c.body, &Style::default(), None);
    }
    let written = s.compose.clone().unwrap();
    // What the window keeps for Undo: the text before, and the signature it had.
    let undo = s.change_signature(Some("Short"), 0).unwrap().1;
    assert_eq!(body(&s), "Hello Riley,\n\nR.");
    assert!(s.compose.as_ref().unwrap().inline.is_empty(), "its logo went with it");
    let c = s.compose.as_mut().unwrap();
    let redo = c.put_back(written.body.clone(), written.styles.clone(), undo);
    let back = |c: &crate::Compose| (c.body.clone(), c.signature.clone(), c.signature_html.clone(), c.signature_id.clone(), c.inline.clone());
    assert_eq!(back(c), back(&written));
    // And again, the other way.
    let again = c.put_back("Hello Riley,\n\nR.".into(), Styles::plain("Hello Riley,\n\nR."), redo);
    assert!(c.inline.is_empty() && c.signature == "R.", "{c:?}");
    c.put_back(written.body.clone(), written.styles.clone(), again);
    assert_eq!(back(c), back(&written));

    // Written in HTML, for one of words, and back: its code and its logo with it.
    s.run("mail.new", &json!({"account": "a2"})).unwrap();
    let written = s.compose.clone().unwrap();
    assert!(written.body.contains(SIGNATURE) && written.inline.len() == 1);
    let undo = s.change_signature(Some("Short"), 0).unwrap().1;
    let c = s.compose.as_mut().unwrap();
    assert!(!c.body.contains(SIGNATURE) && c.signature_html.is_empty() && c.inline.is_empty());
    c.put_back(written.body.clone(), written.styles.clone(), undo);
    assert_eq!(back(c), back(&written));
    done(s);
}

/// A reply to mail that quotes the person's own: its signature's logo is under the id the
/// signature's own has. The quote keeps it whatever signature is chosen, and the reply shows its
/// own, not the one quoted.
#[test]
fn the_logo_of_a_signature_quoted_is_the_quotes() {
    let logo = |n: u8| InlinePicture { cid: "logo@x".into(), name: "logo.png".into(), mime: "image/png".into(), data: vec![n; 9] };
    let raw = b"From: Ann <ann@example.org>\r\nTo: riley@studio.example\r\nSubject: Re: Mix\r\nMessage-ID: <mix@x>\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/related; boundary=\"R\"\r\n\r\n--R\r\nContent-Type: text/html\r\n\r\n\
<p>Fine</p><table><tr><td><img src=\"cid:logo@x\"></td><td>Riley Moreno</td></tr></table>\r\n\
--R\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\nContent-Transfer-Encoding: base64\r\n\r\nAQEBAQEBAQEB\r\n--R--\r\n";
    for (name, mine) in [("same", 1), ("other", 2)] {
        let mut s = sample_session(&format!("signatures-quoted-logo-{name}"));
        let own = crate::signature_from_html("<p><img src=\"cid:logo@x\"><b>Riley Moreno</b></p>", vec![logo(mine)]).unwrap();
        let id = s.signatures()[0].id.clone();
        s.keep_signatures(vec![crate::NamedSignature { id, name: "Work".into(), ..own }], &[]).unwrap();
        super::sending::put_in_inbox(&mut s, "sample", 9500, raw);
        s.run("mail.reply", &json!({})).unwrap();
        let c = s.compose.clone().unwrap();
        assert!(c.quote.is_some(), "quoted as it came");
        let shown = |html: &str| {
            let cid = html.split("cid:").nth(1).and_then(|r| r.split('"').next()).unwrap().to_string();
            c.inline.iter().find(|p| p.cid == cid).map(|p| p.data.clone())
        };
        assert_eq!(shown(&c.signature_html), Some(vec![mine; 9]), "{name}: the signature's own logo");
        assert_eq!(shown(&c.quote.as_ref().unwrap().html), Some(vec![1; 9]), "{name}: the quote's");
        s.run("compose.insertSignature", &json!({"signature": null})).unwrap();
        let (_, html, pictures) = s.compose.as_ref().unwrap().bodies();
        assert!(html.unwrap_or_default().contains("cid:logo@x"));
        let kept: Vec<(&str, &[u8])> = pictures.iter().map(|p| (p.cid.as_str(), p.data.as_slice())).collect();
        assert_eq!(kept, [("logo@x", &[1u8; 9][..])], "{name}: the quote keeps its picture, the signature's goes");
        done(s);
    }
}

/// Changed for another written in HTML too, the text says the same: it's a change all the same,
/// saved with the draft and not dropped with a message left as it came.
#[test]
fn another_signature_in_html_is_a_change() {
    let mut s = sample_session("signatures-fingerprint");
    for name in ["One", "Two"] {
        s.run("signatures.save", &json!({"name": name, "rawHtml": format!("<p><b>Riley</b> {name}</p>")})).unwrap();
    }
    s.run("account.signatures", &json!({"account": "sample", "newMessages": "One", "replies": "One"})).unwrap();
    let first = s.list.first().map(|m| m.key.clone()).unwrap();
    s.open_message(&first);
    s.run("mail.reply", &json!({})).unwrap();
    assert!(s.compose.as_ref().unwrap().untouched());
    s.run("compose.insertSignature", &json!({"signature": "Two"})).unwrap();
    assert!(!s.compose.as_ref().unwrap().untouched());
    done(s);
}

/// What goes out is the signature the message shows: not the code of the account's own, written
/// in HTML, in place of the words of another.
#[test]
fn the_signature_shown_is_the_one_that_goes() {
    let mut s = sample_session("signatures-sent");
    let sent = |s: &mut Session, subject: &str| {
        s.run("compose.update", &json!({"to": "ann@x.example", "subject": subject})).unwrap();
        s.run("compose.send", &json!({})).unwrap();
        let store = s.store.clone().unwrap();
        let sent = store.load_folder("sample", "Sent").unwrap();
        let key = sent.messages.iter().find(|m| m.subject == subject).map(|m| m.key.clone()).unwrap();
        String::from_utf8_lossy(&store.read_body(&key).unwrap()).into_owned()
    };
    s.run("signatures.save", &json!({"name": "Web", "rawHtml": "<table><tr><td>Riley Moreno</td><td>In columns</td></tr></table>"})).unwrap();
    save(&mut s, "Words", "Riley in words");
    s.run("account.signatures", &json!({"account": "sample", "newMessages": "Web", "replies": "Words"})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.insertSignature", &json!({"signature": "Words"})).unwrap();
    let raw = sent(&mut s, "In words");
    assert!(raw.contains("Riley in words") && !raw.contains("In columns"), "{raw}");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.insertSignature", &json!({"signature": "Words"})).unwrap();
    s.run("compose.insertSignature", &json!({"signature": "Web"})).unwrap();
    let raw = sent(&mut s, "In columns");
    assert!(raw.contains("<table") && !raw.contains("in words"), "{raw}");
    // Under the `-- ` line, asked for in the preferences: changed with it, once.
    s.run("view.signatureDashes", &json!({"on": true})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.insertSignature", &json!({"signature": "Words"})).unwrap();
    assert_eq!(body(&s), "\n\n-- \nRiley in words");
    s.run("compose.insertSignature", &json!({"signature": "Web"})).unwrap();
    assert_eq!(body(&s), format!("\n\n-- \n{SIGNATURE}"));
    s.run("compose.insertSignature", &json!({"signature": null})).unwrap();
    assert_eq!(body(&s), "");
    done(s);
}

/// A draft opened again knows which signature it has, to change it for another.
#[test]
fn a_draft_opened_again_knows_its_signature() {
    let mut s = sample_session("signatures-draft");
    s.run("signatures.save", &json!({"name": "Work", "signature": "x", "html": "<p><b>Riley Moreno</b><br>Studio Lantern</p>"})).unwrap();
    s.run("signatures.save", &json!({"name": "Web", "rawHtml": "<table><tr><td>Riley Moreno</td><td>In columns</td></tr></table>"})).unwrap();
    save(&mut s, "Name", "Riley Moreno");
    for (name, dashes) in [("Work", false), ("Work", true), ("Web", false), ("Name", true)] {
        s.prefs.signature_dashes = dashes;
        s.run("account.signatures", &json!({"account": "sample", "newMessages": name})).unwrap();
        s.run("mail.new", &json!({})).unwrap();
        let text = format!("Riley Moreno is me.{}", body(&s));
        let c = s.compose.as_mut().unwrap();
        c.styles.edit_at(&c.body.clone(), &text, &Style::default(), None);
        c.body = text;
        let subject = format!("{name} {dashes}");
        s.run("compose.update", &json!({"to": "ann@x.example", "subject": subject})).unwrap();
        s.run("compose.saveDraft", &json!({})).unwrap();
        s.compose = None;
        s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
        let key = s.list.iter().find(|m| m.subject == subject).map(|m| m.key.clone()).unwrap();
        s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
        let c = s.compose.clone().unwrap();
        assert_eq!(c.signature_there(&s.quote_words), s.signature_named(name).map(|x| x.id.as_str()), "{subject}: {:?}", c.body);
        s.prefs.signature_dashes = false;
        save(&mut s, "Short", "R.");
        s.run("compose.insertSignature", &json!({"signature": "Short"})).unwrap();
        // One in HTML comes back from Drafts right under the text, as it always did.
        let gap = if name == "Web" { "\n" } else { "\n\n" };
        assert_eq!(body(&s), format!("Riley Moreno is me.{gap}R."), "{subject}");
        s.compose = None;
    }
    done(s);
}

/// A draft whose signature begins as the account's own does: the whole of it is known, and goes
/// when another is chosen.
#[test]
fn the_longest_signature_a_draft_has_is_its_own() {
    let mut s = sample_session("signatures-longest");
    save(&mut s, "Mine", "Didier");
    save(&mut s, "Full", "Didier\nDirecteur");
    s.run("account.signatures", &json!({"account": "sample", "newMessages": "Mine", "replies": "Mine"})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.insertSignature", &json!({"signature": "Full"})).unwrap();
    s.run("compose.update", &json!({"subject": "Longest"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let key = s.list.iter().find(|m| m.subject == "Longest").unwrap().key.to_id();
    s.run("draft.edit", &json!({"key": key})).unwrap();
    s.change_signature(None, 0).unwrap();
    assert!(!body(&s).contains("Directeur"), "{:?}", body(&s));
    done(s);
}

/// An account moved to Microsoft Graph keeps its signatures, look and all, not one more each.
#[test]
fn an_account_that_changes_servers_keeps_its_signatures() {
    let store = temp("signatures-graph");
    let mut s = reopen(&store);
    s.oauth_available = vec!["microsoft".into()];
    let id = s.run("account.add", &json!({"email": "zoe@hotmail.com", "oauth": "microsoft"})).unwrap()["account"].as_str().unwrap().to_string();
    s.run("signatures.save", &json!({"name": "Bold", "signature": "x", "html": "<p><b>Zoe</b></p>"})).unwrap();
    save(&mut s, "Short", "Z.");
    s.run("account.signatures", &json!({"account": id, "newMessages": "Bold", "replies": "Short"})).unwrap();
    s.run("account.useGraph", &json!({"account": id})).map(|_| ()).unwrap();
    let new = s.accounts.iter().find(|a| a.config.graph.is_some()).map(|a| a.config.id.clone()).unwrap();
    assert_eq!(uses(&s, &new), (Some("Bold".into()), Some("Short".into())));
    assert_eq!(names(&s), ["Bold", "Short"]);
    done(s);
}

/// The list is the person's own mail's: readable by them alone, no larger than is read again.
#[test]
fn the_list_is_kept_for_the_person_alone_and_within_bounds() {
    let store = temp("signatures-bounds");
    let mut s = reopen(&store);
    save(&mut s, "One", "x");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(store.root().join("signatures.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let one = s.signatures().first().cloned().unwrap();
    let many: Vec<crate::NamedSignature> =
        (0..=crate::SIGNATURES_MAX).map(|n| crate::NamedSignature { id: format!("s{n}"), name: format!("N{n}"), ..one.clone() }).collect();
    assert!(matches!(s.keep_signatures(many, &[]), Err(CmdError::Params(m)) if m.contains("the most kept")));
    // Too large to be read again: refused, and nothing changes.
    let logo = |n: usize| InlinePicture { cid: format!("p{n}@x"), name: "p".into(), mime: "image/png".into(), data: vec![7; 512 * 1024] };
    let html: String = (0..16).map(|n| format!("<img src=\"cid:p{n}@x\">")).collect();
    let large = |n: usize| crate::NamedSignature {
        id: format!("s{n}"),
        name: format!("N{n}"),
        raw_html: format!("<p>x{html}</p>"),
        pictures: (0..16).map(logo).collect(),
        ..Default::default()
    };
    assert!(matches!(s.keep_signatures((0..7).map(large).collect(), &[]), Err(CmdError::Params(m)) if m.contains("MB")));
    assert_eq!(names(&s), ["One"]);
    drop(s);
    assert_eq!(names(&reopen(&store)), ["One"]);
    let _ = std::fs::remove_dir_all(store.root());
}
