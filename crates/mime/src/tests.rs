// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
/// An HTML body's links read whole from its `href`s: a 900-character Teams link that the
/// text's footnote wraps (it came out cut at 395), quoted either way or not, with entities,
/// once each; nothing that isn't a web address, and nothing runaway.
#[test]
fn an_html_bodys_links_come_whole() {
    let long = format!("https://teams.microsoft.com/l/meetup-join/19%3ameeting_{}%40thread.v2/0?context=%7b%22Tid%22%7d", "Nj".repeat(400));
    let html = format!(
        "<p>Hi</p><a href=\"{long}\">Join</a> <A HREF='https://x.example/a?b=1&amp;c=2'>x</A> <a href=https://y.example/u>y</a>             <a href = \"javascript:alert(1)\">no</a><a href=\"mailto:z@x.example\">m</a><a href=\"{long}\">again</a><a href>bare</a>"
    );
    assert_eq!(html_links(&html), [long.clone(), "https://x.example/a?b=1&c=2".into(), "https://y.example/u".into()]);
    let cut = quatrelle_model::ical::CalEvent { description: html_to_text(&html), ..Default::default() }.join_link().unwrap_or_default();
    assert!(cut.len() < long.len(), "the text alone cuts it ({}), which is why the HTML is read", cut.len());
    assert!(html_links(&"<a href=\"".repeat(10_000)).is_empty());
    assert!(html_links("href").is_empty() && html_links("").is_empty());
    let many: String = (0..200).map(|i| format!("<a href=\"https://h{i}.example/\">l</a>")).collect();
    assert_eq!(html_links(&many).len(), 50);
}

/// Issue #1: a Teams invitation's "Join the meeting now" is a link in its HTML body; made
/// text, the address stays (a footnote), so the calendar can offer it to join.
#[test]
fn a_teams_invitations_join_link_survives_as_text() {
    let html = "<html><body><p>Agenda: the release.</p><div>________________</div>\
            <div><span>Microsoft Teams <a href=\"https://aka.ms/JoinTeamsMeeting\">Need help?</a></span></div>\
            <div><a href=\"https://teams.microsoft.com/l/meetup-join/19%3ameeting_NjA3%40thread.v2/0?context=%7b%22Tid%22%3a%22c1%22%7d\">\
            <span>Join the meeting now</span></a></div><div>Meeting ID: 366 254 181 924</div></body></html>";
    let text = html_to_text(html);
    let event = quatrelle_model::ical::CalEvent { description: text.clone(), ..Default::default() };
    let join = event.join_link().unwrap_or_default();
    assert!(join.starts_with("https://teams.microsoft.com/l/meetup-join/19%3ameeting_NjA3%40thread.v2/0?context="), "{join} in {text}");
    assert!(event.links().contains(&"https://aka.ms/JoinTeamsMeeting".to_string()), "{text}");
}

/// A link's address says what it likes: made text, it brings none of the control characters a terminal
/// would take for orders (RUSTSEC-2026-0736), and stays as it was written otherwise.
#[test]
fn a_links_address_brings_no_control_character_into_the_text() {
    for html in [
        "<p>Hi</p><a href=\"https://x.example/\u{1b}]8;;https://y.example\u{7}?a=%3a&b=1\">words</a>",
        "<p>Hi</p><a href=\"https://x.example/&#27;[2J&#7;?a=%3a&b=1\">words</a>",
        "<p>H\u{1b}[31mi</p><a href=\"https://x.example/?a=%3a&b=1\">wor\u{8}ds</a>",
    ] {
        let text = html_to_text(html);
        assert!(text.contains("https://x.example/") && text.contains("?a=%3a&b=1") && text.contains("words"), "{text:?}");
        for said in [text, html_to_plain(html), crate::html::html_preview(html)] {
            assert!(!said.chars().any(|c| c.is_control() && c != '\n'), "{said:?}");
        }
    }
}

use super::outgoing::{MAX_CID, seven_bit};
use super::*;

mod attachments;
mod build_bytes;
mod draft_source;
mod headers;
mod heading_lines;
pub(crate) mod index_text;
mod inline_calendar;
mod inline_names;
mod link_pairs;
mod one_parse;
mod reply_layout;
mod report;
mod report_status;
mod subject;
mod table_footer;
mod tables_left_open;

