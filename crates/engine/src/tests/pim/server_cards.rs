// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a contact kept on a server, edited here.

use quatrelle_model::pim::{PIM_DOC, Pim, StoredCard};
use quatrelle_model::vcard;

use super::*;

/// A contact as Exchange's address book, or a CardDAV server, keeps it: its name whole (a middle
/// name, a prefix and a suffix), and its numbers with a group, several types and a preference.
const SERVER_CARD: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:zoe-server\r\nFN:Dr. Zoe Marie Park Jr.\r\nN:Park;Zoe;Marie;Dr.;Jr.\r\n\
item1.TEL;TYPE=WORK,FAX;PREF=1:+1 555 0100\r\nitem1.X-ABLabel:Studio fax\r\n\
EMAIL;TYPE=INTERNET,WORK;PREF=1:zoe@studio.example\r\nTEL;VALUE=uri;TYPE=cell:tel:+49-151-234\r\nEND:VCARD\r\n";

/// [`SERVER_CARD`] as this engine records it once its work number is changed from the form: the
/// network side's test of the same name starts from this very text (no crate sees both the engine
/// and the fake server, so the document the store keeps is the joint).
const EDITED_CARD: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Quatrelle//Quatrelle//EN\r\nUID:zoe-server\r\nFN:Dr. Zoe Marie Park Jr.\r\n\
N:Park;Zoe;Marie;Dr.;Jr.\r\nEMAIL;TYPE=INTERNET,WORK;PREF=1:zoe@studio.example\r\nTEL;TYPE=work:+1 555 0199\r\n\
TEL;VALUE=uri;TYPE=cell:tel:+49-151-234\r\nitem1.X-ABLabel:Studio fax\r\nEND:VCARD\r\n";

/// What the contact form sends when it saves the card with its first number changed: every field,
/// the name as shown, the addresses as text and the numbers with the kind of the place they are in.
fn form(number: &str) -> Value {
    json!({
        "uid": "zoe-server",
        "name": "Dr. Zoe Marie Park Jr.",
        "emails": ["zoe@studio.example"],
        "phones": [{"value": number, "kind": "work"}, {"value": "+49-151-234", "kind": "cell"}],
        "addresses": [],
        "birthday": "", "org": "", "department": "", "office": "", "title": "", "profession": "", "manager": "", "assistant": "",
        "web": "", "im": "", "nickname": "", "spouse": "", "anniversary": "", "note": "",
    })
}

/// An Exchange account holding the contact its server kept ([`SERVER_CARD`]).
fn account_with_server_card(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let card = vcard::parse(SERVER_CARD).remove(0);
    s.pim_mut(&id).cards.push(StoredCard { book: "ews:contacts".into(), href: "contact:C1".into(), etag: "k".into(), card, dirty: false });
    (s, id)
}

/// The probe of the report, its engine half: a server's contact saved from the contact form with
/// a number changed keeps its first and family names, its middle name, prefix and suffix, and the
/// lines of what was not changed. The form sends the name shown, and that cleared the names it
/// is made of (the card then went to the server with `Surname` and `GivenName` empty).
#[test]
fn a_server_contact_changed_from_the_form_is_kept_with_its_names() {
    let (mut s, id) = account_with_server_card("server-card-form");
    s.run("contact.update", &form("+1 555 0199")).unwrap();
    // What the store keeps for the worker: the account's contacts and calendars document.
    let saved: Pim = s.store.as_ref().unwrap().load_account_doc(&id, PIM_DOC).unwrap();
    let kept = saved.cards.iter().find(|k| k.card.uid == "zoe-server").unwrap();
    assert!(kept.dirty, "to go to the server");
    assert_eq!(kept.href, "contact:C1", "the same item there");
    assert_eq!((kept.card.given.as_str(), kept.card.family.as_str()), ("Zoe", "Park"));
    assert_eq!(kept.card.name_rest, "Marie;Dr.;Jr.");
    assert_eq!(vcard::write(&kept.card), EDITED_CARD);
    done(s);
}

