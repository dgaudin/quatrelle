// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Outlook's contact form has past a card's fields (upstream issue #324): a name's parts,
//! several web pages and IM addresses with their kinds, an anniversary in a 3.0 card. Each set
//! alone changes its own lines and nothing else; set as it was, nothing.

use super::round_trip::{FULL_3, FULL_4, lines};
use super::*;

fn values(l: &[Typed]) -> Vec<(&str, &str)> {
    l.iter().map(|t| (t.value.as_str(), t.kind.as_str())).collect()
}

/// The lines of `card` written after `change` that it didn't have.
fn changed(card: &str, change: impl FnOnce(&mut Card)) -> Vec<String> {
    let mut c = parse(card).remove(0);
    change(&mut c);
    let (was, now) = (lines(card), lines(&write(&c)));
    now.into_iter().filter(|l| !was.contains(l)).collect()
}

/// The middle name, prefix and suffix read from `N`, and set: one changed alone leaves the others
/// as written (a list in them too), and what `N` had past them stays.
#[test]
fn a_names_parts_are_set_each_alone() {
    let c = parse(FULL_4).remove(0);
    assert_eq!(c.name_extras(), ["Marie,Anne".to_string(), "Dr. med.,Prof.".to_string(), "PhD,MBA".to_string()]);
    assert_eq!(changed(FULL_4, |c| c.set_name_extras("Marie,Anne", "Dr. med.,Prof.", "PhD,MBA")), Vec::<String>::new());
    assert_eq!(
        changed(FULL_4, |c| c.set_name_extras("Marie", "Dr. med.,Prof.", "PhD,MBA")),
        ["N:Park-Lee;Zoë;Marie;Dr. med.,Prof.;PhD,MBA"],
        "its sort key, which sorted the old one, goes"
    );
    assert_eq!(changed(FULL_3, |c| c.set_name_extras("Marie", "", "PhD")), ["N:Park-Lee;Zoë;Marie;;PhD"]);
    // A later vCard's parts past the three are kept.
    let mut c = Card { name_rest: "Marie;Dr.;Jr.;more\\;still".into(), ..Default::default() };
    c.set_name_extras("Marie", "Prof.", "Jr.");
    assert_eq!(c.name_rest, "Marie;Prof.;Jr.;more\\;still");
    // Typed ones are escaped, each bounded so the whole is read back.
    c.set_name_extras("Ann, Lee", "", "");
    assert_eq!(c.name_rest, "Ann\\, Lee;;;more\\;still");
    c.set_name_extras(&"é,".repeat(2000), &"x".repeat(2000), "Jr.");
    let read = parse(&write(&c)).remove(0);
    assert_eq!(read.name_rest, c.name_rest, "read back whole");
    assert!(c.name_rest.len() <= MAX_NAME_REST);
}

/// Several web pages and IM addresses, each with its kind: read, and each set alone changes its
/// own line; one added is a line more, one taken off a line less.
#[test]
fn web_pages_and_ims_are_lists_with_kinds() {
    let c = parse(FULL_4).remove(0);
    assert_eq!(values(&c.web_pages), [("https://studio.example", "work"), ("https://zoe.example", "home"), ("https://scholar.example/zoe", "")]);
    assert_eq!(values(&c.ims), [("zoe@chat.example", ""), ("sip:zoe@voip.example", "home")]);
    let three = parse(FULL_3).remove(0);
    assert_eq!(values(&three.web_pages), [("https://studio.example", ""), ("https://zoe.example", "home")]);
    let added = changed(FULL_4, |c| c.web_pages.push(Typed { value: "https://new.example".into(), kind: "work".into() }));
    assert_eq!(added, ["URL;TYPE=work:https://new.example"]);
    let kind = changed(FULL_3, |c| c.web_pages[1].kind = "work".into());
    assert_eq!(kind, ["URL;TYPE=work:https://zoe.example"]);
    let im = changed(FULL_4, |c| c.ims[1].value = "sip:zoe@talk.example".into());
    assert_eq!(im, ["IMPP;TYPE=home:sip:zoe@talk.example"]);
    // One taken off: its line goes, the others stay as written.
    let mut c = parse(FULL_4).remove(0);
    c.web_pages.remove(0);
    c.drop_unused_lines();
    let out = lines(&write(&c));
    assert!(!out.iter().any(|l| l.contains("studio.example") && l.starts_with("URL")), "{out:?}");
    assert!(out.contains(&"URL;TYPE=home:https://zoe.example".to_string()));
    assert!(!c.as_written.keys().any(|k| k.starts_with("URL:https://studio")), "its line forgotten");
}

