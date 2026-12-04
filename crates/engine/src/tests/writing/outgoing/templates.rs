// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! My templates (upstream issue #327): pieces of text with a title, kept for the person on this
//! computer and put into a message being written where its cursor is, formatted as they were
//! made; `templates.json` read as hostile.

use quatrelle_mime::rich::{PICTURE, Style, Styles};

use super::*;
use crate::session::{TEMPLATE_HTML_MAX, TEMPLATE_TEXT_MAX, TEMPLATE_TITLE_MAX, TEMPLATES_FILE_MAX, TEMPLATES_MAX, Template};

fn titles(s: &mut Session) -> Vec<String> {
    let v = s.run("templates.list", &json!({})).unwrap();
    v["templates"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap().to_string()).collect()
}

fn reopen(store: &Store) -> Session {
    Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0))
}

/// Made, listed, renamed, changed, put into a message at a place in it (formatted, in the look
/// around it, or as words alone in plain text), deleted; kept between runs, in a file only the
/// person reads; a title another one has is refused on renaming, and a title is one line.
#[test]
fn templates_are_kept_and_put_into_a_message() {
    let store = temp("templates");
    sample::seed_if_empty(&store, NOW).unwrap();
    let mut s = reopen(&store);
    assert!(titles(&mut s).is_empty());
    s.run("templates.save", &json!({"title": "Bank details", "text": "IBAN on request"})).unwrap();
    s.run(
        "templates.save",
        &json!({"title": "  Directions\nto the studio ", "text": "Take the second left.", "html": "<p>Take the <b>second</b> left.</p>"}),
    )
    .unwrap();
    assert_eq!(titles(&mut s), ["Bank details", "Directions to the studio"]);
    // Saved again under its title, in another case: changed in its place.
    s.run("templates.save", &json!({"title": "bank details", "text": "IBAN FR00 0000"})).unwrap();
    assert_eq!(titles(&mut s), ["bank details", "Directions to the studio"]);
    // Renamed to another's title: refused.
    assert!(matches!(
        s.run("templates.save", &json!({"title": "Directions to the studio", "text": "x", "was": "bank details"})),
        Err(CmdError::Params(_))
    ));
    s.run("templates.save", &json!({"title": "Bank", "text": "IBAN FR00 0000", "was": "bank details"})).unwrap();
    assert_eq!(titles(&mut s), ["Bank", "Directions to the studio"]);
    for bad in [
        json!({"title": " ", "text": "x"}),
        json!({"title": "Empty", "text": "  \n "}),
        json!({"title": "No text"}),
        json!({"title": "\u{202E}", "text": "x"}),
    ] {
        assert!(s.run("templates.save", &bad).is_err(), "{bad}");
    }

    // Into a message at its cursor, formatted.
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"body": "Hello,\n\nSee you."})).unwrap();
    let r = s.run("compose.insertTemplate", &json!({"title": "directions to the studio", "at": 7})).unwrap();
    let c = s.compose.clone().unwrap();
    assert_eq!(c.body, "Hello,\nTake the second left.\nSee you.");
    assert_eq!(r["end"], json!(7 + "Take the second left.".chars().count()));
    let second = c.body.find("second").map(|b| c.body[..b].chars().count()).unwrap();
    assert!(c.styles.style(second).bold && !c.styles.style(second - 2).bold, "its look kept");
    // One with no look of its own takes the look around it, as typing would.
    let s_end = c.body.chars().count();
    let mut italic = c.styles.clone();
    italic.restyle(&c.body, s_end - 8..s_end, |st| Style { italic: true, ..st.clone() });
    s.compose.as_mut().unwrap().styles = italic;
    s.run("compose.insertTemplate", &json!({"title": "Bank", "at": s_end})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.body.ends_with("See you.IBAN FR00 0000"), "{}", c.body);
    assert!(c.styles.style(c.body.chars().count() - 1).italic, "in the look before it");
    // In plain text: the words alone.
    s.run("compose.format", &json!({"plain": true})).unwrap();
    s.run("compose.insertTemplate", &json!({"title": "Directions to the studio"})).unwrap();
    let c = s.compose.clone().unwrap();
    assert!(c.body.starts_with("Take the second left.Hello,"), "{}", c.body);
    assert!(!c.styles.style(9).bold, "no look of its own in plain text");
    assert!(matches!(s.run("compose.insertTemplate", &json!({"title": "Nothing like it"})), Err(CmdError::Params(_))));
    s.run("compose.discard", &json!({})).unwrap();
    assert!(matches!(s.run("compose.insertTemplate", &json!({"title": "Bank"})), Err(CmdError::Disabled(_))), "no message");

    // Kept between runs, only for the person, and deleted.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(store.root().join("templates.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "readable by the person alone");
    }
    drop(s);
    let mut s = reopen(&store);
    assert_eq!(titles(&mut s), ["Bank", "Directions to the studio"]);
    assert!(s.template("Directions to the studio").is_some_and(|t| t.html.contains("<b>") || t.html.contains("bold")));
    s.run("templates.remove", &json!({"title": "bank"})).unwrap();
    assert!(s.run("templates.remove", &json!({"title": "bank"})).is_err());
    assert_eq!(titles(&mut s), ["Directions to the studio"]);
    done(s);
}

