// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a mail merge as it's written, looked at, agreed to and followed on its way.

use quatrelle_engine::model::vcard::{Card, Typed};

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1400.0, 900.0);

fn texts(shapes: &[egui::Shape]) -> Vec<String> {
    shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect()
}

fn settled(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let mut shapes = Vec::new();
    for _ in 0..6 {
        shapes = frame_shapes(ctx, a, vec![], SIZE);
    }
    texts(&shapes)
}

fn has(drawn: &[String], what: &str) -> bool {
    drawn.iter().any(|t| t.contains(what))
}

fn click(ctx: &egui::Context, a: &mut MailApp, what: &str) {
    let at = settled_text_at(ctx, a, what, SIZE).unwrap_or_else(|| panic!("no `{what}` drawn"));
    click_at(ctx, a, at, 1, SIZE);
}

fn contact(a: &mut MailApp, given: &str, family: &str, email: &str) -> String {
    let card = Card {
        name: format!("{given} {family}"),
        given: given.into(),
        family: family.into(),
        emails: vec![Typed { value: email.into(), kind: String::new() }],
        ..Default::default()
    };
    a.session.create_card(None, card).unwrap()["uid"].as_str().unwrap().to_string()
}

/// The `n` first messages of the Outbox went, as an account's worker says it.
fn went(a: &mut MailApp, n: usize) {
    let store = a.session.store.clone().unwrap();
    for (account, item) in a.session.outbox.iter().take(n).cloned().collect::<Vec<_>>() {
        store.outbox_left(&account, item.id, quatrelle_engine::store::Left::Sent).unwrap();
        a.session.apply(MailEvent::Sent { account, id: item.id });
    }
}

/// A message to three people in the main window, a mail merge from the sample mailbox.
fn merging(name: &str) -> (egui::Context, MailApp, std::path::PathBuf) {
    merging_from(name, |_| json!({}))
}

/// The same, from the account `from` gives.
fn merging_from(name: &str, from: impl Fn(&mut MailApp) -> serde_json::Value) -> (egui::Context, MailApp, std::path::PathBuf) {
    let (mut a, dir) = app(name);
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    contact(&mut a, "Claire", "Martin", "claire@studio.example");
    let account = from(&mut a);
    a.run("mail.new", account);
    let to = "claire@studio.example; bob@studio.example; ana@contoso.example";
    a.run("compose.update", json!({"to": to, "subject": "Hello", "body": "Dear «First name», see you soon"}));
    a.run("compose.merge", json!({}));
    (ctx, a, dir)
}

/// The band says how many people it writes to and what's empty; one person's message is shown in
/// place of the text, then the next; and Send says what would go, whole, before anything does.
#[test]
fn a_mail_merge_is_looked_at_then_sent() {
    let (ctx, mut a, dir) = merging("merge-window");
    let drawn = settled(&ctx, &mut a);
    assert!(has(&drawn, "a message of their own to each of the 3 people"), "{drawn:?}");
    assert!(has(&drawn, "First name: empty for 2 people"), "{drawn:?}");
    assert!(has(&drawn, "Dear «First name», see you soon"), "{drawn:?}");
    click(&ctx, &mut a, "Preview");
    let drawn = settled(&ctx, &mut a);
    assert!(has(&drawn, "1 of 3") && has(&drawn, "Dear Claire, see you soon"), "{drawn:?}");
    assert!(!has(&drawn, "Dear «First name»"), "{drawn:?}");
    // What's typed while a message is looked at changes nothing.
    frame_sized(&ctx, &mut a, vec![Event::Text("zzz".into())], SIZE);
    assert_eq!(a.session.compose.as_ref().unwrap().body, "Dear «First name», see you soon");
    a.run("compose.mergePreview", json!({"person": 1}));
    assert!(has(&settled(&ctx, &mut a), "2 of 3"));
    click(&ctx, &mut a, "Back to the text");
    assert!(has(&settled(&ctx, &mut a), "Dear «First name», see you soon"));
    a.run("compose.send", json!({}));
    let drawn = settled(&ctx, &mut a);
    for said in ["Send the mail merge?", "3, one for each person", "First name: empty for 2 people, nothing is written there", "Send 3 messages"] {
        assert!(has(&drawn, said), "{said}: {drawn:?}");
    }
    assert!(!has(&drawn, "Check before sending"));
    assert!(a.session.outbox.is_empty() && a.session.compose.is_some(), "nothing yet");
    click(&ctx, &mut a, "Send 3 messages");
    settled(&ctx, &mut a);
    assert!(a.session.compose.is_none(), "it went");
    assert!(a.ui.dialog.is_none());
    let sent = a.session.folder_state("sample", "Sent").messages.iter().filter(|m| m.subject == "Hello").count();
    assert_eq!(sent, 3);
    let _ = std::fs::remove_dir_all(dir);
}

