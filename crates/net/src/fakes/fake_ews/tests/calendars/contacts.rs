// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact changed here, sent to Exchange: its whole name goes with it, its IM addresses and
//! web page to their entries.

use quatrelle_model::pim::{CardBase, Pim, StoredCard};
use quatrelle_model::vcard::{self, Card, Typed};

use super::*;

/// The contact as the engine records it once its work number is changed from the contact form:
/// the engine's test `a_server_contact_changed_from_the_form_is_kept_with_its_names` ends on this
/// very text (no crate sees both the engine and this server, so the document the store keeps is
/// the joint between the two halves).
const EDITED_CARD: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Quatrelle//Quatrelle//EN\r\nUID:zoe-server\r\nFN:Dr. Zoe Marie Park Jr.\r\n\
N:Park;Zoe;Marie;Dr.;Jr.\r\nEMAIL;TYPE=INTERNET,WORK;PREF=1:zoe@studio.example\r\nTEL;TYPE=work:+1 555 0199\r\n\
TEL;VALUE=uri;TYPE=cell:tel:+49-151-234\r\nitem1.X-ABLabel:Studio fax\r\nEND:VCARD\r\n";

/// The probe of the report, its network half: the account's contacts document carries the card
/// as the engine saved it, marked changed; the sync that sends it leaves the server with the
/// contact's first and family names, its middle name, suffix and prefix, not only the name
/// shown (`GivenName` and `Surname` were empty there).
#[test]
fn a_contact_changed_here_keeps_its_names_on_the_server() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let contacts = d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let there = parse(
        "<t:Contact><t:DisplayName>Dr. Zoe Marie Park Jr.</t:DisplayName><t:GivenName>Zoe</t:GivenName><t:MiddleName>Marie</t:MiddleName>\
         <t:Surname>Park</t:Surname><t:Generation>Jr.</t:Generation></t:Contact>",
    );
    d.pim.push(("C1".into(), contacts, there.kids[0].clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    let mut pim = Pim::default();
    let card = vcard::parse(EDITED_CARD).remove(0);
    pim.cards.push(StoredCard { book: crate::ews_pim::CONTACTS.into(), href: "contact:C1".into(), etag: "k".into(), card, dirty: true });
    let sync = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.pushed_cards.len(), 1);
    assert_eq!(sync.pushed_cards[0].href, "contact:C1", "changed where it is");
    let data = server.data.lock().unwrap();
    let made: Vec<_> = data.pim.iter().filter(|(_, _, el)| el.name == "Contact").collect();
    assert_eq!(made.len(), 1, "never made again: {:?}", data.pim.iter().map(|(i, _, _)| i).collect::<Vec<_>>());
    let el = &made[0].2;
    let said = |name: &str| el.text_of(name).unwrap_or_default().to_string();
    assert_eq!(
        (said("DisplayName"), said("GivenName"), said("MiddleName"), said("Surname"), said("Generation")),
        ("Dr. Zoe Marie Park Jr.".into(), "Zoe".into(), "Marie".into(), "Park".into(), "Jr.".into())
    );
    let prefix = el
        .children("ExtendedProperty")
        .find(|p| p.find("ExtendedFieldURI").and_then(|f| f.attr("PropertyTag")).is_some_and(|t| t.eq_ignore_ascii_case("0x3A45")))
        .and_then(|p| p.text_of("Value"));
    assert_eq!(prefix, Some("Dr."), "the prefix has a property of its own");
}

