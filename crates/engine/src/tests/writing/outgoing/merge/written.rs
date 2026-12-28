// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what each person's message says. The fields are filled in where they are, in
//! their look; what a contact's card or a file says goes in as text, and adds nothing to the
//! message but its words.

use super::*;

/// The message written to `who`.
fn to(s: &Session, who: &str) -> String {
    waiting(s).into_iter().find(|(to, _)| to[0] == who).unwrap_or_else(|| panic!("nothing to {who}")).1
}

fn html_of(raw: &str) -> String {
    quatrelle_mime::html_body(raw.as_bytes()).unwrap_or_default()
}

/// A field in bold is replaced by its value in bold, in the text and in the subject.
#[test]
fn a_field_keeps_its_look() {
    let (mut s, _) = session("merge-look", "imap");
    s.run("mail.new", &json!({})).unwrap();
    s.run(
        "compose.update",
        &json!({"to": THREE, "subject": "For «First name» «Last name»", "body": "Hello **«First name»**, welcome", "marks": true}),
    )
    .unwrap();
    s.run("compose.merge", &json!({})).unwrap();
    send(&mut s);
    let raw = to(&s, "claire@studio.example");
    assert_eq!(read(&raw).subject, "For Claire Martin");
    assert!(html_of(&raw).contains("Hello <b>Claire</b>, welcome"), "{}", html_of(&raw));
    assert!(read(&raw).text.contains("Hello Claire, welcome"));
    // Nobody's name but theirs.
    let raw = to(&s, "ana@contoso.example");
    assert!(!raw.contains("Claire") && !raw.contains('«'), "{raw}");
    done_with(s);
}

/// A value over two lines that looks like a header adds none, in the subject or anywhere.
#[test]
fn a_value_adds_no_header() {
    let check = |s: &Session, subject: &str| {
        let raw = to(s, "eve@studio.example");
        let p = read(&raw);
        assert!(p.bcc.is_empty() && p.cc.is_empty(), "{raw}");
        assert_eq!((p.to.len(), p.subject.as_str()), (1, subject));
        let head = raw.split("\r\n\r\n").next().unwrap();
        assert!(!head.lines().any(|l| l.starts_with("Bcc") || l.starts_with("X-Evil")), "{head}");
        assert_eq!(s.outbox[0].1.recipients, ["eve@studio.example"]);
    };
    let (mut s, _) = session("merge-header", "imap");
    contact(&mut s, "Eve\r\nBcc: spy@evil.example\r\n\r\nX", "Doe\nX-Evil: 1", "eve@studio.example");
    merge(&mut s, "eve@studio.example", "For «First name» «Last name»", "«First name»");
    send(&mut s);
    check(&s, "For Eve Bcc: spy@evil.example X Doe X-Evil: 1");
    done_with(s);

    let (mut s, _) = session("merge-header-file", "imap");
    merge(&mut s, "", "For «First name», «Case»", "«Case»");
    let list = b"Mail,First name,Case\neve@studio.example,\"Eve\r\nBcc: spy@evil.example\",\"1\nX-Evil: 1\n\nX\"\n";
    s.run("compose.mergeFile", &json!({"name": "list.csv", "data": list.to_vec()})).unwrap();
    send(&mut s);
    check(&s, "For Eve Bcc: spy@evil.example, 1 X-Evil: 1 X");
    done_with(s);
}

/// HTML in a value, or a field's name, arrives as it is: text.
#[test]
fn a_value_is_text() {
    let (mut s, _) = session("merge-text", "imap");
    contact(&mut s, "<img src=http://evil.example/x.png>", "«First name»\u{e005}\u{fffc}", "eve@studio.example");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "eve@studio.example", "subject": "Hi", "body": "**Dear** «First name» «Last name»!", "marks": true}))
        .unwrap();
    s.run("compose.merge", &json!({})).unwrap();
    send(&mut s);
    let raw = to(&s, "eve@studio.example");
    assert!(read(&raw).text.contains("Dear <img src=http://evil.example/x.png> «First name»!"), "{}", read(&raw).text);
    let html = html_of(&raw);
    assert!(html.contains("&lt;img src=http://evil.example/x.png&gt; «First name»!"), "{html}");
    assert!(!html.contains("<img"), "{html}");
    done_with(s);
}

/// What's empty: nothing, or what's written in its place; and only for those it's empty for.
#[test]
fn an_empty_field_is_nothing_or_what_is_written_instead() {
    for instead in ["", "all"] {
        let (mut s, _) = session(&format!("merge-empty-{instead}"), "imap");
        merge(&mut s, THREE, "Hello «First name»", "Dear «First name»,");
        s.run("compose.mergeFallback", &json!({"field": "First name", "text": instead})).unwrap();
        let used = s.merge_now().unwrap().used.clone();
        assert_eq!((used[0].missing, used[0].instead.as_str()), (2, instead));
        send(&mut s);
        assert!(read(&to(&s, "claire@studio.example")).text.contains("Dear Claire,"));
        for other in ["bob@studio.example", "ana@contoso.example"] {
            let p = read(&to(&s, other));
            assert!(p.text.contains(&format!("Dear {instead},")), "{}", p.text);
            assert_eq!(p.subject, format!("Hello {instead}").trim());
        }
        done_with(s);
    }
}

