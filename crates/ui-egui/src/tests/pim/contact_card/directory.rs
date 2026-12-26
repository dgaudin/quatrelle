// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the organisation's address book in its window and a colleague's card. What's asked
//! is read from the session's jobs; no server is there.

use quatrelle_engine::model::addr::directory::{Colleague, ColleagueCard, DirectoryAsk, DirectoryNo, DirectorySaid, PAGE, PhoneKind};
use quatrelle_engine::model::{Addressee, AddresseeKind, EmailAddress, Event as MailEvent, Job};

use super::*;
use crate::dialogs::{AddressSearch, ColleagueForm};
use crate::tests::writing::with_exchange;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

fn person(i: u32) -> Colleague {
    Colleague {
        name: format!("Person {i:05}"),
        address: format!("p{i}@contoso.example"),
        kind: AddresseeKind::Person,
        title: "Engineer".into(),
        department: "Research".into(),
        office: "B12".into(),
        phone: "+1 555 0100".into(),
        ..Default::default()
    }
}

fn who(name: &str, address: &str) -> Addressee {
    Addressee::from(EmailAddress::new(name, address))
}

/// What the app asked of address books since the last time.
fn asked(a: &mut MailApp) -> Vec<DirectoryAsk> {
    a.session.take_jobs().into_iter().filter_map(|j| if let Job::Directory { ask, .. } = j { Some(ask) } else { None }).collect()
}

fn says(a: &mut MailApp, account: &str, ask: DirectoryAsk, answer: Result<DirectorySaid, DirectoryNo>) {
    a.session.apply(MailEvent::Directory { account: account.into(), ask, answer });
}

/// Frames drawn at `size`, their jobs kept aside for [`asked`]: the last one's texts.
fn texts(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<(String, egui::Rect)> {
    let mut out = Vec::new();
    for _ in 0..3 {
        out = frame_shapes(ctx, a, vec![], size);
    }
    out.iter()
        .filter_map(
            |s| if let egui::Shape::Text(t) = s { Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))) } else { None },
        )
        .collect()
}

fn has(texts: &[(String, egui::Rect)], what: &str) -> bool {
    texts.iter().any(|(t, _)| t.contains(what))
}

fn at(texts: &[(String, egui::Rect)], what: &str) -> egui::Rect {
    texts.iter().rev().find(|(t, _)| t == what).unwrap_or_else(|| panic!("{what} isn't drawn: {texts:?}")).1
}

/// The app with its organisation's address book open; what it asks isn't sent.
fn opened(name: &str) -> (MailApp, std::path::PathBuf, String) {
    let (mut a, dir) = app(name);
    a.backend = Box::new(Held::default());
    let org = with_exchange(&mut a);
    a.session.take_jobs();
    HANDED.with_borrow_mut(Vec::clear);
    let mut f = AddressSearch::new();
    f.source = format!("directory:{org}");
    a.ui.dialog = Some(Dialog::AddressBook(Box::new(f)));
    (a, dir, org)
}

/// A backend that keeps nothing and answers nothing.
#[derive(Default)]
struct Held(Vec<Job>);