/// The same card saved from the form with nothing changed is written as it was read, its
/// version too (upstream #324): its lines keep their group, types and preference.
#[test]
fn a_server_contact_saved_from_the_form_keeps_what_it_had() {
    let (mut s, id) = account_with_server_card("server-card-same");
    s.run("contact.update", &form("+1 555 0100")).unwrap();
    let c = &s.pim[&id].cards.iter().find(|k| k.card.uid == "zoe-server").unwrap().card;
    let out = vcard::write(c);
    for line in [
        "FN:Dr. Zoe Marie Park Jr.",
        "N:Park;Zoe;Marie;Dr.;Jr.",
        "item1.TEL;TYPE=WORK,FAX;PREF=1:+1 555 0100",
        "item1.X-ABLabel:Studio fax",
        "EMAIL;TYPE=INTERNET,WORK;PREF=1:zoe@studio.example",
        "TEL;VALUE=uri;TYPE=cell:tel:+49-151-234",
    ] {
        assert!(out.lines().any(|l| l == line), "{line}:\n{out}");
    }
    // Renamed, the old name's parts go with it (the contact is not Zoe Park any more).
    s.run("contact.update", &json!({"uid": "zoe-server", "name": "Zoe Park"})).unwrap();
    let c = &s.pim[&id].cards.iter().find(|k| k.card.uid == "zoe-server").unwrap().card;
    assert!(c.given.is_empty() && c.family.is_empty() && c.name_rest.is_empty(), "{c:?}");
    assert!(vcard::write(c).lines().any(|l| l == "N:;;;;"), "{}", vcard::write(c));
    done(s);
}

/// A contact whose lines are as many as a card is read with (the most): renamed from the form,
/// which sends all of them back, it goes to the server with every one, not cut at fewer.
#[test]
fn a_contact_with_the_most_lines_is_written_back_with_all_of_them() {
    let (e, p, a) = (vcard::MAX_CARD_EMAILS, vcard::MAX_CARD_PHONES, vcard::MAX_CARD_ADDRESSES);
    let mut text = String::from("BEGIN:VCARD\r\nVERSION:3.0\r\nUID:zoe-server\r\nFN:Zoe Park\r\n");
    (0..e + 5).for_each(|i| text.push_str(&format!("EMAIL:zoe{i}@studio.example\r\n")));
    (0..p + 5).for_each(|i| text.push_str(&format!("TEL:+1 555 {i:04}\r\n")));
    (0..a + 5).for_each(|i| text.push_str(&format!("ADR;TYPE=work:;;{i} Studio Row;Ghent;;9000;BE\r\n")));
    text.push_str("END:VCARD\r\n");
    let (mut s, id) = account_with_server_card("server-card-most");
    let card = vcard::parse(&text).remove(0);
    assert_eq!((card.emails.len(), card.phones.len(), card.addresses.len()), (e, p, a), "read at the most");
    s.pim_mut(&id).cards.retain(|k| k.card.uid != "zoe-server");
    s.pim_mut(&id).cards.push(StoredCard {
        book: "ews:contacts".into(),
        href: "contact:C2".into(),
        etag: "k".into(),
        card: card.clone(),
        dirty: false,
    });
    let mut sent = form("");
    sent["name"] = json!("Zoe Park-Marie");
    sent["emails"] = json!(card.emails.iter().map(|t| &t.value).collect::<Vec<_>>());
    sent["phones"] = json!(card.phones.iter().map(|t| json!({"value": t.value, "kind": t.kind})).collect::<Vec<_>>());
    sent["addresses"] = json!(
        card.addresses
            .iter()
            .map(|x| json!({"kind": x.kind, "street": x.street, "city": x.city, "region": x.region, "postcode": x.postcode, "country": x.country}))
            .collect::<Vec<_>>()
    );
    s.run("contact.update", &sent).unwrap();
    let c = &s.pim[&id].cards.iter().find(|k| k.card.uid == "zoe-server").unwrap().card;
    assert_eq!(c.name, "Zoe Park-Marie");
    assert_eq!((c.emails.len(), c.phones.len(), c.addresses.len()), (e, p, a), "written back whole");
    assert_eq!(c.emails.last().map(|t| t.value.as_str()), card.emails.last().map(|t| t.value.as_str()));
    done(s);
}