/// Issue #1: a signature copied from Outlook (Word's HTML on the clipboard, only the copied
/// fragment) keeps its look when pasted.
#[test]
fn a_signature_pasted_from_outlook_keeps_its_formatting() {
    let html = "<!--StartFragment--><p class=MsoNormal><b><span style='font-size:14.0pt;font-family:\"Arial\",sans-serif;color:#BFBFBF'>Company bv<o:p></o:p></span></b></p>\r\n\
<p class=MsoNormal><span style='font-size:10.0pt;font-family:\"Tahoma\",sans-serif'><o:p>&nbsp;</o:p></span></p>\r\n\
<p class=MsoNormal><span style='font-size:10.0pt;font-family:\"Tahoma\",sans-serif'>An street 1<br>B-1000 Brussel<br>Belgium<br>VAT BE 01234 567 890<br>Mob&nbsp;&nbsp;&nbsp;&nbsp; +32 (0)490 12 34 56<br>\
<a href=\"http://www.company.com/\"><span style='color:#44546A'>www.company.com</span></a><o:p></o:p></span></p>\r\n\
<p class=MsoNormal><span style='font-size:10.0pt'><o:p>&nbsp;</o:p></span></p>\r\n\
<p class=MsoNormal><i><span style='font-size:14.0pt;color:#BFBFBF'>\u{2018}Choose a job you like' \u{2013} Confucius<o:p></o:p></span></i></p>\r\n\
<p class=MsoNormal><span style='font-size:10.0pt'><o:p>&nbsp;</o:p></span></p>\r\n\
<p class=MsoNormal><i><span style='font-size:10.0pt'>The information contained in this message is confidential &amp; intended for the addressee.<o:p></o:p></span></i></p>\r\n\
<p class=MsoNormal><img width=120 height=40 src=\"file:///C:/Users/x/AppData/Local/Temp/msohtmlclip1/01/clip_image001.png\"><o:p></o:p></p><!--EndFragment-->";
    let (text, styles) = pasted_html(html);
    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(lines.first().map(|l| l.trim()), Some("Company bv"));
    assert_eq!(lines.get(1).map(|l| l.trim()), Some(""), "one empty line, as in Outlook");
    assert_eq!(lines.get(2).map(|l| l.trim()), Some("An street 1"));
    assert!(lines.iter().any(|l| l.contains("Mob") && l.contains("+32")));
    assert!(!text.contains("[picture]") && !text.contains('\u{FFFC}'), "the other program's pictures aren't brought along");
    let at = |needle: &str| styles.style(text.find(needle).map(|b| text[..b].chars().count()).unwrap());
    let company = at("Company");
    assert!(company.bold && company.color == Some([0xBF, 0xBF, 0xBF]), "{company:?}");
    assert_eq!(at("www.company").link.as_deref(), Some("http://www.company.com/"));
    let quote = at("Choose");
    assert!(quote.italic && quote.color == Some([0xBF, 0xBF, 0xBF]), "{quote:?}");
    assert!(at("The information").italic);
    // Issue #1 again: each part keeps its size and typeface (Arial 14, Tahoma 10, 14, 10).
    assert_eq!((company.size, company.font.as_deref()), (Some(14), Some("Arial")));
    assert_eq!((at("Belgium").size, at("Belgium").font.as_deref()), (Some(10), Some("Tahoma")));
    assert_eq!((quote.size, at("The information").size), (Some(14), Some(10)));
    let html = rich::to_html(&text, &styles);
    assert!(html.contains("font-family:'Tahoma',sans-serif") && html.contains("font-size:14pt"), "{html}");
    // As kept and read again (a saved signature): the same.
    let (again, again_styles) = pasted_html(&html);
    assert_eq!(again, text);
    assert_eq!(again_styles.style(text.find("Belgium").map(|b| text[..b].chars().count()).unwrap()).size, Some(10));
    assert!(!at("Belgium").bold && !at("Belgium").italic);
    // As the message sends it: HTML with the look, and a plain-text twin.
    let out = rich::to_html(&text, &styles);
    assert!(out.contains("<b") || out.contains("font-weight"), "{out}");
    assert!(out.contains("http://www.company.com/"));
    // Into a message, between what was there.
    let (mut body, mut st) = ("Hi\n\nBye".to_string(), rich::Styles::plain("Hi\n\nBye"));
    rich::splice(&mut body, &mut st, 3..3, &text, &styles);
    assert!(body.starts_with("Hi\nCompany bv") && body.ends_with("\nBye"), "{body}");
    assert_eq!(st.chars.len(), body.chars().count());
    assert!(st.style(3).bold && !st.style(0).bold && !st.style(body.chars().count() - 1).italic);
    // Word's paragraphs are lines (one line per paragraph isn't double-spaced); a web
    // page's keep their space.
    assert_eq!(pasted_html("<p class=MsoNormal>Riley<o:p></o:p></p>\r\n<p class=MsoNormal>Studio</p>").0, "Riley\nStudio");
    assert_eq!(pasted_html("<p>Riley</p><p>Studio</p>").0, "Riley\n\nStudio");
    assert_eq!(pasted_html("<P CLASS=MsoNormal>a</P><pre class=MsoNormal>b</pre>").0.matches('a').count(), 1);
    assert!(pasted_html("").0.is_empty());
    assert!(pasted_html("<img src=\"https://x.example/a.png\">").0.is_empty());
}

/// Pasted HTML brings its embedded pictures along (a `data:` picture becomes a picture of the
/// message, where it stood), keeps the ids of pictures the message has (`cid:`, text copied
/// from the editor itself), and drops the rest (the web, another program's files).
#[test]
fn pasted_html_keeps_the_pictures_it_can() {
    // A 1×1 GIF, twice (one picture), a cid picture, and two that can't come along.
    let gif = "R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw==";
    let html = format!(
        "<p>Logo <img src=\"data:image/gif;base64,{gif}\"> and <img src=\"data:image/gif;base64,{gif}\"></p>\
         <p>Own <img src=\"cid:pic@x\"> web <img src=\"https://x.example/a.png\"> file <img src=\"file:///C:/clip.png\"></p>"
    );
    let (text, styles, pictures) = pasted_html_with_pictures(&html);
    assert_eq!(pictures.len(), 1, "{pictures:?}");
    assert_eq!((pictures[0].mime.as_str(), pictures[0].name.as_str(), pictures[0].data.len()), ("image/gif", "picture.gif", 43));
    assert!(pictures[0].data.starts_with(b"GIF89a"));
    let cids = rich::pictures(&text, &styles);
    assert_eq!(cids, [pictures[0].cid.clone(), "pic@x".to_string()], "{text:?}");
    assert_eq!(text.matches(rich::PICTURE).count(), 3, "{text:?}");
    assert!(text.contains("Logo") && text.contains("web") && text.contains("file"));
    // Not pictures: junk, a text file, one too big to hold.
    let (_, _, none) = pasted_html_with_pictures("<img src=\"data:image/png;base64,***\"><img src=\"data:text/plain;base64,aGk=\">");
    assert!(none.is_empty());
    let (_, _, none) = pasted_html_with_pictures(&format!("<img src=\"data:image/png;base64,{}\">", "A".repeat(8 << 20)));
    assert!(none.is_empty());
}

/// A signature kept as HTML (one made before its styles were kept, or given as HTML from the
/// command line) reads back with its sizes and typefaces, its own pictures where they stand.
#[test]
fn a_signature_read_from_its_html_keeps_its_sizes_and_pictures() {
    let (text, styles) = signature_html(
        "<p style='font-size:16pt;font-family:Arial'><u>Didier</u> GAUDIN</p><p><img src=\"cid:logo@x\"> <img src=\"https://x.example/a.png\"></p>",
    );
    let at = |needle: &str| styles.style(text.find(needle).map(|b| text[..b].chars().count()).unwrap());
    assert_eq!((at("Didier").size, at("Didier").font.as_deref(), at("GAUDIN").size), (Some(16), Some("Arial"), Some(16)), "{text:?} {styles:?}");
    let pictures = rich::pictures(&text, &styles);
    assert_eq!(pictures, ["logo@x"], "its own picture stays, the one on the web goes: {text:?}");
    let html = rich::to_html(&text, &styles);
    assert!(html.contains("font-size:16pt") && html.contains("cid:logo@x"), "{html}");
}

const SIMPLE: &[u8] = b"From: Zoe Park <zoe@studio.example>\r\n\
To: Ann <ann@studio.example>, ops@studio.example\r\n\
Cc: Kim <kim@studio.example>\r\n\
Subject: =?UTF-8?Q?Caf=C3=A9_plans?=\r\n\
Date: Wed, 14 Oct 2026 09:30:00 +0200\r\n\
Message-ID: <m1@studio.example>\r\n\
References: <m0@studio.example>\r\n\
In-Reply-To: <m0@studio.example>\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Hello team,\r\n\
\r\n\
> quoted earlier text\r\n\
Let's meet at the caf\xc3\xa9.\r\n\
-- \r\n\
Zoe\r\n";

