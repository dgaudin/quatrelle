// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the appointment window's Talk Meeting. Its block in the notes, found whatever
//! language wrote it and only with a link of the server's; the place a meeting takes; the button
//! shown once an account has a Nextcloud server, greyed by Teams and Webex and greying them; what
//! a click asks, and what it does signed out or with several servers to choose from; and what is
//! deleted when the window leaves a meeting unsaved, saves the appointment without it, or
//! Quatrelle closes.

use std::cell::RefCell;
use std::rc::Rc;

use quatrelle_engine::model::ical::CalEvent;
use quatrelle_engine::model::{Job, NextcloudCaps, NextcloudError, TalkFields, TalkMeeting};

use super::teams_meeting::{SIZE, appointment, click};
use super::webex::button;
use super::*;
use crate::i18n::{Lang, in_every_language, set_current};
use crate::pim_dialogs::EventForm;
use crate::pim_dialogs::talk::{block_of, error_text, has_talk, leaving, remove, saved_without, take_meeting, without_block};

const SERVER: &str = "https://cloud.example.org";
const LINK: &str = "https://cloud.example.org/index.php/call/abcd1234";
/// The same conversation's token on someone else's server.
const ELSEWHERE: &str = "https://other.example.net/index.php/call/abcd1234";
const SAMPLE: &str = quatrelle_engine::sample::SAMPLE_ACCOUNT;

fn meeting() -> TalkMeeting {
    TalkMeeting { token: "abcd1234".into(), link: LINK.into() }
}

type Jobs = Rc<RefCell<Vec<Job>>>;

/// A backend that keeps the jobs it is given, and answers each Talk delete as the worker does.
struct Answering {
    jobs: Jobs,
    answers: Vec<MailEvent>,
}

impl crate::Backend for Answering {
    fn submit(&mut self, job: Job) {
        if let Job::TalkDelete { link, .. } = &job {
            self.answers.push(MailEvent::TalkDeleted { link: link.clone(), error: None });
        }
        self.jobs.borrow_mut().push(job);
    }
    fn poll(&mut self) -> Vec<MailEvent> {
        std::mem::take(&mut self.answers)
    }
}

/// The jobs from now on.
fn jobs(a: &mut MailApp) -> Jobs {
    let jobs = Rc::new(RefCell::new(Vec::new()));
    a.backend = Box::new(Answering { jobs: jobs.clone(), answers: Vec::new() });
    jobs
}

/// The Talk meetings asked for (the account whose server makes each), and the links asked to be
/// deleted.
fn creates(jobs: &Jobs) -> Vec<String> {
    jobs.borrow().iter().filter_map(|j| if let Job::TalkCreate { account, .. } = j { Some(account.id.clone()) } else { None }).collect()
}

fn deletes(jobs: &Jobs) -> Vec<String> {
    jobs.borrow().iter().filter_map(|j| if let Job::TalkDelete { link, .. } = j { Some(link.clone()) } else { None }).collect()
}

/// Account `id`'s Nextcloud server, signed in as `user` (`None`: signed out).
fn server(a: &mut MailApp, id: &str, server: Option<&str>, user: Option<&str>) {
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == id) {
        x.config.nextcloud = server.map(str::to_string);
        x.config.nextcloud_user = user.map(str::to_string);
    }
}

/// Another account, a copy of the sample's under `id` and `email`, with its Nextcloud server.
fn another(a: &mut MailApp, id: &str, email: &str, at: &str) {
    let Some(mut b) = a.session.accounts.first().cloned() else { return };
    b.config.id = id.into();
    b.config.email = email.into();
    b.config.nextcloud = Some(at.into());
    b.config.nextcloud_user = Some("ana".into());
    a.session.accounts.push(b);
}

/// An appointment called `title` in its window, Teams signed in, Webex too, and the sample
/// account's Nextcloud signed in; the jobs kept.
fn talk_appointment(name: &str, title: &str) -> (MailApp, std::path::PathBuf, egui::Context, Jobs) {
    let (mut a, dir, ctx, _) = appointment(name, title);
    a.session.prefs.webex_signed_in = true;
    a.session.prefs.webex_site = "acme.webex.com".into();
    server(&mut a, SAMPLE, Some(SERVER), Some("ana"));
    let jobs = jobs(&mut a);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    (a, dir, ctx, jobs)
}

fn form(a: &mut MailApp) -> &mut EventForm {
    &mut a.ui.event_windows[0].1
}

