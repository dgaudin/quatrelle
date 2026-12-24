// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: who comes in to a Teams meeting and who presents, in the appointment's window and in File ›
//! Options › Calendar; and the meeting's conversation. Nothing goes to Teams that wasn't chosen; the menu
//! shows what Teams said, not what was asked; what Teams didn't take is said, and holds the invitation.

use egui::accesskit::{Role, Toggled};
use quatrelle_engine::model::Job;
use quatrelle_engine::model::pim::teams::{self, ChatKind, ChatRow, Lobby, MeetingAccess, MeetingRef, Presenters, TeamsMeetingError};

use super::teams_button::{answer, calendar, choose, form, open_menu, saved_and_opened, served};
use super::teams_meeting::{ID, Jobs, LINK, SIZE, appointment, click, creates, meeting, open_new};
use super::teams_option::{ZOE, frame_at, now, press_at, saved, type_guest, with_the_option};
use super::webex::button;
use super::*;
use crate::i18n::{Lang, tr};
use crate::pim_dialogs::teams_meeting::access::may_wait;

const DECIDES: &str = "What my organization decides";
const WAITING: &str = "People outside wait in the lobby";
const SIGNED_IN: &str = "People of trusted organizations come in directly";
const ANYONE: &str = "Anyone with the link comes in directly";
const ME: &str = "Everyone waits for me";
const MAY_WAIT: &str = "Guests outside your organization may have to wait in the lobby";
const NOT_READ: &str = "Teams didn't say who comes in to this meeting";
const NOT_TAKEN: &str = "Teams didn't take this choice: the meeting stays as it was";
const MADE_WITHOUT: &str = "Teams made the meeting without your choices of who comes in and who presents";
const AT_SAVE: &str = "Microsoft 365 makes the meeting when the appointment is saved: choose then";
const OTHER_ACCOUNT: &str = "Sign in to Teams with this calendar's account to choose who comes in";
const ELSEWHERE: &str = "Chosen in Teams: see Meeting options";
const OPTIONS_ABOUT: &str = "For the Teams meetings you make from now on; a Microsoft 365 calendar's are set once they are saved";
const MAILBOX: &str = "AAMkAGI2";
const ANA: &str = "ana@client.example";

const DECIDED: MeetingAccess = MeetingAccess { lobby: Some(Lobby::Organization), presenters: Some(Presenters::Everyone) };

fn lobby(l: Lobby) -> MeetingAccess {
    MeetingAccess { lobby: Some(l), presenters: None }
}

/// The radio buttons drawn: each one's words, whether it is the one lit, and whether it can be pressed.
fn radios(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, bool, bool)> {
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let of = |n: &egui::accesskit::Node| (n.label().unwrap_or_default().to_string(), n.toggled() == Some(Toggled::True), !n.is_disabled());
    // From the top down, as they are drawn.
    let mut drawn: Vec<_> = nodes.iter().filter(|(_, n)| n.role() == Role::RadioButton).collect();
    drawn.sort_by_key(|(_, n)| n.bounds().map_or(0, |r| r.y0 as i64));
    drawn.into_iter().map(|(_, n)| of(n)).collect()
}

/// The words of those lit.
fn lit(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    radios(ctx, a).into_iter().filter(|r| r.1).map(|r| r.0).collect()
}

/// What was asked of Teams of who comes in: the ask, the meeting and the change.
fn asks(jobs: &Jobs) -> Vec<(u64, MeetingRef, Option<MeetingAccess>)> {
    let of = |j: &Job| match j {
        Job::Teams { job: teams::Job::MeetingAccess { ask, meeting, set } } => Some((*ask, meeting.clone(), *set)),
        _ => None,
    };
    jobs.borrow().iter().filter_map(of).collect()
}

/// What each meeting asked for was to be made with.
fn made_with(jobs: &Jobs) -> Vec<MeetingAccess> {
    let of = |j: &Job| match j {
        Job::Teams { job: teams::Job::MeetingCreate { fields, .. } } => Some(fields.access),
        _ => None,
    };
    jobs.borrow().iter().filter_map(of).collect()
}

