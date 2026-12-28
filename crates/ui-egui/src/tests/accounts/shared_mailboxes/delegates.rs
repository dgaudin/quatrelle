// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an Exchange mailbox's delegates, from File › Info › Account: someone added, their
//! rights, the summary with their whole address and what they'll be able to do, written only on the
//! second click; what the server refused or didn't keep said; a list changed meanwhile shown again
//! with the same change; and the window drawn in every state for the tour.

use quatrelle_engine::DelegatesView;
use quatrelle_engine::model::job::{
    DELEGATES_CHANGED, Delegate, DelegateChange, DelegateDoing, DelegateFolder, DelegateGap, DelegateLevel, DelegateRefusal, Delegates,
    DelegatesAnswer, Level, MeetingDelivery,
};
use quatrelle_engine::model::{Event, SyncStatus};

use super::*;
use crate::tests::windows::main_ribbon::{click, size, texts};
use crate::{Action, Dialog};

const ANNE: &str = "anne@contoso.example";

fn bo() -> Delegate {
    let mut bo = Delegate { address: "bo@contoso.example".into(), name: "Bo Lind".into(), ..Default::default() };
    bo.levels.calendar = DelegateLevel::Reviewer;
    bo.levels.notes = DelegateLevel::Custom;
    bo
}

fn list(people: Vec<Delegate>) -> Delegates {
    Delegates { people, delivery: Some(MeetingDelivery::DelegatesOnly), ..Default::default() }
}

fn exchange(a: &mut MailApp) -> String {
    let id = a
        .session
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.apply(Event::Status { account: id.clone(), status: SyncStatus::Online { at: NOW } });
    a.session.take_jobs();
    id
}

/// What the window waits for: its number, and the list being written.
fn asked(a: &MailApp) -> (u64, Option<Delegates>) {
    let v = a.session.delegates.as_ref().expect("the delegates asked for");
    (v.ask, v.asked.clone().filter(|_| v.writing))
}

fn answer(a: &mut MailApp, id: &str, ask: u64, answer: DelegatesAnswer) {
    a.session.apply(Event::Delegates { account: id.into(), ask, answer: Box::new(answer) });
}

fn form(a: &mut MailApp) -> &mut crate::dialogs::DelegatesForm {
    match &mut a.ui.dialog {
        Some(Dialog::Delegates(f)) => f,
        other => panic!("the delegates' window: {}", other.is_some()),
    }
}

/// The window opened from the account's row of Info.
fn opened(ctx: &egui::Context, a: &mut MailApp, id: &str) -> u64 {
    crate::tests::open_at(a, crate::backstage::Page::Info, "account");
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.to_string());
    }
    click(ctx, a, "Manage delegates…");
    assert!(form(a).account == id);
    asked(a).0
}

