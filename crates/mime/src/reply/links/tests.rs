// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin

use proptest::prelude::*;

use super::*;

/// A message as `build` writes it, the copy of a draft before its links go in.
fn message() -> Vec<u8> {
    let d = Draft { to: vec![EmailAddress::new("Ann", "ann@x.example")], subject: "Plans".into(), body: "Hi".into(), ..Default::default() };
    build(&d, &EmailAddress::new("Me", "me@x.example"), 1_700_000_000, "m@x").unwrap_or_default()
}

fn link(n: u64) -> LinkHeader {
    LinkHeader {
        account: "acc".into(),
        origin: "https://cloud.example".into(),
        id: n,
        token: format!("Tok-en_{n}"),
        path: format!("/Plans/site {n}.pdf"),
        name: format!("site {n}.pdf"),
        size: Some(1_000 * n),
    }
}

/// `raw` with `field` (a whole header line, its line break included) before its blank line.
fn with_field(raw: &[u8], field: &str) -> Vec<u8> {
    let at = header_end(raw).map_or(raw.len(), |r| r.start);
    let mut out = raw.get(..at).unwrap_or_default().to_vec();
    out.extend_from_slice(field.as_bytes());
    out.extend_from_slice(raw.get(at..).unwrap_or_default());
    out
}

fn field_of(l: &LinkHeader) -> String {
    let json = serde_json::to_string(l).unwrap_or_default();
    format!("{LINK_HEADER}: {}\r\n", encodify::base64::STANDARD.encode(json))
}

#[test]
fn link_headers_go_and_come_back() {
    let links = [link(1), link(2), LinkHeader { size: None, ..link(3) }];
    let raw = with_link_headers(message(), &links);
    assert_eq!(link_headers(&raw), (links.to_vec(), 0));
    // The message itself is unchanged by them.
    let p = parse(&raw).unwrap_or_default();
    assert_eq!((p.subject.as_str(), p.text.trim()), ("Plans", "Hi"));
}

#[test]
fn a_long_path_is_folded_and_read_back() {
    let path = format!("/{}", ["Dossier très long"; 214].join("/"));
    assert!(path.len() > 4_000 && path.len() <= 4_096, "{}", path.len());
    let l = LinkHeader { path, ..link(7) };
    let raw = with_link_headers(message(), std::slice::from_ref(&l));
    let head = String::from_utf8_lossy(raw.get(..header_end(&raw).map_or(raw.len(), |r| r.start)).unwrap_or_default()).into_owned();
    assert!(head.split("\r\n").all(|line| line.len() <= 76), "folded at 76 columns");
    assert!(head.split("\r\n").filter(|line| line.starts_with(' ')).count() > 50);
    assert_eq!(link_headers(&raw), (vec![l], 0));
}