/// Teams' word on `ask`.
fn told(ctx: &egui::Context, a: &mut MailApp, ask: u64, access: Option<MeetingAccess>, error: Option<TeamsMeetingError>) {
    a.session.apply(MailEvent::Teams { event: teams::Event::MeetingAccess { ask, access, error } });
    frame_sized(ctx, a, vec![], SIZE);
}

fn shown(ctx: &egui::Context, a: &mut MailApp, text: &str) -> bool {
    settled_text_at(ctx, a, text, SIZE).is_some()
}

/// The menu closed: Escape.
fn close_menu(ctx: &egui::Context, a: &mut MailApp) {
    let key = |pressed| Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    frame_sized(ctx, a, vec![key(true)], SIZE);
    frame_sized(ctx, a, vec![key(false)], SIZE);
    assert!(!shown(ctx, a, "People outside"), "closed");
}

/// A saved appointment whose Teams meeting is `ID`, open in its window, and its menu.
fn there(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, Jobs) {
    let (mut a, dir, ctx, jobs) = appointment(name, "Budget");
    click(&ctx, &mut a, "Teams Meeting");
    answer(&ctx, &mut a, Some(meeting()), None);
    saved_and_opened(&ctx, &mut a);
    open_menu(&ctx, &mut a);
    (a, dir, ctx, jobs)
}

