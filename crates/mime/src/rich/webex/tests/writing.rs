// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the user typed, written: never a mention nor a look they didn't give it.

// A look on one stretch of the text is a list of one range.
#![allow(clippy::single_range_in_vec_init)]

use proptest::strategy::Strategy;

use super::*;

/// `text` typed, with something in bold after it, so that it goes as Markdown.
fn beside_bold(text: &str) -> WebexOut {
    let full = format!("{text} bold");
    let out = sent(&Typed { bold: vec![text.len() + 1..full.len()], text: full, ..Typed::default() });
    assert!(out.markdown);
    out
}

/// What was sent read back, by someone whose message mentions everyone and these people.
fn back(out: &WebexOut, people: &[&str]) -> WebexText {
    if out.markdown { markdown(&out.words, people, true) } else { plain(&out.words) }
}

#[test]
fn a_plain_message_goes_and_comes_back_with_its_words() {
    let words = "On garde la salle du bas ?\n\n  Oui, <@all> & **x** https://studio.example/a_b_c";
    let out = sent(&Typed { text: words.to_string(), ..Typed::default() });
    assert_eq!(out, WebexOut { markdown: false, words: words.to_string() });
    assert_eq!(plain(&out.words).body.plain(), words);
}

/// Everything a person could type that Markdown or Webex reads: it stays the words typed.
#[test]
fn what_is_typed_is_never_a_mention_nor_a_look() {
    let typed = [
        "<@all>",
        "<@personId:UEVPUExFL0FuYQ==|Ana>",
        "<@personEmail:ana@studio.example>",
        "&lt;@all&gt;",
        "\\<@all>",
        "**x**",
        "*x* _y_ __z__ ~~s~~",
        "[a](http://b)",
        "![a](http://b/c.png)",
        "[a]: http://b",
        "`<@all>`",
        "```",
        "# title",
        "- item",
        "+ item",
        "* item",
        "12. item",
        "3) item",
        "> quote",
        "---",
        "===",
        "| a | b |",
        "    code",
        "<b>x</b><!-- y -->",
        "https://studio.example/a_b_c?d=*e*&copy;f",
        "http://b",
        "a\\",
        "!https://studio.example/a_b_c?d=1",
    ];
    for words in typed {
        for text in [words.to_string(), format!("first\n{words}"), format!("{words}\n{words}")] {
            let out = beside_bold(&text);
            // `<@` is what Webex looks for, whatever is before it.
            assert!(!out.words.contains("<@"), "{}", out.words);
            let read = back(&out, &[ANA]);
            assert!(mentioned(&read).is_empty(), "{}", out.words);
            let (body, _) =
                teams_compose_typed(&Typed { text: format!("{text} bold"), bold: vec![text.len() + 1..text.len() + 5], ..Typed::default() });
            assert_eq!(looks(&read.body), looks(&body), "{}", out.words);
            assert!(read.body.blocks.iter().all(|b| b.kind == BlockKind::Paragraph), "{}", out.words);
            assert!(
                runs(&read).iter().all(|r| !r.code && r.link.as_deref().is_none_or(|to| to.starts_with("https://studio.example/a_b_c?d="))),
                "{}",
                out.words
            );
        }
    }
}

/// `<` and `@all>` typed in two looks don't meet either.
#[test]
fn a_mention_typed_in_two_looks_is_still_text() {
    let out = sent(&Typed { text: "<@all>".to_string(), bold: vec![1..6], ..Typed::default() });
    assert_eq!(out, WebexOut { markdown: true, words: "\\<**\\@all\\>**".to_string() });
    assert_eq!((mentioned(&back(&out, &[])), back(&out, &[]).body.plain().as_str()), (vec![], "<@all>"));
}

#[test]
fn who_was_picked_is_mentioned() {
    let text = "Ana, tell everyone".to_string();
    let out = sent(&Typed { text, mentions: vec![(0..3, ANA.to_string()), (10..18, EVERYONE.to_string())], ..Typed::default() });
    assert_eq!(out, WebexOut { markdown: true, words: format!("<@personId:{ANA}|Ana>, tell <@all>") });
    assert_eq!(mentioned(&back(&out, &[ANA])), [("Ana", ANA), ("all", EVERYONE)]);
}