const MULTI: &[u8] = b"From: a@x.example\r\n\
Subject: Pictures\r\n\
Message-ID: <p@x>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"B\"\r\n\
\r\n\
--B\r\n\
Content-Type: text/html; charset=utf-8\r\n\
\r\n\
<html><body><p>See <b>attached</b>.</p><img src=\"https://tracker.example/p.gif\"></body></html>\r\n\
--B\r\n\
Content-Type: image/png; name=\"../../evil.png\"\r\n\
Content-Disposition: attachment; filename=\"../../evil.png\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
iVBORw0KGgo=\r\n\
--B--\r\n";

fn key() -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 9 }
}

#[test]
fn summary_fields() {
    let s = summary_from_header(SIMPLE, key(), Flags::default(), 321, 5);
    assert_eq!(s.subject, "Café plans");
    assert_eq!(s.from, EmailAddress::new("Zoe Park", "zoe@studio.example"));
    assert_eq!(s.to.len(), 2);
    assert_eq!(s.cc[0].name, "Kim");
    assert_eq!(s.message_id, "m1@studio.example");
    assert_eq!(s.in_reply_to, "m0@studio.example");
    assert_eq!(s.references, vec!["m0@studio.example".to_string()]);
    assert_eq!(s.date, 1_791_963_000);
    assert_eq!(s.preview, "Hello team, Let's meet at the café.");
    assert!(!s.has_attachments);
    assert_eq!(s.size, 321);
}

/// What the receiving server wrote about the sender's domain is read from the header alone, a
/// failure only, however the field is folded or cased.
#[test]
fn a_failed_sender_check_is_read_from_the_header() {
    let read =
        |headers: &str, body: &str| parse(format!("From: ana@x.example\r\n{headers}Subject: Hi\r\n\r\n{body}").as_bytes()).unwrap().dmarc_failed;
    assert!(read("Authentication-Results: mx.x.example; dmarc=fail header.from=x.example\r\n", "Hello"));
    assert!(read("AUTHENTICATION-RESULTS: mx.x.example;\r\n spf=pass;\r\n\tDMARC = Fail (p=none)\r\n", "Hello"));
    assert!(read("Authentication-Results: a; dmarc=pass\r\nAuthentication-Results: b; dmarc=fail\r\n", "Hello"));
    assert!(!read("Authentication-Results: mx.x.example; spf=fail; dmarc=pass\r\n", "Hello"));
    assert!(!read("X-Note: dmarc=fail\r\nReceived: from dmarc=fail\r\n", "Hello"));
    assert!(!read("", "Authentication-Results: mx.x.example; dmarc=fail\r\n"), "the body says nothing");
}

#[test]
fn bulk_mail_is_recognised() {
    let s = |head: &str| summary_from_header(format!("{head}From: a@x.example\r\nSubject: s\r\n\r\nb").as_bytes(), key(), Flags::default(), 0, 0);
    assert!(!s("").bulk);
    assert!(s("List-Id: <news.x.example>\r\n").bulk);
    assert!(s("List-Unsubscribe: <mailto:u@x.example>\r\n").bulk);
    assert!(s("Precedence: bulk\r\n").bulk);
    assert!(s("Auto-Submitted: auto-generated\r\n").bulk);
    assert!(!s("Auto-Submitted: no\r\n").bulk);
    assert!(summary_from_header(b"From: noreply@shop.example\r\n\r\nx", key(), Flags::default(), 0, 0).bulk);
    // A report (RFC 6522) is written by a machine, whether or not it says `Auto-Submitted`: a
    // read receipt naming a message isn't someone's reply to it.
    let mdn = s("In-Reply-To: <m1@x.example>\r\nContent-Type: multipart/report; report-type=disposition-notification; boundary=b\r\n");
    assert!(mdn.bulk && mdn.in_reply_to == "m1@x.example", "{mdn:?}");
    assert!(s("Content-Type: Multipart/Report; report-type=delivery-status; boundary=b\r\n").bulk);
    assert!(!s("Content-Type: multipart/mixed; boundary=b\r\n").bulk);
}

/// Issue #288: the list a message came through is kept as its `List-Id` says, on one line, for
/// rules to tell lists apart; a hostile one's length capped.
#[test]
fn a_lists_id_is_kept() {
    let s = |head: &str| summary_from_header(format!("{head}From: a@x.example\r\nSubject: s\r\n\r\nb").as_bytes(), key(), Flags::default(), 0, 0);
    assert_eq!(s("List-Id: Debian developers\r\n <debian-devel.lists.debian.org>\r\n").list_id, "Debian developers <debian-devel.lists.debian.org>");
    assert_eq!(s("").list_id, "");
    let long = s(&format!("List-Id: <{}.example>\r\n", "x".repeat(5000))).list_id;
    assert_eq!(long.chars().count(), LIST_ID_MAX);
}

#[test]
fn garbage_never_panics() {
    for raw in [&b""[..], b"\xff\xfe\x00", b"Subject", b"Content-Type: multipart/mixed; boundary=\r\n\r\n--\r\n--", b"From: <<<@>>>\r\n\r\n"] {
        let _ = summary_from_header(raw, key(), Flags::default(), 0, 7);
        let _ = parse(raw);
        let _ = attachment_data(raw, 3);
    }
    assert_eq!(html_to_text(""), "");
    let _ = html_to_text("<table><tr><td><table><tr><td>x</td></tr></table></td></tr></table><<<>>>&#xFFFFFFFF;");
}

/// A message inside a message inside a multipart, ended by the outer boundary (found by
/// `fuzz/`): mail-parser 0.11 tripped its own `debug_assert!`, a panic in every debug build
/// while its debug assertions were on. 1.0 keeps the content as a part, with them on.
#[test]
fn nested_messages_ended_by_the_outer_boundary_never_panic() {
    let raw = b"Content-Type:multipart;boundary=b1\n\n--b1Content-Type:message/rfc822\n\nContent-Type:message/rfc822\n\n\n--b1--";
    let _ = parse(raw);
    let _ = summary_from_full(raw, key(), Flags::default(), 0, 0);
    let _ = search_text(raw);
    let _ = attachment_data(raw, 0);
}

