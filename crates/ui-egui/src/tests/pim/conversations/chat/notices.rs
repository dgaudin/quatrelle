// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the desktop's notifications of conversations, Talk's and Teams'. One clicked opens
//! the conversation at its message; "Reply" gives the keyboard to its box; "Mark as read" only
//! marks it; one outliving its conversation does nothing worse than show the module. With the text
//! off, only who and where. The bell in the open conversation's header says its level, is struck
//! through when nothing is told, and has the menu's choices.

use quatrelle_engine::ChatService;
use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::pim::talk::{self, TalkRoom, row_id};
use quatrelle_engine::model::pim::teams::News;

use super::talk::{from, messages, open, room, rooms, talk_app};
use super::*;
use crate::{ChatButtons, ChatNoteAction, ChatSpot, NoticesHidden};

mod page;

/// What the fake desktop was told, and what it answers.
#[derive(Default)]
struct Told {
    chats: Vec<(String, String, ChatSpot, Option<ChatButtons>, bool)>,
    plain: Vec<(String, String)>,
    answers: Vec<(ChatSpot, ChatNoteAction)>,
    /// How many times it was asked whether it hides them, and what it says.
    asked: usize,
    hidden: Option<NoticesHidden>,
}

struct Desk(Rc<RefCell<Told>>);

impl crate::Services for Desk {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn notify(&mut self, title: &str, body: &str) {
        self.0.borrow_mut().plain.push((title.into(), body.into()));
    }
    fn notify_chat(&mut self, title: &str, body: &str, about: &ChatSpot, buttons: Option<&ChatButtons>, sound: bool) {
        self.0.borrow_mut().chats.push((title.into(), body.into(), about.clone(), buttons.cloned(), sound));
    }
    fn take_chat_answers(&mut self) -> Vec<(ChatSpot, ChatNoteAction)> {
        std::mem::take(&mut self.0.borrow_mut().answers)
    }
    fn ask_notices_hidden(&mut self) {
        self.0.borrow_mut().asked += 1;
    }
    fn notices_hidden(&self) -> Option<NoticesHidden> {
        self.0.borrow().hidden
    }
}

fn desk(a: &mut MailApp) -> Rc<RefCell<Told>> {
    let told = Rc::new(RefCell::new(Told::default()));
    a.services = Box::new(Desk(told.clone()));
    told
}

fn spot(service: ChatService, chat: &str, message: &str) -> ChatSpot {
    ChatSpot { service, chat: chat.into(), message: message.into(), thread: None }
}

/// The controls a screen reader is told in a frame of `size`: name, whether it's on, where.
fn controls(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>, size: (usize, usize)) -> Vec<(String, Option<bool>, egui::Rect)> {
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0 as f32, size.1 as f32));
    let mut out = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let rect = |b: egui::accesskit::Rect| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
    nodes
        .iter()
        .filter(|(_, n)| n.supports_action(egui::accesskit::Action::Click))
        .filter_map(|(_, n)| {
            let on = n.toggled().map(|t| t == egui::accesskit::Toggled::True);
            Some((n.label().or(n.value())?.to_string(), on, rect(n.bounds()?)))
        })
        .collect()
}

/// The control named `name`, the window settled; the last drawn of several.
fn control(ctx: &egui::Context, a: &mut MailApp, name: &str, size: (usize, usize)) -> Option<(Option<bool>, egui::Rect)> {
    for _ in 0..4 {
        controls(ctx, a, vec![], size);
    }
    // A row's name can be told beside its switch: the switch is the one that says on or off.
    let mut found: Vec<_> = controls(ctx, a, vec![], size).into_iter().filter(|(n, _, _)| n == name).collect();
    found.sort_by_key(|(_, on, _)| on.is_some());
    found.pop().map(|(_, on, r)| (on, r))
}

/// A click on the control named `name`.
fn press(ctx: &egui::Context, a: &mut MailApp, name: &str, size: (usize, usize)) {
    let Some((_, r)) = control(ctx, a, name, size) else {
        panic!("no {name:?} among {:?}", controls(ctx, a, vec![], size).into_iter().map(|c| c.0).collect::<Vec<_>>())
    };
    click_at(ctx, a, r.center(), 1, egui::vec2(size.0 as f32, size.1 as f32));
}

