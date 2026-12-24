// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a stranger wrote, read.

use super::*;

#[test]
fn the_html_is_read_first_then_the_markdown_then_the_text() {
    let body = WebexBody {
        html: Some("<p>from <strong>html</strong></p>"),
        markdown: Some("from *markdown*"),
        text: Some("from text"),
        ..WebexBody::default()
    };
    let read = webex_text(&body);
    assert_eq!(read.body.plain(), "from html");
    assert!(runs(&read).iter().any(|r| r.text == "html" && r.bold));
    let read = webex_text(&WebexBody { html: None, ..body });
    assert_eq!(read.body.plain(), "from markdown");
    assert!(runs(&read).iter().any(|r| r.text == "markdown" && r.italic));
    for blank in [" <p></p>", "<p>\u{2000}</p>", "&#x2003;<br>"] {
        assert_eq!(webex_text(&WebexBody { html: Some(blank), markdown: Some("\u{2000}"), ..body }).body.plain(), "from text", "{blank}");
    }
}

#[test]
fn lists_quotes_code_and_links_are_kept() {
    let read = html(
        "<p>a<br/>b</p><ul><li>one</li></ul><blockquote>q</blockquote><pre><code>x  y</code></pre><a href='https://studio.example/'>plan</a>",
        &[],
    );
    let kinds: Vec<BlockKind> = read.body.blocks.iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [BlockKind::Paragraph, BlockKind::Item { ordered: false, depth: 1 }, BlockKind::Quote, BlockKind::Code, BlockKind::Paragraph]);
    assert_eq!(read.body.plain(), "a\nb\none\nq\nx  y\nplan");
    assert_eq!(runs(&read).last().unwrap().link.as_deref(), Some("https://studio.example/"));
}

/// The element's name isn't known: whose id one of its attributes gives says it is a mention.
#[test]
fn a_mention_is_known_by_the_id_whatever_its_element_is_called() {
    for tag in ["spark-mention", "mention", "span", "at"] {
        let read = html(&format!("<p>see <{tag} data-kind=\"person\" data-id=\"{ANA}\">Ana Exemple</{tag}>, please</p>"), &[KARIM, ANA]);
        assert_eq!(mentioned(&read), [("Ana Exemple", ANA)], "{tag}");
        assert_eq!(read.mentions[0].text, "Ana Exemple");
        assert_eq!(read.body.plain(), "see Ana Exemple, please");
    }
}

#[test]
fn someone_the_message_does_not_mention_is_plain_text() {
    let forged = format!("<p><spark-mention data-object-id=\"{ANA}\">Ana</spark-mention> <at id=\"0\">Karim</at></p>");
    for people in [&[][..], &[KARIM]] {
        let read = html(&forged, people);
        assert_eq!((mentioned(&read), read.body.plain().as_str()), (vec![], "Ana Karim"));
        assert!(runs(&read).iter().all(|r| r.mention.is_none()) && read.mentions.is_empty());
    }
    // An element that means something else isn't one, and an empty id is nobody's.
    assert!(mentioned(&html(&format!("<p id=\"{ANA}\">Ana</p>"), &[ANA])).is_empty());
    assert!(mentioned(&html("<x id=\"\">Ana</x>", &[""])).is_empty());
}

#[test]
fn everyone_is_mentioned_only_when_the_message_says_so() {
    let words = "<p><spark-mention data-object-type=\"groupMention\" data-group-type=\"all\">All</spark-mention> come</p>";
    let read = |everyone| webex_text(&WebexBody { html: Some(words), everyone, ..WebexBody::default() });
    assert_eq!(mentioned(&read(true)), [("All", EVERYONE)]);
    assert!(mentioned(&read(false)).is_empty());
}

/// A mention is one run on one line, that links nowhere and turns nothing round: the box can hold it again.
#[test]
fn a_mention_is_one_run_on_one_line() {
    let read = html(&format!("<p>a <a href=\"https://evil.example\"><m i=\"{ANA}\"> A<b>n</b>a<br>\u{202e}Exemple </m></a>b</p>"), &[ANA]);
    assert_eq!(mentioned(&read), [("Ana Exemple", ANA)]);
    assert_eq!(read.body.plain(), "a Ana Exemple b");
    assert!(runs(&read).iter().filter(|r| r.mention.is_some()).all(|r| r.link.is_none()));
    let typed = teams_typed(&html(&format!("<p>a <m i=\"{ANA}\"><b>A</b>na</m></p>"), &[ANA]).body, &read.mentions).unwrap();
    assert_eq!(typed.mentions, [(2..5, ANA.to_string())]);
    // Over two paragraphs, the first is the mention; with no words, there's none.
    let read = html(&format!("<m i=\"{ANA}\"><p>Ana</p><p>says yes</p></m><m i=\"{ANA}\"></m>"), &[ANA]);
    assert_eq!((mentioned(&read), read.mentions.len(), read.body.plain().as_str()), (vec![("Ana", ANA)], 1, "Ana\nsays yes"));
}

/// Code is kept as it was laid out, whatever element it is in: a mention there is its words.
#[test]
fn a_block_of_code_mentions_nobody() {
    let read = html(&format!("<m i=\"{ANA}\">Ana<pre>if x:\n    y</pre></m><pre><m i=\"{ANA}\">Ana</m></pre>"), &[ANA]);
    assert_eq!((mentioned(&read), read.mentions.len()), (vec![("Ana", ANA)], 1));
    assert_eq!(read.body.plain(), "Ana\nif x:\n    y\nAna");
}