/// A vCard 4.0 card another client wrote, with every part of a name, several of a kind and
/// what Quatrelle has no field for (upstream #324).
const FULL_CARD: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:zoe-full\r\nFN;LANGUAGE=de:Dr. med. Zoë Marie Park-Lee PhD\r\n\
N;SORT-AS=\"Park,Zoë\":Park-Lee;Zoë;Marie,Anne;Dr. med.,Prof.;PhD,MBA\r\nNICKNAME:Zo,Zee\r\nORG:Studio Lantern\\, Ltd.;Story;Animation\r\n\
TITLE:Director\r\nTITLE;LANGUAGE=de:Regisseurin\r\nROLE:Producer\r\nEMAIL;TYPE=work;PREF=1:zoe@studio.example\r\nEMAIL;TYPE=home:zoe@home.example\r\n\
TEL;VALUE=uri;TYPE=\"voice,work\";PREF=1:tel:+1-555-0100\r\nTEL;VALUE=uri;TYPE=cell:tel:+49-151-234\r\nTEL;TYPE=text:+49 151 999\r\n\
ADR;TYPE=work;LABEL=\"Studio Lantern\\n1 Main St\":PO Box 12;Suite 3;1 Main St;Springfield;IL;62701;USA\r\n\
ADR;TYPE=home;GEO=\"geo:51.05,3.72\":;;Rue Haute 9,Flat 2;Gent;;9000;Belgium\r\nURL;TYPE=work:https://studio.example\r\n\
URL:https://scholar.example/zoe\r\nIMPP;PREF=1:xmpp:zoe@chat.example\r\nTZ:Europe/Brussels\r\nBDAY:19850412\r\nANNIVERSARY:20100605\r\n\
CATEGORIES:Clients,Film\r\nNOTE:Prefers mornings\\, not Mondays.\r\nRELATED;TYPE=spouse:urn:uuid:a0b1c2d3-0000-4000-8000-000000000001\r\n\
X-OFFICE:Room 4\r\nX-SPOUSE:Ann Park\r\nX-CUSTOM;X-PARAM=1:value\\, with comma\r\nEND:VCARD\r\n";

/// A card's content lines, sorted, but the writer's own.
fn lines_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in text.split("\r\n") {
        match (l.strip_prefix(' '), out.last_mut()) {
            (Some(rest), Some(prev)) => prev.push_str(rest),
            _ if !l.is_empty() && !l.starts_with("PRODID:") => out.push(l.to_string()),
            _ => {}
        }
    }
    out.sort();
    out
}

/// Every field the contact form has, as it fills them from the full card.
fn full_form() -> Value {
    json!({
        "uid": "zoe-full",
        "name": "Dr. med. Zoë Marie Park-Lee PhD",
        "prefix": "Dr. med.,Prof.", "given": "Zoë", "middle": "Marie,Anne", "family": "Park-Lee", "suffix": "PhD,MBA",
        "nickname": "Zo,Zee",
        "org": "Studio Lantern, Ltd.", "department": "Story, Animation", "office": "Room 4", "title": "Director", "profession": "Producer",
        "manager": "", "assistant": "", "spouse": "Ann Park",
        "emails": ["zoe@studio.example", "zoe@home.example"],
        "phones": [{"value": "+1-555-0100", "kind": "work"}, {"value": "+49-151-234", "kind": "cell"}, {"value": "+49 151 999", "kind": "text"}],
        "addresses": [
            {"kind": "work", "street": "PO Box 12\nSuite 3\n1 Main St", "city": "Springfield", "region": "IL", "postcode": "62701", "country": "USA"},
            {"kind": "home", "street": "Rue Haute 9,Flat 2", "city": "Gent", "region": "", "postcode": "9000", "country": "Belgium"},
        ],
        "webPages": [{"value": "https://studio.example", "kind": "work"}, {"value": "https://scholar.example/zoe", "kind": ""}],
        "ims": ["zoe@chat.example"],
        "birthday": "1985-04-12", "anniversary": "2010-06-05",
        "note": "Prefers mornings, not Mondays.",
    })
}