/// Talk with rooms Agenda (r1, three messages, two unread) and Budget (r2), none open.
fn talk_with_rooms(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>, Rc<RefCell<Told>>) {
    let (mut a, dir, jobs) = talk_app(name);
    rooms(&mut a, "sample", vec![TalkRoom { unread: 2, ..room("r1", "Agenda", NOW - 60) }, room("r2", "Budget", NOW - 120)], vec![]);
    let told = desk(&mut a);
    (a, dir, jobs, told)
}

/// A few wakes and frames, the keyboard's way to the box included.
fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..4 {
        a.logic(ctx);
        frame(ctx, a, vec![]);
    }
}

/// Clicked, a Talk notification opens its conversation and asks for the messages around its own.
#[test]
fn a_talk_notification_opens_at_its_message() {
    let (mut a, dir, jobs, told) = talk_with_rooms("notices-talk-open");
    a.session.module = quatrelle_engine::Module::Mail;
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    let row = row_id("sample", "r1");
    told.borrow_mut().answers.push((spot(ChatService::Talk, &row, "42"), ChatNoteAction::Open));
    settle(&ctx, &mut a);
    assert_eq!(a.session.module, quatrelle_engine::Module::Talk);
    assert_eq!(a.session.talk_chats.open.as_deref(), Some(row.as_str()));
    let at = |j: &Job| matches!(j, Job::Talk { job: talk::Job::OpenAt { room, message: 42, .. } } if room == "r1");
    assert_eq!(jobs.borrow().iter().filter(|j| at(j)).count(), 1, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// One said in a thread opens its conversation, then the thread, at the message; "Reply" gives the
/// keyboard to the thread's box. Where threads aren't, or for one named by no number, it is a
/// conversation's as any other.
#[test]
fn a_notification_of_a_thread_opens_the_thread() {
    use quatrelle_engine::model::pim::talk::written;
    let (mut a, dir, jobs, told) = talk_with_rooms("notices-talk-thread");
    a.session.module = quatrelle_engine::Module::Mail;
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    let row = row_id("sample", "r1");
    let there = |thread: &str| ChatSpot { thread: Some(thread.into()), ..spot(ChatService::Talk, &row, "7") };
    let opened_at =
        |jobs: &Shared<Job>| jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job: talk::Job::OpenAt { message: 7, .. } })).count();
    // Without threads: at its message, in the conversation.
    told.borrow_mut().answers.push((there("5"), ChatNoteAction::Reply));
    settle(&ctx, &mut a);
    assert_eq!((a.session.talk_chats.open.as_deref(), opened_at(&jobs)), (Some(row.as_str()), 1));
    a.session.talk_chats.threads.apart = true;
    let caps = NextcloudCaps { talk: true, chat: true, threads: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    for odd in ["", "-5", "five", "\u{202e}5"] {
        told.borrow_mut().answers.push((there(odd), ChatNoteAction::Open));
        settle(&ctx, &mut a);
        assert!(a.session.talk_chats.thread.is_none(), "{odd:?}");
    }
    jobs.borrow_mut().clear();
    if written::OPENED {
        // From another conversation, in another module.
        a.run("talk.open", json!({"chat": row_id("sample", "r2")}));
        a.session.module = quatrelle_engine::Module::Mail;
    } else {
        let mut t = quatrelle_engine::OpenThread::default();
        t.root = 5;
        a.session.talk_chats.thread = Some(t);
    }
    told.borrow_mut().answers.push((there("5"), ChatNoteAction::Reply));
    settle(&ctx, &mut a);
    assert_eq!((a.session.module, a.session.talk_chats.open.as_deref()), (quatrelle_engine::Module::Talk, Some(row.as_str())));
    assert_eq!(a.session.talk_chats.thread.as_ref().map(|t| t.root), Some(5));
    assert_eq!(opened_at(&jobs), 0, "not in the conversation: {:?}", jobs.borrow());
    if written::OPENED {
        let at = |j: &Job| matches!(j, Job::Talk { job: talk::Job::OpenThread { room, thread: Some(5), at: Some(7), .. } } if room == "r1");
        assert_eq!(jobs.borrow().iter().filter(|j| at(j)).count(), 1, "{:?}", jobs.borrow());
    }
    frame(&ctx, &mut a, vec![Event::Text("On my way".into())]);
    settle(&ctx, &mut a);
    let mut written_in = |key: &str| crate::conversations::draft(&mut a.ui.conversations, key).text.clone();
    let its_own = crate::panes::conversations::thread_draft(&row, "5");
    assert_eq!((written_in(&its_own), written_in(&row)), ("On my way".into(), String::new()));
    let _ = std::fs::remove_dir_all(dir);
}