#[test]
fn a_delegate_is_added_only_after_the_summary_says_who_and_what() {
    let (mut a, dir) = app("delegates-add");
    let ctx = egui::Context::default();
    let id = exchange(&mut a);
    let ask = opened(&ctx, &mut a, &id);
    answer(&mut a, &id, ask, DelegatesAnswer { read: Some(list(vec![bo()])), ..Default::default() });
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == "Bo Lind <bo@contoso.example>"), "the whole address: {drawn:?}");
    assert!(drawn.iter().any(|t| t == "Calendar: Reviewer · Notes: Custom"), "{drawn:?}");
    // Anne typed and added: Outlook's rights, and the Inbox given too.
    form(&mut a).adding = ANNE.into();
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Add");
    let anne = form(&mut a).list.people.last().cloned().unwrap();
    assert_eq!(anne, Delegate::new(ANNE));
    form(&mut a).list.people[1].set_level(DelegateFolder::Inbox, DelegateLevel::Reviewer);
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Review the changes");
    let drawn = texts(&ctx, &mut a);
    for said in [
        "Added: anne@contoso.example",
        "Calendar: Editor (reads, adds, changes and deletes everything in it)",
        "Inbox: Reviewer (reads everything in it)",
        "Receives a copy of your meeting requests, and can answer them for you",
        "Can send mail in your name, whatever their levels",
        "Will be able to read your mail",
    ] {
        assert!(drawn.iter().any(|t| t == said), "{said}: {drawn:?}");
    }
    assert!(!drawn.iter().any(|t| t.contains("bo@contoso.example")), "Bo doesn't change: {drawn:?}");
    assert!(asked(&a).1.is_none(), "nothing written yet");
    click(&ctx, &mut a, "Write to the server");
    let (_, wanted) = asked(&a);
    let wanted = wanted.expect("written");
    assert_eq!((wanted.people.len(), wanted.people[0].clone()), (2, bo()), "Bo as he was, a level of his own kept");
    assert_eq!(wanted.people[1].levels.inbox, DelegateLevel::Reviewer);
    // The server kept no copies: said, the list what it has.
    let mut got = wanted.clone();
    got.people[1].copies = false;
    answer(&mut a, &id, ask, DelegatesAnswer { read: Some(got), wrote: true, ..Default::default() });
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t.starts_with("anne@contoso.example: the server didn't keep that they receive copies")), "{drawn:?}");
    // Escape closes the window, and what it showed is forgotten.
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);
    assert!(a.ui.dialog.is_none() && a.session.delegates.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// Enter adds who is typed, a change waiting or not; with nothing typed, it goes on to the summary.
#[test]
fn enter_adds_who_is_typed_before_it_goes_on() {
    let (mut a, dir) = app("delegates-enter");
    let ctx = egui::Context::default();
    let id = exchange(&mut a);
    let ask = opened(&ctx, &mut a, &id);
    answer(&mut a, &id, ask, DelegatesAnswer { read: Some(list(vec![bo()])), ..Default::default() });
    texts(&ctx, &mut a);
    form(&mut a).list.people.clear();
    form(&mut a).adding = ANNE.into();
    texts(&ctx, &mut a);
    frame_sized(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)], SIZE);
    let f = form(&mut a);
    assert!(f.list.people == [Delegate::new(ANNE)] && f.adding.is_empty() && !f.reviewing);
    texts(&ctx, &mut a);
    frame_sized(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)], SIZE);
    assert!(form(&mut a).reviewing && asked(&a).1.is_none(), "the summary, nothing written");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn someone_taken_off_and_a_list_changed_meanwhile() {
    let (mut a, dir) = app("delegates-off");
    let ctx = egui::Context::default();
    let id = exchange(&mut a);
    let ask = opened(&ctx, &mut a, &id);
    answer(&mut a, &id, ask, DelegatesAnswer { read: Some(list(vec![bo()])), ..Default::default() });
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Bo Lind <bo@contoso.example>");
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Take off");
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Review the changes");
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == "Taken off: Bo Lind <bo@contoso.example>"), "{drawn:?}");
    click(&ctx, &mut a, "Write to the server");
    assert!(asked(&a).1.is_some_and(|w| w.people.is_empty()));
    // Someone made Eve a delegate meanwhile: nothing was written, and the summary is back, on the
    // list as it is now.
    let eve = Delegate { address: "eve@contoso.example".into(), ..Default::default() };
    let now = list(vec![bo(), eve]);
    answer(&mut a, &id, ask, DelegatesAnswer { read: Some(now), error: Some(DELEGATES_CHANGED.into()), ..Default::default() });
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == DELEGATES_CHANGED) && drawn.iter().any(|t| t.starts_with("Taken off: Bo Lind")), "{drawn:?}");
    // Eve is someone else's doing: said first, before what is to be confirmed.
    let at = |start: &str| drawn.iter().position(|t| t.starts_with(start)).unwrap_or_else(|| panic!("{start}: {drawn:?}"));
    assert!(at("What changed on the server meanwhile") < at("Added: eve@contoso.example"), "{drawn:?}");
    assert!(at("Added: eve@contoso.example") < at("What writing to the server changes:"), "{drawn:?}");
    assert_eq!(drawn.iter().filter(|t| t.contains("eve@contoso.example")).count(), 1, "nothing to write for her: {drawn:?}");
    assert!(asked(&a).1.is_none());
    click(&ctx, &mut a, "Write to the server");
    assert!(asked(&a).1.is_some_and(|w| w.people.len() == 1), "confirmed again, Eve left alone");
    let _ = std::fs::remove_dir_all(dir);
}