#[test]
fn rich_html_keeps_formatting_links_and_pictures() {
    let r = html_to_rich(
        "<p>Hello <b>bold</b> and <i>slanted</i> <a href=\"https://x.example/a\">link</a>.</p><p><img src=\"cid:logo@x\" alt=\"Logo\"><img src=\"https://t.example/p.gif\" alt=\"\"></p><pre>code</pre><script>alert(1)</script>",
    );
    let all: Vec<&Span> = r.iter().flatten().collect();
    assert!(all.iter().any(|s| s.bold && s.text.contains("bold")));
    assert!(all.iter().any(|s| s.italic && s.text.contains("slanted")));
    assert!(all.iter().any(|s| s.link.as_deref() == Some("https://x.example/a") && s.text.contains("link")));
    assert!(all.iter().any(|s| s.image.as_deref() == Some("cid:logo@x")));
    assert!(all.iter().any(|s| s.code && s.text.contains("code")));
    assert!(!all.iter().any(|s| s.text.contains("alert")), "scripts never show");
    let h = html_to_rich("<h2>Big news</h2><p># not a heading</p>");
    assert_eq!((h[0][0].text.as_str(), h[0][0].heading), ("Big news", 2));
    assert!(h.iter().flatten().any(|s| s.heading == 0 && s.text.starts_with('#')), "{h:?}");
    // A picture without a description keeps its place (shown once the web is allowed).
    assert_eq!(remote_images(&r), ["https://t.example/p.gif"]);
    assert!(all.iter().filter(|s| s.image.is_some()).all(|s| !s.text.contains(PICTURE_MARK)));
    assert!(html_to_rich("").is_empty());
    let p = parse(MULTI).unwrap();
    assert!(!p.rich.is_empty());
    assert_eq!(p.images, vec!["https://tracker.example/p.gif".to_string()]);
    assert_eq!(
        html_images("<IMG alt=x SRC='https://a.example/1.png?x=1&amp;y=2'><img src=cid:k@x><img src=\"cid:k@x\"><img>"),
        vec!["https://a.example/1.png?x=1&y=2".to_string(), "cid:k@x".to_string()]
    );
    assert_eq!(remote_images(&html_to_rich("<img src=\"https://a.example/x.png\" alt=\"Map\">")), vec!["https://a.example/x.png".to_string()]);
    assert!(parse(SIMPLE).unwrap().rich.is_empty(), "plain mail has no rich body");
}

/// Issue #271: an empty line in a heading (paragraphs apart by `<br><br>` in an `<h3>`, as a
/// survey's mail had them) is an empty line, where it showed the heading's marks, `###`. A
/// paragraph that says `###` still does.
#[test]
fn an_empty_line_in_a_heading_is_empty() {
    let lines = |h: &RichText| h.iter().map(|l| l.iter().map(|s| s.text.as_str()).collect::<String>()).collect::<Vec<_>>();
    let h = html_to_rich("<h3>Thank you.<br><br>After the survey.<br>\n\t\t<br>\n\t\tReady?</h3><p>###</p>");
    assert_eq!(lines(&h), ["Thank you.", "", "After the survey.", "", "Ready?", "", "###"], "{h:?}");
    assert!(h[0].iter().chain(&h[2]).chain(&h[4]).all(|s| s.heading == 3), "{h:?}");
    // In a quote too, and two empty lines in a row.
    let q = html_to_rich("<blockquote><h2>A<br><br><br>B</h2></blockquote>");
    assert!(!lines(&q).iter().any(|l| l.contains('#')), "{q:?}");
    assert!(q.iter().flatten().filter(|s| s.text.contains('A') || s.text.contains('B')).all(|s| s.heading == 2), "{q:?}");
    // As it came: quoted-printable, the heading's paragraph in a box in a table's cell.
    let qp = "<table width=3D\"600\"><tr><td><h3><div>\r\n=09=09=09<p style=3D\"margin-top: 0px;\">Thank you for your visit<strong>&nbsp;=\r\nCambridge</strong>.<br>\r\n=09=09=09<br>\r\n=09=09=09After completing this=\r\n short survey.<br>\r\n=09=09=09<br>\r\n=09=09=09Ready?</p>\r\n=09=09=09</div></h3></td></tr></table>";
    let raw = format!(
        "From: a@b.example\r\nSubject: s\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{qp}\r\n"
    );
    let p = parse(raw.as_bytes()).expect("parsed");
    let mut shown = p.layout.clone();
    let mut words = Vec::new();
    crate::layout::each_span(&mut shown, &mut |s| words.push(s.text.clone()));
    assert!(words.iter().any(|w| w.contains("Ready?")), "{words:?}");
    assert!(!words.iter().any(|w| w.contains('#')), "{words:?}");
}

/// Issue #11: a WebP sent without a name, or with a name without an extension, is named with its
/// type's extension (it was saved as `attachment-1`, which nothing would open); one sent as
/// `application/octet-stream` is still a picture; a name with its own extension is left as it is.
#[test]
fn attachments_are_named_for_their_type() {
    let webp = b"RIFF\x1a\0\0\0WEBPVP8L\x0d\0\0\0\x2f\0\0\0\x10\x07\x10\x11\x11\x88\x88\xfe\x07\0";
    let part = |headers: &str| {
        format!("--b\r\n{headers}\r\nContent-Transfer-Encoding: base64\r\n\r\nUklGRhoAAABXRUJQVlA4TA0AAAAvAAAAEAcQERGIiP4HAA==\r\n").into_bytes()
    };
    let mut raw = b"From: a@x.example\r\nTo: b@x.example\r\nSubject: Pictures\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nHere.\r\n".to_vec();
    raw.extend(part("Content-Type: image/webp\r\nContent-Disposition: attachment"));
    raw.extend(part("Content-Type: image/webp; name=\"holiday\""));
    raw.extend(part("Content-Type: application/octet-stream; name=\"beach.webp\""));
    raw.extend(part("Content-Type: image/webp; name=\"scan.pdf\""));
    raw.extend(b"--b--\r\n");
    let p = parse(&raw).unwrap();
    let names: Vec<&str> = p.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["attachment-1.webp", "holiday.webp", "beach.webp", "scan.pdf"]);
    assert!(p.attachments.iter().take(3).all(|a| a.kind() == AttachmentKind::Image), "{:?}", p.attachments);
    assert_eq!(attachment_data(&raw, 0).as_deref(), Some(&webp[..]), "saved as it came");
}

#[test]
fn html_and_attachments() {
    let p = parse(MULTI).unwrap();
    assert!(p.had_html);
    assert!(p.text.contains("See") && p.text.contains("attached"));
    assert!(!p.text.contains("<b>"));
    assert_eq!(p.attachments.len(), 1);
    let a = &p.attachments[0];
    assert_eq!(a.name, "evil.png");
    assert_eq!(a.mime, "image/png");
    assert_eq!(a.kind(), AttachmentKind::Image);
    assert_eq!(attachment_data(MULTI, 0).unwrap()[..4], [0x89, b'P', b'N', b'G']);
    let s = summary_from_full(MULTI, key(), Flags::default(), 0, 0);
    assert!(s.has_attachments);
    assert!(s.preview.contains("attached"));
}