#[test]
fn forged_headers_are_refused_and_counted() {
    let many: Vec<LinkHeader> = (1..=25).map(link).collect();
    // Never more than 20 written…
    let raw = with_link_headers(message(), &many);
    assert_eq!(link_headers(&raw), (many.get(..MAX_LINK_HEADERS).unwrap_or_default().to_vec(), 0));
    // …and past 20 read, the rest refused.
    let raw = many.iter().fold(message(), |raw, l| with_field(&raw, &field_of(l)));
    let (kept, refused) = link_headers(&raw);
    assert_eq!((kept.len(), refused), (MAX_LINK_HEADERS, 5));
    assert_eq!(kept, many.get(..MAX_LINK_HEADERS).unwrap_or_default());

    let mut raw = message();
    raw = with_field(&raw, &format!("{LINK_HEADER}: not*base64!\r\n"));
    raw = with_field(&raw, &format!("{LINK_HEADER}: {}\r\n", encodify::base64::STANDARD.encode("{not json")));
    raw = with_field(&raw, &field_of(&LinkHeader { path: "/Plans/../secret.pdf".into(), ..link(1) }));
    raw = with_field(&raw, &field_of(&LinkHeader { token: "a/b".into(), ..link(2) }));
    raw = with_field(&raw, &field_of(&LinkHeader { origin: "http://cloud.example".into(), ..link(3) }));
    raw = with_field(&raw, &field_of(&link(4)));
    assert_eq!(link_headers(&raw), (vec![link(4)], 5));

    // Each rule on its own.
    let refused = |l: LinkHeader| link_headers(&with_field(&message(), &field_of(&l))) == (vec![], 1);
    for path in ["", "/", "Plans/a.pdf", "/Plans//a.pdf", "/./a.pdf", "/Plans/..", "/a\\b.pdf", "/a\u{7}.pdf", "/a/"] {
        assert!(refused(LinkHeader { path: path.into(), ..link(1) }), "{path:?}");
    }
    for origin in [
        "https://",
        "https://cloud.example/",
        "https://cloud.example/nextcloud",
        "https://me@cloud.example",
        "https://cloud.example:x",
        "ftp://cloud.example",
    ] {
        assert!(refused(LinkHeader { origin: origin.into(), ..link(1) }), "{origin:?}");
    }
    for token in ["", "a b", &"x".repeat(65)] {
        assert!(refused(LinkHeader { token: token.into(), ..link(1) }), "{token:?}");
    }
    for name in [String::new(), "x".repeat(256), "a\nb.pdf".into(), "a/b.pdf".into()] {
        assert!(refused(LinkHeader { name: name.clone(), ..link(1) }), "{name:?}");
    }
    assert!(refused(LinkHeader { account: String::new(), ..link(1) }));
    // More than 8 KiB once decoded.
    let big = format!(
        r#"{{"account":"acc","origin":"https://cloud.example","id":1,"token":"t","path":"/a","name":"a","size":null,"x":"{}"}}"#,
        "y".repeat(9_000)
    );
    assert_eq!(link_headers(&with_field(&message(), &format!("{LINK_HEADER}: {}\r\n", encodify::base64::STANDARD.encode(big)))), (vec![], 1));
    // A port is an origin's.
    assert!(!refused(LinkHeader { origin: "https://cloud.example:8443".into(), ..link(1) }));
}

#[test]
fn a_message_without_links_is_unchanged() {
    let raw = message();
    assert_eq!(with_link_headers(raw.clone(), &[]), raw);
    assert_eq!(link_headers(&raw), (vec![], 0));
    // No header at all, or no blank line to put them before.
    assert_eq!(link_headers(b""), (vec![], 0));
    assert_eq!(with_link_headers(b"Subject: x".to_vec(), &[link(1)]), b"Subject: x".to_vec());
}

fn block_link(name: &str) -> BlockLink {
    BlockLink {
        name: name.into(),
        size: Some(2_400_000),
        url: "https://cloud.example/s/Tok1".into(),
        editable: false,
        expires: None,
        protected: false,
    }
}

#[test]
fn the_block_escapes_names_and_links_only_the_name() {
    let (text, html) = links_block(&[block_link("<b>x</b>&.pdf")], &LinkWords::default());
    assert!(html.starts_with(&format!("<div class=\"{LINKS_CLASS}\">")), "{html}");
    assert!(html.contains("<a href=\"https://cloud.example/s/Tok1\">&lt;b&gt;x&lt;/b&gt;&amp;.pdf</a>"), "{html}");
    assert!(!html.contains("<b>x"), "{html}");
    assert_eq!(html.matches("<a ").count(), 1);
    assert!(!html.contains("<img"));
    assert!(text.contains("<b>x</b>&.pdf (2.3 MB): https://cloud.example/s/Tok1"), "{text}");
    assert!(text.starts_with(&LinkWords::default().title));
    // An address that isn't a web one is written, never linked.
    let (_, html) = links_block(&[BlockLink { url: "javascript:alert(1)\" onclick=\"x".into(), ..block_link("a.pdf") }], &LinkWords::default());
    assert!(!html.contains("<a "), "{html}");
    assert!(!html.contains("\" onclick"), "{html}");
    assert_eq!(links_block(&[], &LinkWords::default()), (String::new(), String::new()));
}

