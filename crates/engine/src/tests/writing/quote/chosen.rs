// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what becomes of the original in a reply or forward, as chosen (File › Options ›
//! Mail): included as ever, further in, marked down its side, attached, or left out of a reply.

use super::super::drafts::again::put;
use super::super::drafts::open_in_inbox;
use super::*;
use quatrelle_mime::SetOff;
use quatrelle_mime::rich;

fn sign_as(s: &mut Session, text: &str) {
    s.run("account.setSignature", &json!({"account": "sample", "signature": text})).unwrap();
}

fn open_plain(s: &mut Session) {
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let k = key_of(s, "Sound mix, version 3");
    s.run("list.open", &k).unwrap();
}

/// Include is what replies did before: the same text, look and HTML.
#[test]
fn include_is_as_before() {
    let mut s = sample_session("original-include");
    open_mill(&mut s);
    s.run("mail.reply", &json!({})).unwrap();
    let before = s.compose.clone().unwrap();
    s.run("compose.discard", &json!({})).unwrap();
    let out = s.run("options.original", &json!({"reply": "include", "forward": "include"})).unwrap();
    assert_eq!(out, json!({"reply": "include", "forward": "include", "sign": ">"}));
    s.run("mail.reply", &json!({})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!((c.bodies().1, c.body, c.styles), (before.bodies().1, before.body, before.styles));
    assert_eq!(serde_json::to_value(&s.prefs).unwrap().get("defaults"), None, "nothing chosen, nothing saved");
    done(s);
}

/// An original in HTML set off: its header goes in the box with it, further in or with a line
/// down its side; in the plain-text version its lines are moved in or begin with the sign.
#[test]
fn an_original_in_html_is_set_off_with_its_header() {
    let mut s = sample_session("original-html");
    open_mill(&mut s);
    sign_as(&mut s, "Sam Rivers");
    for (code, how, line, mark) in [("indent", SetOff::Indent, "margin:5pt 0 5pt 30pt", "    "), ("prefix", SetOff::Line, "border-left:solid", "| ")]
    {
        s.run("options.original", &json!({"reply": code, "forward": code, "sign": "|"})).unwrap();
        for answer in ["mail.reply", "mail.forward"] {
            s.run(answer, &json!({})).unwrap();
            let c = s.compose.clone().unwrap();
            let q = c.quote.clone().unwrap();
            assert_eq!(q.set_off, how, "{answer}");
            assert!(!c.body.contains("Subject:") && c.body.contains("Sam Rivers"), "{answer}: {}", c.body);
            let (header, styles) = q.cell(0).unwrap();
            assert!(header.contains("Subject: Invoice"), "{answer}: the header is its first block");
            let at = |x: &str| styles.style(header[..header.find(x).unwrap()].chars().count()).bold;
            assert_eq!((at("Subject:"), at("Invoice")), (true, false), "{answer}: its labels in bold");
            let (text, html, pictures) = c.bodies();
            let html = html.unwrap();
            let at = |x: &str| html.find(x).unwrap_or_else(|| panic!("{answer}: {x} in {html}"));
            assert!(at("Sam Rivers") < at(line) && at(line) < at("Invoice") && at("Invoice") < at("A warning in red"), "{answer}");
            assert_eq!(pictures.len(), 1, "{answer}: its picture goes with it");
            let header = text.lines().find(|l| l.contains("Subject: Invoice")).unwrap();
            assert!(header.starts_with(mark), "{answer}: {text}");
            assert!(text.lines().any(|l| l.starts_with(mark) && l.contains("A warning in red")), "{answer}: {text}");
            assert!(text.lines().any(|l| l == "Sam Rivers"), "{answer}: what's written isn't marked: {text}");
            s.run("compose.discard", &json!({})).unwrap();
        }
    }
    done(s);
}

/// Kept as a draft and opened again, the original is set off as it was, once; changed, it still is.
#[test]
fn a_draft_keeps_its_original_set_off() {
    let mut s = sample_session("original-draft");
    open_mill(&mut s);
    s.run("options.original", &json!({"reply": "prefix"})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.update", &json!({"subject": "Set off"})).unwrap();
    let c = s.compose.as_mut().unwrap();
    let n = cell_with(c, "A warning");
    c.in_quote_cell(n, |c| {
        c.body = c.body.replace("A warning in red", "Paid on Friday");
        c.styles.fit(&c.body);
    });
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    for _ in 0..2 {
        s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
        let draft = key_of(&s, "Set off");
        s.run("draft.edit", &draft).unwrap();
        let c = s.compose.clone().unwrap();
        assert_eq!(c.quote.as_ref().map(|q| q.set_off), Some(SetOff::Line));
        let (text, html, _) = c.bodies();
        let html = html.unwrap();
        assert_eq!(html.matches("quatrelle-lined").count(), 1, "{html}");
        assert!(html.contains("Paid on Friday") && text.lines().any(|l| l.starts_with("> ") && l.contains("Paid on Friday")), "{text}");
        s.run("compose.saveDraft", &json!({})).unwrap();
        s.compose = None;
    }
    done(s);
}

/// An original in plain text: a line down its side is drawn as beside one in HTML, its header in the
/// box, and in the plain-text version its lines begin with the sign, each as it was; moved in, it stays
/// in the text.
#[test]
fn an_original_in_plain_text_is_set_off_too() {
    let mut s = sample_session("original-plain");
    open_plain(&mut s);
    sign_as(&mut s, "Sam Rivers");
    s.run("mail.reply", &json!({})).unwrap();
    let before = s.compose.clone().unwrap();
    s.run("compose.discard", &json!({})).unwrap();
    s.run("options.original", &json!({"reply": "prefix", "sign": "|"})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    let c = s.compose.clone().unwrap();
    let at = before.body.split('\n').position(|l| l.starts_with("From: ")).unwrap();
    assert!(!c.body.contains("From:") && c.body.contains("Sam Rivers"), "{}", c.body);
    let (text, html, _) = c.bodies();
    let html = html.unwrap();
    assert_eq!((html.matches("quatrelle-lined").count(), html.matches("<b>From:</b>").count()), (1, 1), "{html}");
    let boxed = html.split("quatrelle-lined").nth(1).unwrap();
    assert!(boxed.contains("From:") && !boxed.contains(">| ") && !html.split("quatrelle-lined").next().unwrap().contains("From:"), "{html}");
    let want: Vec<String> = before.body.trim_end().split('\n').skip(at).map(|l| if l.is_empty() { "|".into() } else { format!("| {l}") }).collect();
    let from = text.split('\n').position(|l| l.starts_with("| From: ")).unwrap();
    assert_eq!(text.trim_end().split('\n').skip(from).collect::<Vec<_>>(), want, "each line as it was");
    // Kept as a draft and opened again, it's set off as it was, once.
    s.run("compose.update", &json!({"subject": "Set off in plain"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let draft = key_of(&s, "Set off in plain");
    s.run("draft.edit", &draft).unwrap();
    let c = s.compose.clone().unwrap();
    let (again, html, _) = c.bodies();
    assert_eq!((again.trim(), html.unwrap().matches("quatrelle-lined").count()), (text.trim(), 1));
    s.run("compose.discard", &json!({})).unwrap();
    open_plain(&mut s);

    s.run("options.original", &json!({"reply": "indent"})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body, before.body);
    assert_eq!((c.styles.para(0).indent, c.styles.para(at).indent, c.styles.para(at + 2).indent), (0, 1, 1));
    done(s);
}

/// Every space, tab, blank line and mark of a plain-text original is in the plain text of the reply as
/// it came, after its sign; in its HTML what looks like a tag is text, and the editor has it so too.
#[test]
fn a_plain_original_marked_down_its_side_loses_nothing() {
    let mut s = sample_session("original-exact");
    let body = "    four spaces\r\na  b\r\n\tone tab\r\n\r\n\r\n* a star\r\n- a dash\r\n1. one\r\n<b>not bold</b> & co\r\n> older\r\n-- \r\nAnn\r\n";
    let raw = format!(
        "From: Ann <ann@x.example>\r\nTo: me@x.example\r\nSubject: Exact\r\nMessage-ID: <e1@x.example>\r\nDate: Mon, 26 Oct 2026 10:07:00 +0000\r\n\r\n{body}"
    );
    let key = open_in_inbox(&mut s, raw.as_bytes(), 9507);
    let mut texts = Vec::new();
    for code in ["include", "prefix"] {
        s.run("options.original", &json!({"reply": code, "sign": "|"})).unwrap();
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        s.run("mail.reply", &json!({})).unwrap();
        let c = s.compose.clone().unwrap();
        let (text, html, _) = c.bodies();
        assert!(html.unwrap().contains("&lt;b&gt;not bold&lt;/b&gt; &amp; co"), "{code}");
        if let Some(q) = &c.quote {
            assert_eq!((q.cells(), c.body.contains("four spaces")), (1, false));
            assert!(q.cell(0).unwrap().0.contains("    four spaces\na  b\n"));
        }
        texts.push(text.trim_end().to_string());
        s.run("compose.discard", &json!({})).unwrap();
    }
    let original = |text: &str, from: &str| text.split_once(from).unwrap().1.to_string();
    let was: Vec<String> = original(&texts[0], "Subject: Exact\n").split('\n').map(str::to_string).collect();
    let now: Vec<String> = original(&texts[1], "| Subject: Exact\n")
        .split('\n')
        .map(|l| l.strip_prefix("| ").or_else(|| l.strip_prefix('|')).unwrap_or("not marked").to_string())
        .collect();
    assert_eq!(now, was);
    done(s);
}

/// Attached, the original goes whole and as it came, nothing of it in the text; left out of a
/// reply, only the thread remembers it. The signature stays, and so does what the reply answers.
#[test]
fn an_original_attached_or_left_out_is_not_in_the_text() {
    let mut s = sample_session("original-attached");
    let key = open_mill(&mut s);
    let raw = s.kept_or_held(&key).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    let before = s.compose.clone().unwrap();
    s.run("compose.discard", &json!({})).unwrap();
    for sig in ["", "Sam Rivers"] {
        sign_as(&mut s, sig);
        let own = if sig.is_empty() { String::new() } else { format!("\n\n{sig}") };
        s.run("options.original", &json!({"reply": "attach", "forward": "attach"})).unwrap();
        for answer in ["mail.reply", "mail.replyAll", "mail.forward"] {
            s.run(answer, &json!({})).unwrap();
            let c = s.compose.clone().unwrap();
            assert_eq!((c.body.as_str(), c.quote.is_none(), c.inline.len()), (own.as_str(), true, 0), "{answer}");
            assert!((0..c.body.split('\n').count()).all(|n| !c.styles.para(n).rule), "{answer}: no line over nothing");
            assert_eq!(c.attachments.len(), 1, "{answer}");
            assert_eq!((c.attachments[0].mime.as_str(), &c.attachments[0].data), ("message/rfc822", &raw), "{answer}");
            s.run("compose.discard", &json!({})).unwrap();
        }
        s.run("options.original", &json!({"reply": "leave"})).unwrap();
        s.run("mail.reply", &json!({})).unwrap();
        let c = s.compose.clone().unwrap();
        assert_eq!((c.body.as_str(), c.attachments.len(), c.quote.is_none()), (own.as_str(), 0, true));
        assert_eq!((c.to, c.subject, c.in_reply_to, c.references), {
            let b = before.clone();
            (b.to, b.subject, b.in_reply_to, b.references)
        });
        s.run("compose.discard", &json!({})).unwrap();
    }
    done(s);
}

/// To be attached, a message that isn't here whole is refused before anything opens; the one being
/// written stays.
#[test]
fn an_original_not_here_whole_isnt_attached() {
    let mut s = sample_session("original-missing");
    s.run("options.original", &json!({"reply": "attach"})).unwrap();
    // One whose text would be enough to quote, and one with pictures.
    open_plain(&mut s);
    for _ in 0..2 {
        s.reading.as_mut().unwrap().text_first = true;
        assert!(s.run("mail.reply", &json!({})).is_err());
        assert!(s.compose.is_none());
        open_mill(&mut s);
    }
    s.reading.as_mut().unwrap().text_first = true;
    s.run("options.original", &json!({"reply": "leave"})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    assert!(s.compose.is_some(), "left out, its text is enough");
    done(s);
}

/// Whatever becomes of the original, its words are never taken for the writer's: the reminder of an
/// attachment said and missing looks at what was written alone.
#[test]
fn the_originals_words_are_never_the_writers() {
    let mut s = sample_session("original-words");
    let raw = b"From: Ann <ann@x.example>\r\nTo: me@x.example\r\nSubject: The file attached\r\nMessage-ID: <w1@x.example>\r\nDate: Mon, 26 Oct 2026 10:07:00 +0000\r\n\r\nSee attached.\r\n";
    let html = b"From: Ann <ann@x.example>\r\nTo: me@x.example\r\nSubject: The file attached\r\nMessage-ID: <w2@x.example>\r\nDate: Mon, 26 Oct 2026 10:07:00 +0000\r\nContent-Type: text/html\r\n\r\n<p>See <b>attached</b>.</p>\r\n";
    for (raw, form, uid) in [(&raw[..], "text", 9501), (&html[..], "html", 9502)] {
        let key = open_in_inbox(&mut s, raw, uid);
        for code in ["include", "indent", "prefix", "leave", "attach"] {
            s.run("options.original", &json!({"reply": code, "sign": "»"})).unwrap();
            s.run("list.open", &json!({"key": key.to_id()})).unwrap();
            s.run("mail.reply", &json!({})).unwrap();
            let checks = |s: &mut Session| {
                let c = s.compose.clone().unwrap();
                s.send_checks(&c, &quatrelle_mime::Draft { attachments: c.attachments.clone(), ..Default::default() })
            };
            let none = checks(&mut s);
            assert!(!none.contains(&crate::SendCheck::MissingAttachment), "{form}, {code}: {none:?}");
            let c = s.compose.as_mut().unwrap();
            rich::splice(&mut c.body, &mut c.styles, 0..0, "Here is my file attached", &rich::Styles::default());
            assert!(checks(&mut s).contains(&crate::SendCheck::MissingAttachment), "{form}, {code}: the writer's are");
            // A file of the writer's own: nothing is missing.
            let file =
                quatrelle_mime::OutAttachment { name: "quote.pdf".into(), mime: "application/pdf".into(), data: vec![1], ..Default::default() };
            s.compose.as_mut().unwrap().attachments.push(file);
            assert!(!checks(&mut s).contains(&crate::SendCheck::MissingAttachment), "{form}, {code}: there is one");
            s.run("compose.discard", &json!({})).unwrap();
        }
    }
    done(s);
}

/// An original marked with a sign in the text (a draft of 1.15's) is known by the one it has, not by
/// the one chosen since: its signature isn't the reply's, its words aren't rewritten nor looked in
/// for an attachment.
#[test]
fn an_original_marked_before_the_sign_changed_is_still_the_original() {
    let mut s = sample_session("original-sign-changed");
    s.run("account.setSignature", &json!({"account": "sample", "signature": "Sam Rivers\nGreen Lantern"})).unwrap();
    s.run("signatures.save", &json!({"name": "Short", "signature": "S."})).unwrap();
    let raw = b"From: Ann <ann@x.example>\r\nTo: me@x.example\r\nSubject: Rates\r\nMessage-ID: <s1@x.example>\r\nDate: Mon, 26 Oct 2026 10:07:00 +0000\r\n\r\nSee attached.\r\n\r\nSam Rivers\r\nGreen Lantern\r\n";
    let key = open_in_inbox(&mut s, raw, 9504);
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    let c = s.compose.as_mut().unwrap();
    let (own, original) = c.body.split_once("From: ").unwrap();
    let marked: Vec<String> = format!("From: {original}").split('\n').map(|l| if l.is_empty() { "|".into() } else { format!("| {l}") }).collect();
    c.body = format!("{own}{}", marked.join("\n"));
    c.styles.fit(&c.body.clone());
    let c = s.compose.clone().unwrap();
    assert!(c.body.contains("| From: Ann"), "{}", c.body);
    assert!(!s.has_written_text(), "nothing of the writer's to rewrite");
    assert!(!s.send_checks(&c, &quatrelle_mime::Draft::default()).contains(&crate::SendCheck::MissingAttachment));
    s.change_signature(Some("Short"), 0).unwrap();
    let body = &s.compose.as_ref().unwrap().body;
    assert!(body.starts_with("\n\nS.\n") && body.contains("| Sam Rivers\n| Green Lantern"), "{body}");
    // The reply's own taken out by hand, the original's is left.
    let c = s.compose.as_mut().unwrap();
    c.body = c.body.replacen("S.", "", 1);
    c.styles.fit(&c.body.clone());
    let was = c.body.clone();
    s.change_signature(None, 0).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().body, was);
    done(s);
}

/// A draft opened again keeps the sign its original's lines have in plain text.
#[test]
fn a_draft_keeps_the_sign_of_its_original() {
    let mut s = sample_session("original-sign-draft");
    open_mill(&mut s);
    s.run("options.original", &json!({"reply": "prefix", "sign": "»"})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.update", &json!({"subject": "Signed off"})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.compose = None;
    s.run("options.original", &json!({"sign": ">"})).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let draft = key_of(&s, "Signed off");
    s.run("draft.edit", &draft).unwrap();
    let (text, ..) = s.compose.as_ref().unwrap().bodies();
    assert!(text.lines().any(|l| l.starts_with("» From: ")) && !text.contains("\n> "), "{text}");
    done(s);
}

/// In a thread of the writer's own, the original has their signature too: the reply's keeps its
/// look, and what's typed has the one chosen.
#[test]
fn the_reply_s_signature_keeps_its_look_when_the_original_has_it_too() {
    let mut s = sample_session("original-own-signature");
    s.run("account.setSignature", &json!({"account": "sample", "signature": "Sam Rivers\nGreen Lantern"})).unwrap();
    let raw = b"From: Ann <ann@x.example>\r\nTo: me@x.example\r\nSubject: Again\r\nMessage-ID: <s2@x.example>\r\nDate: Mon, 26 Oct 2026 10:07:00 +0000\r\n\r\nYes.\r\n\r\nSam Rivers\r\nGreen Lantern\r\n";
    let key = open_in_inbox(&mut s, raw, 9505);
    s.run("options.writingLook", &json!({"font": "Georgia"})).unwrap();
    for answer in ["mail.reply", "mail.forward"] {
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        s.run(answer, &json!({})).unwrap();
        let c = s.compose.as_ref().unwrap();
        let at = c.body[..c.body.find("Sam Rivers").unwrap()].chars().count();
        assert_eq!((c.styles.style(0).font.as_deref(), c.styles.style(at).font), (Some("Georgia"), None), "{answer}");
        s.run("compose.discard", &json!({})).unwrap();
    }
    done(s);
}

/// The settings file and the commands: what isn't a choice is refused, or read as Include; a forward
/// can't leave out what it forwards.
#[test]
fn a_choice_that_is_none_is_refused_or_read_as_include() {
    let mut s = sample_session("original-odd");
    for bad in [
        json!({"reply": "bottom"}),
        json!({"reply": 1}),
        json!({"forward": "leave"}),
        json!({"sign": ""}),
        json!({"sign": "a b"}),
        json!({"sign": "\u{202e}>"}),
        json!({"sign": ">\nX"}),
        json!({"reply": "indent", "forward": "leave"}),
    ] {
        assert!(s.run("options.original", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.prefs.defaults, Default::default(), "nothing is changed by half");
    let saved = json!({"defaults": {"replyOriginal": "leave", "forwardOriginal": "leave", "quoteSign": "\u{202e}"}});
    let (p, unread) = crate::Prefs::from_saved(&saved).unwrap();
    assert!(unread.is_empty());
    assert_eq!((p.defaults.reply_original, p.defaults.forward_original, p.defaults.sign()), (crate::Original::Leave, crate::Original::Include, ">"));
    s.run("options.original", &json!({"reply": "prefix", "sign": "»"})).unwrap();
    let (p, _) = crate::Prefs::from_saved(&serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert_eq!(p.defaults, s.prefs.defaults);
    done(s);
}

/// A long original's lines are all given the sign in one go.
#[test]
fn a_long_original_is_marked_quickly() {
    let mut s = sample_session("original-long");
    let body = "a line of it\r\n".repeat(60_000);
    let raw = format!("From: Ann <ann@x.example>\r\nTo: me@x.example\r\nSubject: Long\r\nMessage-ID: <l1@x.example>\r\n\r\n{body}");
    open_in_inbox(&mut s, raw.as_bytes(), 9503);
    s.run("options.original", &json!({"reply": "prefix"})).unwrap();
    let start = std::time::Instant::now();
    s.run("mail.reply", &json!({})).unwrap();
    assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
    let c = s.compose.as_ref().unwrap();
    assert!(c.body.matches("\n> a line of it").count() > 50_000 || c.body.len() < 200_000, "{}", c.body.len());
    done(s);
}

/// The original attached, of one's own mail: its copy says who had it in blind copy, and where that
/// copy was to go; whoever the answer is for is told neither. The rest goes as it was, and the
/// message kept here stays whole.
#[test]
fn an_original_attached_names_nobody_in_blind_copy() {
    let mut s = sample_session("original-attached-bcc");
    let rest = "From: Riley Chen <riley@studio.example>\r\nTo: Ana <ana@soundlab.example>\r\nSubject: The plan\r\n\
                Message-ID: <plan@studio.example>\r\nDate: Tue, 01 Dec 2026 10:00:00 +0000\r\n\r\nBcc: only a word here\r\n";
    let asked = quatrelle_mime::DraftOptions {
        send: quatrelle_model::SendOptions { delivery_receipt: true, copy: quatrelle_model::SentCopy::Folder("Secret".repeat(40)) },
        ..Default::default()
    };
    let copy = format!("Bcc: boss@studio.example,\r\n lea@studio.example\r\n{rest}").into_bytes();
    let copy = quatrelle_mime::with_draft_options(copy, &asked);
    assert_eq!(quatrelle_mime::draft_options(&copy), asked, "read as Quatrelle writes it");
    let key = put(&mut s, "Sent", 9100, &copy);
    s.run("options.original", &json!({"reply": "attach", "forward": "attach"})).unwrap();
    for answer in ["mail.reply", "mail.replyAll", "mail.forward"] {
        s.run(answer, &json!({"key": key.to_id()})).unwrap();
        s.run("compose.update", &json!({"to": "zoe@example.org"})).unwrap();
        let c = s.compose.clone().unwrap();
        assert_eq!(c.attachments.len(), 1, "{answer}");
        assert_eq!(String::from_utf8_lossy(&c.attachments[0].data), rest, "{answer}");
        s.run("compose.discard", &json!({})).unwrap();
    }
    assert_eq!(s.store.as_ref().unwrap().read_body(&key), Some(copy));
    done(s);
}