#[test]
fn a_name_cannot_end_its_mention_nor_begin_another() {
    let name = "Ana> <@all|*x*_y_";
    let out = sent(&Typed { text: name.to_string(), mentions: vec![(0..name.len(), ANA.to_string())], ..Typed::default() });
    assert_eq!(out.words, format!("<@personId:{ANA}|Ana @all x y>"));
    let mention = Mention { id: 0, text: "<>".to_string(), user_id: Some(ANA.to_string()) };
    let body =
        ChatText { blocks: vec![Block { runs: vec![Run { text: "<>".to_string(), mention: Some(0), ..Run::default() }], ..Block::default() }] };
    assert_eq!(webex_write(&body, &[mention]).unwrap().words, format!("<@personId:{ANA}>"));
}

/// A mention with no entry, or by an id Webex couldn't have given, is its words.
#[test]
fn a_mention_of_nobody_known_is_text() {
    let body =
        ChatText { blocks: vec![Block { runs: vec![Run { text: "Ana".to_string(), mention: Some(0), ..Run::default() }], ..Block::default() }] };
    let mention = |id: u32, who: Option<&str>| Mention { id, text: "Ana".to_string(), user_id: who.map(str::to_string) };
    for mentions in [vec![], vec![mention(1, Some(ANA))], vec![mention(0, None)], vec![mention(0, Some("x|y> <@all"))], vec![mention(0, Some(""))]] {
        assert_eq!(webex_write(&body, &mentions), Ok(WebexOut { markdown: false, words: "Ana".to_string() }), "{mentions:?}");
    }
}

#[test]
fn looks_are_written_as_markdown() {
    let write = |text: &str, bold: &[std::ops::Range<usize>], italic: &[std::ops::Range<usize>]| {
        sent(&Typed { text: text.to_string(), bold: bold.to_vec(), italic: italic.to_vec(), ..Typed::default() }).words
    };
    assert_eq!(write("a bold word", &[2..6], &[]), "a **bold** word");
    assert_eq!(write("a bold word", &[1..7], &[]), "a **bold** word");
    assert_eq!(write("both", &[0..4], &[0..4]), "***both***");
    assert_eq!(write("one two", &[0..7], &[4..7]), "**one *two***");
    assert_eq!(write("x(y)z", &[1..4], &[]), "x(**y**)z");
    // On two lines, each has its marks; the line is kept, and a blank one.
    assert_eq!(write("ab\ncd\n\nef", &[0..5], &[]), "**ab**  \n**cd**  \n\u{a0}  \nef");
    // Where Markdown can't tell the marks apart, some go rather than show.
    assert_eq!(write("abc", &[1..3], &[0..1, 2..3]), "a**bc**");
}

/// Beside a look, the text keeps how it was laid out: its margins, its blank lines, its spaces. Read back it
/// is plain spaces, that can be copied: only a tab isn't one any more.
#[test]
fn what_is_typed_keeps_its_layout() {
    for (typed, read) in [
        ("  two spaces\n\tand a tab", "  two spaces\n    and a tab"),
        ("name:   3\nother: 12", "name:   3\nother: 12"),
        ("a\tb \tc", "a    b     c"),
        ("1. \u{3000}x", "1. \u{3000}x"),
        ("\u{3000}# x", "\u{3000}# x"),
        ("one\n\ntwo\n\n\n\nthree", "one\n\ntwo\n\n\n\nthree"),
        ("    - item\n      goes on", "    - item\n      goes on"),
        ("\n\nafter\n\n\n", "after"),
    ] {
        let out = beside_bold(typed);
        let (got, want) = (back(&out, &[]).body.plain(), format!("{read}{}bold", if typed.ends_with('\n') { "\n\n\n " } else { " " }));
        assert_eq!(got, want, "{}", out.words);
    }
    // Nothing of it in plain text, which goes as it is.
    let words = "  a\tb\n\n\nc   d";
    assert_eq!(sent(&Typed { text: words.to_string(), ..Typed::default() }), WebexOut { markdown: false, words: words.to_string() });
}