/// A link with escapes (`http\://`, as some 3.0 clients write one) is read without them, and one
/// typed with a backslash comes back with it.
#[test]
fn a_link_is_read_without_its_escapes() {
    let c = parse("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:A\r\nURL:http\\://a.example/x\\,y\r\nIMPP:xmpp\\:a@chat.example\r\nEND:VCARD\r\n").remove(0);
    assert_eq!(values(&c.web_pages), [("http://a.example/x,y", "")]);
    assert_eq!(values(&c.ims), [("a@chat.example", "")]);
    let mut d = Card { uid: "a".into(), name: "A".into(), ..Default::default() };
    d.web_pages.push(Typed { value: "https://a.example/a\\b;c,d".into(), kind: String::new() });
    assert_eq!(parse(&write(&d)).remove(0).web_pages, d.web_pages);
}

/// The web pages and IM addresses a stranger's card carries are bounded: the first 50 of each
/// read, at most 4,000 characters each; the others kept as written with the rest of its lines.
#[test]
fn links_are_read_bounded() {
    let mut text = String::from("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:a\r\nFN:A\r\nN:;A;;;\r\n");
    (0..MAX_CARD_LINKS + 10).for_each(|i| text.push_str(&format!("URL:https://p{i}.example\r\nIMPP:sip:a{i}@x.example\r\n")));
    text.push_str(&format!("URL:https://long.example/{}\r\nEND:VCARD\r\n", "a".repeat(MAX_LINK_CHARS)));
    let c = parse(&text).remove(0);
    assert_eq!((c.web_pages.len(), c.ims.len()), (MAX_CARD_LINKS, MAX_CARD_LINKS));
    assert_eq!(c.extra.len(), 21, "the others, and the long one, kept");
    assert_eq!(lines(&write(&c)), lines(&text), "all written back");
}

/// An anniversary in 3.0's `X-ANNIVERSARY` (vCard 3.0 has no `ANNIVERSARY`): read, written back
/// as it was, and a new one in a 3.0 card written so; in a 4.0 card, as `ANNIVERSARY`.
#[test]
fn an_anniversary_in_a_three_card() {
    let card = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:a\r\nFN:A\r\nN:;A;;;\r\nX-ANNIVERSARY:2010-06-05\r\nEND:VCARD\r\n";
    assert_eq!(parse(card).remove(0).anniversary, "2010-06-05");
    assert_eq!(changed(card, |_| {}), Vec::<String>::new());
    assert_eq!(changed(card, |c| c.anniversary = "2011-06-05".into()), ["X-ANNIVERSARY:20110605"]);
    let none = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:a\r\nFN:A\r\nN:;A;;;\r\nEND:VCARD\r\n";
    assert_eq!(changed(none, |c| c.anniversary = "2011-06-05".into()), ["X-ANNIVERSARY:20110605"]);
    assert_eq!(changed(&none.replace("3.0", "4.0"), |c| c.anniversary = "2011-06-05".into()), ["ANNIVERSARY:20110605"]);
}