thread_local! {
    static HANDED: std::cell::RefCell<Vec<DirectoryAsk>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl crate::Backend for Held {
    fn submit(&mut self, job: Job) {
        if let Job::Directory { ask, .. } = &job {
            HANDED.with_borrow_mut(|h| h.push(ask.clone()));
        }
        self.0.push(job);
    }

    fn poll(&mut self) -> Vec<MailEvent> {
        Vec::new()
    }
}

/// What was asked since the last time, handed to the backend or still in the session.
fn questions(a: &mut MailApp) -> Vec<DirectoryAsk> {
    let mut out = HANDED.with_borrow_mut(std::mem::take);
    out.extend(asked(a));
    out
}

fn first_page(a: &mut MailApp, org: &str, total: u32) {
    let people = (0..total.min(PAGE)).map(person).collect();
    says(a, org, DirectoryAsk::Page { offset: 0 }, Ok(DirectorySaid::Page { total, people }));
}

/// 200,000 people: the first page is asked, five columns are drawn, only the rows in sight are;
/// scrolled, the page it stops on is asked.
#[test]
fn a_long_address_book_is_listed_as_it_is_scrolled() {
    let (mut a, dir, org) = opened("directory-long");
    let ctx = egui::Context::default();
    texts(&ctx, &mut a, SIZE);
    assert_eq!(questions(&mut a), [DirectoryAsk::Page { offset: 0 }]);
    first_page(&mut a, &org, 200_000);
    let drawn = texts(&ctx, &mut a, SIZE);
    for t in ["Name", "Job title", "Department", "Office", "Phone", "Person 00000", "Engineer", "Research", "B12", "+1 555 0100"] {
        assert!(has(&drawn, t), "{t} is drawn");
    }
    let rows = drawn.iter().filter(|(t, _)| t.starts_with("Person ")).count();
    assert!((5..40).contains(&rows), "{rows} rows drawn");
    assert!(questions(&mut a).is_empty());
    // Far down the list.
    let row = at(&drawn, "Person 00002").center();
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -120_000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    };
    frame_shapes(&ctx, &mut a, vec![Event::PointerMoved(row)], SIZE);
    frame_shapes(&ctx, &mut a, vec![wheel], SIZE);
    for _ in 0..80 {
        frame_shapes(&ctx, &mut a, vec![], SIZE);
    }
    let first = questions(&mut a);
    assert!(first.len() == 1 && first[0] != DirectoryAsk::Page { offset: 0 }, "one page at a time: {first:?}");
    says(&mut a, &org, first[0].clone(), Err(DirectoryNo::Failed { why: "the server closed the connection".into() }));
    let drawn = texts(&ctx, &mut a, SIZE);
    assert!(has(&drawn, "The address book couldn't be reached"), "said over the list");
    let _ = std::fs::remove_dir_all(dir);
}

/// A narrow window drops the last columns and keeps every one inside it; in Arabic they begin
/// on the right.
#[test]
fn its_columns_follow_the_window_and_the_language() {
    let (mut a, dir, org) = opened("directory-narrow");
    let ctx = egui::Context::default();
    texts(&ctx, &mut a, SIZE);
    first_page(&mut a, &org, 3);
    let small = egui::vec2(480.0, 700.0);
    let drawn = texts(&ctx, &mut a, small);
    let columns = |d: &[(String, egui::Rect)]| (has(d, "Job title"), has(d, "+1 555 0100"));
    assert_eq!(columns(&drawn), (true, false));
    for t in ["Person 00001", "Engineer"] {
        let r = at(&drawn, t);
        assert!(r.min.x >= 0.0 && r.max.x <= small.x, "{t} at {r:?}");
    }
    // Someone picked: every button whole.
    click_at(&ctx, &mut a, at(&drawn, "Person 00001").center(), 1, small);
    let drawn = texts(&ctx, &mut a, small);
    assert!(at(&drawn, "Details").min.x > 40.0 && !has(&drawn, "Add to contacts"));
    let wide = texts(&ctx, &mut a, SIZE);
    assert_eq!(at(&wide, "Job title").min.x, at(&wide, "Engineer").min.x, "a title over its column");
    assert!(at(&wide, "Person 00001").min.x < at(&wide, "Engineer").min.x);
    a.ui.language = "ar".into();
    let arabic = texts(&ctx, &mut a, SIZE);
    a.ui.language = "en".into();
    frame(&ctx, &mut a, vec![]);
    assert!(at(&arabic, "Person 00001").min.x > at(&arabic, "Engineer").min.x, "read from the right");
    let _ = std::fs::remove_dir_all(dir);
}

