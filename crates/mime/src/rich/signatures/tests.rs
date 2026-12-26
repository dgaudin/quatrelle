// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Named signatures: the file read as hostile, and where one stands in a message.

use super::*;
use crate::rich::Style;

fn read(json: &str) -> Vec<NamedSignature> {
    serde_json::from_str::<ReadSignatures>(json).map(|r| r.0).unwrap_or_default()
}

/// What `place` finds in `text`, as the text it finds.
fn found(text: &str, signature: &str) -> Option<String> {
    let r = place(text, signature, text.chars().count())?;
    Some(text.chars().skip(r.start).take(r.len()).collect())
}

#[test]
fn what_is_kept_comes_back() {
    let text = format!("Riley Moreno\n{PICTURE}\nStudio");
    let mut styles = Styles::plain(&text);
    styles.restyle(&text, 0..5, |s| Style { bold: true, ..s.clone() });
    styles.restyle(&text, 13..14, |s| Style { picture: Some("logo@x".into()), ..s.clone() });
    let logo = InlinePicture { cid: "logo@x".into(), name: "logo.png".into(), mime: "image/png".into(), data: vec![0, 1, 254, 255, 7] };
    let s = NamedSignature { id: "a1".into(), name: "Work".into(), text, styles, pictures: vec![logo], ..Default::default() }.sound().unwrap();
    let json = serde_json::to_string(&[&s]).unwrap();
    assert!(json.contains("\"AAH+/wc=\""), "its pictures in base64: {json}");
    assert_eq!(read(&json), [s]);
    // Written in HTML: its words and its look are what the HTML reads as, and it stays as it is
    // however many times it's read (cleaned each time).
    let raw = r#"<table width="300"><tr><td><img src="cid:logo@x" width="40"></td><td><b>Riley</b> &amp; Co<br><a href="https://studio.example/?a=1&amp;b=2">Studio</a></td></tr></table>"#;
    let once = NamedSignature { name: "Web".into(), raw_html: raw.into(), ..Default::default() }.sound().unwrap();
    assert!(once.is_html() && once.text.contains("Riley & Co"), "{once:?}");
    let two = "<table border=1><tr><td>Riley Moreno<br>Producer</td><td>Studio</td></tr></table><p><img src=\"cid:logo@x\"></p>";
    let two = NamedSignature { name: "Two".into(), raw_html: two.into(), ..Default::default() }.sound().unwrap();
    assert_eq!(two.words(), "Riley Moreno Studio\nProducer", "told in a list without the table's lines: {}", two.text);
    let again = once.clone().sound().unwrap();
    assert!(again.same_content(&once), "{}\n{}", once.raw_html, again.raw_html);
}