/// A card cached before there were lists (`"web": "…"`, `"im": "…"`) is read with them as its
/// first web page and IM address.
#[test]
fn a_card_cached_with_one_web_page_reads_as_a_list() {
    let old: Card = serde_json::from_str(r#"{"uid":"a","name":"A","web":"https://a.example","im":"a@chat.example"}"#).unwrap();
    assert_eq!(values(&old.web_pages), [("https://a.example", "")]);
    assert_eq!(values(&old.ims), [("a@chat.example", "")]);
    let empty: Card = serde_json::from_str(r#"{"uid":"a","name":"A","web":"","im":" "}"#).unwrap();
    assert!(empty.web_pages.is_empty() && empty.ims.is_empty());
    let again: Card = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
    assert_eq!(again, old);
}

/// The name a card goes by. What comes after the address is only for a card without one: it's
/// written with it to others, who aren't told a nickname, and `Dr.` is nobody's name.
#[test]
fn a_card_goes_by_its_name_then_its_address_then_what_it_has() {
    let one = |value: &str| vec![Typed { value: value.into(), kind: String::new() }];
    let mut card = Card {
        name: "Zoe Park".into(),
        given: "Zoé".into(),
        family: "Parc".into(),
        nickname: "Zozo".into(),
        org: "Studio".into(),
        emails: one("zoe@studio.example"),
        phones: vec![Typed::default(), Typed { value: "+33 2 40".into(), kind: "work".into() }],
        ..Default::default()
    };
    card.set_name_extras("Marie", "Dr.", "Jr.");
    let steps: [(&str, fn(&mut Card)); 8] = [
        ("Zoe Park", |c| c.name = " ".into()),
        ("Zoé Marie Parc", |c| (c.given, c.family) = Default::default()),
        ("zoe@studio.example", |c| c.emails.clear()),
        ("Marie", |c| c.set_name_extras("", "Dr.", "Jr.")),
        ("Zozo", |c| c.nickname.clear()),
        ("Studio", |c| c.org.clear()),
        ("+33 2 40", |c| c.phones.clear()),
        ("", |_| {}),
    ];
    for (name, without) in steps {
        assert_eq!(card.display(), name);
        without(&mut card);
    }
}

/// A card as Google Contacts writes it: an address whose label is there and says nothing. It
/// gives no kind and no note, and the line is kept once however often the card is written again.
/// The group it has everyone in is read as it's written: a server's card isn't changed for it.
#[test]
fn an_empty_label_stays_one_line() {
    let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ana Lima\r\nN:Lima;Ana;;;\r\nitem1.EMAIL;TYPE=INTERNET:ana@example.com\r\n\
item1.X-ABLabel:\r\nCATEGORIES:myContacts\r\nEND:VCARD\r\n";
    let mut card = parse(text).remove(0);
    assert_eq!(card.categories, ["myContacts"]);
    let first = write(&card);
    for _ in 0..3 {
        assert_eq!((card.emails.len(), card.emails[0].kind.as_str(), card.note.as_str()), (1, "", ""));
        assert_eq!(card.extra, ["item1.X-ABLabel:"]);
        assert_eq!(write(&card), first);
        card = parse(&write(&card)).remove(0);
    }
    assert!(first.contains("item1.EMAIL;TYPE=INTERNET:ana@example.com\r\n"), "{first}");
}

/// A card as classic Outlook writes it, vCard 2.1: all of it is read, and it's written again
/// without what only 2.1 has (quoted-printable, a character set, types without `TYPE=`), its
/// picture byte for byte, its other lines decoded, the same however often it goes round.
#[test]
fn outlooks_own_card_goes_out_as_a_valid_one() {
    let picture = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 0xFF, 0xD9];
    let text = format!(
        "BEGIN:VCARD\r\nVERSION:2.1\r\nN;LANGUAGE=fr;CHARSET=utf-8:Martin;Zoé;;M.\r\nFN;CHARSET=utf-8:M. Zoé Martin\r\nORG:Studio;Image\r\n\
TEL;WORK;VOICE:02 40 00 00 01\r\nADR;WORK;PREF:;;1 rue du Four;Nantes;;44000;France\r\n\
LABEL;WORK;PREF;ENCODING=QUOTED-PRINTABLE:1 rue du Four=0D=0A=\r\n44000 Nantes=0D=0A=\r\nFrance\r\n\
X-MS-OL-DEFAULT-POSTAL-ADDRESS:2\r\nEMAIL;PREF;INTERNET:zoe@studio.example\r\n\
PHOTO;TYPE=JPEG;ENCODING=BASE64:\r\n {}\r\n\r\nLOGO;PNG;BASE64:aGk=\r\n\
X-MS-OL-DESIGN;CHARSET=utf-8:<card xmlns=\"http://schemas.example/cards\" ver=\"1.0\"><fld name=\"é\"/></card>\r\nREV:20261225T100000Z\r\nEND:VCARD\r\n",
        base64_encode(&picture)
    );
    let card = parse(&text).remove(0);
    let first = write(&card);
    for card in [card, parse(&first).remove(0)] {
        assert_eq!((card.given.as_str(), card.family.as_str(), card.emails.len(), card.phones[0].kind.as_str()), ("Zoé", "Martin", 1, "work"));
        assert_eq!(card.photo.as_ref().and_then(|p| p.bytes(100)).as_deref(), Some(&picture[..]));
        assert_eq!(card.addresses[0].one_line(), "1 rue du Four, 44000 Nantes, France");
        assert_eq!(write(&card), first);
    }
    let lines = first.replace("\r\n ", "");
    for wrong in ["QUOTED-PRINTABLE", "CHARSET", "BASE64", "=0D", ";PREF:", ";VOICE", "LABEL;WORK"] {
        assert!(!lines.contains(wrong), "{wrong}: {lines}");
    }
    for right in [
        "VERSION:3.0\r\n",
        "LABEL;TYPE=WORK,PREF:1 rue du Four\\n44000 Nantes\\nFrance\r\n",
        "X-MS-OL-DEFAULT-POSTAL-ADDRESS:2\r\n",
        "X-MS-OL-DESIGN:<card xmlns=\"http://schemas.example/cards\" ver=\"1.0\"><fld name=\"é\"/></card>\r\n",
        "LOGO;TYPE=PNG;ENCODING=b:aGk=\r\n",
        "PHOTO;ENCODING=b;TYPE=JPEG:",
    ] {
        assert!(lines.contains(right), "{right}: {lines}");
    }
    // A server's own card is given back as it wrote it.
    let theirs = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:a\r\nFN:Ana\r\nX-ODD;CHARSET=utf-8;BARE:é\r\nEND:VCARD\r\n";
    assert!(write(&parse(theirs)[0]).contains("X-ODD;CHARSET=utf-8;BARE:é\r\n"));
}