/// The meeting as Talk made it in this session, taken into the window.
fn made(a: &mut MailApp) {
    a.session.talk.sent.insert(LINK.into(), TalkFields::default());
    take_meeting(form(a), &meeting());
}

/// Whether the button `label` can be pressed (`None`: it isn't drawn).
fn pressable(ctx: &egui::Context, a: &mut MailApp, label: &str) -> Option<bool> {
    button(ctx, a, label).map(|b| b.1)
}

/// A frame in which the window is closed.
fn close_window(ctx: &egui::Context, a: &mut MailApp) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)),
        viewports: std::iter::once((egui::ViewportId::ROOT, egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() }))
            .collect(),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    assert!(a.ui.event_windows.is_empty(), "closed");
    frame_sized(ctx, a, vec![], SIZE);
}

/// The block's first line, in each catalog's language, followed by the link: found, and taken out
/// whole, the notes before it kept. One written in French is found by an English interface, and
/// the next meeting takes its place. The words alone, or followed by anything but a Talk link,
/// are no block.
#[test]
fn the_talk_block_is_found_in_any_language() {
    let labels = in_every_language("Join the Talk meeting:");
    assert!(labels.len() >= 10, "a line in every catalog: {labels:?}");
    for label in &labels {
        let notes = format!("Agenda\n\n{label}\n{LINK}\n");
        let b = block_of(&notes, SERVER).unwrap_or_else(|| panic!("{label:?} isn't found"));
        assert_eq!(b.link, LINK);
        assert_eq!(without_block(&notes, SERVER), "Agenda", "{label:?}");
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let mut f = EventForm { description: "Ordre du jour\n".into(), ..Default::default() };
    take_meeting(&mut f, &meeting());
    set_current(Lang::EN);
    assert!(f.description.starts_with("Ordre du jour\n\nRejoindre la réunion Talk"), "{:?}", f.description);
    assert!(block_of(&f.description, SERVER).is_some(), "read in English");
    let link = |token: &str| format!("{SERVER}/index.php/call/{token}");
    f.talk.link = None;
    take_meeting(&mut f, &TalkMeeting { token: "efgh5678".into(), link: link("efgh5678") });
    assert_eq!(f.description, format!("Ordre du jour\n\nJoin the Talk meeting:\n{}\n", link("efgh5678")), "in place of the first");
    for not_one in [format!("{}\n", labels[0]), format!("{}\nsee you there\n", labels[0]), format!("Join the meeting:\n{LINK}\n")] {
        assert!(block_of(&not_one, SERVER).is_none(), "{not_one:?}");
        assert_eq!(without_block(&not_one, SERVER), not_one);
    }
}

/// A block whose link is on another server (another host, another port, not https) is someone
/// else's: never found, never taken out, though its token is the same; taking a meeting in, or
/// removing it, leaves it as it was.
#[test]
fn a_block_with_another_servers_link_is_not_ours() {
    for other in [ELSEWHERE, "https://cloud.example.org:8443/index.php/call/abcd1234", "http://cloud.example.org/index.php/call/abcd1234"] {
        let notes = format!("Join the Talk meeting:\n{other}\n");
        assert!(block_of(&notes, SERVER).is_none(), "{other}");
        assert_eq!(without_block(&notes, SERVER), notes, "{other}");
    }
    let theirs = format!("Join the Talk meeting:\n{ELSEWHERE}\n");
    let mut f = EventForm { description: theirs.clone(), ..Default::default() };
    take_meeting(&mut f, &meeting());
    assert!(f.description.starts_with(&theirs) && f.description.ends_with(&format!("{LINK}\n")), "{:?}", f.description);
    remove(&mut f);
    assert_eq!(f.description.trim_end(), theirs.trim_end(), "theirs stays");
}

/// The meeting's link is the place when none was typed, a place typed stays; its block ends the
/// notes, and Join opens it, before and after the appointment is saved.
#[test]
fn taking_a_meeting_keeps_a_typed_place() {
    let mut f = EventForm { description: "Agenda\n".into(), ..Default::default() };
    take_meeting(&mut f, &meeting());
    assert_eq!(f.location, LINK);
    assert_eq!(f.description, format!("Agenda\n\nJoin the Talk meeting:\n{LINK}\n"));
    assert_eq!((f.join.as_deref(), f.talk.link.as_deref(), f.talk.fresh), (Some(LINK), Some(LINK), true));
    let mut f = EventForm { location: "Salle B".into(), ..Default::default() };
    take_meeting(&mut f, &meeting());
    assert_eq!(f.location, "Salle B");
    assert_eq!(f.description, format!("Join the Talk meeting:\n{LINK}\n"));
    let e = CalEvent { location: f.location.clone(), description: f.description.clone(), ..Default::default() };
    assert_eq!(e.join_link().as_deref(), Some(LINK), "what Join finds once it's saved");
}

/// Removing it takes out the block, the place that was its link (a typed one stays) and Join. One
/// made in this window is deleted at once; the saved appointment's waits for the save.
#[test]
fn removing_a_meeting_takes_out_what_it_put_in() {
    let mut f = EventForm { description: "Agenda\n".into(), ..Default::default() };
    take_meeting(&mut f, &meeting());
    f.talk.account = Some(SAMPLE.into());
    assert_eq!(remove(&mut f), Some(json!({"account": SAMPLE, "link": LINK})), "made here: deleted now");
    assert_eq!((f.description.as_str(), f.location.as_str(), f.join.as_deref()), ("Agenda", "", None));
    assert!(f.talk.link.is_none() && !f.talk.fresh);
    assert_eq!(remove(&mut f), None, "nothing left");
    let mut f = EventForm { location: "Salle B".into(), ..Default::default() };
    take_meeting(&mut f, &meeting());
    (f.talk.fresh, f.talk.saved, f.talk.account) = (false, Some(LINK.into()), Some(SAMPLE.into()));
    assert_eq!(remove(&mut f), None, "the saved appointment's: at the save");
    assert_eq!((f.description.as_str(), f.location.as_str()), ("", "Salle B"));
}

/// Talk's own words for what went wrong.
#[test]
fn a_refusal_is_said_in_quatrelles_words() {
    assert_eq!(error_text(&NextcloudError::SignIn), "Sign in to Nextcloud again");
    assert_eq!(error_text(&NextcloudError::NoTalk), "Talk isn't installed on this Nextcloud server");
    assert_eq!(error_text(&NextcloudError::Refused { status: 503, message: "busy".into() }), "Nextcloud answered 503: busy");
    assert_eq!(error_text(&NextcloudError::Failed("the connection was reset".into())), "the connection was reset");
}

/// Talk Meeting shows once an account has a Nextcloud server, and not before.
#[test]
fn the_button_shows_once_an_account_has_a_server() {
    let (mut a, dir, ctx, _) = talk_appointment("talk-shown", "Budget");
    settled_text_at(&ctx, &mut a, "Talk Meeting", SIZE).expect("the button");
    assert_eq!(pressable(&ctx, &mut a, "Talk Meeting"), Some(true));
    server(&mut a, SAMPLE, None, None);
    assert_eq!(pressable(&ctx, &mut a, "Talk Meeting"), None, "no server: no button");
    let _ = std::fs::remove_dir_all(dir);
}

/// One online meeting at a time: a Talk meeting greys Teams Meeting and Webex Meeting, saying why,
/// and a Teams or Webex meeting (a Webex room's link included) greys Talk Meeting. So does a
/// server without Talk, someone else's appointment, and a meeting it already has.
#[test]
fn teams_webex_and_talk_grey_each_other() {
    let (mut a, dir, ctx, _) = talk_appointment("talk-grey", "Budget");
    settled_text_at(&ctx, &mut a, "Talk Meeting", SIZE).expect("the button");
    for label in ["Talk Meeting", "Webex Meeting", "Teams Meeting"] {
        assert_eq!(pressable(&ctx, &mut a, label), Some(true), "{label}");
    }
    take_meeting(form(&mut a), &meeting());
    for label in ["Talk Meeting", "Webex Meeting", "Teams Meeting"] {
        assert_eq!(pressable(&ctx, &mut a, label), Some(false), "{label} with a Talk meeting");
    }
    form(&mut a).talk = Default::default();
    form(&mut a).talk.allowed = true;
    form(&mut a).webex_id = Some("w1".into());
    assert_eq!(pressable(&ctx, &mut a, "Talk Meeting"), Some(false), "Webex's meeting");
    form(&mut a).webex_id = None;
    form(&mut a).location = "https://acme.webex.com/meet/ana".into();
    assert_eq!(pressable(&ctx, &mut a, "Talk Meeting"), Some(false), "a Webex room");
    form(&mut a).location.clear();
    form(&mut a).teams_meeting_id = Some("t1".into());
    assert_eq!(pressable(&ctx, &mut a, "Talk Meeting"), Some(false), "Teams' meeting");
    form(&mut a).teams_meeting_id = None;
    assert_eq!(pressable(&ctx, &mut a, "Talk Meeting"), Some(true));
    a.session.nextcloud.accounts.entry(SAMPLE.into()).or_default().caps =
        Some(NextcloudCaps { talk: false, event_rooms: false, ..Default::default() });
    assert_eq!(pressable(&ctx, &mut a, "Talk Meeting"), Some(false), "no Talk on the server");
    a.session.nextcloud.accounts.clear();
    form(&mut a).talk.allowed = false;
    assert_eq!(pressable(&ctx, &mut a, "Talk Meeting"), Some(false), "not the user's to keep");
    form(&mut a).talk.allowed = true;
    form(&mut a).talk.wait = Some(9);
    for label in ["Talk Meeting", "Webex Meeting", "Teams Meeting"] {
        assert_eq!(pressable(&ctx, &mut a, label), Some(false), "{label} while it's made");
    }
    settled_text_at(&ctx, &mut a, "Creating the Talk meeting…", SIZE).expect("said in the window");
    let _ = std::fs::remove_dir_all(dir);
}

/// A click on a titled appointment asks the account's server for a meeting; the window waits, and
/// the answer goes into the appointment (or why not is said there).
#[test]
fn a_click_asks_and_the_answer_goes_in() {
    let (mut a, dir, ctx, jobs) = talk_appointment("talk-click", "Budget");
    click(&ctx, &mut a, "Talk Meeting");
    assert_eq!(creates(&jobs), vec![SAMPLE.to_string()]);
    let ask = form(&mut a).talk.wait.expect("waiting");
    assert_eq!(form(&mut a).talk.account.as_deref(), Some(SAMPLE));
    assert_eq!(leaving(form(&mut a)), Some(json!({"ask": ask})));
    a.session.apply(MailEvent::TalkCreated { ask, meeting: Some(meeting()), error: None });
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let f = form(&mut a);
    assert_eq!((f.talk.wait, f.talk.link.as_deref(), f.location.as_str()), (None, Some(LINK), LINK));
    assert!(f.description.ends_with(&format!("Join the Talk meeting:\n{LINK}\n")), "{:?}", f.description);
    assert_eq!(leaving(f), Some(json!({"account": SAMPLE, "link": LINK})));
    // Refused: said, nothing in the appointment.
    form(&mut a).talk = Default::default();
    form(&mut a).talk.wait = Some(77);
    a.session.talk.answers.insert(77, (SAMPLE.into(), Err(NextcloudError::SignIn)));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(form(&mut a).error.as_deref(), Some("Sign in to Nextcloud again"));
    assert!(form(&mut a).talk.link.is_none() && form(&mut a).talk.wait.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// No title: the window says so and asks nothing. Signed out: File › Info opens at the account's
/// Nextcloud, and nothing is asked either.
#[test]
fn untitled_or_signed_out_asks_nothing() {
    let (mut a, dir, ctx, jobs) = talk_appointment("talk-untitled", " ");
    click(&ctx, &mut a, "Talk Meeting");
    assert_eq!(form(&mut a).error.as_deref(), Some("A meeting needs a title and a start"));
    form(&mut a).summary = "Budget".into();
    server(&mut a, SAMPLE, Some(SERVER), None);
    click(&ctx, &mut a, "Talk Meeting");
    let b = a.ui.backstage.as_ref().expect("File is open");
    assert_eq!((b.page, b.account.as_deref()), (crate::backstage::Page::Info, Some(SAMPLE)));
    a.ui.backstage = None;
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(creates(&jobs).is_empty() && form(&mut a).talk.wait.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// The appointment's account without a server, and two others with one: the click asks which,
/// each by its address, and the meeting is made on the one chosen.
#[test]
fn several_servers_elsewhere_are_chosen_from() {
    let (mut a, dir, ctx, jobs) = talk_appointment("talk-several", "Budget");
    server(&mut a, SAMPLE, None, None);
    another(&mut a, "b2", "me@home.example", "https://cloud.home.example");
    another(&mut a, "c3", "me@club.example", "https://cloud.club.example");
    click(&ctx, &mut a, "Talk Meeting");
    assert!(creates(&jobs).is_empty(), "nothing yet: which one?");
    click(&ctx, &mut a, "New Talk meeting on me@club.example");
    assert_eq!(creates(&jobs), vec!["c3".to_string()]);
    assert_eq!(form(&mut a).talk.account.as_deref(), Some("c3"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Closed unsaved, the window deletes the meeting it made, or gives up the one on its way; saved,
/// it deletes nothing.
#[test]
fn closing_unsaved_deletes_what_the_window_made() {
    let (mut a, dir, ctx, jobs) = talk_appointment("talk-close", "Budget");
    take_meeting(form(&mut a), &meeting());
    form(&mut a).talk.account = Some(SAMPLE.into());
    close_window(&ctx, &mut a);
    assert_eq!(deletes(&jobs), vec![LINK.to_string()]);

    a.ui.dialog = Some(Dialog::new_event(&a.session, Some(NOW + 2 * 3600)));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    form(&mut a).summary = "Budget".into();
    click(&ctx, &mut a, "Talk Meeting");
    let ask = form(&mut a).talk.wait.expect("waiting");
    close_window(&ctx, &mut a);
    assert!(a.session.talk.asks.get(&ask).is_some_and(|x| x.abandoned), "given up");

    a.ui.dialog = Some(Dialog::new_event(&a.session, Some(NOW + 2 * 3600)));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    form(&mut a).summary = "Budget".into();
    made(&mut a);
    form(&mut a).talk.account = Some(SAMPLE.into());
    let (w, p) = (a.ui.event_windows[0].0, form(&mut a).params());
    assert_eq!(p["talkLink"], LINK);
    a.for_event(w, "event.create", p);
    assert!(a.ui.event_windows.is_empty(), "saved");
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(deletes(&jobs).len(), 1, "the saved one stays");
    let saved = a.session.agenda(NOW, NOW + 86_400).into_iter().find(|i| i.summary == "Budget").expect("saved");
    assert_eq!(a.session.find_event(&saved.uid).and_then(|(_, e)| e.event.talk_link.clone()).as_deref(), Some(LINK));
    let _ = std::fs::remove_dir_all(dir);
}

/// The saved appointment's meeting, taken out by Remove the Talk meeting, is deleted once the
/// appointment is saved without it; closed unsaved, it stays. A link on no server of the user's
/// any more is only taken out.
#[test]
fn saving_without_the_meeting_deletes_it() {
    for (n, how) in ["menu", "unsaved", "server gone"].into_iter().enumerate() {
        let (mut a, dir, ctx, jobs) = talk_appointment(&format!("talk-saved-{n}"), "Budget");
        made(&mut a);
        let w = a.ui.event_windows[0].0;
        let p = form(&mut a).params();
        a.for_event(w, "event.create", p);
        let saved = a.session.agenda(NOW, NOW + 86_400).into_iter().find(|i| i.summary == "Budget").expect("saved");
        a.ui.dialog = Dialog::open_event(&a.session, &saved.uid, saved.occurrence);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        let f = form(&mut a);
        assert_eq!(
            (f.talk.link.as_deref(), f.talk.saved.as_deref(), f.talk.account.as_deref(), f.talk.fresh),
            (Some(LINK), Some(LINK), Some(SAMPLE), false)
        );
        assert_eq!(leaving(f), None, "the saved one isn't the window's to delete");
        match how {
            "server gone" => {
                assert_eq!(remove(f), None);
                server(&mut a, SAMPLE, Some("https://cloud.elsewhere.example"), Some("ana"));
            }
            _ => assert_eq!(remove(f), None),
        }
        if how == "unsaved" {
            close_window(&ctx, &mut a);
            assert!(deletes(&jobs).is_empty(), "{how}");
            let _ = std::fs::remove_dir_all(dir);
            continue;
        }
        let (w, p) = (a.ui.event_windows[0].0, form(&mut a).params());
        assert_eq!(p["talkLink"], "", "{how}");
        let gone = saved_without(&a.ui.event_windows[0].1, &a.session, &p);
        a.for_event(w, "event.update", p);
        assert!(a.ui.event_windows.is_empty(), "{how}: saved");
        frame_sized(&ctx, &mut a, vec![], SIZE);
        let want = if how == "server gone" { Vec::<String>::new() } else { vec![LINK.to_string()] };
        assert_eq!(deletes(&jobs), want, "{how}");
        assert_eq!(gone.len(), want.len(), "{how}");
        assert_eq!(a.session.find_event(&saved.uid).and_then(|(_, e)| e.event.talk_link.clone()), None, "{how}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Quitting deletes the meeting an open window made, once, and stops waiting as soon as Talk
/// answers; with nothing made, it adds no wait.
#[test]
fn quitting_deletes_a_fresh_meeting_once() {
    let (mut a, dir, _ctx, jobs) = talk_appointment("talk-quit", "Budget");
    assert!(!a.talk_closing(), "nothing to wait for");
    a.session.talk.closing = false;
    take_meeting(form(&mut a), &meeting());
    form(&mut a).talk.account = Some(SAMPLE.into());
    assert!(a.talk_closing(), "the delete is on its way");
    assert_eq!(deletes(&jobs), vec![LINK.to_string()]);
    assert!(!a.talk_closing(), "answered");
    assert!(!a.talk_closing());
    assert_eq!(deletes(&jobs).len(), 1, "once");
    let _ = std::fs::remove_dir_all(dir);
}

/// Its text erased from the place and the notes (by hand, or cut with notes too long) isn't
/// Remove: the appointment keeps its meeting, saved with it, and nothing is deleted.
#[test]
fn erasing_the_meetings_text_keeps_it() {
    let (mut a, dir, ctx, jobs) = talk_appointment("talk-erased", "Budget");
    made(&mut a);
    let w = a.ui.event_windows[0].0;
    let p = form(&mut a).params();
    a.for_event(w, "event.create", p);
    let saved = a.session.agenda(NOW, NOW + 86_400).into_iter().find(|i| i.summary == "Budget").expect("saved");
    a.ui.dialog = Dialog::open_event(&a.session, &saved.uid, saved.occurrence);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let f = form(&mut a);
    (f.description, f.location) = ("Agenda".into(), String::new());
    assert!(has_talk(f), "still the appointment's");
    let (w, p) = (a.ui.event_windows[0].0, form(&mut a).params());
    assert_eq!(p["talkLink"], LINK);
    assert!(saved_without(&a.ui.event_windows[0].1, &a.session, &p).is_empty());
    a.for_event(w, "event.update", p);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(deletes(&jobs).is_empty());
    assert_eq!(a.session.find_event(&saved.uid).and_then(|(_, e)| e.event.talk_link.clone()).as_deref(), Some(LINK));
    let _ = std::fs::remove_dir_all(dir);
}

/// A window that holds a meeting it made and didn't save, and gets another (asked for before
/// this fix closed the way to it): the new one goes in, with the account that made it, and the
/// old one, which nothing would hold, is deleted.
#[test]
fn a_meeting_replaced_before_saving_is_deleted() {
    let (mut a, dir, ctx, jobs) = talk_appointment("talk-replaced", "Budget");
    made(&mut a);
    form(&mut a).talk.account = Some(SAMPLE.into());
    form(&mut a).talk.wait = Some(78);
    let other = TalkMeeting { token: "efgh5678".into(), link: LINK.replace("abcd1234", "efgh5678") };
    a.session.talk.answers.insert(78, (SAMPLE.into(), Ok(other.clone())));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let f = form(&mut a);
    assert_eq!((f.talk.link.as_deref(), f.talk.account.as_deref(), f.talk.fresh), (Some(other.link.as_str()), Some(SAMPLE), true));
    assert_eq!(deletes(&jobs), vec![LINK.to_string()]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Two accounts on the same server: a saved meeting opens as the signed-in one's; the account
/// the window holds it as (the one that made it) deletes it.
#[test]
fn two_accounts_on_one_server_follow_the_one_that_made_it() {
    let (mut a, dir, ctx, _jobs) = talk_appointment("talk-two-accounts", "Budget");
    made(&mut a);
    let w = a.ui.event_windows[0].0;
    let p = form(&mut a).params();
    a.for_event(w, "event.create", p);
    let saved = a.session.agenda(NOW, NOW + 86_400).into_iter().find(|i| i.summary == "Budget").expect("saved");
    server(&mut a, SAMPLE, Some(SERVER), None);
    another(&mut a, "zoe", "zoe@studio.example", SERVER);
    a.ui.dialog = Dialog::open_event(&a.session, &saved.uid, saved.occurrence);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(form(&mut a).talk.account.as_deref(), Some("zoe"), "the one signed in");
    // Held as the sample's (it made it): removed, the sample deletes it, though Zoe is signed in.
    form(&mut a).talk.account = Some(SAMPLE.into());
    assert_eq!(remove(form(&mut a)), None, "saved: deleted once saved without it");
    let p = form(&mut a).params();
    assert_eq!(saved_without(&a.ui.event_windows[0].1, &a.session, &p), vec![json!({"account": SAMPLE, "link": LINK})]);
    let _ = std::fs::remove_dir_all(dir);
}