#[test]
fn a_meeting_to_make_goes_with_what_is_chosen() {
    let (mut a, dir, ctx, jobs) = appointment("teams-access-to-make", "Budget");
    open_menu(&ctx, &mut a);
    let all: Vec<String> = radios(&ctx, &mut a).into_iter().map(|r| r.0).collect();
    assert_eq!(all, [DECIDES, WAITING, SIGNED_IN, ANYONE, ME, DECIDES, "Everyone", "My organization", "Only me"]);
    assert_eq!(lit(&ctx, &mut a), [DECIDES, DECIDES]);
    click(&ctx, &mut a, SIGNED_IN);
    click(&ctx, &mut a, "Only me");
    assert_eq!(lit(&ctx, &mut a), [SIGNED_IN, "Only me"], "the menu stays open for both");
    assert!(jobs.borrow().iter().all(|j| !matches!(j, Job::Teams { .. })), "nothing is asked by a choice");
    click(&ctx, &mut a, "Add a Teams meeting");
    assert_eq!(made_with(&jobs), [MeetingAccess { lobby: Some(Lobby::Trusted), presenters: Some(Presenters::OnlyMe) }]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn nothing_chosen_nothing_is_sent() {
    let (mut a, dir, ctx, jobs) = appointment("teams-access-nothing", "Budget");
    open_menu(&ctx, &mut a);
    click(&ctx, &mut a, "Add a Teams meeting");
    assert_eq!(made_with(&jobs), [MeetingAccess::default()]);
    assert!(asks(&jobs).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// The options' default goes with a meeting, unless the window says otherwise: the organisation's too.
#[test]
fn the_options_default_goes_unless_another_is_chosen() {
    let (mut a, dir, ctx, jobs) = appointment("teams-access-default", "Budget");
    a.session.prefs.teams_meeting_access = lobby(Lobby::Everyone);
    open_menu(&ctx, &mut a);
    assert_eq!(lit(&ctx, &mut a), [ANYONE, DECIDES]);
    click(&ctx, &mut a, "Add a Teams meeting");
    open_new(&ctx, &mut a);
    let last = a.ui.event_windows.len() - 1;
    a.ui.event_windows.drain(..last);
    form(&mut a).summary = "Review".into();
    open_menu(&ctx, &mut a);
    // The first of the two so called: who comes in.
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let at = shapes.iter().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text() == DECIDES => Some(t.pos + t.galley.rect.center().to_vec2()),
        _ => None,
    });
    click_at(&ctx, &mut a, at.unwrap(), 1, SIZE);
    click(&ctx, &mut a, "Add a Teams meeting");
    assert_eq!(made_with(&jobs), [lobby(Lobby::Everyone), MeetingAccess::default()]);
    let _ = std::fs::remove_dir_all(dir);
}

/// One there is read once the menu is open, once; then changed by a click, the one chosen alone, and shown as
/// Teams answers.
#[test]
fn a_meeting_there_is_read_then_changed() {
    let (mut a, dir, ctx, jobs) = there("teams-access-there");
    for _ in 0..5 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let id = MeetingRef::Id { id: ID.into() };
    let asked = asks(&jobs);
    assert_eq!(asked.iter().map(|x| (x.1.clone(), x.2)).collect::<Vec<_>>(), [(id.clone(), None)], "read, once");
    let all = radios(&ctx, &mut a);
    assert!(all.iter().all(|r| !r.1 && !r.2), "nothing is lit nor pressed before the answer: {all:?}");
    assert!(!all.iter().any(|r| r.0 == DECIDES), "Teams has no word to give it back to the organization");
    told(&ctx, &mut a, asked[0].0, Some(DECIDED), None);
    assert_eq!(lit(&ctx, &mut a), [WAITING, "Everyone"]);
    click(&ctx, &mut a, WAITING);
    assert_eq!(asks(&jobs).len(), 1, "the one lit changes nothing");
    click(&ctx, &mut a, ANYONE);
    let (ask, of, set) = asks(&jobs).pop().unwrap();
    assert_eq!((of, set), (id, Some(lobby(Lobby::Everyone))));
    assert_eq!(lit(&ctx, &mut a), [WAITING, "Everyone"], "not lit before Teams says so");
    assert!(radios(&ctx, &mut a).iter().all(|r| !r.2), "one change at a time");
    told(&ctx, &mut a, ask, Some(MeetingAccess { lobby: Some(Lobby::Everyone), ..DECIDED }), None);
    assert_eq!(lit(&ctx, &mut a), [ANYONE, "Everyone"]);
    assert!(!shown(&ctx, &mut a, NOT_TAKEN));
    assert_eq!(asks(&jobs).len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_choice_teams_doesnt_take_is_said() {
    let (mut a, dir, ctx, jobs) = there("teams-access-refused");
    let first = asks(&jobs)[0].0;
    told(&ctx, &mut a, first, Some(DECIDED), None);
    // Answered with something else than what was asked.
    click(&ctx, &mut a, ME);
    let ask = asks(&jobs).pop().unwrap().0;
    told(&ctx, &mut a, ask, Some(DECIDED), None);
    assert!(shown(&ctx, &mut a, NOT_TAKEN));
    assert_eq!(lit(&ctx, &mut a), [WAITING, "Everyone"]);
    // Refused: said, the meeting stays, and it is read again rather than supposed.
    click(&ctx, &mut a, ANYONE);
    let ask = asks(&jobs).pop().unwrap().0;
    assert!(!shown(&ctx, &mut a, NOT_TAKEN), "asked again, nothing is said yet");
    told(&ctx, &mut a, ask, None, Some(TeamsMeetingError::Refused { status: 400, code: "BadRequest".into() }));
    let refused = TeamsMeetingError::Refused { status: 400, code: "BadRequest".into() };
    let whole = format!("{NOT_TAKEN} ({})", crate::pim_dialogs::teams_meeting::error_text(&refused));
    assert!(shown(&ctx, &mut a, &whole));
    assert_eq!(form(&mut a).teams_meeting_id.as_deref(), Some(ID));
    let (again, _, set) = asks(&jobs).pop().unwrap();
    assert!(again != ask && set.is_none(), "read again");
    let _ = std::fs::remove_dir_all(dir);
}

/// The answer to a change lost, or the server failing: whether the meeting changed isn't known, and that is what
/// is said, never that it stays as it was. It is read again, and what it has then is shown.
#[test]
fn a_change_without_an_answer_isnt_said_undone() {
    for lost in [
        TeamsMeetingError::Offline,
        TeamsMeetingError::Untrusted,
        TeamsMeetingError::SignIn,
        TeamsMeetingError::Refused { status: 503, code: String::new() },
    ] {
        let (mut a, dir, ctx, jobs) = there("teams-access-lost");
        let first = asks(&jobs)[0].0;
        told(&ctx, &mut a, first, Some(DECIDED), None);
        click(&ctx, &mut a, ANYONE);
        let ask = asks(&jobs).pop().unwrap().0;
        told(&ctx, &mut a, ask, None, Some(lost.clone()));
        let with_code = |said: &str| match &lost {
            TeamsMeetingError::Refused { .. } => format!("{said} ({})", crate::pim_dialogs::teams_meeting::error_text(&lost)),
            _ => said.to_string(),
        };
        assert!(shown(&ctx, &mut a, &with_code(NOT_READ)), "{lost:?}");
        assert!(!shown(&ctx, &mut a, &with_code(NOT_TAKEN)) && !shown(&ctx, &mut a, NOT_TAKEN), "{lost:?}");
        let (again, _, set) = asks(&jobs).pop().unwrap();
        assert!(again != ask && set.is_none(), "read again");
        told(&ctx, &mut a, again, Some(MeetingAccess { lobby: Some(Lobby::Everyone), ..DECIDED }), None);
        assert_eq!(lit(&ctx, &mut a), [ANYONE, "Everyone"], "it had been made");
        assert!(!shown(&ctx, &mut a, NOT_READ));
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Not said, it isn't asked again and again: once more when the menu is opened again.
#[test]
fn what_teams_doesnt_say_is_asked_once_an_opening() {
    let (mut a, dir, ctx, jobs) = there("teams-access-unread");
    let first = asks(&jobs)[0].0;
    told(&ctx, &mut a, first, None, Some(TeamsMeetingError::Offline));
    for _ in 0..10 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert_eq!(asks(&jobs).len(), 1);
    assert!(shown(&ctx, &mut a, NOT_READ));
    close_menu(&ctx, &mut a);
    open_menu(&ctx, &mut a);
    assert_eq!(asks(&jobs).len(), 2);
    // A way Teams has and Quatrelle doesn't offer: none lit, and said so.
    let ask = asks(&jobs)[1].0;
    told(&ctx, &mut a, ask, Some(MeetingAccess { lobby: None, ..DECIDED }), None);
    assert_eq!(lit(&ctx, &mut a), ["Everyone"]);
    assert!(shown(&ctx, &mut a, ELSEWHERE));
    let _ = std::fs::remove_dir_all(dir);
}

/// Teams unable to be asked: greyed, saying why, and nothing asked; the permission missing is asked for.
#[test]
fn it_is_greyed_when_teams_cant_be_asked() {
    let (mut a, dir, ctx, jobs) = there("teams-access-greyed");
    let first = asks(&jobs)[0].0;
    told(&ctx, &mut a, first, None, Some(TeamsMeetingError::Consent));
    assert_eq!(form(&mut a).teams_prompt, Some(crate::pim_dialogs::TeamsPrompt::Consent));
    close_menu(&ctx, &mut a);
    a.session.prefs.teams.signed_in = false;
    open_menu(&ctx, &mut a);
    assert!(shown(&ctx, &mut a, "Teams is signed out"));
    let all = radios(&ctx, &mut a);
    assert!(!all.is_empty() && all.iter().all(|r| !r.1 && !r.2), "{all:?}");
    assert_eq!(asks(&jobs).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// A Microsoft 365 mailbox's: nothing to choose before Exchange Online made it; then found by its link, when
/// Teams is signed in with that mailbox's account.
#[test]
fn a_mailboxs_meeting_is_found_by_its_link() {
    let (mut a, dir, ctx, jobs) = appointment("teams-access-mailbox", "Budget");
    a.ui.event_windows.clear();
    served(&mut a, "sample", true);
    calendar(&mut a, "sample", MAILBOX, false);
    a.session.prefs.teams_meeting_access = lobby(Lobby::Everyone);
    open_new(&ctx, &mut a);
    form(&mut a).summary = "Budget".into();
    choose(&mut a, "sample", MAILBOX);
    open_menu(&ctx, &mut a);
    assert!(shown(&ctx, &mut a, AT_SAVE));
    assert!(lit(&ctx, &mut a).is_empty(), "the options' default isn't said to hold here");
    close_menu(&ctx, &mut a);
    a.ui.event_windows.clear();

    let p = json!({"summary": "Budget", "start": "2026-10-21T15:00", "account": "sample", "calendar": MAILBOX, "teamsOnline": true});
    let uid = a.session.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    let e = a.session.pim_mut("sample").events.iter_mut().find(|e| e.event.uid == uid).unwrap();
    e.event.join_url = LINK.into();
    let start = e.event.start;
    a.ui.dialog = Dialog::open_event(&a.session, &uid, start);
    a.session.prefs.teams.address = "someone@contoso.example".into();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    open_menu(&ctx, &mut a);
    assert!(shown(&ctx, &mut a, OTHER_ACCOUNT));
    assert!(asks(&jobs).is_empty());
    a.session.prefs.teams.address = a.session.account("sample").unwrap().config.email.clone();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let asked = asks(&jobs);
    assert_eq!(asked.iter().map(|x| (x.1.clone(), x.2)).collect::<Vec<_>>(), [(MeetingRef::Link { url: LINK.into() }, None)]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A link the appointment had before Exchange Online made its meeting isn't that meeting's.
#[test]
fn a_link_there_before_the_mailboxs_meeting_isnt_asked_about() {
    let (mut a, dir, ctx, jobs) = appointment("teams-access-older-link", "Budget");
    a.ui.event_windows.clear();
    served(&mut a, "sample", true);
    calendar(&mut a, "sample", MAILBOX, false);
    a.session.prefs.teams.address = a.session.account("sample").unwrap().config.email.clone();
    open_new(&ctx, &mut a);
    choose(&mut a, "sample", MAILBOX);
    let f = form(&mut a);
    (f.teams_online, f.teams_online_saved, f.join) = (true, false, Some(LINK.into()));
    open_menu(&ctx, &mut a);
    assert!(shown(&ctx, &mut a, AT_SAVE));
    assert!(asks(&jobs).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// One ask at a time for a window; and what Teams said of a meeting isn't shown of the next.
#[test]
fn an_answer_is_of_the_meeting_it_was_asked_for() {
    let (mut a, dir, ctx, jobs) = there("teams-access-another");
    let w = a.ui.event_windows[0].0;
    a.act(crate::Action::ForTeamsMeeting(w, json!({"access": {"meeting": ID, "lobby": "everyone"}})));
    let asked = asks(&jobs);
    assert_eq!(asked.len(), 1, "the first isn't answered yet");
    told(&ctx, &mut a, asked[0].0, Some(DECIDED), None);
    assert_eq!(lit(&ctx, &mut a), [WAITING, "Everyone"]);
    form(&mut a).teams_meeting_id = Some("MSpvdGhlcg==".into());
    assert!(lit(&ctx, &mut a).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// Made without what was chosen: the window says so before any invitation goes; a second press sends it.
#[test]
fn an_invitation_waits_when_the_choice_wasnt_taken() {
    let (mut a, dir, ctx, jobs) = with_the_option("teams-access-held", "Budget");
    a.session.prefs.teams_meeting_access = lobby(Lobby::OnlyMe);
    let send = settled_text_at(&ctx, &mut a, "Send", SIZE).expect("the meeting's Send");
    let t = now(&ctx) + 1.0;
    type_guest(&ctx, &mut a, ZOE, t);
    press_at(&ctx, &mut a, send, t + 0.3);
    let ask = form(&mut a).teams_wait.expect("asked for as it goes");
    assert_eq!(made_with(&jobs), [lobby(Lobby::OnlyMe)]);
    for event in [
        teams::Event::MeetingAccess { ask, access: None, error: Some(TeamsMeetingError::NotAllowed) },
        teams::Event::MeetingCreated { ask, meeting: Some(meeting()), error: None },
    ] {
        a.session.apply(MailEvent::Teams { event });
    }
    frame_at(&ctx, &mut a, vec![], t + 0.5);
    assert!(saved(&a, "Budget").is_none() && a.ui.event_windows.len() == 1, "nothing went");
    assert_eq!(form(&mut a).teams_meeting_id.as_deref(), Some(ID), "the meeting is there");
    assert!(form(&mut a).teams_send_held.is_none());
    assert!(shown(&ctx, &mut a, MADE_WITHOUT));
    click(&ctx, &mut a, "Send");
    assert_eq!(saved(&a, "Budget").expect("sent").teams_meeting_id.as_deref(), Some(ID));
    assert_eq!(creates(&jobs).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// Guests outside may wait: said when there is one, a Teams meeting, and nothing lets them in.
#[test]
fn guests_outside_are_said_to_wait_when_nothing_is_set() {
    let (mut a, dir, ctx, _) = appointment("teams-access-may-wait", "Budget");
    form(&mut a).inviting = true;
    form(&mut a).guests = format!("Ana <{ANA}>; ");
    assert!(!may_wait(&form(&mut a).clone(), &a.session), "no Teams meeting");
    click(&ctx, &mut a, "Teams Meeting");
    answer(&ctx, &mut a, Some(meeting()), None);
    assert!(shown(&ctx, &mut a, MAY_WAIT));
    let mut says = |change: &dyn Fn(&mut EventForm)| {
        let mut f = form(&mut a).clone();
        change(&mut f);
        may_wait(&f, &a.session)
    };
    use crate::pim_dialogs::EventForm;
    assert!(says(&|_| {}));
    assert!(says(&|f| (f.guests, f.optional) = (String::new(), format!("{ANA}; "))), "an optional one too");
    assert!(!says(&|f| f.guests = "Paul <paul@CONTOSO.example>; ".into()), "a colleague");
    assert!(!says(&|f| f.guests = "Ana; not an address; ".into()));
    assert!(says(&|f| f.guests = "ana@contoso.example.evil.example; ".into()));
    assert!(!says(&|f| f.can_invite = false), "someone else's meeting");
    // One there Teams wasn't asked about: nothing is known of it.
    assert!(!says(&|f| f.teams_fresh = false));
    // Chosen: they come in, or the user knows.
    for l in [Lobby::Trusted, Lobby::Everyone, Lobby::OnlyMe] {
        let mut f = form(&mut a).clone();
        f.teams_access.chosen = Some(lobby(l));
        assert!(!may_wait(&f, &a.session), "{l:?}");
        // ... unless Teams made it without.
        crate::pim_dialogs::teams_meeting::access::made_without(&mut f, Err(TeamsMeetingError::NotAllowed));
        assert!(may_wait(&f, &a.session), "{l:?}");
    }
    // Whose organisation isn't known, nobody is said to be outside.
    a.session.prefs.teams.tenant = "organizations".into();
    a.session.prefs.teams.address = String::new();
    assert!(!may_wait(&form(&mut a).clone(), &a.session));
    // Exchange Online's: the mailbox's organisation; a personal mailbox has none.
    let mut f = form(&mut a).clone();
    (f.teams_online, f.teams_online_saved, f.join) = (true, false, None);
    let account = f.account_id();
    for (email, waits) in [("me@contoso.example", true), ("me@outlook.com", false)] {
        a.session.accounts.iter_mut().find(|x| x.config.id == account).unwrap().config.email = email.into();
        assert_eq!(may_wait(&f, &a.session), waits, "{email}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Conversation, beside Join, when the meeting's is listed: it opens there, whoever made the meeting.
#[test]
fn the_meetings_conversation_opens_from_its_appointment() {
    let (mut a, dir, ctx, jobs) = there("teams-access-conversation");
    close_menu(&ctx, &mut a);
    assert!(button(&ctx, &mut a, "Conversation").is_none(), "none is listed");
    let chat = "19:meeting_a@thread.v2";
    let row = ChatRow { id: chat.into(), kind: ChatKind::Meeting, name: "Budget".into(), ..ChatRow::default() };
    a.session.apply(MailEvent::Teams { event: teams::Event::Chats { rows: vec![row] } });
    let before = jobs.borrow().len();
    assert!(button(&ctx, &mut a, "Conversation").is_some());
    assert_eq!(jobs.borrow().len(), before, "nothing is asked to show it");
    a.session.prefs.teams.signed_in = false;
    assert!(button(&ctx, &mut a, "Conversation").is_none(), "signed out");
    a.session.prefs.teams.signed_in = true;
    form(&mut a).join = Some("https://teams.microsoft.com.evil.example/l/meetup-join/19%3ameeting_a%40thread.v2/0".into());
    assert!(button(&ctx, &mut a, "Conversation").is_none(), "a link elsewhere opens nothing");
    form(&mut a).join = Some(LINK.into());
    frame_sized(&ctx, &mut a, vec![], SIZE);
    // The ribbon makes room for it first.
    settled_text_at(&ctx, &mut a, "Join meeting", SIZE).unwrap();
    let (at, _) = button(&ctx, &mut a, "Conversation").unwrap();
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert_eq!(a.session.teams.open.as_deref(), Some(chat));
    assert_eq!(a.session.module, quatrelle_engine::Module::Conversations);
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Calendar: a list each, the organisation's choice first; each keeps the other.
#[test]
fn the_options_set_the_default() {
    use crate::panes::backstage::Page;
    let size = egui::vec2(1280.0, 3000.0);
    let (mut a, dir) = app("teams-access-options");
    let ctx = egui::Context::default();
    crate::tests::tour::open_at(&mut a, Page::Options, "calendar");
    settled_text_at(&ctx, &mut a, OPTIONS_ABOUT, size).expect("the setting");
    let pick = |a: &mut MailApp, row: &str, from: &str, to: &str| {
        let y = settled_text_at(&ctx, a, row, size).expect(row).y;
        let shapes = frame_shapes(&ctx, a, vec![], size);
        let at = shapes.iter().filter_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == from => Some(t.pos + t.galley.rect.center().to_vec2()),
            _ => None,
        });
        let list = at.min_by_key(|at| (at.y - y).abs() as i64).expect(from);
        click_at(&ctx, a, list, 1, size);
        let at = settled_text_at(&ctx, a, to, size).expect(to);
        click_at(&ctx, a, at, 1, size);
    };
    assert!(a.session.prefs.teams_meeting_access.is_unset());
    pick(&mut a, "Who comes in to your Teams meetings", DECIDES, SIGNED_IN);
    assert_eq!(a.session.prefs.teams_meeting_access, lobby(Lobby::Trusted));
    pick(&mut a, "Who can present", DECIDES, "Only me");
    assert_eq!(a.session.prefs.teams_meeting_access, MeetingAccess { lobby: Some(Lobby::Trusted), presenters: Some(Presenters::OnlyMe) });
    let _ = std::fs::remove_dir_all(dir);
}

/// Every word of it is in every language, and the menu draws in each, light and dark, in a narrow window too.
#[test]
fn it_draws_in_every_language_and_width() {
    for key in [WAITING, NOT_READ, NOT_TAKEN, MADE_WITHOUT, AT_SAVE, OTHER_ACCOUNT, ELSEWHERE, OPTIONS_ABOUT] {
        for lang in Lang::all().skip(1) {
            assert_ne!(tr(lang, key), key, "{}: {key}", lang.code());
        }
    }
    let (mut a, dir, ctx, jobs) = there("teams-access-drawn");
    let first = asks(&jobs)[0].0;
    told(&ctx, &mut a, first, Some(DECIDED), None);
    for code in ["ar", "he", "de", "ru", "ja", "en"] {
        a.ui.language = code.into();
        for size in [SIZE, egui::vec2(560.0, 700.0)] {
            for _ in 0..3 {
                frame_sized(&ctx, &mut a, vec![], size);
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