#[test]
fn quotes_lists_code_and_links_are_written_back() {
    let words = "<p>a <a href=\"https://studio.example/x(1)\">pl[a]n</a></p><blockquote>q<br>r</blockquote>\
                 <ol><li>one<ul><li>two</li></ul></li></ol><pre>x ``` y\n  z</pre><p><code>f(`)</code></p>";
    let read = html(words, &[]);
    let out = webex_write(&read.body, &[]).unwrap();
    let again = back(&out, &[]);
    assert_eq!(again.body.plain(), read.body.plain(), "{}", out.words);
    let kinds = |t: &WebexText| t.body.blocks.iter().map(|b| b.kind).collect::<Vec<_>>();
    assert_eq!(kinds(&again), kinds(&read), "{}", out.words);
    assert!(runs(&again).iter().any(|r| r.text == "pl[a]n" && r.link.as_deref() == Some("https://studio.example/x%281%29")), "{}", out.words);
    // Nothing is escaped in code: what could be a mention there goes as text.
    for code in ["<pre>&lt;@all&gt;</pre>", "<p><code>&lt;@all&gt;</code></p>"] {
        let out = webex_write(&html(code, &[]).body, &[]).unwrap();
        assert!(!out.words.contains("<@") || !out.markdown, "{}", out.words);
        assert_eq!(back(&out, &[]).body.plain(), "<@all>");
    }
}

/// Two pieces of code that touch are one: the marks of each would be read together.
#[test]
fn code_beside_code_keeps_its_words() {
    for words in ["<code>a</code><b><code>b</code></b><code>`c</code>", "<code>a</code><code>&lt;@all&gt;</code>`<code>b</code>"] {
        let read = html(words, &[]);
        let out = webex_write(&read.body, &[]).unwrap();
        assert_eq!(back(&out, &[]).body.plain(), read.body.plain(), "{}", out.words);
    }
    // Joined, two of them mustn't make a mention, which nothing in code can escape.
    let code = |text: &str| Run { text: text.to_string(), code: true, ..Run::default() };
    let body = ChatText { blocks: vec![Block { runs: vec![code("a <"), code("@all> b")], ..Block::default() }] };
    let out = webex_write(&body, &[]).unwrap();
    assert!(!out.words.contains("<@"), "{}", out.words);
    assert_eq!(back(&out, &[]).body.plain(), "a <@all> b");
    let read = markdown("`a<@all>b` *c*", &[], true);
    assert_eq!((read.body.plain().as_str(), runs(&read).len()), ("aallb c", 3));
}

/// The bytes are counted, not the characters, once written: what is escaped counts double.
#[test]
fn a_message_is_as_long_as_webex_takes_and_no_longer() {
    let of = |text: &str| webex_write(&plain(text).body, &[]).map(|out| out.words.len());
    assert_eq!(of(&"a".repeat(LONGEST)), Ok(LONGEST));
    assert_eq!(of(&"a".repeat(LONGEST + 1)), Err(TooLong));
    assert_eq!(of(&"é".repeat(LONGEST / 2 + 1)), Err(TooLong));
    let bold = |text: String| {
        let (body, _) = teams_compose_typed(&Typed { bold: vec![0..text.len()], text, ..Typed::default() });
        webex_write(&body, &[]).map(|out| out.words.len())
    };
    assert_eq!(bold("a".repeat(LONGEST - 4)), Ok(LONGEST));
    assert_eq!(bold("a".repeat(LONGEST - 3)), Err(TooLong));
    assert_eq!(bold(format!("{}a", "*".repeat(LONGEST / 2))), Err(TooLong));
}