/// Hostile and huge: pictures and the editor's own marks left out of a template (made from text
/// with them, or read from HTML naming a picture on the web), right-to-left text as it is, a
/// text far past any kept to its length, a title of a thousand characters cut and one that turns
/// the text around cleaned, hundreds of templates up to the most.
#[test]
fn templates_hold_what_they_should_and_no_more() {
    let store = temp("templates-hostile");
    sample::seed_if_empty(&store, NOW).unwrap();
    let mut s = reopen(&store);
    // A picture in its text, as the editor keeps one, and the signature's mark: left out, with
    // their look.
    let text = format!("Logo {PICTURE}here{}", quatrelle_mime::rich::SIGNATURE);
    let mut styles = Styles::plain(&text);
    styles.restyle(&text, 5..6, |st| Style { picture: Some("logo@x".into()), ..st.clone() });
    styles.restyle(&text, 6..10, |st| Style { bold: true, ..st.clone() });
    let t = Template::new("Logo", &text, &styles).unwrap();
    assert_eq!(t.text, "Logo here");
    assert!(!t.html.contains("<img"), "{}", t.html);
    let (body, st) = t.parts();
    assert_eq!(body, "Logo here");
    assert!(st.style(6).bold && st.palette.iter().all(|p| p.picture.is_none()));
    // HTML naming pictures, on the web and in the message: none comes in, the words do.
    s.run(
        "templates.save",
        &json!({"title": "Pictured", "text": "", "html": "<p>Hi <img src=\"https://tracker.example.com/p.gif\"><img src=\"cid:logo@x\"> there</p>"}),
    )
    .unwrap();
    let t = s.template("Pictured").unwrap();
    assert!(!t.html.contains("tracker.example.com") && !t.html.contains("<img"), "{}", t.html);
    let words = t.parts().0;
    assert!(words.starts_with("Hi") && words.ends_with("there") && !words.contains(PICTURE), "{words:?}");
    // Right to left, kept as written; a title's direction override taken out.
    let hebrew = "שלום, ההודעה התקבלה";
    s.run("templates.save", &json!({"title": "תודה", "text": hebrew})).unwrap();
    assert_eq!(s.template("תודה").map(|t| t.parts().0), Some(hebrew.to_string()));
    s.run("templates.save", &json!({"title": "\u{202E}gnp.exe", "text": "x"})).unwrap();
    assert!(titles(&mut s).contains(&"gnp.exe".to_string()), "{:?}", titles(&mut s));
    // Huge: kept to its length.
    let huge = "word ".repeat(200_000);
    s.run("templates.save", &json!({"title": "Huge", "text": huge})).unwrap();
    assert_eq!(s.template("Huge").map(|t| t.text.chars().count()), Some(TEMPLATE_TEXT_MAX - 1), "cut, its end trimmed");
    let long_title = "T".repeat(1000);
    s.run("templates.save", &json!({"title": long_title, "text": "x"})).unwrap();
    assert!(titles(&mut s).iter().any(|t| t.chars().count() == TEMPLATE_TITLE_MAX));
    // Hundreds: up to the most, then refused.
    for n in 0..TEMPLATES_MAX {
        let _ = s.run("templates.save", &json!({"title": format!("Reply {n}"), "text": format!("Answer {n}")}));
    }
    assert_eq!(titles(&mut s).len(), TEMPLATES_MAX);
    assert!(matches!(s.run("templates.save", &json!({"title": "One more", "text": "x"})), Err(CmdError::Params(_))));
    done(s);
}