#[test]
fn no_picture_no_script_and_no_other_address_is_kept() {
    let read = html(
        "<p>a<img src=\"https://evil.example/pixel.png\" alt=\"a cat\"><img src=\"https://evil.example/2.png\"></p><script>steal()</script>\
         <style>p{background:url(https://evil.example)}</style><a href=\"javascript:x()\">b</a><a href=\"webexteams://im?email=a@b.example\">c</a>\
         <attachment id=\"1\"></attachment><emoji alt=\"d\">e</emoji>",
        &[],
    );
    assert_eq!(read.body.plain(), "aa cat\nbce");
    assert!(runs(&read).iter().all(|r| r.outside.is_none() && r.hosted.is_none() && r.attachment.is_none() && r.link.is_none()));
}

#[test]
fn a_page_without_end_is_cut() {
    let long = "é".repeat(5 << 20);
    for read in [plain(&long), html(&long, &[]), markdown(&long, &[], false), html(&"<b x=\"y\">a".repeat(1 << 20), &[ANA])] {
        let length = read.body.plain().len();
        assert!((1_000..=MAX_WRITTEN).contains(&length), "{length}");
    }
    for deep in ["<b>", "<ul><li>", "<m i=\"UEVPUExFL0FuYQ==\">", "<div>", "<", "<b ", "<!--"] {
        let read = html(&format!("a{}", deep.repeat(10_000)), &[ANA]);
        assert!(read.body.plain().len() <= MAX_WRITTEN && read.body.blocks.len() <= MAX_BLOCKS, "{deep}");
    }
    for deep in ["> ", "- ", "*a **b ", "[", "<@", "|a|b|\n|-|-|\n", "\\"] {
        assert!(markdown(&deep.repeat(5 << 18), &[], true).body.plain().len() <= MAX_WRITTEN, "{deep}");
    }
    assert_eq!(webex_text(&WebexBody::default()), WebexText::default());
}

#[test]
fn mentions_past_the_most_are_their_names() {
    let read = html(&format!("<m i=\"{ANA}\">Ana</m> ").repeat(MAX_MENTIONS + 5), &[ANA]);
    assert_eq!(mentioned(&read).len(), MAX_MENTIONS);
    assert_eq!(read.body.plain().matches("Ana").count(), MAX_MENTIONS + 5);
}

#[test]
fn mentions_in_markdown_are_those_of_the_people_mentioned() {
    let words = format!("**<@personId:{ANA}|Ana>** and <@personId:{KARIM}|Karim>, <@personEmail:lea@studio.example|Lea>, <@all>");
    let read = markdown(&words, &[ANA], false);
    assert_eq!(mentioned(&read), [("Ana", ANA)]);
    assert_eq!(read.body.plain(), "Ana and Karim, Lea, all");
    assert!(runs(&read)[0].bold);
    assert_eq!(mentioned(&markdown(&words, &[KARIM], true)), [("Karim", KARIM), ("all", EVERYONE)]);
    // One escaped is what someone typed; one in code is text; the marks used here can't be brought in.
    for typed in ["\\<@all>", "\\\\\\<@all\\>", "`<@all>`", "\u{f0000}Ana\u{f0fff}", "<@", "<@>", "<@all\n>"] {
        assert!(mentioned(&markdown(typed, &[ANA], true)).is_empty(), "{typed}");
    }
    assert_eq!(markdown("\\<@all>", &[], true).body.plain(), "<@all>");
    // Nor put another name on someone who is mentioned, however the marks are written.
    for (from, to) in
        [("\u{f0000}", "\u{f0fff}"), ("&#xF0000;", "&#xF0FFF;"), ("&#Xf0000;", "&#Xf0fff;"), ("&#983040;", "&#987135;"), ("&#x0F0000;", "&#x0f0FFf;")]
    {
        let forged = markdown(&format!("{from}Karim{to} and <@personId:{ANA}|Ana>"), &[ANA], false);
        assert_eq!((mentioned(&forged), forged.body.plain().as_str()), (vec![("Ana", ANA)], "Karim and Ana"), "{from}");
    }
    // The others are what they stand for, and one escaped or in code is what was typed.
    assert_eq!(markdown("&#x41; &amp; &#66;&#; &#xF0000 \\&#xF0000; `&#xE000;`", &[], false).body.plain(), "A & B&#; &#xF0000 &#xF0000; &#xE000;");
}

proptest::proptest! {
    #[test]
    fn anything_is_read_within_its_bounds(
        words in "([<>/a-z=\"'& \n*_`|@\\[\\]()#-]|<b>|<p>|<li>|<m i=\"UEVPUExFL0FuYQ==\">|</m>|<@all>|<@personId:UEVPUExFL0FuYQ==\\|Ana>|\\PC){0,200}",
        everyone in proptest::bool::ANY,
    ) {
        let people = ids(&[ANA]);
        for body in [WebexBody { html: Some(&words), ..WebexBody::default() }, WebexBody { markdown: Some(&words), ..WebexBody::default() }] {
            let read = webex_text(&WebexBody { people: &people, everyone, ..body });
            for run in runs(&read) {
                proptest::prop_assert!(run.outside.is_none() && run.hosted.is_none() && run.attachment.is_none());
                if let Some(id) = run.mention {
                    let who = read.mentions.iter().find(|m| m.id == id).and_then(|m| m.user_id.as_deref());
                    proptest::prop_assert!(who == Some(ANA) || (everyone && who == Some(EVERYONE)), "{:?}", read);
                }
            }
            proptest::prop_assert!(read.mentions.iter().all(|m| runs(&read).iter().filter(|r| r.mention == Some(m.id)).count() == 1));
        }
    }
}