/// Cancelled in its summary, nothing goes and the message is there.
#[test]
fn cancelled_in_its_summary_nothing_goes() {
    let (ctx, mut a, dir) = merging("merge-cancelled");
    a.run("compose.send", json!({}));
    settled(&ctx, &mut a);
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);
    settled(&ctx, &mut a);
    assert!(a.ui.dialog.is_none() && a.session.outbox.is_empty());
    assert!(a.session.compose.as_ref().is_some_and(|c| !c.sending && c.merge.is_some()));
    let _ = std::fs::remove_dir_all(dir);
}

/// A field from the menu goes where the cursor was, in the text; the cursor goes after it.
#[test]
fn a_field_goes_where_the_cursor_was() {
    let (ctx, mut a, dir) = merging("merge-field");
    settled(&ctx, &mut a);
    let c = a.session.compose.clone().unwrap();
    let id = crate::rich_edit::body_id(&c);
    ctx.memory_mut(|m| m.request_focus(id));
    crate::rich_edit::set_caret(&ctx, id, 5, 5);
    settled(&ctx, &mut a);
    click(&ctx, &mut a, "Insert a field");
    settled(&ctx, &mut a);
    click(&ctx, &mut a, "Company");
    settled(&ctx, &mut a);
    assert_eq!(a.session.compose.as_ref().unwrap().body, "Dear «Company»«First name», see you soon");
    assert_eq!(crate::rich_edit::caret(&ctx, id), Some((14, 14)));
    let _ = std::fs::remove_dir_all(dir);
}