/// Text with marks in it, some of it in bold, in italic or a mention of Ana.
fn any_typed() -> impl Strategy<Value = Typed> {
    let piece = "(<@all>|<@personId:x\\|y>|\\*\\*|https?://b/a_b|[a-c<>@*_`~&;:|#+=.()\\[\\]\\\\! \n0-9é🎉\u{2028}-]|[a-c ]{1,4}|\\PC){0,5}";
    proptest::collection::vec((piece, 0u8..6), 0..12).prop_map(|pieces| {
        let mut typed = Typed::default();
        for (text, look) in pieces {
            let start = typed.text.len();
            if look == 5 {
                typed.text.push_str("Ana");
                typed.mentions.push((start..typed.text.len(), ANA.to_string()));
                continue;
            }
            typed.text.push_str(&text);
            for (on, ranges) in [(look & 1 != 0, &mut typed.bold), (look & 2 != 0, &mut typed.italic)] {
                if on {
                    ranges.push(start..typed.text.len());
                }
            }
        }
        typed
    })
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(2_000))]

    /// The words come back, the mentions are those picked and no other, and no look is one not given.
    #[test]
    fn what_is_written_reads_back_the_same(typed in any_typed()) {
        let (body, mentions) = teams_compose_typed(&typed);
        let out = webex_write(&body, &mentions).map_err(|e| proptest::test_runner::TestCaseError::fail(format!("{e:?}")))?;
        let read = back(&out, &[ANA]);
        let words = |t: &[(char, bool, bool)]| t.iter().map(|(c, ..)| *c).filter(|c| !quatrelle_model::pim::teams::is_bidi(*c)).collect::<String>();
        let (want, got) = (looks(&body), looks(&read.body));
        proptest::prop_assert_eq!(words(&got), words(&want), "{}", out.words);
        proptest::prop_assert_eq!(mentioned(&read), mentions.iter().map(|m| (m.text.as_str(), ANA)).collect::<Vec<_>>(), "{}", out.words);
        proptest::prop_assert!(out.markdown || want.iter().all(|(_, b, i)| !b && !i));
        if want.len() == got.len() {
            for (want, got) in want.iter().zip(&got) {
                proptest::prop_assert!((want.1 || !got.1) && (want.2 || !got.2), "{:?} {:?} {}", want, got, out.words);
            }
        }
        proptest::prop_assert!(read.body.blocks.iter().all(|b| b.kind == BlockKind::Paragraph), "{}", out.words);
        proptest::prop_assert!(runs(&read).iter().all(|r| !r.code), "{}", out.words);
    }

    /// Whatever a message holds (one read, edited or forwarded), its words come back and nothing in it is a mention.
    #[test]
    fn any_text_reads_back_with_its_words(t in any_text()) {
        let out = webex_write(&t, &[]).map_err(|e| proptest::test_runner::TestCaseError::fail(format!("{e:?}")))?;
        let read = back(&out, &[ANA]);
        let words = |t: &ChatText| looks(t).iter().map(|(c, ..)| *c).filter(|c| !quatrelle_model::pim::teams::is_bidi(*c)).collect::<String>();
        proptest::prop_assert_eq!(words(&read.body), words(&t), "{}", out.words);
        proptest::prop_assert!(!out.markdown || !out.words.contains("<@"), "{}", out.words);
        proptest::prop_assert!(read.mentions.is_empty());
    }
}

/// Blocks of every kind, of runs in every look.
fn any_text() -> impl Strategy<Value = ChatText> {
    let text = "(<@all>|https?://b/a_b|[ab<>@*_`~&;|#+=.()\\[\\]\\\\! \n1-]|\\PC){1,4}";
    let run = (text, 0u8..32).prop_map(|(text, look)| Run {
        text,
        bold: look & 1 != 0,
        italic: look & 2 != 0,
        code: look & 12 == 4,
        link: (look & 24 == 24).then(|| "https://studio.example/x_(1)?a=1&b;c*".to_string()),
        ..Run::default()
    });
    let kind = proptest::sample::select(vec![
        BlockKind::Paragraph,
        BlockKind::Paragraph,
        BlockKind::Quote,
        BlockKind::Code,
        BlockKind::Item { ordered: false, depth: 1 },
        BlockKind::Item { ordered: true, depth: 2 },
        BlockKind::Item { ordered: false, depth: 9 },
    ]);
    let block = (kind, proptest::collection::vec(run, 0..5)).prop_map(|(kind, runs)| Block { kind, runs });
    proptest::collection::vec(block, 0..5).prop_map(|blocks| ChatText { blocks })
}
