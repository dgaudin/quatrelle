// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a contact's card.

use super::*;

mod contacts_csv;
mod contacts_into;
pub(crate) mod directory;
mod groups;
mod same_uid;

/// The Email button on a card named the Outlook way, "Last, First", starts a message to that one
/// person, whatever the name holds: put in bare, a `;`, or a comma the reading doesn't join
/// ("Park, Ann, Jr."), parted it into several recipients, the first not an address.
#[test]
fn email_on_a_card_named_last_first_writes_to_that_person() {
    use quatrelle_engine::model::addr::parse_list;
    let (mut a, dir) = app("email-last-first");
    for name in ["Park, Ann", "Park, Ann, Jr.", "Lee; Jo"] {
        for act in crate::panes::people::card::write_to(name, "ann@studio.example") {
            a.act(act);
        }
        let to = a.session.compose.as_ref().map(|c| c.to.clone()).unwrap_or_default();
        let people = parse_list(&to).unwrap_or_default();
        assert_eq!(people.len(), 1, "{name}: {to}");
        assert_eq!((people[0].name.as_str(), people[0].email.as_str()), (name, "ann@studio.example"));
        a.run("compose.discard", json!({}));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A contact with more postal addresses than the form has places for (two at home), and a number
/// and an address of kinds it has no place for (a pager, a postal address), saved from the form
/// as it opened keeps them all, each with its kind. The second home address was dropped, and the
/// pager number and the postal address, put in the form's Other places, lost their kinds.
#[test]
fn a_contact_saved_from_the_form_keeps_its_extra_addresses_and_kinds() {
    let (mut a, dir) = app("contact-extras");
    let address = |kind: &str, city: &str| json!({"kind": kind, "street": "1 Quay", "city": city});
    let made = a.session.run(
        "contact.create",
        &json!({
            "name": "Ana Exemple",
            "phones": [{"value": "+1 555 0100", "kind": "pager"}, {"value": "+1 555 0101", "kind": "home"}],
            "addresses": [address("home", "Gent"), address("home", "Brugge"), address("postal", "Antwerpen")],
        }),
    );
    let uid = made.unwrap()["uid"].as_str().unwrap().to_string();
    let before = a.session.find_person(&uid).unwrap().card.clone();
    let form = crate::pim_dialogs::ContactForm::edit(&before.uid, &before);
    a.act(crate::Action::Submit("contact.update", form.params()));
    let after = a.session.find_person(&uid).unwrap().card.clone();
    let kinds = |c: &quatrelle_engine::model::vcard::Card| {
        let mut phones: Vec<(String, String)> = c.phones.iter().map(|p| (p.kind.clone(), p.value.clone())).collect();
        let mut places: Vec<(String, String)> = c.addresses.iter().map(|x| (x.kind.clone(), x.city.clone())).collect();
        phones.sort();
        places.sort();
        (phones, places)
    };
    assert_eq!(kinds(&after), kinds(&before));
    assert_eq!(after.addresses.len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

/// The kind kept for the Other places (a pager, a postal address) is the one of the value that
/// was there: a number typed in the box once the old one is gone, or an address put in its
/// place, takes the box's own kind rather than the pager's.
#[test]
fn a_number_typed_in_the_other_box_takes_that_boxs_kind() {
    let (mut a, dir) = app("contact-other-box");
    let made = a.session.run(
        "contact.create",
        &json!({
            "name": "Ana Exemple",
            "phones": [{"value": "+1 555 0100", "kind": "pager"}],
            "addresses": [{"kind": "postal", "street": "1 Quay", "city": "Antwerpen", "postcode": "2000"}],
        }),
    );
    let uid = made.unwrap()["uid"].as_str().unwrap().to_string();
    let card = a.session.find_person(&uid).unwrap().card.clone();
    let opened = crate::pim_dialogs::ContactForm::edit(&card.uid, &card);
    assert_eq!(opened.phones[4], "+1 555 0100", "the pager number is in the Other box");
    let kinds = |f: &crate::pim_dialogs::ContactForm| {
        let p = f.params();
        let phone = p["phones"][0]["kind"].as_str().unwrap_or("?").to_string();
        let place = p["addresses"][0]["kind"].as_str().unwrap_or("?").to_string();
        (phone, place)
    };
    // As it opened: both keep their kinds.
    assert_eq!(kinds(&opened), ("pager".to_string(), "postal".to_string()));
    // The pager number erased and another typed: the box's kind, which is none.
    let mut changed = opened.clone();
    changed.phones[4] = "+1 555 0123".into();
    changed.addresses[2] = quatrelle_engine::model::vcard::PostalAddress { street: "9 Mill".into(), city: "Leuven".into(), ..Default::default() };
    assert_eq!(kinds(&changed), (String::new(), String::new()));
    a.act(crate::Action::Submit("contact.update", changed.params()));
    let saved = a.session.find_person(&uid).unwrap().card.clone();
    assert_eq!((saved.phones[0].value.as_str(), saved.phones[0].kind.as_str()), ("+1 555 0123", ""));
    assert_eq!(saved.addresses[0].kind, "");
    let _ = std::fs::remove_dir_all(dir);
}

/// The business-card grid shows the business phone, as Outlook's Business Card view does: the
/// work number, not the first number of the card when that is a home one.
#[test]
fn the_business_card_grid_shows_the_business_phone() {
    let (mut a, dir) = app("cards-phone");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "people"}));
    a.session
        .run(
            "contact.create",
            &json!({
                "name": "Ada Byron",
                "emails": [{"value": "ada@x.example", "kind": "work"}],
                "phones": [{"value": "+1 555 0001", "kind": "home"}, {"value": "+1 555 0100", "kind": "work"}],
            }),
        )
        .unwrap();
    a.session.prefs.people_view = crate::people::PeopleView::Cards;
    let size = egui::vec2(1280.0, 800.0);
    let _ = frame_shapes(&ctx, &mut a, vec![], size);
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let phone = text_at(&shapes, "+1 555 0100").expect("the business phone is on the card");
    assert!(text_at(&shapes, "+1 555 0001").is_none(), "the home number, first in the card, is not the one shown");
    let name = text_at(&shapes, "Ada Byron").expect("the card's name");
    assert!(phone.y > name.y, "the phone line is under the name ({name:?} vs {phone:?})");
    assert!((phone.x - name.x).abs() < 1.0, "same text column, right of the photo band ({name:?} vs {phone:?})");
    let _ = std::fs::remove_dir_all(dir);
}

/// Without a business number (work, voice or the preferred one), the card's phone line stays
/// empty, as Outlook's does: no fallback to the first number, even a home or fax one.
#[test]
fn a_card_without_a_business_number_shows_no_phone_line() {
    let (mut a, dir) = app("cards-no-phone");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "people"}));
    a.session
        .run(
            "contact.create",
            &json!({
                "name": "Grace Hopper",
                "emails": [{"value": "grace@x.example", "kind": "work"}],
                "phones": [{"value": "+1 555 0007", "kind": "home"}, {"value": "+1 555 0008", "kind": "fax"}],
            }),
        )
        .unwrap();
    a.session.prefs.people_view = crate::people::PeopleView::Cards;
    let size = egui::vec2(1280.0, 800.0);
    let _ = frame_shapes(&ctx, &mut a, vec![], size);
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    assert!(text_at(&shapes, "Grace Hopper").is_some(), "the card is drawn");
    assert!(text_at(&shapes, "+1 555 0007").is_none(), "the home number isn't shown as the business one");
    assert!(text_at(&shapes, "+1 555 0008").is_none(), "nor the fax one");
    let _ = std::fs::remove_dir_all(dir);
}

