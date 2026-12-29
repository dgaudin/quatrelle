// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: with which account other people's calendars, contacts, tasks and mailboxes are opened
//! when several can: shown, the address's own proposed, the user's choice kept, the names checked
//! with it, and only its server asked.

use super::*;
use crate::dialogs::{OpenWhat, OpenWith};

/// A second Exchange account, of another organisation.
fn another(a: &mut MailApp) -> String {
    let config = quatrelle_engine::model::AccountConfig {
        name: "Riley".into(),
        email: "riley@example.org".into(),
        username: "riley".into(),
        ews: Some("https://mail.example.org/EWS/Exchange.asmx".into()),
        ..Default::default()
    };
    a.session.add_account(config, Some("pw".into())).unwrap()
}

/// The account the open window opens with, and whether it was chosen.
fn with(a: &MailApp) -> (&str, bool) {
    match &a.ui.dialog {
        Some(Dialog::OpenSharedCalendar(f)) => (&f.with.account, f.with.chosen),
        Some(Dialog::OpenSharedMailbox { with, .. }) => (&with.account, with.chosen),
        _ => panic!("the window is open"),
    }
}

/// What of theirs `account` has open.
fn opened(a: &MailApp, what: OpenWhat, account: &str) -> Vec<String> {
    let p = a.session.pim.get(account).cloned().unwrap_or_default();
    match what {
        OpenWhat::Calendar => p.shared,
        OpenWhat::Contacts => p.shared_books,
        OpenWhat::Tasks => p.shared_tasks,
    }
}

/// Where `text` is highest in the window: its list of accounts, over the people listed below, and
/// away from the folder pane's accounts.
fn highest(ctx: &egui::Context, a: &mut MailApp, text: &str) -> Option<egui::Pos2> {
    frames(ctx, a, 20);
    let shapes = frame_shapes(ctx, a, vec![], SIZE);
    let at = shapes.iter().filter_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text() == text && t.pos.x > 300.0 => Some(t.pos + t.galley.rect.center().to_vec2()),
        _ => None,
    });
    at.min_by(|a, b| a.y.total_cmp(&b.y))
}

/// Whether the window's list of accounts shows `email`.
fn account_shown(ctx: &egui::Context, a: &mut MailApp, email: &str) -> bool {
    let label = highest(ctx, a, "Account").expect("the list of accounts");
    highest(ctx, a, email).is_some_and(|at| (at.y - label.y).abs() < 8.0)
}

/// `email` chosen in the window's list of accounts, which shows `shown`.
fn choose(ctx: &egui::Context, a: &mut MailApp, shown: &str, email: &str) {
    for text in [shown, email] {
        let at = highest(ctx, a, text).unwrap_or_else(|| panic!("{text} is drawn"));
        click_at(ctx, a, at, 1, SIZE);
    }
    frames(ctx, a, 2);
    assert!(account_shown(ctx, a, email));
}