/// What a server can't do is said in the window, for Exchange and Microsoft 365 alike, and what
/// was seen before stands in, with its day.
#[test]
fn what_cannot_be_had_is_said_in_the_window() {
    let (mut a, dir, org) = opened("directory-refused");
    let ctx = egui::Context::default();
    texts(&ctx, &mut a, SIZE);
    says(&mut a, &org, DirectoryAsk::Search { query: "zoe".into() }, Ok(DirectorySaid::Found { people: vec![person(7)], more: false }));
    says(&mut a, &org, DirectoryAsk::Page { offset: 0 }, Err(DirectoryNo::NotBrowsable));
    let drawn = texts(&ctx, &mut a, SIZE);
    assert!(has(&drawn, "This server doesn't list its address book") && has(&drawn, "People seen before, up to ") && has(&drawn, "Person 00007"));
    says(&mut a, &org, DirectoryAsk::Copy { known: None }, Err(DirectoryNo::NoCopy));
    a.act(crate::Action::Run("directory.download", json!({"account": org})));
    assert!(has(&texts(&ctx, &mut a, SIZE), "Taking a copy…"));
    says(&mut a, &org, DirectoryAsk::Copy { known: None }, Err(DirectoryNo::NoCopy));
    assert!(has(&texts(&ctx, &mut a, SIZE), "This server offers no copy of its address book."));
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == org) {
        x.config.graph = Some(Default::default());
    }
    questions(&mut a);
    let drawn = texts(&ctx, &mut a, SIZE);
    assert!(has(&drawn, "What you allowed Quatrelle in Microsoft 365") && !has(&drawn, "Keep a copy on this computer"));
    assert!(questions(&mut a).is_empty(), "nothing asked");
    let _ = std::fs::remove_dir_all(dir);
}

/// Double-clicked, someone's card is asked for and drawn; their manager's and a report's open
/// from it, two who manage each other as often as they're clicked; Back goes back, and Close to
/// the address book as it was.
#[test]
fn a_colleagues_card_opens_their_manager_and_reports() {
    let (mut a, dir, org) = opened("directory-card");
    let ctx = egui::Context::default();
    texts(&ctx, &mut a, SIZE);
    first_page(&mut a, &org, 3);
    questions(&mut a);
    let drawn = texts(&ctx, &mut a, SIZE);
    click_at(&ctx, &mut a, at(&drawn, "Person 00001").center(), 2, SIZE);
    texts(&ctx, &mut a, SIZE);
    assert!(matches!(a.ui.dialog, Some(Dialog::Colleague(_))));
    let one = DirectoryAsk::Card { address: "p1@contoso.example".into() };
    assert_eq!(questions(&mut a), std::slice::from_ref(&one), "asked when it's opened");
    let card = |i: u32, manager: u32| ColleagueCard {
        who: person(i),
        phones: vec![(PhoneKind::Fax, "+1 555 0199".into())],
        notes: "Desk by the window".into(),
        manager: Some(who(&format!("Person {manager:05}"), &format!("p{manager}@contoso.example"))),
        reports: vec![who(&format!("Person {manager:05}"), &format!("p{manager}@contoso.example")), who("No address", "")],
        ..Default::default()
    };
    says(&mut a, &org, one, Ok(DirectorySaid::Card { card: Some(Box::new(card(1, 2))) }));
    let drawn = texts(&ctx, &mut a, SIZE);
    for t in ["Person 00001", "Engineer · Research", "+1 555 0199", "Fax", "Manager", "People they manage (2)", "Desk by the window", "No address"] {
        assert!(has(&drawn, t), "{t} is drawn");
    }
    // The manager, whose manager is the first one.
    click_at(&ctx, &mut a, at(&drawn, "Person 00002").center(), 1, SIZE);
    texts(&ctx, &mut a, SIZE);
    let two = DirectoryAsk::Card { address: "p2@contoso.example".into() };
    assert_eq!(questions(&mut a), std::slice::from_ref(&two));
    says(&mut a, &org, two, Ok(DirectorySaid::Card { card: Some(Box::new(card(2, 1))) }));
    let drawn = texts(&ctx, &mut a, SIZE);
    click_at(&ctx, &mut a, at(&drawn, "Person 00001").center(), 1, SIZE);
    let drawn = texts(&ctx, &mut a, SIZE);
    assert!(questions(&mut a).is_empty(), "known already");
    click_at(&ctx, &mut a, at(&drawn, "Back").center(), 1, SIZE);
    let drawn = texts(&ctx, &mut a, SIZE);
    let Some(Dialog::Colleague(f)) = a.ui.dialog.as_ref() else { panic!("the card") };
    assert_eq!(f.who.email, "p2@contoso.example");
    click_at(&ctx, &mut a, at(&drawn, "Close").center(), 1, SIZE);
    texts(&ctx, &mut a, SIZE);
    assert!(matches!(a.ui.dialog, Some(Dialog::AddressBook(_))), "back to the list");
    let _ = std::fs::remove_dir_all(dir);
}