/// The full card saved with every field the form has (upstream #324): unchanged, it goes back as
/// it came; one field changed, only that field's line changes.
#[test]
fn a_full_card_saved_from_the_form_changes_only_what_changed() {
    let with_full_card = |name: &str| {
        let (mut s, id) = account_with_server_card(name);
        s.pim_mut(&id).cards.iter_mut().for_each(|k| k.card = vcard::parse(FULL_CARD).remove(0));
        (s, id)
    };
    let written = |s: &Session, id: &str| vcard::write(&s.pim[id].cards.iter().find(|k| k.card.uid == "zoe-full").unwrap().card);
    let (mut s, id) = with_full_card("full-card");
    s.run("contact.update", &full_form()).unwrap();
    assert_eq!(lines_of(&written(&s, &id)), lines_of(FULL_CARD));
    done(s);
    let prop = |l: &str| l.split([';', ':']).next().unwrap_or("").rsplit('.').next().unwrap_or("").to_string();
    for (field, value, line) in [
        ("title", json!("Head of story"), "TITLE:Head of story"),
        ("department", json!("Story"), "ORG:Studio Lantern\\, Ltd.;Story"),
        ("profession", json!("Writer"), "ROLE:Writer"),
        ("nickname", json!("Zed"), "NICKNAME:Zed"),
        ("anniversary", json!("2011-07-01"), "ANNIVERSARY:20110701"),
        ("suffix", json!("PhD"), "N:Park-Lee;Zoë;Marie,Anne;Dr. med.,Prof.;PhD"),
        ("middle", json!("Marie"), "N:Park-Lee;Zoë;Marie;Dr. med.,Prof.;PhD,MBA"),
        ("webPages", json!([{"value": "https://studio.example", "kind": "home"}]), "URL;TYPE=home:https://studio.example"),
        ("ims", json!(["zoe@chat.example", "sip:zoe@voip.example"]), "IMPP:sip:zoe@voip.example"),
        ("categories", json!(["Film"]), "CATEGORIES:Film"),
        ("office", json!("Room 5"), "X-OFFICE:Room 5"),
    ] {
        let (mut s, id) = with_full_card("full-card-field");
        let mut form = full_form();
        form[field] = value;
        s.run("contact.update", &form).unwrap();
        let out = written(&s, &id);
        // (The name shown isn't what its parts make, so a part changed leaves it as it was.)
        let changed = prop(line);
        let others = |t: &str| lines_of(t).into_iter().filter(|l| prop(l) != changed).collect::<Vec<_>>();
        assert_eq!(others(&out), others(FULL_CARD), "{field}:\n{out}");
        assert!(lines_of(&out).iter().any(|l| l == line), "{field}: {line}\n{out}");
        done(s);
    }
}

/// The name shown follows its parts while it's what they make (Outlook's Full Name), and is
/// left alone where it isn't (`Annie` for an Ann Lee) or is changed with them.
#[test]
fn the_name_shown_follows_its_parts() {
    let mut s = sample_session("name-parts");
    let id = s.run("contact.create", &json!({"name": "Ann Lee", "given": "Ann", "family": "Lee"})).unwrap()["uid"].as_str().unwrap().to_string();
    let card = |s: &Session| s.find_person(&id).unwrap().card.clone();
    s.run("contact.update", &json!({"uid": id, "name": "Ann Lee", "given": "Ann", "middle": "May", "family": "Lee", "prefix": "Dr."})).unwrap();
    assert_eq!((card(&s).name, card(&s).name_extras()), ("Dr. Ann May Lee".to_string(), ["May".to_string(), "Dr.".to_string(), String::new()]));
    s.run("contact.update", &json!({"uid": id, "name": "Annie", "given": "Ann", "middle": "", "family": "Lee"})).unwrap();
    assert_eq!((card(&s).name, card(&s).name_extras()), ("Annie".to_string(), [String::new(), "Dr.".to_string(), String::new()]));
    s.run("contact.update", &json!({"uid": id, "name": "Annie", "given": "Anna"})).unwrap();
    assert_eq!((card(&s).name.as_str(), card(&s).given.as_str(), card(&s).family.as_str()), ("Annie", "Anna", "Lee"));
    // The first web page and IM address alone, as before there were lists.
    s.run("contact.update", &json!({"uid": id, "webPages": ["https://a.example", "https://b.example"]})).unwrap();
    s.run("contact.update", &json!({"uid": id, "web": "https://c.example"})).unwrap();
    let pages: Vec<String> = card(&s).web_pages.into_iter().map(|t| t.value).collect();
    assert_eq!(pages, ["https://c.example", "https://b.example"]);
    s.run("contact.update", &json!({"uid": id, "web": ""})).unwrap();
    assert_eq!(card(&s).web_pages.len(), 1);
    // A day that isn't one is refused, as a birthday is.
    assert!(s.run("contact.update", &json!({"uid": id, "anniversary": "soon"})).is_err());
    done(s);
}