/// A colleague of the second account's organisation: their address typed, that account is
/// proposed, and it alone has what's opened.
#[test]
fn an_address_typed_proposes_the_account_of_its_domain() {
    for what in [OpenWhat::Calendar, OpenWhat::Contacts, OpenWhat::Tasks] {
        let (mut a, dir) = app(&format!("open-with-domain-{what:?}"));
        let (first, second) = (with_exchange(&mut a), another(&mut a));
        let ctx = egui::Context::default();
        open_dialog(&ctx, &mut a, Dialog::open_shared(what));
        assert_eq!(with(&a), (first.as_str(), false), "the first until something is typed");
        assert!(account_shown(&ctx, &mut a, "riley@contoso.example"));
        type_in(&ctx, &mut a, dialog_field(0, "calendar"), "ana@example.org");
        assert_eq!(with(&a), (second.as_str(), false), "{what:?}");
        assert!(account_shown(&ctx, &mut a, "riley@example.org"));
        press(&ctx, &mut a, "Open");
        assert!(a.ui.dialog.is_none(), "{what:?}: opened");
        assert_eq!((opened(&a, what, &first), opened(&a, what, &second)), (vec![], vec!["ana@example.org".to_string()]), "{what:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Chosen by the user, the account stays whatever is typed after.
#[test]
fn an_account_chosen_isnt_changed_by_an_address() {
    let (mut a, dir) = app("open-with-chosen");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    let ctx = egui::Context::default();
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    choose(&ctx, &mut a, "riley@contoso.example", "riley@example.org");
    assert_eq!(with(&a), (second.as_str(), true));
    type_in(&ctx, &mut a, dialog_field(0, "calendar"), "ana@contoso.example");
    assert_eq!(with(&a), (second.as_str(), true));
    press(&ctx, &mut a, "Open");
    assert_eq!((shared(&a, &first), shared(&a, &second)), (vec![], vec!["ana@contoso.example".to_string()]));
    let _ = std::fs::remove_dir_all(dir);
}

/// The people listed are those of the account shown, from the first: the one the window opens with,
/// the one an address typed proposes, the one chosen. Another list picked in the window stays until
/// the account is another.
#[test]
fn the_people_listed_are_those_of_the_account_shown() {
    let (mut a, dir) = app("open-with-list");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    let ctx = egui::Context::default();
    let listed = |a: &MailApp| match &a.ui.dialog {
        Some(Dialog::OpenSharedCalendar(f)) => f.search.source.clone(),
        _ => panic!("the window is open"),
    };
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    assert_eq!((with(&a), listed(&a)), ((first.as_str(), false), format!("directory:{first}")), "as it opens");
    if let Some(Dialog::OpenSharedCalendar(f)) = &mut a.ui.dialog {
        assert!(f.search.books.iter().any(|(b, _, _)| *b == format!("directory:{second}")), "the other books are there to pick");
        (f.search.source, f.search.stale) = ("all".into(), true);
    }
    frames(&ctx, &mut a, 3);
    assert_eq!(listed(&a), "all", "picked in the window");
    type_in(&ctx, &mut a, dialog_field(0, "calendar"), "ana@example.org");
    assert_eq!((with(&a), listed(&a)), ((second.as_str(), false), format!("directory:{second}")), "the account proposed");
    choose(&ctx, &mut a, "riley@example.org", "riley@contoso.example");
    assert_eq!(listed(&a), format!("directory:{first}"));
    a.ui.dialog = None;
    a.session.prefs.address_book = format!("directory:{first}");
    frames(&ctx, &mut a, 2);
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    assert_eq!(listed(&a), format!("directory:{first}"));
    type_in(&ctx, &mut a, dialog_field(0, "calendar"), "ana@example.org");
    assert_eq!(listed(&a), format!("directory:{second}"), "never another's than the account shown");
    // A Microsoft 365 account: no directory of its own to read, so everyone's.
    for x in a.session.accounts.iter_mut().filter(|x| x.config.id == second) {
        (x.config.graph, x.config.ews) = (Some(quatrelle_engine::model::GRAPH_URL.into()), None);
    }
    for preferred in ["all".to_string(), format!("directory:{first}")] {
        a.ui.dialog = None;
        a.session.prefs.address_book = preferred;
        frames(&ctx, &mut a, 2);
        open_dialog(&ctx, &mut a, Dialog::open_calendars());
        assert_eq!(listed(&a), format!("directory:{first}"));
        choose(&ctx, &mut a, "riley@contoso.example", "riley@example.org");
        assert_eq!(listed(&a), "all");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// One account alone can: the window is as it was, with nothing to choose. (The sample's own
/// account isn't an Exchange one.)
#[test]
fn a_single_account_has_nothing_to_choose() {
    let (mut a, dir) = app("open-with-one");
    let only = with_exchange(&mut a);
    let ctx = egui::Context::default();
    for d in [Dialog::open_calendars(), open_mailbox(&only)] {
        open_dialog(&ctx, &mut a, d);
        assert_eq!(with(&a).0, only);
        assert!(settled_text_at(&ctx, &mut a, "Account", SIZE).is_none(), "no list of accounts");
        a.ui.dialog = None;
        frames(&ctx, &mut a, 2);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A name the first account's directory doesn't know: another account chosen, it's asked of that
/// one's at once, and the person found opens with it. An answer of the first's come late is
/// nothing to it.
#[test]
fn another_account_has_the_names_checked_again_with_it() {
    let (mut a, dir) = app("open-with-again");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    let ctx = egui::Context::default();
    let f = dialog_field(0, "calendar");
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    type_in(&ctx, &mut a, f, "Dupont");
    press(&ctx, &mut a, "Open");
    assert!(a.ui.people.holding(DIALOG_WINDOWS), "asked");
    assert_eq!(with(&a), (first.as_str(), false));
    directory_answers(&mut a, &first, "Dupont", &[]);
    frames(&ctx, &mut a, 3);
    let unknown = Piece::Text { text: "Dupont".into(), error: Some(PieceError::NotFound) };
    assert_eq!(a.ui.people.pieces(f), [unknown].as_slice());
    choose(&ctx, &mut a, "riley@contoso.example", "riley@example.org");
    assert_eq!(a.ui.people.pieces(f), [Piece::Text { text: "Dupont".into(), error: None }].as_slice(), "asked again");
    directory_answers(&mut a, &first, "Dupont", &[("Ana Dupont", "ana@contoso.example")]);
    frames(&ctx, &mut a, 2);
    assert!(a.ui.people.addressees(f).is_empty(), "the first's answer isn't waited for any more");
    directory_answers(&mut a, &second, "Dupont", &[("Bo Dupont", "bo@example.org")]);
    frames(&ctx, &mut a, 2);
    assert_eq!(a.ui.people.addressees(f).iter().map(|w| w.address.as_str()).collect::<Vec<_>>(), ["bo@example.org"]);
    press(&ctx, &mut a, "Open");
    assert_eq!((shared(&a, &first), shared(&a, &second)), (vec![], vec!["bo@example.org".to_string()]));
    let _ = std::fs::remove_dir_all(dir);
}

/// Open another mailbox: from the File page, the address's account is proposed; from an account's
/// own menu, that one is kept, and another can still be chosen.
#[test]
fn another_mailbox_opens_with_the_account_shown() {
    let (mut a, dir) = app("open-with-mailbox");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    let ctx = egui::Context::default();
    let f = dialog_field(0, "mailbox");
    let from = |chosen| Dialog::OpenSharedMailbox { with: OpenWith::of(&first, chosen), email: String::new(), calendar: false, error: None };
    open_dialog(&ctx, &mut a, from(true));
    type_in(&ctx, &mut a, f, "support@example.org");
    assert_eq!(with(&a), (first.as_str(), true), "the account whose menu it was");
    a.ui.dialog = None;
    frames(&ctx, &mut a, 2);
    open_dialog(&ctx, &mut a, from(false));
    type_in(&ctx, &mut a, f, "support@example.org");
    assert_eq!(with(&a), (second.as_str(), false));
    press(&ctx, &mut a, "Open");
    frames(&ctx, &mut a, 2);
    assert_eq!((mailboxes(&a, &first), mailboxes(&a, &second)), (vec![], vec!["support@example.org".to_string()]));
    let _ = std::fs::remove_dir_all(dir);
}

/// What stays in the window is said, with the account it goes to now.
fn waits_for(a: &MailApp, account: &str) {
    assert_eq!(with(a), (account, false));
    let Some(Dialog::OpenSharedCalendar(f)) = &a.ui.dialog else { panic!("the window stays") };
    assert!(f.error.as_deref().is_some_and(|e| e.contains("Press Open again")), "{:?}", f.error);
}

/// A name known here, settled only as Open is pressed, is of the second account's organisation:
/// nothing goes to the first's server. The second is shown, and Open pressed again opens it.
#[test]
fn a_name_settled_as_it_opens_goes_to_no_account_not_shown() {
    let (mut a, dir) = app("open-with-late-name");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    a.session.run("contact.create", &json!({"name": "Bo Exemple", "emails": ["bo@example.org"]})).unwrap();
    a.session.contacts_step(usize::MAX);
    let ctx = egui::Context::default();
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    type_in(&ctx, &mut a, dialog_field(0, "calendar"), "Bo Exemple");
    assert_eq!(with(&a), (first.as_str(), false));
    a.act(Action::DialogOk);
    assert_eq!((shared(&a, &first), shared(&a, &second)), (vec![], vec![]));
    frames(&ctx, &mut a, 2);
    waits_for(&a, &second);
    a.act(Action::DialogOk);
    assert_eq!((shared(&a, &first), shared(&a, &second)), (vec![], vec!["bo@example.org".to_string()]));
    let _ = std::fs::remove_dir_all(dir);
}

/// Two people of two organisations: each goes to their own account's server, one after the other,
/// with the account shown first.
#[test]
fn people_of_two_accounts_open_each_with_theirs() {
    let (mut a, dir) = app("open-with-two");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    let ctx = egui::Context::default();
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    type_in(&ctx, &mut a, dialog_field(0, "calendar"), "ana@contoso.example; bo@example.org; ");
    a.act(Action::DialogOk);
    assert_eq!((shared(&a, &first), shared(&a, &second)), (vec!["ana@contoso.example".to_string()], vec![]));
    frames(&ctx, &mut a, 2);
    waits_for(&a, &second);
    a.act(Action::DialogOk);
    assert_eq!((shared(&a, &first).len(), shared(&a, &second)), (1, vec!["bo@example.org".to_string()]));
    assert!(a.ui.dialog.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// One's own address, refused with its account, can be opened with the other: it's an entry like
/// any other there.
#[test]
fn what_an_account_refused_is_tried_with_the_one_chosen_after() {
    let (mut a, dir) = app("open-with-after");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    let ctx = egui::Context::default();
    let f = dialog_field(0, "calendar");
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    type_in(&ctx, &mut a, f, "riley@contoso.example; ");
    a.act(Action::DialogOk);
    frames(&ctx, &mut a, 2);
    assert!(a.ui.people.blocked(f), "one's own: {:?}", a.ui.people.pieces(f));
    choose(&ctx, &mut a, "riley@contoso.example", "riley@example.org");
    assert!(!a.ui.people.blocked(f), "{:?}", a.ui.people.pieces(f));
    a.act(Action::DialogOk);
    assert_eq!((shared(&a, &first), shared(&a, &second)), (vec![], vec!["riley@contoso.example".to_string()]));
    let _ = std::fs::remove_dir_all(dir);
}

/// The first entry can't be opened: it stays red with why, and the person after it, of the other
/// account's organisation, still opens.
#[test]
fn an_entry_that_failed_doesnt_hold_the_next_back() {
    let (mut a, dir) = app("open-with-failed-first");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    let ctx = egui::Context::default();
    let f = dialog_field(0, "calendar");
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    type_in(&ctx, &mut a, f, "riley@contoso.example; bo@example.org; ");
    let own = Piece::Text { text: "riley@contoso.example".into(), error: Some(PieceError::Failed("that's this account's own calendar".into())) };
    for bo in [vec![], vec!["bo@example.org".to_string()]] {
        a.act(Action::DialogOk);
        frames(&ctx, &mut a, 4);
        assert_eq!((shared(&a, &first), shared(&a, &second)), (vec![], bo));
        assert_eq!(a.ui.people.pieces(f).first(), Some(&own), "red, with why");
    }
    assert_eq!(a.ui.people.pieces(f).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// An entry the window refuses (a list) has no say in the account: the person after it opens.
#[test]
fn an_entry_refused_doesnt_choose_the_account() {
    let (mut a, dir) = app("open-with-refused");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    team_is_a_list(&mut a, &first);
    let ctx = egui::Context::default();
    open_dialog(&ctx, &mut a, Dialog::open_calendars());
    type_in(&ctx, &mut a, dialog_field(0, "calendar"), "team@contoso.example; bo@example.org; ");
    assert_eq!(with(&a), (second.as_str(), false));
    a.act(Action::DialogOk);
    assert_eq!((shared(&a, &first), shared(&a, &second)), (vec![], vec!["bo@example.org".to_string()]));
    let _ = std::fs::remove_dir_all(dir);
}

/// The account follows what's typed as it's typed, a name before the address too, and goes back
/// to the first when the domain is no account's.
#[test]
fn the_account_proposed_follows_the_address_being_typed() {
    let (mut a, dir) = app("open-with-typing");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    let ctx = egui::Context::default();
    let f = dialog_field(0, "calendar");
    for (typed, more) in [("ana@example.org", "a"), ("Ana Dupont <ana@example.org", ">")] {
        open_dialog(&ctx, &mut a, Dialog::open_calendars());
        let named = more == ">";
        type_in(&ctx, &mut a, f, typed);
        assert!(named || with(&a) == (second.as_str(), false), "{typed}");
        frame_sized(&ctx, &mut a, vec![Event::Text(more.into())], SIZE);
        frames(&ctx, &mut a, 3);
        assert_eq!(with(&a), (if named { &second } else { &first }.as_str(), false), "{typed}{more}");
        a.ui.dialog = None;
        frames(&ctx, &mut a, 2);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A Microsoft 365 account shown: a name typed isn't asked of the other account's directory.
#[test]
fn a_name_is_asked_of_no_other_accounts_directory() {
    let (mut a, dir) = app("open-with-cloud");
    let (first, second) = (with_exchange(&mut a), another(&mut a));
    for x in a.session.accounts.iter_mut().filter(|x| x.config.id == second) {
        (x.config.graph, x.config.ews) = (Some(quatrelle_engine::model::GRAPH_URL.into()), None);
    }
    let ctx = egui::Context::default();
    for (n, d) in [Dialog::open_calendars(), open_mailbox(&second)].into_iter().enumerate() {
        let f = dialog_field(0, ["calendar", "mailbox"][n]);
        open_dialog(&ctx, &mut a, d);
        if n == 0 {
            choose(&ctx, &mut a, "riley@contoso.example", "riley@example.org");
        }
        type_in(&ctx, &mut a, f, "Dupont");
        a.act(Action::DialogOk);
        assert!(!a.ui.people.holding(DIALOG_WINDOWS) || a.session.people_pending(f) == 0, "{n}: asked of no one");
        directory_answers(&mut a, &first, "Dupont", &[("Ana Dupont", "ana@contoso.example")]);
        frames(&ctx, &mut a, 3);
        assert!(a.ui.people.addressees(f).is_empty(), "{n}: {:?}", a.ui.people.pieces(f));
        assert_eq!(with(&a), (second.as_str(), true));
        a.ui.dialog = None;
        frames(&ctx, &mut a, 2);
    }
    let _ = std::fs::remove_dir_all(dir);
}