/// The card of someone from outside has no button for the organisation's details; a colleague's
/// has it, and nothing is asked before it's clicked.
#[test]
fn only_a_colleagues_card_offers_the_organisations_details() {
    let (mut a, dir, _) = opened("directory-button");
    a.ui.dialog = None;
    questions(&mut a);
    let ctx = egui::Context::default();
    let mut offered = |address: &str| {
        let made = a.session.run("contact.create", &json!({"name": "Ana Exemple", "emails": [{"value": address, "kind": "work"}]})).unwrap();
        a.session.module = quatrelle_engine::Module::People;
        a.ui.person = made["uid"].as_str().map(str::to_string);
        let drawn = texts(&ctx, &mut a, SIZE);
        assert!(has(&drawn, "Ana Exemple"));
        (has(&drawn, "Organisation details"), questions(&mut a), drawn)
    };
    let (shown, asks, _) = offered("ana@elsewhere.example");
    assert!(!shown && asks.is_empty());
    let (shown, asks, drawn) = offered("ana@contoso.example");
    assert!(shown && asks.is_empty(), "offered, and nothing asked: {asks:?}");
    click_at(&ctx, &mut a, at(&drawn, "Organisation details").center(), 1, SIZE);
    texts(&ctx, &mut a, SIZE);
    assert_eq!(questions(&mut a), [DirectoryAsk::Card { address: "ana@contoso.example".into() }]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A row says who it is to a screen reader, with their job; a name that would turn the line
/// round, or be long, stays in its column.
#[test]
fn a_row_is_named_and_stays_in_its_column() {
    let (mut a, dir, org) = opened("directory-named");
    let ctx = egui::Context::default();
    texts(&ctx, &mut a, SIZE);
    let long = Colleague { name: "M".repeat(200), ..person(1) };
    says(&mut a, &org, DirectoryAsk::Page { offset: 0 }, Ok(DirectorySaid::Page { total: 2, people: vec![person(0), long] }));
    let drawn = texts(&ctx, &mut a, SIZE);
    let (name, title) = (at(&drawn, &"M".repeat(200)), at(&drawn, "Job title"));
    assert!(name.max.x <= title.min.x + 1.0, "{name:?} runs into {title:?}");
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    assert!(nodes.iter().any(|(_, n)| n.label() == Some("Person 00000, Engineer, Research, B12, +1 555 0100")), "a row's name");
    let _ = std::fs::remove_dir_all(dir);
}

/// The names of the rows a screen reader is told are picked.
fn picked(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let on = |n: &egui::accesskit::Node| n.toggled() == Some(egui::accesskit::Toggled::True);
    nodes.iter().filter(|(_, n)| on(n)).filter_map(|(_, n)| n.label()).filter(|l| l.starts_with("Person")).map(str::to_string).collect()
}

/// The one picked is a person, not a row: the list changed under them, they're still the one
/// shown as picked, wherever they are.
#[test]
fn the_one_picked_is_followed_in_the_list() {
    let (mut a, dir, org) = opened("directory-followed");
    let ctx = egui::Context::default();
    texts(&ctx, &mut a, SIZE);
    first_page(&mut a, &org, 5);
    let drawn = texts(&ctx, &mut a, SIZE);
    click_at(&ctx, &mut a, at(&drawn, "Person 00002").center(), 1, SIZE);
    let told = |n: &str| vec![format!("{n}, Engineer, Research, B12, +1 555 0100")];
    assert_eq!(picked(&ctx, &mut a), told("Person 00002"));
    // Two people went from the server's list.
    says(&mut a, &org, DirectoryAsk::Page { offset: 0 }, Ok(DirectorySaid::Page { total: 3, people: (2..5).map(person).collect() }));
    assert_eq!(picked(&ctx, &mut a), told("Person 00002"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The address book has someone else's address where one was asked for (another of theirs, or
/// not): the card says so, and a message goes to the address it shows.
#[test]
fn a_card_at_another_address_says_so() {
    let (mut a, dir, org) = opened("directory-other-address");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    a.act(crate::Action::Run("directory.card", json!({"account": org, "address": "old@contoso.example"})));
    a.ui.dialog = Some(Dialog::Colleague(Box::new(ColleagueForm::new(&org, EmailAddress::new("Old", "old@contoso.example")))));
    let ask = DirectoryAsk::Card { address: "old@contoso.example".into() };
    let card = |i| Ok(DirectorySaid::Card { card: Some(Box::new(ColleagueCard { who: person(i), ..Default::default() })) });
    says(&mut a, &org, ask.clone(), card(1));
    let drawn = texts(&ctx, &mut a, SIZE);
    assert!(has(&drawn, "For old@contoso.example, the address book gives this person, whose address is another."));
    assert!(has(&drawn, "p1@contoso.example"));
    click_at(&ctx, &mut a, at(&drawn, "New message").center(), 1, SIZE);
    let to: Vec<String> = a.session.all_composes().map(|c| c.to.clone()).collect();
    assert!(to.len() == 1 && to[0].contains("p1@contoso.example") && !to[0].contains("old@"), "{to:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A copy the server offers no more is said to be old, with its day, and can still be removed.
#[test]
fn a_copy_no_longer_offered_is_said_to_be_old() {
    use quatrelle_engine::model::addr::directory::book::BookFile;
    let (mut a, dir, org) = opened("directory-old-copy");
    let ctx = egui::Context::default();
    let mut file = BookFile::new(1, NOW - 86_400);
    assert!(file.push(&person(1)));
    a.act(crate::Action::Run("directory.download", json!({"account": org})));
    says(&mut a, &org, DirectoryAsk::Copy { known: None }, Ok(DirectorySaid::Book { book: file.into(), fresh: true }));
    assert!(!has(&texts(&ctx, &mut a, SIZE), "no longer offers"));
    a.act(crate::Action::Run("directory.download", json!({"account": org})));
    says(&mut a, &org, DirectoryAsk::Copy { known: Some(1) }, Err(DirectoryNo::NoCopy));
    let drawn = texts(&ctx, &mut a, SIZE);
    assert!(has(&drawn, "The server no longer offers a copy: this one, of ") && has(&drawn, "Remove the copy") && has(&drawn, "Person 00001"));
    assert!(!has(&drawn, "The people you see are kept instead"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The window and a card, drawn in light and dark for the tour and the pseudo-language's.
pub(crate) fn tour(ctx: &egui::Context, a: &mut MailApp) {
    let org = with_exchange(a);
    a.session.take_jobs();
    let mut f = AddressSearch::new();
    f.source = format!("directory:{org}");
    a.ui.dialog = Some(Dialog::AddressBook(Box::new(f)));
    texts(ctx, a, SIZE);
    first_page(a, &org, 3);
    texts(ctx, a, SIZE);
    says(a, &org, DirectoryAsk::Page { offset: 0 }, Err(DirectoryNo::NotBrowsable));
    texts(ctx, a, SIZE);
    a.act(crate::Action::Run("directory.card", json!({"account": org, "address": "p1@contoso.example"})));
    a.ui.dialog = Some(Dialog::Colleague(Box::new(ColleagueForm::new(&org, EmailAddress::new("Person", "p1@contoso.example")))));
    texts(ctx, a, SIZE);
    let ask = DirectoryAsk::Card { address: "p1@contoso.example".into() };
    let phones = [PhoneKind::Work, PhoneKind::Mobile, PhoneKind::Home, PhoneKind::Fax, PhoneKind::Pager, PhoneKind::Assistant, PhoneKind::Other];
    let card = ColleagueCard {
        who: person(1),
        phones: phones.into_iter().map(|k| (k, "+1 555 0100".to_string())).collect(),
        manager: Some(who("Person 00002", "p2@contoso.example")),
        reports: vec![who("Person 00000", "p0@contoso.example")],
        more_reports: true,
        assistant: "Person 00000".into(),
        notes: "Desk".into(),
        ..Default::default()
    };
    says(a, &org, ask.clone(), Ok(DirectorySaid::Card { card: Some(Box::new(card)) }));
    texts(ctx, a, SIZE);
    says(a, &org, ask, Ok(DirectorySaid::Card { card: None }));
    texts(ctx, a, SIZE);
    a.ui.dialog = None;
    a.session.accounts.retain(|x| x.config.id != org);
    a.session.take_jobs();
}

/// The window and a card, saved for someone to look at (`QUATRELLE_DIRECTORY=folder`): light and
/// dark, right to left, narrow.
#[test]
#[ignore = "writes pictures to look at"]
fn save_the_address_book_to_look_at() {
    use crate::tests::pictures::raster::Screen;
    let Some(folder) = std::env::var_os("QUATRELLE_DIRECTORY").map(std::path::PathBuf::from) else { return };
    let shots = [
        ("en", false, 1280.0, "list"),
        ("fr", true, 1280.0, "list"),
        ("ar", false, 1000.0, "list"),
        ("fr", false, 460.0, "list"),
        ("fr", false, 1280.0, "refused"),
        ("fr", false, 1280.0, "card"),
        ("ar", true, 460.0, "card"),
        ("fr", false, 1280.0, "contact"),
    ];
    let names = ["Ana Exemple", "Bo Lindqvist", "Chloé Martin", "Zoé Park"];
    for (language, dark, width, what) in shots {
        let (mut a, dir, org) = opened("directory-look");
        (a.ui.language, a.ui.dark) = (language.into(), Some(dark));
        let ctx = egui::Context::default();
        let size = egui::vec2(width, 800.0);
        let mut screen = Screen::new(size, 1.0);
        screen.frame(&ctx, |ui| a.ui(ui));
        screen.frame(&ctx, |ui| a.ui(ui));
        let people: Vec<Colleague> = (0..PAGE).map(|i| Colleague { name: format!("{} {i}", names[i as usize % names.len()]), ..person(i) }).collect();
        says(&mut a, &org, DirectoryAsk::Page { offset: 0 }, Ok(DirectorySaid::Page { total: 12_345, people: people.clone() }));
        let ask = DirectoryAsk::Card { address: "p1@contoso.example".into() };
        match what {
            "refused" => says(&mut a, &org, DirectoryAsk::Page { offset: 0 }, Err(DirectoryNo::NotBrowsable)),
            "card" => {
                a.act(crate::Action::Run("directory.card", json!({"account": org, "address": "p1@contoso.example"})));
                let card = ColleagueCard {
                    who: people[1].clone(),
                    phones: vec![(PhoneKind::Work, "+1 555 0100".into()), (PhoneKind::Mobile, "+1 555 0101".into())],
                    postal: "1 Quay Street, Springfield".into(),
                    manager: Some(who("Chloé Martin", "p2@contoso.example")),
                    reports: (3..9).map(|i| who(names[i % names.len()], &format!("p{i}@contoso.example"))).collect(),
                    ..Default::default()
                };
                says(&mut a, &org, ask, Ok(DirectorySaid::Card { card: Some(Box::new(card)) }));
                a.ui.dialog = Some(Dialog::Colleague(Box::new(ColleagueForm::new(&org, people[1].who().email()))));
            }
            "contact" => {
                let params = json!({"name": "Ana Exemple", "emails": [{"value": "p0@contoso.example", "kind": "work"}]});
                let made = a.session.run("contact.create", &params).unwrap();
                a.run("view.module", json!({"name": "people"}));
                a.ui.person = made["uid"].as_str().map(str::to_string);
                a.ui.dialog = None;
            }
            _ => {
                if let Some(Dialog::AddressBook(f)) = a.ui.dialog.as_mut() {
                    f.listing.picked = Some(people[2].who().email());
                }
            }
        }
        for _ in 0..30 {
            screen.frame(&ctx, |ui| a.ui(ui));
        }
        let out = screen.frame(&ctx, |ui| a.ui(ui));
        let picture = screen.pixels(&ctx, out, egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        picture.save_with_format(folder.join(format!("{language}-{what}-{width}.png")), image::ImageFormat::Png).unwrap();
        a.ui.language = "en".into();
        frame(&egui::Context::default(), &mut a, vec![]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