#[test]
fn the_file_is_read_as_hostile() {
    // More than are kept: the rest passed over.
    let many: Vec<String> = (0..SIGNATURES_MAX + 50).map(|i| format!(r#"{{"id":"s{i}","name":"N{i}","text":"x"}}"#)).collect();
    assert_eq!(read(&format!("[{}]", many.join(","))).len(), SIGNATURES_MAX);
    // A name: on one line, nothing that turns the direction or hides, not two alike; no name or no
    // words, no signature. An id an account couldn't name, or another's, is none.
    let list = read(
        r#"[{"id":"a","name":" Wo\u202erk\u200b\n now\u0007 ","text":"Riley"}, {"id":"a","name":"work NOW","text":"R."},
            {"id":"../x","name":"Path","text":"R."}, {"name":"\u202e","text":"x"}, {"name":"Empty","text":" \n "}]"#,
    );
    let names: Vec<(&str, &str)> = list.iter().map(|s| (s.id.as_str(), s.name.as_str())).collect();
    assert_eq!(names, [("a", "Work now"), ("", "work NOW (2)"), ("", "Path")]);
    assert_eq!(signature_name(&"é".repeat(5000)).unwrap().chars().count(), SIGNATURE_NAME_MAX);
    // Its HTML goes out with every message: cleaned again, whoever wrote the file.
    let list =
        read(r#"[{"name":"H","text":"x","rawHtml":"<p onclick=\"a()\">Riley<script>b()</script><iframe src=\"https://x.example\"></iframe></p>"}]"#);
    let raw = &list[0].raw_html;
    assert!(raw.contains("Riley") && !raw.contains("script") && !raw.contains("onclick") && !raw.contains("iframe"), "{raw}");
    // The editor's own marks and control characters aren't words; styles are made to fit.
    let list = read(r#"[{"name":"M","text":"Ri\u0000ley\ue005\ue001!","styles":{"chars":[9,9],"palette":[],"paras":[]}}]"#);
    assert_eq!(list[0].text, "Riley!");
    assert!(list[0].styles.is_plain());
    // Pictures: only those shown, only pictures, none too large, not one that isn't base64.
    let big = crate::subject::base64(&vec![0u8; SIGNATURE_PICTURE_BYTES + 1]);
    let picture = |cid: &str, mime: &str, data: &str| format!(r#"{{"cid":"{cid}","name":"n","mime":"{mime}","data":"{data}"}}"#);
    let pictures = [
        picture("a@x", "image/png", "AAAA"),
        picture("a@x", "image/png", "BBBB"),
        picture("b@x", "text/html", "AAAA"),
        picture("c@x", "image/png", &big),
        picture("d@x", "image/png", "*not base64*"),
        picture("nobody@x", "image/png", "AAAA"),
    ];
    let html = "<p>R<img src='cid:a@x'><img src='cid:b@x'><img src='cid:c@x'><img src='cid:d@x'></p>";
    let list = read(&format!(r#"[{{"name":"P","text":"x","rawHtml":"{html}","pictures":[{}]}}]"#, pictures.join(",")));
    let kept: Vec<(&str, usize)> = list[0].pictures.iter().map(|p| (p.cid.as_str(), p.data.len())).collect();
    assert_eq!(kept, [("a@x", 3)]);
    // Junk is no list, and takes nothing down.
    for junk in ["", "{}", "[1]", "[{\"name\":3}]", "[[[[", "null"] {
        assert!(read(junk).is_empty(), "{junk}");
    }
}

#[test]
fn names_are_made_free() {
    assert_eq!(free_name("Work", &[]), "Work");
    assert_eq!(free_name("work", &["Work", "Work (2)"]), "work (3)");
    let long = "n".repeat(SIGNATURE_NAME_MAX);
    let free = free_name(&long, &[&long]);
    assert!(free.ends_with(" (2)") && free.chars().count() == SIGNATURE_NAME_MAX, "{free}");
}

#[test]
fn a_signature_is_found_where_it_stands() {
    let sig = "Riley Moreno\nStudio Lantern\nTel. 555 0100";
    assert_eq!(found(&format!("Hello,\nBye\n\n{sig}"), sig).as_deref(), Some(sig));
    // Written under, beside or around it: still it, and no more than it.
    assert_eq!(found(&format!("Hello\n{sig}\n\nPS: call me"), sig).as_deref(), Some(sig));
    assert_eq!(found(&format!("Hello {sig} thanks"), sig).as_deref(), Some(sig));
    // Gone.
    assert_eq!(found("Hello,\nBye", sig), None);
    assert_eq!(found("", sig), None);
    assert_eq!(found("Hello", ""), None);
    // Twice: the last, the one the message was given.
    let twice = format!("{sig}\n\nHello\n{sig}");
    assert_eq!(place(&twice, sig, usize::MAX).map(|r| r.start), Some(twice.chars().count() - sig.chars().count()));
    // Not in what's past the person's own text (an original quoted that has it too).
    let own = format!("Hello\n\n{sig}\n\n");
    let all = format!("{own}From: Riley\n{sig}\n");
    assert_eq!(place(&all, sig, own.chars().count()).map(|r| r.start), Some(7));
}

/// A signature of one name is never the sentence with that name in it.
#[test]
fn a_short_signature_isnt_the_sentence_with_its_words() {
    for text in ["Dear Riley,\nsee you", "Thanks Riley", "Riley, can you call?", "Best regards, Riley", "Ri"] {
        assert_eq!(found(text, "Riley"), None, "{text}");
    }
    assert_eq!(found("Riley\n\nRiley says hello", "Riley").as_deref(), Some("Riley"));
    assert_eq!(found("Dear Riley Moreno,\nBye", "Riley Moreno"), None);
}

/// What the person writes that begins as their signature does isn't it, whether the signature is
/// still there or gone: the words after its name make a sentence.
#[test]
fn a_sentence_that_begins_as_the_signature_isnt_it() {
    let sig = "Didier Gaudin";
    for text in [
        "Bonjour,\n\nDidier Gaudin est absent",
        "Bonjour,\n\nDidier Gaudin part",
        "Bonjour,\n\nDidier est absent",
        "Didier Gaudin\u{a0}est absent",
        "Bonjour,\n\nDidier Gaudon\n\nDidier Gaudin est absent",
    ] {
        assert_eq!(found(text, sig), None, "{text:?}");
    }
    let two = "Didier Gaudin\nDirecteur";
    for text in ["Bonjour,\n\nDidier Gaudin est absent", "Didier Gaudin est là.\n\nMerci", "Didier Gaudin est là.\n\nLe directeur"] {
        assert_eq!(found(text, two), None, "{text:?}");
    }
    // Its own line rather than the same word in a list under it.
    let list = "Bonjour,\n\nDidier\n\nPS : présents\nAnne\nDidier\nZoé";
    assert_eq!(place(list, "Didier", usize::MAX), Some(10..16));
}

/// Where no one looks (a command, a message behind), it's its own words in its own place, or
/// nothing: a paragraph at the end of what's written, or anywhere when it has several lines and is
/// there once.
#[test]
fn unseen_only_its_own_words_in_its_own_place_are_it() {
    let at = |text: &str, sig: &str| placed(text, sig, text.chars().count());
    let (one, two) = ("Didier", "Didier Gaudin\nDirecteur");
    assert_eq!(at("Bonjour,\n\nDidier", one), Some(10..16));
    assert_eq!(at("\n\nDidier\n\n", one), Some(2..8));
    assert_eq!(at("Didier", one), Some(0..6));
    assert_eq!(at("Bonjour,\n\nDidier Gaudin\nDirecteur\n\nPS : à demain", two), Some(10..33));
    for (text, sig) in [
        ("Présents :\nAnne\nDidier", one),
        ("Bonjour,\n\nDidier\n\nPS : à demain", one),
        ("Bonjour,\n\nDidier G.", one),
        ("Bonjour,\n\nDidier Gaudin\nDirecteur général", two),
        ("Bonjour Didier Gaudin\nDirecteur", two),
        ("Didier Gaudin\nDirecteur\n\nou\n\nDidier Gaudin\nDirecteur\n\nfin", two),
        ("", one),
        ("Bonjour", ""),
    ] {
        assert_eq!(at(text, sig), None, "{text:?}");
    }
}

/// Changed by hand it's still found, with what was put in among its lines, when it's the last thing
/// written; what's written around it isn't in it.
#[test]
fn a_signature_changed_by_hand_is_found() {
    let sig = "-- \nRiley Moreno\nStudio Lantern\nTel. 555 0100";
    let changed = "-- \nRiley Moreno\nAway until Monday\nStudio Lantern\nTel. 555 0199";
    assert_eq!(found(&format!("Hello Riley,\n\n{changed}\n\n"), sig).as_deref(), Some(changed));
    assert_eq!(found(&format!("Hello Riley,\n\n{changed}\n\nPS: see you"), sig), None, "not the last thing written");
    let one = "Riley Moreno · Studio Lantern";
    assert_eq!(found("Hello\n\nRiley Moreno · Studio Lantern, on leave", one).as_deref(), Some("Riley Moreno · Studio Lantern, on leave"));
    // One of its lines left alone in the text, far from being it: no longer it.
    assert_eq!(found("Hello\nTel. 555 0100\nBye", sig), None);
    // Its lines here and there in a long letter: not the letter.
    let letter = format!("Riley Moreno\n{}Studio Lantern\n{}Tel. 555 0100", "One more thing to say.\n".repeat(12), "And another one.\n".repeat(12));
    assert_eq!(found(&letter, sig), None);
}

/// Long, repeated or strange text costs a moment, and never panics.
#[test]
fn finding_one_in_strange_text_is_bounded() {
    let sig = "ab ".repeat(3000);
    let started = std::time::Instant::now();
    let _ = found(&"ab ".repeat(30_000), &sig);
    let _ = found(&"ab\n".repeat(30_000), &"ba\nab\n".repeat(2000));
    let _ = found(&format!("{}\n", "xy".repeat(400)).repeat(200), &format!("{}\n", "yx".repeat(400)).repeat(60));
    let _ = found("\u{200f}é\n\u{301}\n", "é\n\u{301}");
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

proptest::proptest! {
    /// Whatever is written around it, a signature that stands as it was put in is found, whole
    /// and nothing more, and never past the end of what's looked in.
    #[test]
    fn a_signature_put_in_is_found_whatever_is_around(
        above in "[a-zé ,.\n\u{200f}]{0,80}",
        sig in "[a-zé][a-zé ]{0,12}\n[a-zé][a-zé .]{0,12}(\n[a-z0-9]{1,8})?",
        below in "[a-zé ,.\n]{0,80}",
        cut in 0usize..200,
    ) {
        let sig = sig.trim_end();
        let text = format!("{above}\n{sig}\n{below}");
        proptest::prop_assert_eq!(found(&text, sig), Some(sig.to_string()));
        if let Some(r) = place(&text, sig, cut) {
            proptest::prop_assert!(r.start < r.end && r.end <= cut.min(text.chars().count()));
        }
    }
}