#[test]
fn build_round_trips() {
    let d = Draft {
        to: vec![EmailAddress::new("Ann", "ann@studio.example")],
        cc: vec![EmailAddress::new("", "kim@studio.example")],
        bcc: vec![EmailAddress::new("", "secret@studio.example")],
        subject: "Storyboard v2 ✏️".into(),
        body: "Hi Ann,\nhere it is.\n".into(),
        in_reply_to: "m1@studio.example".into(),
        references: vec!["m0@studio.example".into(), "m1@studio.example".into()],
        attachments: vec![OutAttachment { name: "board.png".into(), mime: String::new(), data: vec![1, 2, 3, 4], ..Default::default() }],
        ..Default::default()
    };
    let raw = build(&d, &EmailAddress::new("Zoe Park", "zoe@studio.example"), 1_791_963_000, "x1@studio.example").unwrap();
    let text = String::from_utf8_lossy(&raw);
    assert!(!text.contains("secret@"), "Bcc must not be written");
    let p = parse(&raw).unwrap();
    assert_eq!(p.subject, d.subject);
    assert_eq!(p.to, d.to);
    assert_eq!(p.cc, d.cc);
    assert_eq!(p.message_id, "x1@studio.example");
    assert_eq!(p.text.trim(), "Hi Ann,\nhere it is.");
    assert_eq!(p.attachments[0].name, "board.png");
    assert_eq!(p.attachments[0].mime, "image/png");
    assert_eq!(attachment_data(&raw, 0).unwrap(), vec![1, 2, 3, 4]);
    let s = summary_from_header(&raw, key(), Flags::default(), 0, 0);
    assert_eq!(s.references, d.references);
    assert_eq!(s.in_reply_to, "m1@studio.example");
    assert_eq!(d.recipients(), vec!["ann@studio.example", "kim@studio.example", "secret@studio.example"]);
    // The same message builds the same bytes: nothing comes from the clock (which a browser
    // doesn't have), and each message's boundaries are its own.
    assert_eq!(build(&d, &EmailAddress::new("Zoe Park", "zoe@studio.example"), 1_791_963_000, "x1@studio.example").unwrap(), raw);
    let other = build(&d, &EmailAddress::new("Zoe Park", "zoe@studio.example"), 1_791_963_000, "x2@studio.example").unwrap();
    assert_ne!(other, raw);
    // Replies sent elsewhere; a held-back message dated when it goes.
    let to_desk = Draft { reply_to: vec![EmailAddress::new("Desk", "desk@studio.example")], ..d.clone() };
    let raw2 = build(&to_desk, &EmailAddress::new("Zoe Park", "zoe@studio.example"), 1_791_963_000, "x3@studio.example").unwrap();
    assert_eq!(parse(&raw2).unwrap().reply_to, to_desk.reply_to);
    let later = with_date(&raw2, 1_792_000_000);
    let p2 = parse(&later).unwrap();
    assert_eq!((p2.date, p2.subject.as_str(), p2.text.trim()), (1_792_000_000, d.subject.as_str(), "Hi Ann,\nhere it is."));
    assert_eq!(String::from_utf8_lossy(&later).matches("Date:").count(), 1);
    assert_eq!(with_date(b"no header block", 5), b"no header block".to_vec());
    let rich = Draft {
        html: Some("<p>Hi <b>Ann</b><img src=\"cid:pic@x\"></p>".into()),
        inline: vec![InlinePicture { cid: "pic@x".into(), name: "pic.png".into(), mime: "image/png".into(), data: vec![9, 9] }],
        ..d.clone()
    };
    let raw = build(&rich, &EmailAddress::new("", "zoe@studio.example"), 5, "x3@studio.example").unwrap();
    let text = String::from_utf8_lossy(&raw);
    for kind in ["multipart/mixed", "multipart/related", "multipart/alternative"] {
        assert!(text.contains(kind), "{kind}");
    }
    assert_eq!(text.matches("boundary=").count(), 3);
    let p = parse(&raw).unwrap();
    assert!(p.had_html && p.text.contains("Ann"));
    assert_eq!(p.attachments.iter().filter(|a| !a.inline).map(|a| a.name.as_str()).collect::<Vec<_>>(), ["board.png"]);
    // Plain text alone is a single part.
    let plain = Draft { attachments: Vec::new(), ..d };
    let raw = build(&plain, &EmailAddress::new("", "zoe@studio.example"), 5, "x4@studio.example").unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("multipart"));
}

#[test]
fn formatted_mail_with_inline_pictures() {
    let d = Draft {
        to: vec![EmailAddress::new("", "ann@studio.example")],
        subject: "Look".into(),
        body: "See the picture.".into(),
        html: Some("<p>See the <b>picture</b>.</p><img src=\"cid:pic1@quatrelle\" alt=\"pic\">".into()),
        inline: vec![InlinePicture { cid: "pic1@quatrelle".into(), name: "p.png".into(), mime: "image/png".into(), data: vec![9, 9] }],
        ..Default::default()
    };
    let raw = build(&d, &EmailAddress::new("", "z@studio.example"), 0, "f@x").unwrap();
    let text = String::from_utf8_lossy(&raw).to_ascii_lowercase();
    assert!(text.contains("multipart/alternative") && text.contains("multipart/related"), "{text}");
    let p = parse(&raw).unwrap();
    assert_eq!(p.text.trim(), "See the picture.");
    assert!(p.rich.iter().flatten().any(|s| s.bold && s.text == "picture"));
    assert_eq!(p.images, vec!["cid:pic1@quatrelle".to_string()]);
    let pic = p.attachments.iter().find(|a| a.content_id.as_deref() == Some("pic1@quatrelle")).unwrap();
    assert!(pic.inline);
    assert_eq!(attachment_data(&raw, pic.index).unwrap(), vec![9, 9]);
}

#[test]
fn replies() {
    let p = parse(SIMPLE).unwrap();
    assert!(!p.had_html, "plain text is not HTML");
    let clock = Clock::new(1_792_000_000, 0);
    let me = vec!["ann@studio.example".to_string()];
    let r = reply(&p, ReplyMode::Reply, &me, &clock, "", &QuoteWords::default());
    assert_eq!(r.subject, "Re: Café plans");
    assert_eq!(r.to, vec![p.from.clone()]);
    assert!(r.cc.is_empty());
    assert_eq!(r.in_reply_to, "m1@studio.example");
    assert_eq!(r.references, vec!["m0@studio.example".to_string(), "m1@studio.example".into()]);
    // Outlook's layout: a rule, who sent it to whom and when, then the original as it was.
    let tail = &r.body[r.body.find(markup::RULE).unwrap()..];
    assert!(tail.starts_with(&format!("{}\nFrom: Zoe Park <zoe@studio.example>\nSent: ", markup::RULE)), "{tail}");
    assert!(
        tail.contains("\nTo: Ann <ann@studio.example>; ops@studio.example\nCc: Kim <kim@studio.example>\nSubject: Café plans\n\nHello team,"),
        "{tail:?}"
    );
    assert!(!r.body.contains("wrote:"));
    // Sent formatted: the rule is a rule, the labels bold, the rest plain text.
    let html = markup::to_html(&r.body);
    assert!(html.contains("<hr") && html.contains("<b>From:</b> Zoe Park &lt;zoe@studio.example&gt;") && html.contains("<b>Subject:</b> Café plans"));
    assert!(html.contains("Hello team,") && !html.contains("<b>Hello"));
    assert!(markup::has_formatting(&r.body));
    assert_eq!(markup::header_lines("x\n____________\nFrom: a\n  b\nTo: c\n\nFrom: not a header"), [false, false, true, true, true, false, false]);
    let all = reply(&p, ReplyMode::ReplyAll, &me, &clock, "-- \nAnn", &QuoteWords::default());
    let cc: Vec<&str> = all.cc.iter().map(|a| a.email.as_str()).collect();
    assert_eq!(cc, vec!["ops@studio.example", "kim@studio.example"]);
    assert!(all.body.starts_with("\n\n-- \nAnn"));
    let f = reply(&p, ReplyMode::Forward, &me, &clock, "", &QuoteWords::default());
    assert_eq!(f.subject, "Fwd: Café plans");
    assert!(f.to.is_empty() && f.in_reply_to.is_empty());
    assert!(f.body.contains("Subject: Café plans"));
    let rr = reply(
        &parse(&build(&r, &EmailAddress::new("", "ann@studio.example"), 0, "r@x").unwrap()).unwrap(),
        ReplyMode::Reply,
        &me,
        &clock,
        "",
        &QuoteWords::default(),
    );
    assert_eq!(rr.subject, "Re: Café plans");
    // Replying to my own message addresses its recipients.
    assert_eq!(rr.to[0].email, "zoe@studio.example");
}