/// A double click on the summary's button isn't a yes to the summary, wherever the next one is; and
/// a name as long as a server gives leaves the address in the list.
#[test]
fn a_double_click_doesnt_write_and_a_long_name_leaves_the_address() {
    let (mut a, dir) = app("delegates-double");
    let ctx = egui::Context::default();
    let id = exchange(&mut a);
    let ask = opened(&ctx, &mut a, &id);
    let long = Delegate { name: "Bo ".repeat(80).trim_end().to_string(), ..bo() };
    answer(&mut a, &id, ask, DelegatesAnswer { read: Some(list(vec![long])), ..Default::default() });
    let drawn = texts(&ctx, &mut a);
    let row = drawn.iter().find(|t| t.ends_with("… <bo@contoso.example>")).unwrap_or_else(|| panic!("{drawn:?}"));
    assert!(row.chars().count() < 70, "{row}");
    form(&mut a).list.people[0].private = true;
    form(&mut a).reviewing = true;
    texts(&ctx, &mut a);
    // The second of two quick clicks there, the first having been on the button before.
    let at = crate::tests::settled_text_at(&ctx, &mut a, "Write to the server", size()).expect("the button");
    let press = |down| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE };
    frame_sized(&ctx, &mut a, vec![egui::Event::PointerMoved(at)], size());
    for reviewing in [false, true] {
        form(&mut a).reviewing = reviewing;
        [vec![], vec![press(true)], vec![press(false)]].into_iter().for_each(|events| frame_sized(&ctx, &mut a, events, size()));
    }
    assert!(asked(&a).1.is_none(), "not written");
    // Looked at, then a click.
    (0..30).for_each(|_| frame_sized(&ctx, &mut a, vec![], size()));
    click(&ctx, &mut a, "Write to the server");
    assert!(asked(&a).1.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Copies only for an editor of the calendar; where the requests go only once someone has them.
#[test]
fn the_meeting_requests_follow_the_calendar() {
    let (mut a, dir) = app("delegates-meetings");
    let ctx = egui::Context::default();
    let id = exchange(&mut a);
    let ask = opened(&ctx, &mut a, &id);
    answer(&mut a, &id, ask, DelegatesAnswer { read: Some(Delegates { delivery: None, ..list(vec![bo()]) }), ..Default::default() });
    form(&mut a).selected = Some(bo().key());
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == "Only an editor of your calendar can receive them."), "{drawn:?}");
    assert!(drawn.iter().any(|t| t == "No delegate receives copies of them."), "{drawn:?}");
    click(&ctx, &mut a, "Receives copies of my meeting requests");
    assert!(!form(&mut a).list.people[0].copies, "greyed");
    form(&mut a).list.people[0].set_level(DelegateFolder::Calendar, DelegateLevel::Editor);
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Receives copies of my meeting requests");
    texts(&ctx, &mut a);
    assert!(form(&mut a).list.people[0].copies && form(&mut a).list.delivery == Some(MeetingDelivery::DelegatesAndInform), "Outlook's choice");
    click(&ctx, &mut a, "My delegates and me");
    assert_eq!(form(&mut a).list.delivery, Some(MeetingDelivery::DelegatesAndMe));
    let _ = std::fs::remove_dir_all(dir);
}