/// Three IM addresses and a web page (upstream #324) go to Exchange's entries (`ImAddress1` to
/// `ImAddress3`, `BusinessHomePage`) in the schema's order, which the server checks, and come
/// back; a second page goes to the contact's personal home page (`0x3A50`), and a fourth address
/// stays here. One address taken off moves the others up, and only those entries are written; a
/// page changed, only it.
#[test]
fn ims_and_a_web_page_go_to_their_entries() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    let typed = |value: &str, kind: &str| Typed { value: value.into(), kind: kind.into() };
    let card = Card {
        uid: "ana-new".into(),
        name: "Ana Lima".into(),
        given: "Ana".into(),
        family: "Lima".into(),
        nickname: "Nana".into(),
        web_pages: vec![typed("https://ana.example", "work"), typed("https://blog.example", "home")],
        ims: vec![
            typed("sip:ana@contoso.example", ""),
            typed("ana@chat.example", ""),
            typed("ana@talk.example", ""),
            typed("ana@fourth.example", ""),
        ],
        ..Default::default()
    };
    let mut pim = Pim::default();
    pim.cards.push(StoredCard { book: crate::ews_pim::CONTACTS.into(), href: String::new(), etag: String::new(), card, dirty: true });
    let first = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let ims_there = || {
        let data = server.data.lock().unwrap();
        let el = data.pim.iter().find(|(_, _, el)| el.name == "Contact").map(|x| x.2.clone()).expect("made");
        let ims: Vec<(String, String)> = el
            .child("ImAddresses")
            .map(|l| l.children("Entry").map(|e| (e.attr("Key").unwrap_or("").to_string(), e.text.trim().to_string())).collect())
            .unwrap_or_default();
        (ims, el.text_of("BusinessHomePage").unwrap_or_default().to_string())
    };
    let pair = |k: &str, v: &str| (k.to_string(), v.to_string());
    let (ims, page) = ims_there();
    assert_eq!(ims, [pair("ImAddress1", "sip:ana@contoso.example"), pair("ImAddress2", "ana@chat.example"), pair("ImAddress3", "ana@talk.example")]);
    assert_eq!(page, "https://ana.example");
    let href = first.pushed_cards.first().map(|k| k.href.clone()).expect("pushed");
    let base = first.cards.iter().find(|k| k.href == href).cloned().expect("read back");
    let values = |l: &[Typed]| l.iter().map(|t| t.value.clone()).collect::<Vec<_>>();
    assert_eq!(values(&base.card.ims), ["sip:ana@contoso.example", "ana@chat.example", "ana@talk.example"]);
    assert_eq!(values(&base.card.web_pages), ["https://ana.example", "https://blog.example"]);

    // Changed here as the engine records it: the card, and how the server had it.
    let changed = |edit: &dyn Fn(&mut Card)| {
        let mut pim = Pim::default();
        pim.card_bases.insert(base.href.clone(), CardBase { book: base.book.clone(), card: base.card.clone() });
        let mut card = base.card.clone();
        edit(&mut card);
        pim.cards.push(StoredCard { card, dirty: true, ..base.clone() });
        pim
    };
    let second = crate::ews_pim::sync(&c, &changed(&|c| drop(c.ims.remove(0))), 1_792_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let (ims, page) = ims_there();
    assert_eq!(ims, [pair("ImAddress1", "ana@chat.example"), pair("ImAddress2", "ana@talk.example")]);
    assert_eq!(page, "https://ana.example");
    let update = server.data.lock().unwrap().updates.last().cloned().unwrap_or_default();
    assert!(update.contains("FieldIndex=\"ImAddress3\"") && update.contains("DeleteItemField"), "{update}");
    for untouched in ["BusinessHomePage", "GivenName", "Surname", "DisplayName", "Nickname"] {
        assert!(!update.contains(untouched), "{untouched}: {update}");
    }
    let third = crate::ews_pim::sync(&c, &changed(&|c| c.web_pages[0].value = "https://lima.example".into()), 1_792_000_200).unwrap();
    assert!(third.errors.is_empty(), "{:?}", third.errors);
    assert_eq!(ims_there().1, "https://lima.example");
    let update = server.data.lock().unwrap().updates.last().cloned().unwrap_or_default();
    assert!(update.contains("BusinessHomePage") && !update.contains("ImAddress") && !update.contains("0x3A50"), "{update}");
}

/// The fake refuses a new contact as Exchange does: a field out of the schema's order, an IM
/// address under a key the schema hasn't, or one key twice.
#[test]
fn a_contact_out_of_the_schemas_order_is_refused() {
    let order = |xml: &str| crate::fakes::fake_ews::route::in_schema_order(&parse(xml).kids[0]);
    let ims = |entries: &str| {
        format!("<t:Contact><t:DisplayName>A</t:DisplayName><t:ImAddresses>{entries}</t:ImAddresses><t:Surname>A</t:Surname></t:Contact>")
    };
    assert!(order(&ims(r#"<t:Entry Key="ImAddress1">a@x.example</t:Entry><t:Entry Key="ImAddress3">b@x.example</t:Entry>"#)));
    assert!(!order(&ims(r#"<t:Entry Key="ImAddress4">a@x.example</t:Entry>"#)));
    assert!(!order(&ims(r#"<t:Entry Key="ImAddress1">a@x.example</t:Entry><t:Entry Key="ImAddress1">b@x.example</t:Entry>"#)));
    assert!(!order("<t:Contact><t:ImAddresses/><t:Department>Story</t:Department></t:Contact>"));
    assert!(!order("<t:Contact><t:Surname>A</t:Surname><t:BusinessHomePage>https://a.example</t:BusinessHomePage></t:Contact>"));
}