/// The original's header in the language the reply is written in (the interface's), its date
/// written out as the interface writes it.
#[test]
fn the_quoted_header_is_in_the_replys_language() {
    let p = parse(SIMPLE).unwrap();
    let clock = Clock::new(1_792_000_000, 0);
    let english = reply(&p, ReplyMode::Reply, &[], &clock, "", &QuoteWords::default());
    let sent = QuoteWords::default().when(p.date, &clock);
    assert!(english.body.contains(&format!("\nSent: {sent}\n")), "{}", english.body);
    assert!(
        sent.starts_with(&format!("{}, ", QuoteWords::default().weekdays[quatrelle_model::dates::civil(p.date, &clock).weekday as usize])),
        "{sent}"
    );
    let french = QuoteWords {
        from: "De :".into(),
        sent: "Envoyé :".into(),
        to: "À :".into(),
        cc: "Cc :".into(),
        subject: "Objet :".into(),
        weekdays: ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"].map(String::from),
        months: ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"]
            .map(String::from),
        date: "{weekday} {day} {month} {year}".into(),
    };
    assert_eq!(french.when(1_793_006_400, &Clock::new(0, 3600)), "lundi 26 octobre 2026 10:20");
    let (d, styles) = reply_doc(&p, ReplyMode::Reply, &[], &clock, "", &french);
    let tail = &d.body[d.body.find("De :").unwrap()..];
    assert!(tail.starts_with("De : Zoe Park <zoe@studio.example>\nEnvoyé : "), "{tail}");
    assert!(tail.contains("\nÀ : Ann <ann@studio.example>; ops@studio.example\nCc : Kim <kim@studio.example>\nObjet : Café plans\n"), "{tail}");
    // The labels are bold, as the English ones are.
    let html = rich::to_html(&d.body, &styles);
    assert!(html.contains("<b>Objet :</b> Café plans") && html.contains("<b>Envoyé :</b> "), "{html}");
}

#[test]
fn html_tables() {
    let html = "<p>Before</p><table><tr><th>Item</th><th>Qty</th></tr><tr><td>Poster A2</td><td>2</td></tr></table>                    <table width=600><tr><td><p>Layout cell</p></td></tr></table><p>After</p>";
    let rich = html_to_rich(html);
    let lines: Vec<String> = rich.iter().map(|l| l.iter().map(|s| s.text.as_str()).collect()).collect();
    let row = rich.iter().find(|l| l.iter().any(|s| s.text.contains("Poster A2"))).unwrap();
    assert!(row.iter().all(|s| s.code), "data rows line up in monospace");
    let layout = rich.iter().find(|l| l.iter().any(|s| s.text.contains("Layout cell"))).unwrap();
    assert!(!layout.iter().any(|s| s.code), "a layout table is just text");
    assert!(!lines.iter().any(|l| !l.is_empty() && l.chars().all(|c| c == '─')), "no stray rules: {lines:?}");
}

#[test]
fn html_colours_and_hidden_parts() {
    let html = r#"<style>span.warn { font-weight: normal; color: #cc0000 }</style><div style="display:none">preheader text</div>
<p>Plain <span style="color:#ff0000">red</span> <span style="background-color: yellow">marked</span> <span class="warn">styled</span> <font color="blue">old</font></p>"#;
    let rich = html_to_rich(html);
    let spans: Vec<&Span> = rich.iter().flatten().collect();
    let find = |t: &str| spans.iter().find(|s| s.text.contains(t)).copied();
    assert_eq!(find("red").and_then(|s| s.color), Some([255, 0, 0]));
    assert_eq!(find("marked").and_then(|s| s.background), Some([255, 255, 0]));
    assert_eq!(find("styled").and_then(|s| s.color), Some([0xcc, 0, 0]), "<style> rules");
    assert!(find("old").and_then(|s| s.color).is_some(), "<font color>");
    assert_eq!(find("Plain").and_then(|s| s.color), None);
    assert!(find("preheader").is_none(), "display:none stays hidden");
}

/// A style sheet that stops inside an attribute selector (found by `fuzz/`): html2text panicked
/// inside its fence and the message lost its formatting; now it reads, and the rules before it
/// still apply.
#[test]
fn a_style_sheet_cut_off_in_a_selector_still_reads() {
    for html in
        ["<style>[s=", "<style>.w{color:#cc0000}[s=</style><p class=w>styled</p>", "<style>.w{color:#cc0000}\n[s= </style><p class=w>styled</p>"]
    {
        assert!(
            std::panic::catch_unwind(|| html2text::config::rich().use_doc_css().lines_from_read(close_css_rules(html).as_bytes(), 80)).is_ok(),
            "{html}"
        );
    }
    let rich = html_to_rich("<style>.w{color:#cc0000}[s=</style><p class=w>styled</p>");
    let styled = rich.iter().flatten().find(|s| s.text.contains("styled"));
    assert_eq!(styled.and_then(|s| s.color), Some([0xcc, 0, 0]), "{rich:?}");
}

#[test]
fn helpers() {
    assert_eq!(sanitize_filename("..\\..\\a:b?.txt"), "a_b_.txt");
    assert_eq!(sanitize_filename("..."), "attachment");
    assert_eq!(mime_from_name("X.JPG"), "image/jpeg");
    assert_eq!(new_message_id("z@studio.example", 255, 1), "ff.0000000000000001@studio.example");
    assert_eq!(new_message_id("bad", -5, 0), "0.0000000000000000@quatrelle.invalid");
    assert_eq!(preview("a\n\n  b   c\n> q\n-- \nsig"), "a b c");
    assert_eq!(preview(&"x".repeat(500)).chars().count(), PREVIEW_CHARS + 1);
}