/// A Microsoft 365 account's row says why, and where in Outlook; it has nothing to open.
#[test]
fn a_microsoft_365_account_says_where_its_delegates_are() {
    let (mut a, dir) = app("delegates-graph");
    let ctx = egui::Context::default();
    let id = exchange(&mut a);
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == id) {
        (x.config.ews, x.config.graph) = (None, Some("https://graph.microsoft.com/v1.0".into()));
    }
    crate::tests::open_at(&mut a, crate::backstage::Page::Info, "account");
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.clone());
    }
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t.starts_with("Microsoft 365 doesn't let Quatrelle change delegates")), "{drawn:?}");
    assert!(!drawn.iter().any(|t| t == "Manage delegates…"), "{drawn:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// For the tour: the account's row, on Exchange and on Microsoft 365; the window reading, writing,
/// listing (someone picked, with a level of their own; someone nobody can name), summing up, saying
/// what a write came to, or that the list isn't known. Back as before.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let id = exchange(a);
    crate::tests::open_at(a, crate::backstage::Page::Info, "account");
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.clone());
    }
    frame(ctx, a, vec![]);
    let graph = |a: &mut MailApp, on: bool| {
        if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == id) {
            x.config.graph = on.then(|| "https://graph.microsoft.com/v1.0".into());
        }
    };
    graph(a, true);
    frame(ctx, a, vec![]);
    graph(a, false);
    a.ui.backstage = None;
    let anne = Delegate { private: true, ..Delegate::new(ANNE) };
    let nobody = Delegate { name: "Old Account".into(), ..Default::default() };
    let read = Delegates { unread: 2, unset: true, ..list(vec![bo(), nobody.clone()]) };
    let base = DelegatesView {
        account: id.clone(),
        ask: 1,
        read: Some(read.clone()),
        loading: false,
        writing: false,
        error: None,
        asked: None,
        refused: Vec::new(),
        gaps: None,
        again: None,
        meanwhile: Vec::new(),
        unknown: None,
        revision: 1,
        put_away: false,
        written: 0,
    };
    let mut less = anne.clone();
    (less.copies, less.private) = (false, false);
    let refusal = |who: Option<Delegate>, doing| DelegateRefusal { who, doing, why: "this person owns the mailbox".into() };
    let gaps = vec![
        DelegateGap::Level { who: anne.clone(), folder: DelegateFolder::Inbox, asked: DelegateLevel::Editor, got: DelegateLevel::Author },
        DelegateGap::Copies { who: anne.clone(), asked: true },
        DelegateGap::Copies { who: anne.clone(), asked: false },
        DelegateGap::Private { who: anne.clone(), asked: true },
        DelegateGap::Private { who: anne.clone(), asked: false },
        DelegateGap::Missing { who: anne.clone() },
        DelegateGap::Kept { who: bo() },
        DelegateGap::Extra { who: bo() },
        DelegateGap::Delivery { asked: MeetingDelivery::DelegatesAndMe, got: Some(MeetingDelivery::NoForward) },
        DelegateGap::Delivery { asked: MeetingDelivery::DelegatesAndMe, got: None },
        DelegateGap::Still { who: bo(), folder: DelegateFolder::Calendar, level: Level::Reviewer },
        DelegateGap::Unchecked,
    ];
    let refused = vec![
        refusal(Some(anne.clone()), DelegateDoing::Add),
        refusal(Some(bo()), DelegateDoing::Change),
        refusal(Some(bo()), DelegateDoing::Remove),
        refusal(None, DelegateDoing::Delivery),
    ];
    let mut all = anne.clone();
    all.levels.inbox = DelegateLevel::Author;
    let changed = Delegate { private: true, copies: true, levels: all.levels, ..bo() };
    let off = |d: &Delegate| Delegate { levels: Default::default(), copies: false, private: false, ..d.clone() };
    let had = Delegates { people: vec![Delegate { private: true, copies: true, ..bo() }, all.clone()], ..list(vec![]) };
    // Each view, the list as edited over it, whether the summary shows, who is picked.
    let states: Vec<(DelegatesView, Delegates, bool, Option<String>)> = vec![
        (DelegatesView { loading: true, read: None, ..base.clone() }, Delegates::default(), false, None),
        (DelegatesView { writing: true, ..base.clone() }, read.clone(), false, None),
        (base.clone(), read.clone(), false, Some(bo().key())),
        (base.clone(), read.clone(), false, Some(nobody.key())),
        (base.clone(), list(vec![bo(), all.clone()]), false, Some(all.key())),
        (DelegatesView { read: Some(list(vec![])), gaps: Some(vec![]), ..base.clone() }, list(vec![]), false, None),
        (base.clone(), Delegates { delivery: Some(MeetingDelivery::DelegatesAndInform), ..list(vec![changed, anne.clone()]) }, true, None),
        (DelegatesView { read: Some(had.clone()), ..base.clone() }, list(had.people.iter().map(off).collect()), true, None),
        (
            DelegatesView {
                again: Some(read.clone()),
                meanwhile: vec![DelegateChange::Added { who: anne.clone() }],
                error: Some(DELEGATES_CHANGED.into()),
                ..base.clone()
            },
            read.clone(),
            true,
            None,
        ),
        (DelegatesView { gaps: Some(gaps), refused, error: Some("network: gone".into()), ..base.clone() }, read.clone(), false, None),
        (
            DelegatesView { read: Some(Delegates { cut: true, delivery: None, ..list(vec![anne.clone()]) }), ..base.clone() },
            Delegates { delivery: None, ..list(vec![anne.clone()]) },
            false,
            Some(anne.key()),
        ),
        (
            DelegatesView { read: Some(Delegates { delivery: Some(MeetingDelivery::NoForward), ..list(vec![anne.clone()]) }), ..base.clone() },
            Delegates { delivery: Some(MeetingDelivery::NoForward), ..list(vec![anne.clone()]) },
            false,
            None,
        ),
        (DelegatesView { read: None, error: Some("network: gone".into()), ..base }, Delegates::default(), false, None),
    ];
    for (view, list, reviewing, selected) in states {
        a.session.delegates = Some(view);
        let mut acts = Vec::new();
        crate::dialogs::open_delegates(&id, &mut acts);
        if let Some(Action::Dialog(Dialog::Delegates(mut f))) = acts.pop() {
            f.taken = Some(1);
            (f.list, f.reviewing, f.selected) = (list, reviewing, selected);
            a.ui.dialog = Some(Dialog::Delegates(f));
            frame(ctx, a, vec![]);
        }
    }
    // Closed under the window.
    a.session.delegates = None;
    frame(ctx, a, vec![]);
    a.ui.dialog = None;
    // The mailbox watch's journal, once the user made a delegate and took one off.
    for (before, after) in [(vec![], vec![anne.clone()]), (vec![anne], vec![])] {
        a.session.run("delegates.open", &json!({"account": id})).unwrap();
        let (ask, _) = asked(a);
        answer(a, &id, ask, DelegatesAnswer { read: Some(Delegates { people: before, ..Default::default() }), ..Default::default() });
        let people: Vec<serde_json::Value> = after.iter().map(|d| json!({"address": d.address})).collect();
        a.session.run("delegates.save", &json!({"delegates": people, "confirm": true})).unwrap();
        a.session.take_jobs();
        answer(a, &id, ask, DelegatesAnswer { read: Some(Delegates { people: after, ..Default::default() }), wrote: true, ..Default::default() });
    }
    crate::tests::open_at(a, crate::backstage::Page::Info, "security");
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.clone());
    }
    frame(ctx, a, vec![]);
    a.ui.backstage = None;
    a.session.delegates = None;
    a.session.accounts.retain(|x| x.config.id != id);
    a.session.take_jobs();
}