/// Quotes stay as they are; a name of no field is said, and goes as it is.
#[test]
fn quotes_stay_and_a_stray_field_is_said() {
    let (mut s, _) = session("merge-quotes", "imap");
    merge(&mut s, "claire@studio.example", "Hello", "Bonjour « Claire », «First name» et «Inconnu»");
    assert_eq!(summary(&mut s).strays, ["Inconnu"]);
    send(&mut s);
    assert!(read(&to(&s, "claire@studio.example")).text.contains("Bonjour « Claire », Claire et «Inconnu»"));
    done_with(s);
}

/// A pasted table's fields are filled in, in its code and in its text; so is a message with a
/// signature written in HTML, which goes with each.
#[test]
fn a_table_and_a_signature_go_with_each() {
    let (mut s, id) = session("merge-table", "imap");
    s.run("account.setSignature", &json!({"account": id, "signature": "Zoe", "rawHtml": "<p><i>Zoe Park</i></p>"})).unwrap();
    contact(&mut s, "Eve\n<b>", "Doe", "eve@studio.example");
    // Its text left as it begins, with the account's signature in it.
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "claire@studio.example; eve@studio.example", "subject": "Hello"})).unwrap();
    s.run("compose.merge", &json!({})).unwrap();
    let html = "<table><tr><td>Name</td><td><b>«First</b> name»</td></tr><tr><td>City</td><td>«City»</td></tr></table>";
    s.run("compose.pasteHtml", &json!({"html": html, "at": 0})).unwrap();
    assert_eq!(s.merge_now().unwrap().used.len(), 2, "{:?}", s.compose.as_ref().unwrap().body);
    send(&mut s);
    for (who, name) in [("claire@studio.example", "Claire"), ("eve@studio.example", "Eve <b>")] {
        let raw = to(&s, who);
        let html = html_of(&raw);
        assert!(html.contains(quatrelle_mime::TABLE_CLASS) && html.contains("<table"), "{html}");
        assert!(html.contains(&name.replace('<', "&lt;").replace('>', "&gt;")) && !html.contains("«"), "{html}");
        assert!(html.contains("<i>Zoe Park</i>"), "{html}");
        assert!(read(&raw).text.contains(&format!("Name\t{name}\nCity")), "{:?}", read(&raw).text);
    }
    done_with(s);
}

/// Someone of the list mentioned: the others read their name, not their address; someone who isn't
/// in it is mentioned as in any message. A mention adds nobody to the list.
#[test]
fn a_mention_shows_nobodys_address_to_the_others() {
    let (mut s, _) = session("merge-mention", "imap");
    merge(&mut s, "claire@studio.example; bob@studio.example", "Hello", "Ask @Cl");
    s.run("compose.mention", &json!({"email": "claire@studio.example", "name": "Claire Martin"})).unwrap();
    let body = s.compose.as_ref().unwrap().body.clone();
    s.compose.as_mut().unwrap().replace_text(body.len(), body.len(), " or @he").unwrap();
    s.run("compose.mention", &json!({"email": "help@studio.example", "name": "Help"})).unwrap();
    assert_eq!(s.merge_now().unwrap().list.people.len(), 2, "nobody more");
    send(&mut s);
    let bob = to(&s, "bob@studio.example");
    assert!(!bob.contains("claire@studio.example"), "{bob}");
    assert!(read(&bob).text.contains("Ask @Claire Martin or @Help"), "{}", read(&bob).text);
    assert!(html_of(&bob).contains("mailto:help@studio.example"));
    assert!(html_of(&to(&s, "claire@studio.example")).contains("mailto:claire@studio.example"));
    done_with(s);
}

/// A field in a link's address isn't filled in, and that's said.
#[test]
fn a_field_in_a_links_address_is_said() {
    let (mut s, _) = session("merge-link", "imap");
    merge(&mut s, "claire@studio.example", "Hello", "Your page");
    let c = s.compose.as_mut().unwrap();
    let body = c.body.clone();
    c.styles.restyle(&body, 5..9, |st| quatrelle_mime::rich::Style { link: Some("https://studio.example/?who=«First name»".into()), ..st.clone() });
    s.run("compose.update", &json!({"subject": "Hello you"})).unwrap();
    assert_eq!(summary(&mut s).in_links, ["First name"]);
    done_with(s);
}

