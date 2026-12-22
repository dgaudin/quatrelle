// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use super::*;

fn object(key: &str, kind: &str, id: &str, name: &str) -> RichObject {
    RichObject { key: key.into(), kind: kind.into(), id: id.into(), name: name.into(), ..RichObject::default() }
}

fn runs(t: &TalkText) -> Vec<&Run> {
    t.body.blocks.iter().flat_map(|b| &b.runs).collect()
}

#[test]
fn a_mention_is_its_name_and_a_mention() {
    let t = talk_text("Bonjour {mention-user1}", &[object("mention-user1", "user", "ana", "Ana")], false);
    assert_eq!(t.body.plain(), "Bonjour @Ana");
    assert_eq!(t.mentions, vec![Mention { id: 0, text: "@Ana".into(), user_id: Some("ana".into()) }]);
    assert!(runs(&t).iter().any(|r| r.mention == Some(0) && r.text == "@Ana"));
}

#[test]
fn a_file_is_its_name_and_one_shared_file() {
    let file = RichObject {
        path: Some("/Talk/devis.pdf".into()),
        link: Some("https://cloud.example/f/1".into()),
        size: Some(1200),
        ..object("file", "file", "17", "devis.pdf")
    };
    let t = talk_text("{file} et {file}", &[file], false);
    assert_eq!(t.body.plain(), "devis.pdf et devis.pdf");
    assert_eq!(t.files.len(), 1);
    match &t.files[0] {
        Attachment::Shared { path, link, size, id, .. } => {
            assert_eq!(path.as_deref(), Some("/Talk/devis.pdf"));
            assert_eq!(link.as_deref(), Some("https://cloud.example/f/1"));
            assert_eq!((*size, id.as_str()), (Some(1200), "17"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_shared_file_never_links_off_the_web() {
    let file = RichObject { link: Some("javascript:alert(1)".into()), ..object("file", "file", "1", "a.txt") };
    let t = talk_text("{file}", &[file], false);
    assert!(matches!(&t.files[0], Attachment::Shared { link: None, .. }));
}

#[test]
fn other_objects_are_their_name_and_unknown_keys_stay() {
    let t = talk_text("{inconnu} {poll}", &[object("poll", "deck-card", "3", "Dej ?")], false);
    assert_eq!(t.body.plain(), "{inconnu} Dej ?");
    assert!(t.mentions.is_empty() && t.files.is_empty());
}

/// A poll is what its type says, alone on its line or among words, and one card however often it is
/// named; without a number it can be asked for by, it stays its name.
#[test]
fn a_poll_is_a_card_with_its_number_and_question() {
    let question = format!("Which day? {}", "x".repeat(200));
    let poll = |id: &str| object("object", "talk-poll", id, &question);
    let card = vec![Attachment::Poll { id: "7".into(), question: question.clone() }];
    let t = talk_text("{object}", &[poll("7")], true);
    assert_eq!((t.body.plain(), t.files), (String::new(), card.clone()));
    let t = talk_text("Ana ended {object}, {object}", &[poll("7")], false);
    assert!(t.body.plain().starts_with("Ana ended Which day?"));
    assert_eq!(t.files, card);
    for id in ["", "0", "-7", "7/../8", "007", "9223372036854775808"] {
        let t = talk_text("{object}", &[poll(id)], true);
        assert!(t.files.is_empty() && t.body.plain().starts_with("Which day?"), "{id:?}");
    }
    let voted = talk_text("{object}", &[object("object", "talk-poll-voted", "7", "Which day?")], true);
    assert!(voted.files.is_empty());
    let hostile = talk_text("{object}", &[object("object", "talk-poll", "7", "a\n\u{202E}b")], true);
    assert_eq!(hostile.files, [Attachment::Poll { id: "7".into(), question: "a b".into() }]);
}

#[test]
fn a_sound_is_told_by_its_type() {
    let audio = |mime: Option<&str>| {
        let file = RichObject { mime: mime.map(Into::into), ..object("file", "file", "1", "a.mp3") };
        match talk_text("{file}", &[file], false).files.first() {
            Some(Attachment::Shared { audio, voice: false, .. }) => *audio,
            other => panic!("{other:?}"),
        }
    };
    assert!(audio(Some("audio/mpeg")) && audio(Some("Audio/wav")));
    // The name of the file says nothing.
    assert!(!audio(None) && !audio(Some("video/mp4")) && !audio(Some("audio")) && !audio(Some("x-audio/wav")));
}

#[test]
fn markdown_styles() {
    let t = talk_text("**gras** et `code`", &[], true);
    let r = runs(&t);
    assert!(r.iter().any(|r| r.bold && r.text == "gras"));
    assert!(r.iter().any(|r| r.code && r.text == "code"));
    assert_eq!(t.body.plain(), "gras et code");
    let t = talk_text("a *b* snake_case_name 2 * 3 * 4", &[], true);
    assert_eq!(t.body.plain(), "a b snake_case_name 2 * 3 * 4");
    assert!(runs(&t).iter().any(|r| r.italic && r.text == "b"));
}

#[test]
fn markdown_blocks() {
    let t = talk_text("- un\n  - deux\n3. trois\n> cité\n```\nlet a = 1;\n*x*\n```\ntexte", &[], true);
    let kinds: Vec<BlockKind> = t.body.blocks.iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        vec![
            BlockKind::Item { ordered: false, depth: 1 },
            BlockKind::Item { ordered: false, depth: 2 },
            BlockKind::Item { ordered: true, depth: 1 },
            BlockKind::Quote,
            BlockKind::Code,
            BlockKind::Paragraph
        ]
    );
    assert_eq!(t.body.blocks[4].runs[0].text, "let a = 1;\n*x*");
    let deep = talk_text(&format!("{}- x", " ".repeat(100)), &[], true);
    assert_eq!(deep.body.blocks[0].kind, BlockKind::Item { ordered: false, depth: 8 });
}

#[test]
fn only_web_links() {
    let t = talk_text("[x](javascript:alert(1)) [ok](https://a.example/p_(1)) data:text/html,x", &[], true);
    let links: Vec<_> = runs(&t).iter().filter_map(|r| r.link.clone()).collect();
    assert_eq!(links, vec!["https://a.example/p_(1)".to_string()]);
    let t = talk_text("voir https://a.example/x.", &[], false);
    assert_eq!(runs(&t).iter().filter_map(|r| r.link.clone()).collect::<Vec<_>>(), vec!["https://a.example/x".to_string()]);
}

/// The fuzzer's find (talk_text, 14/12): a scheme written in mixed case is still a web link, as
/// URLs read their scheme in any case, and nothing else slips through with it.
#[test]
fn a_web_link_in_mixed_case_is_still_a_web_link() {
    let t = talk_text("Hello {mention-user1}, here is {file}.hTtps://cloud.example/call/abc123ereentio", &[], false);
    let links: Vec<_> = runs(&t).iter().filter_map(|r| r.link.clone()).collect();
    assert_eq!(links, vec!["hTtps://cloud.example/call/abc123ereentio".to_string()]);
    assert!(links.iter().all(|l| l.get(..8).unwrap_or(l).to_ascii_lowercase().starts_with("https://")));
    let t = talk_text("JaVaScRiPt:alert(1) DATA:text/html,x", &[], false);
    assert!(runs(&t).iter().all(|r| r.link.is_none()));
}

#[test]
fn the_text_and_the_objects_are_capped() {
    let t = talk_text(&"a".repeat(40_000), &[], false);
    assert_eq!(t.body.plain().chars().count(), MAX_TEXT);
    let objects: Vec<RichObject> = (0..100).map(|i| object(&format!("file{i}"), "file", &i.to_string(), "f")).collect();
    let text: String = (0..100).map(|i| format!("{{file{i}}}")).collect();
    let t = talk_text(&text, &objects, false);
    assert_eq!(t.files.len(), MAX_OBJECTS);
    assert!(t.body.plain().contains("{file99}"));
}

#[test]
fn html_stays_text_and_names_are_one_line() {
    let t = talk_text("<b>non</b> {file}", &[object("file", "file", "1", "a\nb\u{202e}c")], true);
    assert_eq!(t.body.plain(), "<b>non</b> a bc");
}

#[test]
fn hostile_texts_do_not_panic() {
    let o = [object("k", "user", "", "é")];
    for s in [
        "{",
        "{}",
        "{k",
        "}{k}{",
        "[",
        "[]()",
        "[a](",
        "[a](http://",
        "**",
        "*_*_",
        "`",
        "``",
        "```",
        "> ",
        "- ",
        "99999999999. x",
        "é{k}é**é*",
        "\u{0}\r\t{k}",
    ] {
        for md in [false, true] {
            talk_text(s, &o, md);
            talk_text(&s.repeat(300), &o, md);
        }
    }
}

fn shared_names(t: &TalkText) -> Vec<&str> {
    t.files
        .iter()
        .filter_map(|a| match a {
            Attachment::Shared { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_line_of_only_a_file_is_the_card_and_no_text() {
    let file = object("file", "file", "17", "devis.pdf");
    for markdown in [false, true] {
        let t = talk_text("{file}", std::slice::from_ref(&file), markdown);
        assert!(t.body.blocks.is_empty(), "{:?}", t.body);
        assert_eq!(shared_names(&t), ["devis.pdf"]);
        let t = talk_text("Voici\n  {file}  \n{file}", std::slice::from_ref(&file), markdown);
        assert_eq!(t.body.plain(), "Voici", "the card says the rest");
        assert_eq!(shared_names(&t), ["devis.pdf"], "one card, however often the text names the file");
    }
}

#[test]
fn a_file_in_a_sentence_keeps_its_name_in_the_text() {
    let file = object("file", "file", "17", "devis.pdf");
    let t = talk_text("Voir {file}, merci", &[file], false);
    assert_eq!(t.body.plain(), "Voir devis.pdf, merci");
    assert_eq!(shared_names(&t), ["devis.pdf"]);
}

#[test]
fn a_file_the_text_doesnt_name_is_a_card_once() {
    let (a, b) = (object("file", "file", "1", "a.txt"), object("file2", "file", "2", "b.txt"));
    let t = talk_text("A caption", &[a.clone(), b.clone()], true);
    assert_eq!(t.body.plain(), "A caption");
    assert_eq!(shared_names(&t), ["a.txt", "b.txt"]);
    let t = talk_text("{file2} and the rest", &[a, b], false);
    assert_eq!(t.body.plain(), "b.txt and the rest");
    assert_eq!(shared_names(&t), ["b.txt", "a.txt"], "each file once");
    let many: Vec<RichObject> = (0..100).map(|i| object(&format!("file{i}"), "file", &i.to_string(), "f")).collect();
    assert_eq!(talk_text("caption", &many, false).files.len(), MAX_OBJECTS);
}

#[test]
fn a_nameless_file_is_not_a_card_that_empties_the_line() {
    let t = talk_text("{file}", &[object("file", "file", "1", "")], false);
    assert_eq!(t.body.plain(), "{file}");
}