/// A message reads in the sizes and typefaces it was written in (a signature in 10-point Arial
/// under a 12-point body, as Outlook shows it): `font-size` / `font-family` (Word writes the
/// family as `&quot;Arial&quot;`) and bold set with CSS come with the spans; the indent beside
/// a picture doesn't push it to the next line.
#[test]
fn a_message_reads_in_its_own_sizes_and_typefaces() {
    let html = r#"<style>p.MsoNormal { font-size:12.0pt; font-family:"Aptos",sans-serif }</style>
        <p class="MsoNormal">Merci,</p>
        <p class="MsoNormal"> <a href="https://www.example.com/"><img width="194" src="cid:logo@x"></a></p>
        <p class="MsoNormal"><b><span style="font-size:10.5pt;font-family:&quot;Arial&quot;,sans-serif;color:#4B5763">Riley MORENO</span></b><br>
        <span style="font-size:10.0pt;font-family:&quot;Arial&quot;,sans-serif">T&eacute;l. 01 02 03 04 05</span><br>
        <span style="font-weight:bold;font-size:13px">Bold by style</span></p>"#;
    let rich = html_to_rich(&crate::layout::inline_css(html));
    let span = |text: &str| rich.iter().flatten().find(|s| s.text.contains(text)).cloned().unwrap_or_else(|| panic!("{text} in {rich:?}"));
    let body = span("Merci");
    assert_eq!(body.size, Some(12), "the body's 12 points (its own typeface, Aptos, is the reader's)");
    let name = span("Riley MORENO");
    assert_eq!((name.size, name.font.as_deref(), name.bold), (Some(11), Some("Arial"), true));
    let tel = span("01 02 03");
    assert_eq!((tel.size, tel.font.as_deref()), (Some(10), Some("Arial")));
    assert!(span("Bold by style").bold, "bold set with CSS");
    let picture = rich.iter().find(|l| l.iter().any(|s| s.image.is_some())).expect("the picture's line");
    assert!(picture.iter().all(|s| s.image.is_some()), "nothing beside the picture to push it down: {picture:?}");
    assert!(!rich.iter().flatten().any(|s| s.text.chars().any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c))), "no marks left");
}

/// Addresses an HTML message writes out without a link (`www.…`, `https://…`, `name@host`) open
/// as links, keeping their formatting; a real link stays as it is.
#[test]
fn addresses_written_in_html_are_links() {
    let rich = html_to_rich(
        r#"<p>Le site <b>www.example.com</b> et https://docs.example.org/guide?x=1.</p><p><a href="https://link.example">ici</a> ou <i>support@example.com</i></p>"#,
    );
    let link = |text: &str| rich.iter().flatten().find(|s| s.text == text).unwrap_or_else(|| panic!("{text} in {rich:?}")).clone();
    let site = link("www.example.com");
    assert_eq!((site.link.as_deref(), site.bold), (Some("http://www.example.com"), true));
    assert_eq!(link("https://docs.example.org/guide?x=1").link.as_deref(), Some("https://docs.example.org/guide?x=1"));
    assert_eq!(link("ici").link.as_deref(), Some("https://link.example"));
    let mail = link("support@example.com");
    assert_eq!((mail.link.as_deref(), mail.italic), (Some("mailto:support@example.com"), true));
}

/// Underlined text comes through as such: `<u>`, `<ins>`, `text-decoration` set inline or by
/// a style sheet rule; a link is underlined, as a browser and Outlook draw one, unless its own
/// style (inline or a rule) takes it away, or it is an anchor without an address; an address
/// written out in the text is a link underlined too. A mailing's links in the colour of its text
/// (`<body link="#000001">`) showed nothing that they were links until the pointer was on them.
/// The editor keeps the underline of a signature pasted with one.
#[test]
fn underlined_text_reads_underlined() {
    let html = r#"<style>.key { text-decoration: underline }</style>
        <p>Plain <u>tagged</u> and <ins>inserted</ins> and <span style="text-decoration: underline">styled</span>
        and <span style="text-decoration-line: underline dotted">lined</span> and <b class="key">ruled</b>;
        <a href="https://example.com/a">a link</a>, <a href="https://example.com/b" style="text-decoration:none">a plain one</a>,
        <a href="https://example.com/c" style="text-decoration:underline">an underlined one</a>, <a name="top">an anchor</a>,
        <span class="quiet"><a href="https://example.com/d" class="quiet">a quiet one</a></span>, www.contoso.example.</p>
        <style>a.quiet { text-decoration: none }</style>"#;
    let rich = html_to_rich(&crate::layout::inline_css(html));
    let span = |text: &str| rich.iter().flatten().find(|s| s.text.contains(text)).cloned().unwrap_or_else(|| panic!("{text} in {rich:?}"));
    for word in ["tagged", "inserted", "styled", "lined", "ruled"] {
        assert!(span(word).underline, "{word}: {rich:?}");
    }
    assert!(!span("Plain").underline && !span("and").underline);
    assert!(span("a link").underline && span("a link").link.is_some(), "a link is underlined");
    assert!(!span("a plain one").underline && span("a plain one").link.is_some(), "its own style takes it away");
    assert!(!span("a quiet one").underline, "a style sheet's rule too");
    assert!(span("an underlined one").underline && span("an underlined one").link.is_some());
    assert!(!span("an anchor").underline && span("an anchor").link.is_none(), "no address: no link");
    let written = span("www.contoso.example");
    assert!(written.underline && written.link.is_some(), "an address written out: {written:?}");
    // Pasted into the editor, the underline is a style of the text.
    let (text, styles) = pasted_html("<p>Hello <u>there</u></p>");
    assert_eq!(text.trim(), "Hello there");
    assert!(styles.style(text.find("there").unwrap_or(0)).underline && !styles.style(0).underline);
}

