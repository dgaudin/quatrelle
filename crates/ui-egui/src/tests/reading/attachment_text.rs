// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a text file in another charset previews in it.

/// The pane read its bytes as they came (Save's) as UTF-8, so Windows-1252 and UTF-16 files
/// showed replacement characters.
#[test]
fn a_text_attachment_previews_in_its_charset() {
    let raw = b"From: Sam <sam@studio.example>\r\nSubject: Notes\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHere.\r\n\
        --b1\r\nContent-Type: text/plain; charset=windows-1252\r\nContent-Disposition: attachment; filename=\"latin.txt\"\r\n\
        Content-Transfer-Encoding: 8bit\r\n\r\nCaf\xe9 au lait\r\n\
        --b1\r\nContent-Type: text/plain; charset=utf-16\r\nContent-Disposition: attachment; filename=\"wide.txt\"\r\n\
        Content-Transfer-Encoding: quoted-printable\r\n\r\n=FF=FEh=00i=00\r\n--b1--\r\n";
    let p = quatrelle_engine::mime::parse(raw).unwrap();
    assert_eq!(p.attachments.len(), 2);
    let shown: Vec<String> = p.attachments.iter().map(|a| crate::reading::previewed_text(raw, a).unwrap()).collect();
    assert!(shown[0].starts_with("Caf\u{e9} au lait"), "{:?}", shown[0]);
    assert_eq!(shown[1].trim_end(), "hi");
    assert!(shown.iter().all(|t| !t.contains('\u{fffd}')));
    // Saved, the Windows-1252 file is still its own bytes.
    assert!(quatrelle_engine::mime::attachment_data(raw, 0).unwrap().starts_with(b"Caf\xe9"));
}

/// An email attached in HTML previews formatted, as a message reads (Outlook opens it so), not as
/// its plain-text part with every link's address spelled out; one in plain text stays text.
#[test]
fn an_attached_html_email_previews_formatted() {
    let raw = b"From: Sam <sam@studio.example>\r\nSubject: Fwd\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nSee attached.\r\n\
        --b1\r\nContent-Type: message/rfc822\r\nContent-Disposition: attachment; filename=\"letter.eml\"\r\n\r\n\
        From: News <news@shop.example>\r\nSubject: The news\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/alternative; boundary=\"b2\"\r\n\r\n--b2\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
        Read it here <https://shop.example/a-long-tracking-address>\r\n--b2\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
        <p><b>The news</b>: <a href=\"https://shop.example/a-long-tracking-address\">read it here</a></p>\r\n--b2--\r\n\
        --b1\r\nContent-Type: message/rfc822\r\nContent-Disposition: attachment; filename=\"plain.eml\"\r\n\r\n\
        From: Ann <ann@studio.example>\r\nSubject: Plain\r\n\r\nJust text.\r\n--b1--\r\n";
    let p = quatrelle_engine::mime::parse(raw).unwrap();
    assert_eq!(p.attachments.len(), 2);
    assert!(crate::reading::previewed_formatted(raw, &p.attachments[0]), "the HTML one is formatted");
    assert!(!crate::reading::previewed_formatted(raw, &p.attachments[1]), "the plain one stays text");
    assert!(crate::reading::previewed_text(raw, &p.attachments[1]).is_some_and(|t| t.contains("Just text.")));
}

/// A Markdown file attached (upper case `.MD` too) previews laid out, not with its marks.
#[test]
fn a_markdown_attachment_previews_as_a_page() {
    let raw = b"From: Sam <sam@studio.example>\r\nSubject: Notes\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHere.\r\n\
        --b1\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"NOTES.MD\"\r\n\r\n\
        # The notes\r\n\r\nSay **hello**.\r\n\
        --b1\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=\"notes.txt\"\r\n\r\n\
        # The notes\r\n--b1--\r\n";
    let p = quatrelle_engine::mime::parse(raw).unwrap();
    assert!(crate::reading::previewed_formatted(raw, &p.attachments[0]), "laid out");
    let text = crate::reading::previewed_text(raw, &p.attachments[0]).unwrap();
    assert!(text.contains("The notes") && text.contains("Say hello.") && !text.contains('#'), "{text}");
    assert!(!crate::reading::previewed_formatted(raw, &p.attachments[1]), "a text file stays text");
}