/// The same for Teams: the conversation is opened at the message.
#[test]
fn a_teams_notification_opens_at_its_message() {
    let (mut a, dir, jobs) = chat_app("notices-teams-open", group_row(), TEAMS_LINK, vec![]);
    a.run("teams.open", json!({"chat": null}));
    a.session.module = quatrelle_engine::Module::Mail;
    let told = desk(&mut a);
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    jobs.borrow_mut().clear();
    told.borrow_mut().answers.push((spot(ChatService::Teams, CHAT, "m7"), ChatNoteAction::Open));
    settle(&ctx, &mut a);
    assert_eq!(a.session.module, quatrelle_engine::Module::Conversations);
    assert_eq!(a.session.teams.open.as_deref(), Some(CHAT));
    let asked = format!("{:?}", jobs.borrow());
    assert!(asked.contains("\"m7\""), "{asked}");
    let _ = std::fs::remove_dir_all(dir);
}

/// "Reply" opens the conversation and what is typed next lands in its draft.
#[test]
fn reply_gives_the_keyboard_to_the_box() {
    let (mut a, dir, _, told) = talk_with_rooms("notices-reply");
    a.session.module = quatrelle_engine::Module::Mail;
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    let row = row_id("sample", "r1");
    told.borrow_mut().answers.push((spot(ChatService::Talk, &row, "3"), ChatNoteAction::Reply));
    settle(&ctx, &mut a);
    messages(&mut a, "r1", (1..=3).map(|i| from("r1", i, user("bob", "Bob"), "Lunch?")).collect());
    settle(&ctx, &mut a);
    assert_eq!(a.ui.write_in, None, "asked for only until the box has it");
    frame(&ctx, &mut a, vec![Event::Text("On my way".into())]);
    settle(&ctx, &mut a);
    let shown = texts_of(&frame_shapes(&ctx, &mut a, vec![], egui::vec2(1280.0, 800.0)));
    assert!(!texts_with(&shown, "On my way").is_empty(), "{shown:?}");
    // Clicked only, the keyboard isn't taken.
    told.borrow_mut().answers.push((spot(ChatService::Talk, &row_id("sample", "r2"), ""), ChatNoteAction::Open));
    settle(&ctx, &mut a);
    assert_eq!(a.session.talk_chats.open, Some(row_id("sample", "r2")));
    let _ = std::fs::remove_dir_all(dir);
}