/// `templates.json` read as hostile: damaged by hand, it's set aside and the next run starts
/// with none (and keeps new ones); past its length, set aside unread; wrong in parts, what can
/// be a template is kept (each title once, each part to its length); a million empty ones read
/// no further than the most kept; a file that can't be read is never written over.
#[test]
fn a_hostile_templates_file_is_set_aside_or_read_within_bounds() {
    let store = temp("templates-file");
    sample::seed_if_empty(&store, NOW).unwrap();
    let path = store.root().join("templates.json");
    // Damaged.
    std::fs::write(&path, b"[{\"title\": \"Half").unwrap();
    let mut s = reopen(&store);
    assert!(titles(&mut s).is_empty());
    assert!(path.with_extension("json.bad").exists(), "set aside");
    s.run("templates.save", &json!({"title": "Fresh", "text": "Start again"})).unwrap();
    drop(s);
    // Past its length: set aside, unread.
    let _ = std::fs::remove_file(path.with_extension("json.bad"));
    let long = format!("[{{\"title\": \"Big\", \"text\": \"{}\"}}]", "a".repeat(usize::try_from(TEMPLATES_FILE_MAX).unwrap()));
    std::fs::write(&path, long.as_bytes()).unwrap();
    let mut s = reopen(&store);
    assert!(titles(&mut s).is_empty());
    assert!(path.with_extension("json.bad").exists() && !path.exists(), "set aside");
    drop(s);
    // Wrong in parts.
    let parts = json!([
        {"title": "", "text": "no title"},
        {"title": "Ok", "text": "fine\r\nsecond\u{0007} line"},
        {"title": "ok", "text": "twice"},
        {"title": "Empty"},
        {"title": "Odd\u{0000}\u{001B}[2J", "text": "kept", "extra": [1, 2, 3]},
        {"title": "Html too big", "text": "words", "html": "x".repeat(TEMPLATE_HTML_MAX + 1)},
    ]);
    std::fs::write(&path, serde_json::to_vec(&parts).unwrap()).unwrap();
    let mut s = reopen(&store);
    assert_eq!(titles(&mut s), ["Ok", "Odd[2J", "Html too big"]);
    assert_eq!(s.template("Ok").unwrap().text, "fine\nsecond line");
    assert!(s.template("Html too big").unwrap().html.is_empty());
    drop(s);
    // A million empty ones, then a real one past the most: read no further.
    let mut many = "[".to_string();
    for n in 0..TEMPLATES_MAX {
        many.push_str(&format!("{{\"title\":\"T{n}\",\"text\":\"x\"}},"));
    }
    many.push_str(&"{},".repeat(1_000_000));
    many.push_str("{\"title\":\"Last\",\"text\":\"x\"}]");
    std::fs::write(&path, many.as_bytes()).unwrap();
    let mut s = reopen(&store);
    let read = titles(&mut s);
    assert_eq!(read.len(), TEMPLATES_MAX);
    assert!(!read.contains(&"Last".to_string()));
    drop(s);
    // Not JSON's kind of list at all: set aside.
    std::fs::write(&path, b"{\"title\": \"Not a list\"}").unwrap();
    let mut s = reopen(&store);
    assert!(titles(&mut s).is_empty());
    done(s);
}

/// A templates file that can't be read (here, a folder where it should be) is never written
/// over: changes are refused, saying why, and the session opens all the same.
#[test]
fn templates_that_cant_be_read_are_never_written_over() {
    let store = temp("templates-unread");
    sample::seed_if_empty(&store, NOW).unwrap();
    let path = store.root().join("templates.json");
    std::fs::create_dir_all(&path).unwrap();
    let mut s = reopen(&store);
    assert!(titles(&mut s).is_empty());
    let r = s.run("templates.save", &json!({"title": "New", "text": "x"}));
    assert!(matches!(&r, Err(CmdError::Failed(m)) if m.contains("couldn't be read")), "{r:?}");
    assert!(path.is_dir(), "left as it was");
    done(s);
}