/// A file: a row a person, both rows of an address that's there twice, its columns as fields, the
/// contacts for what it doesn't say; those it can't write to, said.
#[test]
fn a_files_rows_are_written_to() {
    let (mut s, _) = session("merge-file", "imap");
    merge(&mut s, "ana@contoso.example", "File «Dossier»", "Dear «First name», «Dossier» is ready");
    let csv = "Mail;Dossier\r\nclaire@studio.example;12\r\nclaire@studio.example;13\r\neve@a.example, eve@b.example;14\r\n;15\r\n";
    let took = s.run("compose.mergeFile", &json!({"name": "list.csv", "data": csv.as_bytes()})).unwrap();
    assert_eq!((took["people"].as_u64(), &took["columns"]), (Some(2), &json!(["Mail", "Dossier"])));
    assert_eq!(s.compose.as_ref().unwrap().to, "", "the file's people take the place of those in To");
    let said = summary(&mut s);
    assert_eq!((said.count, said.twice.as_slice(), said.each_time), (2, ["claire@studio.example".to_string()].as_slice(), true));
    assert_eq!(
        said.left_out.iter().map(|l| (l.who.as_str(), l.why)).collect::<Vec<_>>(),
        [("eve@a.example, eve@b.example", Why::Several), ("15", Why::NoAddress)]
    );
    // Someone typed in To beside them: said, never written to or left out unsaid.
    s.run("compose.update", &json!({"to": "bob@studio.example"})).unwrap();
    assert_eq!(s.merge_now().unwrap().stop, Some(MergeStop::BothLists));
    s.run("compose.update", &json!({"to": ""})).unwrap();
    send(&mut s);
    let all = waiting(&s);
    assert_eq!(all.iter().map(|(_, raw)| read(raw).subject).collect::<Vec<_>>(), ["File 12", "File 13"]);
    assert!(all.iter().all(|(to, raw)| to[0] == "claire@studio.example" && read(raw).text.contains("Dear Claire,")));
    done_with(s);
}

/// What isn't a list is refused in its words, the message and its people as they were; another
/// column can be the addresses'; and turned off, the message has those it had.
#[test]
fn a_file_that_isnt_a_list_changes_nothing() {
    let (mut s, _) = session("merge-file-refused", "imap");
    merge(&mut s, "ana@contoso.example", "Hello", "Hi");
    let take = |s: &mut Session, data: &[u8]| s.run("compose.mergeFile", &json!({"name": "list.csv", "data": data}));
    let long = format!("Mail\n{}", "p@studio.example\n".repeat(1240));
    for (data, why) in [
        (b"PK\x03\x04".as_slice(), "spreadsheet"),
        (b"Name;Case\nClaire;12\n".as_slice(), "no column"),
        (b"Mail;Case\n".as_slice(), "no one"),
        (long.as_bytes(), "1,000 people at most, and this file has: 1240"),
    ] {
        let e = take(&mut s, data).unwrap_err();
        assert!(matches!(&e, CmdError::Failed(m) if m.contains(why)), "{e}");
        assert_eq!(s.compose.as_ref().unwrap().to, "ana@contoso.example");
        assert!(s.compose.as_ref().unwrap().merge.as_ref().unwrap().file.is_none());
    }
    take(&mut s, b"Mail,Boss\nclaire@studio.example,bob@studio.example\n").unwrap();
    s.run("compose.mergeColumn", &json!({"column": "Boss"})).unwrap();
    assert_eq!(s.merge_now().unwrap().list.people[0].who.email, "bob@studio.example");
    assert!(s.run("compose.mergeColumn", &json!({"column": "None"})).is_err());
    s.run("compose.mergeOff", &json!({})).unwrap();
    let c = s.compose.as_ref().unwrap();
    assert_eq!((c.to.as_str(), c.body.as_str(), c.merge.is_none()), ("ana@contoso.example", "Hi", true));
    done_with(s);
}

/// A field put in at the cursor has the look of what's there; the preview is the message as that
/// person gets it, and changes nothing of what's written.
#[test]
fn a_field_is_put_in_and_a_message_looked_at() {
    let (mut s, _) = session("merge-preview", "imap");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": THREE, "body": "Dear **friend**", "marks": true})).unwrap();
    s.run("compose.merge", &json!({})).unwrap();
    assert_eq!(s.run("compose.mergeField", &json!({"field": "First name", "at": 8})).unwrap()["at"], 20);
    s.run("compose.mergeField", &json!({"field": "City", "in": "subject"})).unwrap();
    assert!(s.run("compose.mergeField", &json!({"field": "Case"})).is_err(), "no such field");
    let c = s.compose.clone().unwrap();
    assert_eq!((c.body.as_str(), c.subject.as_str()), ("Dear fri«First name»end", "«City»"));
    assert!(c.styles.style(10).bold);
    let shown = s.run("compose.mergePreview", &json!({"person": 0})).unwrap();
    assert_eq!((shown["body"].as_str(), shown["of"].as_u64()), (Some("Dear friClaireend"), Some(3)));
    assert_eq!(s.run("compose.mergePreview", &json!({"person": 99})).unwrap()["person"], 2, "the last");
    s.run("compose.mergePreview", &json!({})).unwrap();
    let now = s.compose.clone().unwrap();
    assert_eq!((now.body, now.styles, now.to), (c.body, c.styles, c.to));
    done_with(s);
}