/// "Mark as read" marks up to the notification's own message, and leaves the window where it is:
/// what came since (kept quiet by the quiet hours, say) has only its badge to tell of it.
#[test]
fn mark_as_read_goes_no_further_than_its_message() {
    let (mut a, dir, jobs, told) = talk_with_rooms("notices-read");
    a.session.module = quatrelle_engine::Module::Mail;
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    jobs.borrow_mut().clear();
    told.borrow_mut().answers.push((spot(ChatService::Talk, &row_id("sample", "r1"), "2"), ChatNoteAction::Read));
    // One about a conversation that is gone, or about no message (a missed call): nothing.
    told.borrow_mut().answers.push((spot(ChatService::Talk, "sample:gone", "3"), ChatNoteAction::Read));
    told.borrow_mut().answers.push((spot(ChatService::Talk, &row_id("sample", "r2"), "n7"), ChatNoteAction::Read));
    settle(&ctx, &mut a);
    assert_eq!((a.session.module, a.session.talk_chats.open.as_deref()), (quatrelle_engine::Module::Mail, None));
    let marks: Vec<Job> =
        jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job: talk::Job::MarkRead { .. } | talk::Job::Setting { .. } })).cloned().collect();
    assert_eq!(marks, [Job::Talk { job: talk::Job::MarkRead { account: "sample".into(), room: "r1".into(), last: 2 } }]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The same for Teams: the message is named to the worker, which knows its time.
#[test]
fn a_teams_notification_is_marked_read_up_to_its_message() {
    let (mut a, dir, jobs) = chat_app("notices-teams-read", ChatRow { unread: 2, ..group_row() }, TEAMS_LINK, vec![]);
    a.run("teams.open", json!({"chat": null}));
    a.session.module = quatrelle_engine::Module::Mail;
    let told = desk(&mut a);
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    jobs.borrow_mut().clear();
    told.borrow_mut().answers.push((spot(ChatService::Teams, CHAT, "m1"), ChatNoteAction::Read));
    told.borrow_mut().answers.push((spot(ChatService::Teams, CHAT, ""), ChatNoteAction::Read));
    settle(&ctx, &mut a);
    let asked: Vec<String> =
        jobs.borrow().iter().filter(|j| matches!(j, Job::Teams { job: teams::Job::Setting { .. } })).map(|j| format!("{j:?}")).collect();
    assert!(matches!(asked.as_slice(), [one] if one.contains("ReadTo {") && one.contains("\"m1\"")), "{asked:?}");
    assert_eq!(a.session.teams.row(CHAT).map(|r| r.unread), Some(2), "what is left unread is the worker's to say");
    let _ = std::fs::remove_dir_all(dir);
}

/// A notification outlives its conversation, and its message's name is anything: the module shows,
/// nothing else, nothing breaks.
#[test]
fn a_notification_of_a_conversation_gone_opens_nothing() {
    let (mut a, dir, _, told) = talk_with_rooms("notices-gone");
    a.session.module = quatrelle_engine::Module::Mail;
    let ctx = egui::Context::default();
    for (chat, message) in [("sample:gone", "3"), ("", ""), ("\u{202e}", "-1")] {
        told.borrow_mut().answers.push((spot(ChatService::Talk, chat, message), ChatNoteAction::Reply));
    }
    settle(&ctx, &mut a);
    assert_eq!((a.session.module, a.session.talk_chats.open.clone()), (quatrelle_engine::Module::Talk, None));
    assert_eq!(a.ui.write_in, None);
    // A message named by no number opens the conversation, at no message.
    told.borrow_mut().answers.push((spot(ChatService::Talk, &row_id("sample", "r2"), "not a number"), ChatNoteAction::Open));
    settle(&ctx, &mut a);
    assert_eq!(a.session.talk_chats.open, Some(row_id("sample", "r2")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Teams' news on the desktop: about its message, with the two buttons, silent unless the sound is
/// on; the text only when it's to be shown.
#[test]
fn teams_news_carry_their_message_and_their_buttons() {
    let (mut a, dir, _) = chat_app("notices-teams-news", group_row(), TEAMS_LINK, vec![]);
    a.run("teams.open", json!({"chat": null}));
    let told = desk(&mut a);
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    let news = |message: &str| News {
        chat: CHAT.into(),
        message: message.into(),
        sender: "Ana Exemple".into(),
        external: false,
        app: false,
        mentions_me: false,
        chat_name: Some("Support team".into()),
        direct: false,
        hidden: false,
        text: "Lunch at noon?".into(),
        at: NOW * 1_000,
    };
    a.session.teams_apply(teams::Event::News { news: vec![news("m1")] });
    settle(&ctx, &mut a);
    let buttons = Some(ChatButtons { reply: "Reply".into(), read: Some("Mark as read".into()) });
    let about = |m: &str| spot(ChatService::Teams, CHAT, m);
    let first = ("Ana Exemple in Support team".to_string(), "Lunch at noon?".to_string(), about("m1"), buttons.clone(), false);
    assert_eq!(std::mem::take(&mut told.borrow_mut().chats), [first]);
    a.run("notify.source", json!({"source": "teams", "text": false, "sound": true}));
    a.session.set_clock(NOW + 3_600, 0);
    a.session.teams_apply(teams::Event::News { news: vec![News { at: (NOW + 3_600) * 1_000, ..news("m2") }] });
    settle(&ctx, &mut a);
    let second = ("Ana Exemple in Support team".to_string(), "New message".to_string(), about("m2"), buttons, true);
    assert_eq!(std::mem::take(&mut told.borrow_mut().chats), [second]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A reminder with its text off says only that there is one and when; silenced with the others, it
/// isn't on the desktop at all, and its window waits in the main one.
#[test]
fn a_reminder_without_its_text_says_only_when() {
    let (mut a, dir, _, told) = talk_with_rooms("notices-reminder");
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    let day = quatrelle_engine::model::dates::day_string(NOW.div_euclid(86_400));
    let at = |s: i64| format!("{day}T{:02}:{:02}", s.div_euclid(3600).rem_euclid(24), s.div_euclid(60).rem_euclid(60));
    let told_of = |a: &mut MailApp, name: &str| {
        told.borrow_mut().plain.clear();
        a.run("event.create", json!({"summary": name, "start": at(NOW + 90), "reminder": 15}));
        settle(&ctx, a);
        told.borrow().plain.clone()
    };
    let shown = told_of(&mut a, "Dentist");
    assert!(shown.iter().any(|(t, b)| format!("{t} {b}").contains("Dentist")), "{shown:?}");
    a.run("notify.source", json!({"source": "reminders", "text": false}));
    let shown = told_of(&mut a, "Lawyer");
    assert!(!shown.is_empty() && !format!("{shown:?}").contains("Lawyer"), "{shown:?}");
    // Do not disturb lets reminders through, until it's told not to.
    a.run("notify.silence", json!({"for": "1h"}));
    assert!(!told_of(&mut a, "Bank").is_empty());
    a.run("notify.through", json!({"reminders": false}));
    assert_eq!(told_of(&mut a, "Notary"), []);
    let _ = std::fs::remove_dir_all(dir);
}

/// The bell in Talk's header: the default in words, what the server keeps for the conversation,
/// struck through when nothing is told; it opens the menu's choices, and one picked is run.
#[test]
fn the_bell_of_a_talk_conversation() {
    let (mut a, dir, _, _) = talk_with_rooms("notices-bell-talk");
    let server = |levels: bool| NextcloudCaps { talk: true, chat: true, notification_levels: levels, ..Default::default() };
    let checked = |a: &mut MailApp, levels: bool| {
        a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(server(levels)), error: None, token_user: None });
    };
    checked(&mut a, true);
    open(&mut a, "r1");
    let ctx = egui::Context::default();
    let size = (1280, 800);
    let said = |a: &mut MailApp| {
        for _ in 0..4 {
            controls(&ctx, a, vec![], size);
        }
        controls(&ctx, a, vec![], size).into_iter().map(|c| c.0).find(|n| n.starts_with("Notifications: ")).unwrap_or_default()
    };
    assert_eq!(said(&mut a), "Notifications: All messages");
    a.run("notify.source", json!({"source": "talk", "of": "direct"}));
    assert_eq!(said(&mut a), "Notifications: Direct messages and mentions");
    a.run("notify.source", json!({"source": "talk", "of": "all"}));
    assert_eq!(said(&mut a), "Notifications: All messages");
    a.run("notify.source", json!({"source": "talk", "show": false}));
    assert_eq!(said(&mut a), "Notifications: Off in File › Options › Notifications");
    a.run("notify.source", json!({"source": "talk", "show": true}));
    press(&ctx, &mut a, "Notifications: All messages", size);
    press(&ctx, &mut a, "Mentions only", size);
    assert_eq!(said(&mut a), "Notifications: Mentions only");
    // A server that keeps no level: no bell.
    checked(&mut a, false);
    assert_eq!(said(&mut a), "");
    let _ = std::fs::remove_dir_all(dir);
}

/// Teams' bell: the level kept on this computer, and the mute.
#[test]
fn the_bell_of_a_teams_conversation() {
    let (mut a, dir, _) = chat_app("notices-bell-teams", group_row(), TEAMS_LINK, vec![]);
    let ctx = egui::Context::default();
    let size = (1400, 900);
    a.run("notify.source", json!({"source": "teams", "of": "none"}));
    assert!(control(&ctx, &mut a, "Notifications: Nothing", size).is_some());
    a.run("notify.source", json!({"source": "teams", "of": "all"}));
    press(&ctx, &mut a, "Notifications: All messages", size);
    press(&ctx, &mut a, "Mute", size);
    press(&ctx, &mut a, "For 8 hours", size);
    let muted = control(&ctx, &mut a, "Notifications: Muted", size);
    assert!(muted.is_some(), "{:?}", controls(&ctx, &mut a, vec![], size).into_iter().map(|c| c.0).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(dir);
}