/// A contact group kept on an Exchange server: its card lists its members, asked of the server
/// once (as a message going to it asks for them), and its Email writes to the group itself, which
/// the message expands into them as it goes.
#[test]
fn a_contact_groups_card_lists_its_members_and_writes_to_it() {
    use quatrelle_engine::model::pim::{BookInfo, StoredCard};
    use quatrelle_engine::model::vcard::Card;
    use quatrelle_engine::model::{Addressee, AddresseeKind};
    let (mut a, dir) = app("group-card");
    let ctx = egui::Context::default();
    a.session.accounts[0].config.ews = Some("https://mail.contoso.example/EWS/Exchange.asmx".into());
    let account = a.session.accounts[0].config.id.clone();
    let p = a.session.pim_mut(&account);
    p.books.push(BookInfo { id: "ews:contacts".into(), name: "Contacts".into(), ..Default::default() });
    let team = Card { uid: "G1".into(), name: "Team".into(), extra: vec!["KIND:group".into()], ..Default::default() };
    p.cards.push(StoredCard { book: "ews:contacts".into(), href: "contact:G1".into(), etag: "k".into(), card: team, dirty: false });
    a.run("view.module", json!({"name": "people"}));
    a.session.prefs.people_view = crate::people::PeopleView::People;
    a.ui.person = Some("G1".into());
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let who = Addressee { item_id: "G1".into(), ..Addressee::new("Team", "", AddresseeKind::ContactGroup) };
    assert!(matches!(a.session.expansion_now(&account, &who), Some(quatrelle_engine::Fetched::Loading)), "its members asked");
    let members = vec![
        Addressee::new("Ann Lee", "ann@contoso.example", AddresseeKind::Person),
        Addressee::new("Bo Chen", "bo@contoso.example", AddresseeKind::Person),
    ];
    a.session.apply(MailEvent::ListExpanded {
        account: account.clone(),
        address: String::new(),
        item_id: Some("G1".into()),
        members,
        more: false,
        total: 2,
        error: None,
    });
    assert!(settled_text_at(&ctx, &mut a, "Members: 2", egui::vec2(1280.0, 800.0)).is_some(), "its members, counted");
    assert!(
        settled_text_at(&ctx, &mut a, "Ann Lee", egui::vec2(1280.0, 800.0)).is_some()
            && settled_text_at(&ctx, &mut a, "bo@contoso.example", egui::vec2(1280.0, 800.0)).is_some()
    );
    let email = settled_text_at(&ctx, &mut a, "Email", egui::vec2(1280.0, 800.0)).expect("its Email");
    click_at(&ctx, &mut a, email, 1, egui::vec2(1280.0, 800.0));
    let to = a.session.compose.as_ref().map(|c| c.to.clone()).unwrap_or_default();
    assert!(to.starts_with("Team <group:G1>"), "written to as itself: {to}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A 3.0 card with a name's parts, web pages of their kinds (one the form has no name for) and
/// IM addresses (upstream #324), saved from the form as it opened, is written as it was, line
/// for line; a page's kind chosen changes that page's line only.
#[test]
fn a_full_card_through_the_form_is_saved_unchanged() {
    use quatrelle_engine::model::vcard;
    let (mut a, dir) = app("contact-full-form");
    let uid = a.session.run("contact.create", &json!({"name": "Zoë"})).unwrap()["uid"].as_str().unwrap().to_string();
    let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Dr. Zoë Marie Park-Lee PhD\r\nN:Park-Lee;Zoë;Marie,Anne;Dr.;PhD\r\nNICKNAME:Zo\r\n\
                ORG:Studio Lantern;Story\r\nTITLE:Director\r\nROLE:Producer\r\nitem1.URL;TYPE=WORK:https://studio.example\r\n\
                URL;TYPE=x-blog:https://zoe.example\r\nIMPP;TYPE=home:xmpp:zoe@chat.example\r\nIMPP:sip:zoe@voip.example\r\n\
                X-ANNIVERSARY:2010-06-05\r\nEMAIL;TYPE=INTERNET:zoe@studio.example\r\nEND:VCARD\r\n";
    let mut card = vcard::parse(text).remove(0);
    card.uid.clone_from(&uid);
    a.session.update_card(&uid, |c| *c = card).unwrap();
    let before = a.session.find_person(&uid).unwrap().card.clone();
    let form = crate::pim_dialogs::ContactForm::edit(&before.uid, &before);
    let parts = [&form.prefix, &form.given, &form.middle, &form.family, &form.suffix].map(|x| x.as_str());
    assert_eq!(parts, ["Dr.", "Zoë", "Marie,Anne", "Park-Lee", "PhD"]);
    assert_eq!(form.ims, ["zoe@chat.example", "sip:zoe@voip.example"]);
    a.act(crate::Action::Submit("contact.update", form.params()));
    let after = a.session.find_person(&uid).unwrap().card.clone();
    assert_eq!(vcard::write(&after), vcard::write(&before));
    let mut kind = crate::pim_dialogs::ContactForm::edit(&after.uid, &after);
    kind.pages[1].kind = "home".into();
    a.act(crate::Action::Submit("contact.update", kind.params()));
    let changed = vcard::write(&a.session.find_person(&uid).unwrap().card);
    let lines = |t: &str| t.split("\r\n").map(str::to_string).collect::<Vec<_>>();
    let new: Vec<String> = lines(&changed).into_iter().filter(|l| !lines(&vcard::write(&after)).contains(l)).collect();
    assert_eq!(new, ["URL;TYPE=home:https://zoe.example"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The full name and its parts follow each other as Outlook's Full Name does: a name typed fills
/// in the first and last names while they were none or those of the name before ("Ann Lee", or
/// "Lee, Ann"); parts typed make the full name while it's empty or what they made, and leave one
/// typed by hand.
#[test]
fn the_full_name_and_its_parts_follow_each_other() {
    let mut f = crate::pim_dialogs::ContactForm { name: "Lee, Ann".into(), ..Default::default() };
    f.name_typed("");
    f.follow_parts();
    assert_eq!((f.given.as_str(), f.family.as_str(), f.name.as_str()), ("Ann", "Lee", "Lee, Ann"));
    let was = f.name.clone();
    f.name = "Ann Park".into();
    f.name_typed(&was);
    assert_eq!((f.given.as_str(), f.family.as_str()), ("Ann", "Park"));
    let mut g = crate::pim_dialogs::ContactForm { given: "Ann".into(), ..Default::default() };
    g.follow_parts();
    assert_eq!(g.name, "Ann");
    (g.family, g.prefix) = ("Lee".into(), "Dr.".into());
    g.follow_parts();
    assert_eq!(g.name, "Dr. Ann Lee");
    g.name = "Annie".into();
    g.middle = "May".into();
    g.follow_parts();
    assert_eq!(g.name, "Annie", "a name typed by hand stays");
    // With a middle name, a name typed leaves the parts as they are.
    let was = g.name.clone();
    g.name = "Annie Lee-Park".into();
    g.name_typed(&was);
    assert_eq!(g.family, "Lee");
    let p = g.params();
    assert_eq!((p["middle"].as_str(), p["prefix"].as_str(), p["family"].as_str()), (Some("May"), Some("Dr."), Some("Lee")));
    // A new contact from someone in a message: the name's first and last names.
    let from = crate::pim_dialogs::ContactForm::from_address(&quatrelle_engine::model::EmailAddress {
        name: "Mira Chen".into(),
        email: "mira@colour.example".into(),
    });
    assert_eq!((from.given.as_str(), from.family.as_str()), ("Mira", "Chen"));
}

/// The form draws the name's parts once Full name is pressed, a row for each web page with its
/// kind and each IM address, and an Add link under each list; with nothing in them, one empty
/// row of each.
#[test]
fn the_contact_form_draws_the_names_parts_web_pages_and_ims() {
    let (mut a, dir) = app("contact-form-rows");
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 2000.0);
    let shown = |a: &mut MailApp, form: crate::pim_dialogs::ContactForm| {
        a.ui.dialog = Some(Dialog::Contact(Box::new(form)));
        // (A dialog fades in: drawn once it has.)
        for _ in 0..8 {
            let _ = frame_shapes(&ctx, a, vec![], size);
        }
        let shapes = frame_shapes(&ctx, a, vec![], size);
        let has = |s: &str| text_at(&shapes, s).is_some();
        let count = |s: &str| shapes.iter().filter(|x| matches!(x, egui::Shape::Text(t) if t.galley.text() == s)).count();
        (has("Middle name"), count("Web page"), count("IM address"), has("+ Add web page"), has("+ Add IM address"))
    };
    let empty = crate::pim_dialogs::ContactForm::default();
    assert_eq!(shown(&mut a, empty), (false, 1, 1, false, false), "one empty row of each, no link while it's empty");
    let typed = |value: &str, kind: &str| quatrelle_engine::model::vcard::Typed { value: value.into(), kind: kind.into() };
    let full = crate::pim_dialogs::ContactForm {
        name: "Ann Lee".into(),
        parts_shown: true,
        pages: vec![typed("https://a.example", "work"), typed("https://b.example", "x-blog")],
        ims: vec!["ann@chat.example".into()],
        ..Default::default()
    };
    assert_eq!(shown(&mut a, full), (true, 2, 1, true, true));
    let _ = std::fs::remove_dir_all(dir);
}