#[test]
fn the_block_goes_before_the_signature() {
    let block = links_block(&[block_link("a.pdf")], &LinkWords::default());
    let html = format!("<div>Hello</div>\n<div class=\"{SIGNATURE_CLASS}\"><div>Ann</div></div>\n");
    let (text, html) = insert_links("Hello\n\n-- \nAnn\n", Some(&html), &block);
    let (before, _, _) = split_marked(&html.unwrap_or_default(), SIGNATURE_CLASS).unwrap_or_default();
    assert!(before.starts_with("<div>Hello</div>") && before.contains(LINKS_CLASS), "{before}");
    let at = text.find("a.pdf").unwrap_or(usize::MAX);
    assert!(text.starts_with("Hello") && at < text.find("\n-- \n").unwrap_or(0), "{text}");
    assert!(text.ends_with("-- \nAnn\n"), "{text}");
    // Without a signature, before the original under a reply.
    let reply = format!("<div>Hi</div>\n{}\n<div>From: Bob</div><div class=\"{QUOTE_CLASS}\">old</div>", crate::rich::RULE_HTML);
    let (text, html) = insert_links(&format!("Hi\n{}\nFrom: Bob\n\nold", crate::markup::RULE), Some(&reply), &block);
    let html = html.unwrap_or_default();
    assert!(html.find(LINKS_CLASS) < html.find("<hr"), "{html}");
    assert!(text.find("a.pdf") < text.find(crate::markup::RULE), "{text}");
}

#[test]
fn without_a_signature_the_block_ends_the_text() {
    let block = links_block(&[block_link("a.pdf")], &LinkWords::default());
    let (text, html) = insert_links("Hello\n", None, &block);
    assert_eq!(html, None);
    assert_eq!(text, format!("Hello\n\n{}", block.0));
    let (_, html) = insert_links("Hello", Some("<html><body><div>Hello</div></body></html>"), &block);
    assert_eq!(html, Some(format!("<html><body><div>Hello</div>{}</body></html>", block.1)));
    let (_, html) = insert_links("Hello", Some("<div>Hello</div>"), &block);
    assert_eq!(html, Some(format!("<div>Hello</div>{}", block.1)));
    // No link: nothing changes.
    assert_eq!(insert_links("Hello", Some("<div>Hello</div>"), &(String::new(), String::new())), ("Hello".into(), Some("<div>Hello</div>".into())));
}

#[test]
fn the_block_says_editable_expiry_and_password_without_the_password() {
    let words = LinkWords::default();
    let l = BlockLink { editable: true, expires: Some("2027-03-05".into()), protected: true, size: Some(3_000), ..block_link("plan.pdf") };
    let (text, html) = links_block(&[l, block_link("other.pdf")], &words);
    for out in [&text, &html] {
        assert!(out.contains(&words.editable), "{out}");
        assert!(out.contains(&words.expires.replace("{date}", "05/03/2027")), "{out}");
        assert!(out.contains(&words.protected), "{out}");
        assert!(out.contains("3 KB"), "{out}");
        // Said once: the other link is none of these.
        assert_eq!(out.matches(&words.protected).count(), 1, "{out}");
    }
    assert!(text.contains("other.pdf (2.3 MB): https://cloud.example/s/Tok1"), "{text}");
    let french = LinkWords { date: "{day}.{month}.{year}".into(), expires: "bis {date}".into(), ..words };
    assert!(links_block(&[BlockLink { expires: Some("2027-03-05".into()), ..block_link("a") }], &french).0.contains("bis 05.03.2027"));
}

fn valid_link() -> impl Strategy<Value = LinkHeader> {
    (
        "[a-z0-9:-]{1,20}",
        "https://[a-z][a-z0-9-]{0,10}\\.example(:[1-9][0-9]{0,3})?",
        any::<u64>(),
        "[A-Za-z0-9_-]{1,64}",
        prop::collection::vec("[a-zA-Z0-9é #%+&'-]{1,12}(\\.[a-z]{1,4})?", 1..6),
        "[^/\\\\\\p{Cc}]{1,40}",
        any::<Option<u64>>(),
    )
        .prop_map(|(account, origin, id, token, segments, name, size)| LinkHeader {
            account,
            origin,
            id,
            token,
            path: format!("/{}", segments.join("/")),
            name,
            size,
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn valid_links_come_back(links in prop::collection::vec(valid_link(), 0..=MAX_LINK_HEADERS)) {
        let raw = with_link_headers(message(), &links);
        prop_assert_eq!(link_headers(&raw), (links, 0));
    }
}