/// A hostile Message-ID with a bare CR inside its brackets: the reply's In-Reply-To and
/// References carry the id without it, and nothing is written outside a line ending.
#[test]
fn a_message_id_cannot_break_a_replys_headers() {
    let raw = b"From: Ana <ana@studio.example>\r\nTo: ann@studio.example\r\nSubject: hi\r\nMessage-ID: <abc\rBcc: x@evil.example@host>\r\nReferences: <r1\r@host> <r2@host>\r\n\r\nbody\r\n";
    let p = parse(raw).unwrap();
    assert!(!p.message_id.contains(['\r', '\n', ' ']), "{:?}", p.message_id);
    let clock = Clock::new(1_792_000_000, 0);
    let r = reply(&p, ReplyMode::Reply, &["ann@studio.example".to_string()], &clock, "", &QuoteWords::default());
    let out = build(&r, &EmailAddress::new("Ann", "ann@studio.example"), 1_792_000_000, "n@studio.example").unwrap();
    let text = String::from_utf8_lossy(&out);
    let head = text.split("\r\n\r\n").next().unwrap_or_default();
    for (i, w) in head.as_bytes().windows(2).enumerate() {
        assert!(w[0] != b'\r' || w[1] == b'\n', "a bare CR at {i}: {head:?}");
    }
    assert!(!head.lines().any(|l| l.starts_with("Bcc:")), "no header smuggled in: {head}");
    // A draft's ids, from anywhere, are cleaned as they're written too.
    let mut d = r.clone();
    d.in_reply_to = "<x\r\nBcc: y@evil.example>".into();
    d.references = vec!["<\r\n>".into(), "<ok@host>".into()];
    let out = build(&d, &EmailAddress::new("Ann", "ann@studio.example"), 1_792_000_000, "n2@studio.example").unwrap();
    let text = String::from_utf8_lossy(&out);
    assert!(!text.split("\r\n\r\n").next().unwrap_or_default().lines().any(|l| l.starts_with("Bcc:")), "{text}");
}

/// Issue #10 (Larsene): a reply or forward quotes every picture of the message, not "[picture]":
/// one by `cid:`, one by its `Content-Location`, one written into the HTML (`data:`), each sent
/// with it; one on the web by its address (never loaded); a tracking picture left out.
#[test]
fn a_reply_quotes_every_picture() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let raw = format!(
        "From: Zoe <zoe@studio.example>\r\nTo: riley@studio.example\r\nSubject: Frames\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"R\"\r\n\r\n\
--R\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<p>Frames:</p><img src=\"cid:a@x\"><img src=\"frame2.png\"><img src=\"data:image/png;base64,{png}\"><img src=\"https://cdn.example/poster.jpg\" width=\"300\"><img src=\"https://open.example/t.gif\" width=\"1\" height=\"1\">\r\n\
--R\r\nContent-Type: image/png\r\nContent-ID: <a@x>\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n\
--R\r\nContent-Type: image/png\r\nContent-Location: frame2.png\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n--R--\r\n"
    );
    let mut p = parse(raw.as_bytes()).unwrap();
    let (pictures, used) = quoted_pictures(&mut p, raw.as_bytes());
    assert_eq!(used, [0, 1]);
    assert_eq!(pictures.len(), 3, "{pictures:?}");
    assert_eq!(pictures[0].cid, "a@x");
    assert!(pictures.iter().all(|q| q.mime == "image/png" && q.data.starts_with(b"\x89PNG")), "{pictures:?}");
    let (d, styles) = reply_doc(&p, ReplyMode::Forward, &[], &Clock::default(), "", &QuoteWords::default());
    let html = rich::to_html(&d.body, &styles);
    for q in &pictures {
        assert!(html.contains(&format!("<img src=\"cid:{}\"", q.cid)), "{} in {html}", q.cid);
    }
    assert!(html.contains("<img src=\"https://cdn.example/poster.jpg\" width=\"300\""), "{html}");
    assert!(!html.contains("open.example") && !html.contains("[picture]"), "{html}");
    assert_eq!(rich::pictures(&d.body, &styles).len(), 4);
    // Twice the same picture: one copy.
    let twice = raw.replace("<img src=\"frame2.png\">", "<img src=\"cid:a@x\">");
    let mut p = parse(twice.as_bytes()).unwrap();
    assert_eq!(quoted_pictures(&mut p, twice.as_bytes()).0.len(), 2);
}

/// Mail in the East Asian code pages reads as text: Shift_JIS, GBK, Big5 and EUC-KR came out as
/// U+FFFD (found testing `winmail.dat`, issue #18, whose strings can be in them too).
#[test]
fn east_asian_mail_reads() {
    let raw = b"From: a@b.example\r\nSubject: =?shift_jis?B?gqA=?=\r\nContent-Type: text/plain; charset=shift_jis\r\n\r\n\x82\xa0\x82\xa2\r\n";
    let p = parse(raw).unwrap();
    assert_eq!((p.subject.as_str(), p.text.trim()), ("あ", "あい"));
    for (charset, bytes, text) in
        [("gbk", &b"\xc4\xe3\xba\xc3"[..], "你好"), ("big5", &b"\xa7\x41\xa6\x6e"[..], "你好"), ("euc-kr", &b"\xbe\xc8\xb3\xe7"[..], "안녕")]
    {
        let mut raw = format!("From: a@b.example\r\nSubject: x\r\nContent-Type: text/plain; charset={charset}\r\n\r\n").into_bytes();
        raw.extend(bytes);
        assert_eq!(parse(&raw).map(|p| p.text.trim().to_string()).as_deref(), Some(text), "{charset}");
    }
}

/// Outlook draws a thin line above each message a reply quotes (a block with a top border over
/// its « De : » lines), and an `<hr>` is one too (Quatrelle's own replies write one): each comes
/// out as a rule line, where the exchanges ran together. A box framed all round isn't one.
#[test]
fn a_quotes_top_border_and_an_hr_are_rule_lines() {
    let rule_at = |rich: &RichText| rich.iter().position(|l| l.iter().any(|s| s.rule));
    let line_of = |rich: &RichText, text: &str| rich.iter().position(|l| l.iter().any(|s| s.text.contains(text)));
    let outlook = r#"<p class=MsoNormal>Cordialement,</p><div style='border:none;border-top:solid #E1E1E1 1.0pt;padding:3.0pt 0cm 0cm 0cm'>
        <p class=MsoNormal><b>De&nbsp;:</b> Fred &lt;f@x.example&gt;<br><b>Envoyé&nbsp;:</b> mercredi</p></div><p>Texte cité</p>"#;
    let rich = html_to_rich(outlook);
    let (rule, above, below) = (rule_at(&rich), line_of(&rich, "Cordialement"), line_of(&rich, "Fred"));
    assert!(rule.is_some() && above < rule && rule < below, "{rich:?}");
    assert!(rich.iter().flatten().filter(|s| s.rule).all(|s| s.text.is_empty()));
    let rich = html_to_rich("<p>Merci</p><HR size=2 width=\"100%\"><p><b>From:</b> Fred</p>");
    assert!(rule_at(&rich).is_some_and(|r| line_of(&rich, "Merci") < Some(r) && Some(r) < line_of(&rich, "Fred")), "{rich:?}");
    // Framed all round, or no border at all: no line.
    assert_eq!(rule_at(&html_to_rich(r#"<div style="border:1px solid #ccc">Encadré</div><p>Suite</p>"#)), None);
    assert_eq!(rule_at(&html_to_rich(r#"<div style="border-top:none">Rien</div><p style="margin-top:4px">Suite</p>"#)), None);
}