/// What stops it is said in the band, and over the message when it's sent all the same.
#[test]
fn what_stops_it_is_said() {
    let (ctx, mut a, dir) = merging("merge-stopped");
    a.run("compose.update", json!({"cc": "boss@studio.example"}));
    assert!(has(&settled(&ctx, &mut a), "Empty Cc and Bcc: whoever is there would get every message"));
    a.run("compose.send", json!({}));
    settled(&ctx, &mut a);
    assert!(a.ui.compose_alert.as_deref().is_some_and(|m| m.contains("Cc and Bcc")) && a.ui.dialog.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// From People: the contacts picked together; else everyone shown, which is said.
#[test]
fn from_people_it_writes_to_those_picked_or_everyone_shown() {
    let (mut a, dir) = app("merge-people");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let uids = [contact(&mut a, "Claire", "Martin", "claire@studio.example"), contact(&mut a, "Eve", "Doe", "eve@studio.example")];
    a.run("view.module", json!({"name": "people"}));
    settled(&ctx, &mut a);
    let shown = crate::people::shown(&a.session, &a.ui).iter().filter(|p| !p.card.emails.is_empty() || p.card.is_group()).count();
    assert!(shown > 2);
    let run = |a: &mut MailApp| {
        for act in crate::people::picking::mail_merge(&a.session, &a.ui) {
            a.act(act);
        }
        let people = a.session.merge_now().unwrap().list.people.len();
        a.run("compose.discard", json!({}));
        people
    };
    a.session.notices.clear();
    let everyone = run(&mut a);
    assert!(everyone > 2, "{everyone}");
    assert!(a.session.notices.iter().any(|n| n.text.contains("everyone shown")), "{:?}", a.session.notices);
    a.session.notices.clear();
    let picked = uids.map(|uid| a.session.contact_ref(&uid).unwrap());
    crate::people::picking::pick_all(&mut a.ui, &picked);
    assert_eq!(run(&mut a), 2);
    assert!(!a.session.notices.iter().any(|n| n.text.contains("everyone shown")), "{:?}", a.session.notices);
    let _ = std::fs::remove_dir_all(dir);
}

/// On its way: how many went of how many, in the status bar, and what stops the rest.
#[test]
fn on_its_way_it_is_counted_and_can_be_stopped() {
    let (ctx, mut a, dir) = merging_from("merge-going", |a| json!({"account": with_exchange(a)}));
    let send = |a: &mut MailApp| {
        a.run("compose.send", json!({}));
        let Some(Dialog::Merge(m)) = a.ui.dialog.take() else { panic!("no summary") };
        a.run("compose.send", json!({"merge": m.accept}));
    };
    send(&mut a);
    went(&mut a, 1);
    let drawn = settled(&ctx, &mut a);
    assert!(has(&drawn, "Mail merge: 1 of 3 sent"), "{drawn:?}");
    click(&ctx, &mut a, "Stop what hasn't gone");
    let drawn = settled(&ctx, &mut a);
    assert!(!has(&drawn, "Stop what hasn't gone") && a.session.outbox.is_empty(), "{drawn:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// For later, its server having them until then: when they go, and the same button; then how many
/// are still to come back from there. Not going on by itself, that's said there too.
#[test]
fn for_later_it_can_be_stopped_until_its_time() {
    let (ctx, mut a, dir) = merging_from("merge-later-window", |a| json!({"account": with_exchange(a)}));
    let at = a.session.clock.now + 7200;
    a.run("compose.update", json!({"sendAfter": at}));
    a.run("compose.send", json!({}));
    let Some(Dialog::Merge(m)) = a.ui.dialog.take() else { panic!("no summary") };
    a.run("compose.send", json!({"merge": m.accept}));
    let store = a.session.store.clone().unwrap();
    for (account, item) in a.session.outbox.clone() {
        store.outbox_hand(&account, &item).unwrap();
        a.session.apply(MailEvent::ServerHolds { account, id: item.id, at });
    }
    let drawn = settled(&ctx, &mut a);
    assert!(has(&drawn, "Mail merge: 3 of 3 to go "), "{drawn:?}");
    click(&ctx, &mut a, "Stop what hasn't gone");
    let drawn = settled(&ctx, &mut a);
    assert!(has(&drawn, "Mail merge: 3 of 3 still to be taken back from the server"), "{drawn:?}");
    let merge = a.session.outbox_merges()[0].clone();
    a.session.apply(MailEvent::MailingWaits { account: merge.account, mailing: merge.id, error: "sign-in failed: no".into(), again: false });
    assert!(has(&settled(&ctx, &mut a), "not tried again by itself"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A thousand people in To: a frame stays a frame. (What the engine works out is kept; only what
/// changed is worked out again.)
#[test]
fn a_thousand_people_are_drawn_quickly() {
    let (mut a, dir) = app("merge-thousand-drawn");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    let to: String = (0..1000).map(|n| format!("Person {n} <p{n}@studio.example>; ")).collect();
    a.run("compose.update", json!({"to": to, "subject": "Hello", "body": "Dear «First name»"}));
    a.run("compose.merge", json!({}));
    settled(&ctx, &mut a);
    let c = a.session.compose.as_ref().unwrap();
    assert_eq!(quatrelle_engine::model::addr::split_entries(&c.to).len(), 1000, "nobody cut");
    let begun = std::time::Instant::now();
    for _ in 0..20 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let each = begun.elapsed() / 20;
    println!("a frame with a thousand people: {each:?}");
    assert!(each < std::time::Duration::from_millis(250), "{each:?} a frame");
    // As it's written: what it comes to is worked out again at each key.
    let begun = std::time::Instant::now();
    for n in 0..20 {
        a.run("compose.update", json!({"body": format!("Dear «First name», {n}")}));
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let each = begun.elapsed() / 20;
    println!("a key with a thousand people: {each:?}");
    assert!(each < std::time::Duration::from_millis(250), "{each:?} a key");
    let _ = std::fs::remove_dir_all(dir);
}

/// To holds more people while the message is a mail merge, and keeps them all once it isn't any
/// more; any other field, no more than it did.
#[test]
fn to_holds_everyone_a_merge_writes_to() {
    let (mut a, dir) = app("merge-many");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    a.run("mail.new", json!({}));
    a.run("compose.merge", json!({}));
    settled(&ctx, &mut a);
    let to: String = (0..700).map(|n| format!("p{n}@x.example; ")).collect();
    a.run("compose.update", json!({"to": to}));
    settled(&ctx, &mut a);
    let field = |a: &MailApp, name| quatrelle_engine::FieldId { window: a.session.compose.as_ref().unwrap().id, name };
    let held = |a: &MailApp, name| (a.ui.people.pieces(field(a, name)).len(), a.ui.people.left_out(field(a, name)));
    assert_eq!(held(&a, "to"), (700, None));
    a.run("compose.mergeOff", json!({}));
    settled(&ctx, &mut a);
    a.run("compose.update", json!({"to": format!("{to}last@x.example; "), "cc": to}));
    settled(&ctx, &mut a);
    assert_eq!(held(&a, "to"), (701, None), "nobody lost");
    assert_eq!(held(&a, "cc"), (500, Some(200)), "as any field");
    let _ = std::fs::remove_dir_all(dir);
}

/// The band, one person's message, the messages being made, the summary and what's said as they
/// go, in French, on both themes; painted when pictures are asked for (`QUATRELLE_FRAME_PNG`, a
/// folder).
#[test]
fn it_reads_in_french_on_both_themes() {
    use crate::tests::list::follow_up::{Textures, frame_with_size};
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (dark, theme) in [(false, "clair"), (true, "sombre")] {
        let (mut a, dir) = app(&format!("merge-french-{theme}"));
        a.session.prefs.new_mail_window = false;
        a.ui.language = "fr".into();
        a.ui.dark = Some(dark);
        let ctx = egui::Context::default();
        let mut tex = Textures::default();
        let mut drawn = |a: &mut MailApp, name: &str| -> Vec<String> {
            for _ in 0..8 {
                frame_with_size(&ctx, a, &mut tex, vec![], None, (1280, 940));
            }
            let png = pictures.as_ref().map(|d| d.join(format!("{name}-{theme}.png")));
            texts(&frame_with_size(&ctx, a, &mut tex, vec![], png, (1280, 940)).1)
        };
        drawn(&mut a, "depart");
        a.session.defer_merges(true);
        let people: Vec<(String, String)> = (0..42).map(|n| (format!("Prénom{n}"), format!("p{n}@studio.example"))).collect();
        contact(&mut a, "Claire", "Martin", "claire@studio.example");
        for (given, email) in people.iter().skip(4) {
            contact(&mut a, given, "Exemple", email);
        }
        let account = with_exchange(&mut a);
        a.run("mail.new", json!({ "account": account }));
        let to: String = people.iter().map(|(_, e)| format!("{e}; ")).collect();
        let body = "Bonjour **«Prénom»**,\n\nVotre rendez-vous est le 12 janvier à 14 h, au studio.\nLe dossier «Dossier» vous attend.\n\nÀ bientôt";
        a.run(
            "compose.update",
            json!({"to": format!("claire@studio.example; {to}"), "subject": "Rendez-vous pour «Nom complet»", "body": body, "marks": true}),
        );
        a.run("compose.merge", json!({}));
        let t = drawn(&mut a, "bandeau");
        for said in [
            "Publipostage : un message à chacune des 43 personnes",
            "Prénom : manque pour 4 personnes. Écrire à la place :",
            "Insérer un champ",
            "Aucun champ ne porte ce nom, il part tel quel : «Dossier»",
        ] {
            assert!(has(&t, said), "{said}: {t:?}");
        }
        a.run("compose.mergeFallback", json!({"field": "Prénom", "text": "à vous"}));
        a.run("compose.mergePreview", json!({"person": 0}));
        let t = drawn(&mut a, "apercu");
        assert!(has(&t, "1 sur 43") && has(&t, "Rendez-vous pour Claire Martin") && has(&t, "Revenir au texte"), "{t:?}");
        a.run("compose.mergePreview", json!({}));
        a.run("compose.send", json!({}));
        let t = drawn(&mut a, "resume");
        for said in [
            "Envoyer le publipostage ?",
            "43, un par personne",
            "Prénom : vide pour 4 personnes, « à vous » est écrit à la place",
            "Envoyer 43 messages",
        ] {
            assert!(has(&t, said), "{said}: {t:?}");
        }
        let Some(Dialog::Merge(m)) = a.ui.dialog.take() else { panic!("no summary") };
        a.run("compose.send", json!({"merge": m.accept}));
        // Its messages not made yet: the lane is busy.
        let work = a.session.take_merge_work().unwrap();
        assert!(has(&drawn(&mut a, "preparation"), "Préparation des messages : 0 sur 43"));
        work.run();
        a.session.tick();
        went(&mut a, 7);
        let t = drawn(&mut a, "avancement");
        assert!(has(&t, "Publipostage : 7 partis sur 43") && has(&t, "Arrêter ce qui n’est pas parti"), "{t:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
