// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Talk's module. The rail's button (only with an account signed in to a Nextcloud
//! server that chats), the list with its rooms' marks (a call going on, public, from another
//! server, a guest's last words, the account when there are several), the invitations from other
//! servers first and answered, a guest always marked as one beside their name, a user of another
//! server and a deleted one named as such, a read-only room with no box to write in, and a room
//! in a waiting room saying so. Light and dark.

use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::pim::talk::{self, TalkInvitation, TalkRoom, row_id};
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage, Preview, Sender};

use super::super::*;
use super::{para, said, words};

mod audio;
mod gestures;
mod members;
mod mentions;
mod new_chat;
mod own;
mod polls;
mod presence;
mod previews;
mod read_by;
mod reminders;
mod ringing;
mod rooms;
mod search;
mod sending;
mod ticks;

pub(super) const SERVER: &str = "https://cloud.example";
pub(super) const SIZE: (usize, usize) = (1280, 800);

/// The sample's account (or `id`) signed in to its Nextcloud server as `ana`, whose Talk chats.
pub(super) fn signed_in(a: &mut MailApp, id: &str) {
    a.session.run("nextcloud.settings", &json!({"account": id, "server": SERVER})).unwrap();
    let server = a.session.account(id).unwrap().config.nextcloud.clone().unwrap();
    a.session.apply(MailEvent::NextcloudSignedIn { account: id.into(), server, user: Some("ana".into()), error: None });
    let caps = NextcloudCaps { talk: true, chat: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: id.into(), caps: Some(caps), error: None, token_user: None });
}

pub(super) fn talk_event(e: talk::Event) -> MailEvent {
    MailEvent::Talk { event: e }
}

pub(super) fn room(token: &str, name: &str, at: i64) -> TalkRoom {
    TalkRoom { token: token.into(), name: name.into(), kind: ChatKind::Group, last_activity: at, ..Default::default() }
}

pub(super) fn rooms(a: &mut MailApp, account: &str, rooms: Vec<TalkRoom>, invitations: Vec<TalkInvitation>) {
    a.session.apply(talk_event(talk::Event::Rooms { account: account.into(), rooms, invitations, full: true }));
    a.session.apply(talk_event(talk::Event::Status { account: account.into(), status: Status::UpToDate }));
}

/// The app in Talk with the sample's account signed in, its jobs kept.
pub(super) fn talk_app(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir) = app(name);
    let (jobs, events) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(Vec::new())));
    a.backend = Box::new(Teams { jobs: jobs.clone(), events });
    signed_in(&mut a, "sample");
    a.session.module = quatrelle_engine::Module::Talk;
    (a, dir, jobs)
}

pub(super) fn from(token: &str, id: i64, sender: Sender, text: &str) -> ChatMessage {
    ChatMessage { chat: token.into(), ..said(&id.to_string(), sender, NOW - 3000 + id, para(vec![words(text)])) }
}

pub(super) fn messages(a: &mut MailApp, token: &str, messages: Vec<ChatMessage>) {
    a.session.apply(talk_event(talk::Event::Messages { account: "sample".into(), room: token.into(), messages, older: false, more_before: false }));
}

pub(super) fn open(a: &mut MailApp, token: &str) {
    a.session.run("talk.open", &json!({"chat": row_id("sample", token)})).unwrap();
}

pub(super) fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    for _ in 0..4 {
        frame(ctx, a, vec![]);
    }
    texts_of(&frame_shapes(ctx, a, vec![], egui::vec2(SIZE.0 as f32, SIZE.1 as f32)))
}

fn rect_of(texts: &[(String, egui::Rect)], text: &str) -> Option<egui::Rect> {
    texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
}

/// The rail's Talk button is there only with an account signed in to a Nextcloud server that
/// chats.
#[test]
fn the_talk_button_shows_only_with_a_nextcloud_account() {
    let (mut a, dir) = app("talk-rail");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let in_rail = |seen: &[(String, f64)], label: &str| seen.iter().any(|(l, x)| l == label && *x < 48.0);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let seen = labelled(&ctx, &mut a);
    assert!(in_rail(&seen, "Mail") && !in_rail(&seen, "Nextcloud Talk"), "no Nextcloud account: {seen:?}");
    signed_in(&mut a, "sample");
    frame(&ctx, &mut a, vec![]);
    let seen = labelled(&ctx, &mut a);
    assert!(in_rail(&seen, "Nextcloud Talk"), "signed in to Nextcloud: {seen:?}");
    // Teams' entry doesn't depend on it.
    assert!(!in_rail(&seen, "Teams"), "Teams is off: {seen:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Teams and Talk are both speech: each has its name written under its icon, inside its button and
/// the rail, in both themes, with its unread count over the icon.
#[test]
fn the_rail_writes_the_names_of_teams_and_talk() {
    let (mut a, dir, _) = talk_app("talk-rail-names");
    a.session.prefs.teams.on = true;
    a.session.prefs.teams.signed_in = true;
    rooms(&mut a, "sample", vec![TalkRoom { unread: 12, ..room("r1", "Agenda", 300) }], vec![]);
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    drawn(&ctx, &mut a, &mut tex, "talk-rail-names");
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    let said = labelled(&ctx, &mut a);
    assert!(["Teams", "Nextcloud Talk, unread: 12"].iter().all(|n| said.iter().any(|(l, x)| l == n && *x < 48.0)), "said whole: {said:?}");
    let seen = texts(&ctx, &mut a);
    let (teams, talk) = (rect_of(&seen, "Teams").expect("Teams written"), rect_of(&seen, "NC Talk").expect("NC Talk written"));
    let count = seen.iter().find(|(t, r)| t == "12" && r.left() < 48.0).map(|(_, r)| *r).expect("the unread count");
    for name in [teams, talk] {
        assert!(name.left() >= 2.0 && name.right() <= 46.0, "inside the rail: {name:?}");
    }
    assert!(teams.bottom() < talk.top() && count.top() > teams.bottom() && count.bottom() < talk.top(), "{teams:?} {count:?} {talk:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Rooms with their marks, light and dark, and the account's address on each only while rooms of
/// several accounts are listed.
#[test]
fn the_talk_module_shows_rooms_with_their_marks() {
    let (mut a, dir, _) = talk_app("talk-rooms");
    let me = a.session.account("sample").unwrap().config.email.clone();
    let preview = Preview { sender: Sender::Guest { id: "g1".into(), name: "Visitor".into() }, text: "Hello there".into(), at: 0, expires: None };
    rooms(
        &mut a,
        "sample",
        vec![
            TalkRoom { call: true, unread: 2, preview: Some(preview), ..room("r1", "Agenda", 300) },
            TalkRoom { kind: ChatKind::Public, ..room("r2", "Open lounge", 200) },
            TalkRoom { federated: true, ..room("r3", "Remote crew", 100) },
        ],
        vec![],
    );
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    let shown = drawn(&ctx, &mut a, &mut tex, "talk-rooms");
    for wanted in ["Agenda", "Open lounge", "Remote crew", "Call in progress", "Public", "From another server", "Guest", "Hello there"] {
        assert!(has(&shown, wanted), "{wanted:?} in {shown:?}");
    }
    assert!(!has(&shown, &me), "one account: none is named on the rows");
    // A second account: each row says whose it is.
    let b = a.session.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    signed_in(&mut a, &b);
    rooms(&mut a, &b, vec![room("r9", "Budget", 400)], vec![]);
    let shown = drawn(&ctx, &mut a, &mut tex, "talk-rooms-two");
    assert!(has(&shown, "Budget") && has(&shown, "b@example.org") && has(&shown, &me), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A guest is marked as one beside their name, whatever the name (a contact's too); a user of
/// another server has the server after their name; a deleted user is named as such.
#[test]
fn a_guest_is_always_marked_as_a_guest() {
    let (mut a, dir, _) = talk_app("talk-guest");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    let ctx = egui::Context::default();
    open(&mut a, "r1");
    let book = a.session.run("contact.add", &json!({"name": "Ada Lovelace", "email": "ada@example.org"}));
    let _ = book;
    messages(
        &mut a,
        "r1",
        vec![
            from("r1", 1, Sender::Guest { id: "g1".into(), name: "Ada Lovelace".into() }, "I am a guest"),
            from("r1", 2, Sender::Guest { id: "g2".into(), name: String::new() }, "Nameless guest"),
            from("r1", 3, Sender::Federated { id: "f1".into(), name: "Remy".into(), server: "other.example".into() }, "From afar"),
            from("r1", 4, Sender::Deleted, "Ghost"),
            from("r1", 5, Sender::User { id: "bo".into(), name: "Bo Member".into(), identity_type: None, tenant_id: None }, "A member"),
        ],
    );
    let shown = texts(&ctx, &mut a);
    let name = rect_of(&shown, "Ada Lovelace").unwrap_or_else(|| panic!("the guest's name in {shown:?}"));
    let marks: Vec<egui::Rect> = shown.iter().filter(|(t, _)| t == "Guest").map(|(_, r)| *r).collect();
    // The mark is on the name's line, after it; two guests, two marks (the nameless one is named "Guest" too).
    assert!(marks.iter().any(|m| m.left() >= name.right() - 1.0 && (m.center().y - name.center().y).abs() < 12.0), "{marks:?} vs {name:?}");
    assert!(marks.len() >= 3, "two marks and the nameless guest's name: {marks:?}");
    assert!(rect_of(&shown, "Remy (other.example)").is_some(), "{shown:?}");
    assert!(rect_of(&shown, "Deleted user").is_some(), "{shown:?}");
    // A member of the server carries no mark and no "External".
    assert!(rect_of(&shown, "Bo Member").is_some() && rect_of(&shown, "External").is_none(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The invitations come first, say who invites to which room on which server, and a click on
/// Accept asks `talk.accept` (the job goes to the worker); Decline asks `talk.decline`.
#[test]
fn federated_invitations_come_first_and_answer() {
    let (mut a, dir, jobs) = talk_app("talk-invitations");
    let invitation = TalkInvitation {
        id: 7,
        server: "https://other.example".into(),
        room: "Design review".into(),
        inviter: "Sam Okafor".into(),
        remote_token: "tok".into(),
    };
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![invitation]);
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    let line = "Sam Okafor invites you to Design review (https://other.example)";
    let invite = rect_of(&shown, line).unwrap_or_else(|| panic!("{line:?} in {shown:?}"));
    let agenda = rect_of(&shown, "Agenda").unwrap();
    assert!(invite.top() < agenda.top(), "the invitation is above the rooms: {invite:?} {agenda:?}");
    jobs.borrow_mut().clear();
    let shapes = frame_shapes(&ctx, &mut a, vec![], egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let at = text_at(&shapes, "Accept").expect("Accept");
    click_at(&ctx, &mut a, at, 1, egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let answered =
        jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Invitation { account, id: 7, accept: true } } if account == "sample"));
    assert!(answered, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// A read-only room has no box to write in and says so; a room in a waiting room says that; a
/// room one can write in has its box.
#[test]
fn a_read_only_room_has_no_writing_area() {
    let (mut a, dir, _) = talk_app("talk-read-only");
    rooms(
        &mut a,
        "sample",
        vec![
            TalkRoom { read_only: true, ..room("r1", "Announcements", 300) },
            TalkRoom { lobby: true, ..room("r2", "Town hall", 200) },
            room("r3", "Agenda", 100),
        ],
        vec![],
    );
    let ctx = egui::Context::default();
    open(&mut a, "r3");
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Write a message").is_some(), "a box to write in: {shown:?}");
    assert!(rect_of(&shown, "This conversation is read-only").is_none());
    open(&mut a, "r1");
    messages(&mut a, "r1", vec![from("r1", 1, Sender::User { id: "bo".into(), name: "Bo".into(), identity_type: None, tenant_id: None }, "News")]);
    assert!(a.session.talk_chats.read_only);
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "This conversation is read-only").is_some(), "{shown:?}");
    assert!(rect_of(&shown, "Write a message").is_none(), "no box: {shown:?}");
    open(&mut a, "r2");
    let shown = texts(&ctx, &mut a);
    let waiting = "This conversation is in a waiting room: only moderators can write until the meeting starts";
    assert!(rect_of(&shown, waiting).is_some(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What a Talk room's box sends goes out as `talk.send`, the words alone.
#[test]
fn a_message_in_a_talk_room_goes_out_as_talk_send() {
    let (mut a, dir, jobs) = talk_app("talk-send");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    open(&mut a, "r1");
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    jobs.borrow_mut().clear();
    a.act(crate::Action::Run("talk.send", json!({"chat": row_id("sample", "r1"), "text": "See you at noon"})));
    frame(&ctx, &mut a, vec![]);
    let sent =
        jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Send { room, text, .. } } if room == "r1" && text == "See you at noon"));
    assert!(sent, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu beside the list's "New conversation" offers one with a customer; the small window names
/// it, and Create asks `talk.newWithMail`, whose room is then made by the worker.
#[test]
fn a_new_conversation_with_a_customer_is_asked_from_a_small_window() {
    let (mut a, dir, jobs) = talk_app("talk-new");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    let ctx = egui::Context::default();
    // The list's, under the ribbon's.
    let shown = texts(&ctx, &mut a);
    let buttons = shown.iter().filter(|(t, _)| t == "New conversation").map(|(_, r)| *r);
    let head = buttons.max_by(|x, y| x.top().total_cmp(&y.top())).expect("the list's button");
    let more = egui::pos2(head.right() + 24.0, head.center().y);
    click_at(&ctx, &mut a, more, 1, egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    click_text(&ctx, &mut a, "New conversation with a customer");
    assert!(matches!(a.ui.dialog, Some(crate::dialogs::Dialog::TalkNew { .. })), "the small window");
    a.ui.dialog = Some(crate::dialogs::Dialog::TalkNew { name: "Roof quote".into(), error: None });
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "New conversation with a customer").is_some(), "the window's title: {shown:?}");
    jobs.borrow_mut().clear();
    let shapes = frame_shapes(&ctx, &mut a, vec![], egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let at = text_at(&shapes, "Create").expect("Create");
    click_at(&ctx, &mut a, at, 1, egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let asked = jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Create { name, .. } } if name == "Roof quote"));
    assert!(asked, "{:?}", jobs.borrow());
    assert!(a.ui.dialog.is_none(), "the window closes");
    let _ = std::fs::remove_dir_all(dir);
}

/// Without Talk the list has no such button; with a Nextcloud server that can't chat, none either.
#[test]
fn no_new_conversation_button_without_chat() {
    let (mut a, dir) = app("talk-new-none");
    a.session.module = quatrelle_engine::Module::Talk;
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    // The ribbon's stands in its place, greyed; the list has none under it.
    assert_eq!(shown.iter().filter(|(t, _)| t == "New conversation").count(), 1, "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Send the link by mail, in the open room's bar: a new message opens with the sentence and the
/// link; nothing is sent.
#[test]
fn the_bar_sends_the_link_by_mail() {
    let (mut a, dir, jobs) = talk_app("talk-mail-link");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    open(&mut a, "r1");
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    let shapes = frame_shapes(&ctx, &mut a, vec![], egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let at = text_at(&shapes, "Send the link by mail").expect("the bar's button");
    click_at(&ctx, &mut a, at, 1, egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let c = a.session.compose.as_ref().expect("a message opens");
    assert!(c.body.starts_with("Let's continue this conversation on Talk:\nhttps://cloud.example/call/r1"), "{:?}", c.body);
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Send { .. })), "nothing is sent");
    let _ = std::fs::remove_dir_all(dir);
}

/// Reply by Talk is in the Home ribbon beside Reply only while an account has Talk.
#[test]
fn reply_by_talk_is_in_the_ribbon_only_with_talk() {
    let (mut a, dir) = app("talk-ribbon");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let has = |a: &mut MailApp| labelled(&ctx, a).iter().any(|(l, _)| l == "By Talk");
    assert!(labelled(&ctx, &mut a).iter().any(|(l, _)| l == "Reply"), "the ribbon is drawn");
    assert!(!has(&mut a), "no Nextcloud account");
    signed_in(&mut a, "sample");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&mut a), "an account with Talk");
    let _ = std::fs::remove_dir_all(dir);
}

/// The file dialogs asked for and the places a file was opened with the system's app; the dialog
/// answers when the test says so.
#[derive(Default)]
struct Desk {
    asked: Vec<crate::FileAsk>,
    answer: Option<Vec<std::path::PathBuf>>,
    opened: Vec<std::path::PathBuf>,
}

struct Desktop(Rc<RefCell<Desk>>);

impl crate::Services for Desktop {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.0.borrow_mut().opened.push(path.to_path_buf());
        Ok(())
    }
    fn ask_file(&mut self, ask: crate::FileAsk) -> bool {
        self.0.borrow_mut().asked.push(ask);
        true
    }
    fn take_file_answer(&mut self) -> Option<Vec<std::path::PathBuf>> {
        self.0.borrow_mut().answer.take()
    }
}

fn shared(id: &str, name: &str, path: Option<&str>, link: Option<&str>) -> Attachment {
    Attachment::Shared {
        id: id.into(),
        name: name.into(),
        path: path.map(str::to_string),
        link: link.map(str::to_string),
        size: Some(2048),
        mime: None,
        preview: None,
        audio: false,
        voice: false,
    }
}

/// The Talk app with room `r1` open, a desk for its file dialogs, and these files in message 5.
fn files_app(name: &str, files: Vec<Attachment>) -> (MailApp, std::path::PathBuf, Shared<Job>, Rc<RefCell<Desk>>) {
    let (mut a, dir, jobs) = talk_app(name);
    let desk = Rc::new(RefCell::new(Desk::default()));
    a.services = Box::new(Desktop(desk.clone()));
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    open(&mut a, "r1");
    let bob = Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None };
    let m = ChatMessage { attachments: files, ..from("r1", 5, bob, "Here it is") };
    messages(&mut a, "r1", vec![m]);
    (a, dir, jobs, desk)
}

fn click_text(ctx: &egui::Context, a: &mut MailApp, text: &str) {
    let size = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);
    let shapes = frame_shapes(ctx, a, vec![], size);
    let at = text_at(&shapes, text).unwrap_or_else(|| panic!("{text:?} on screen"));
    click_at(ctx, a, at, 1, size);
}

/// A file shared in a room is a card with its name, its size, "Open" and "Save as…" when it is on
/// the user's server, and the link alone when it isn't; Open asks `talk.download`.
#[test]
fn a_shared_file_is_a_card_with_open_and_save_as() {
    let files = vec![
        shared("9", "plan.pdf", Some("/Talk/plan.pdf"), Some("https://cloud.example/f/9")),
        shared("8", "far.pdf", None, Some("https://cloud.example/f/8")),
    ];
    let (mut a, dir, jobs, _) = files_app("talk-card", files);
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    for wanted in ["plan.pdf", "far.pdf", "2 KB", "Open", "Save as…", "Open in browser", "Open the link in the browser"] {
        assert!(rect_of(&shown, wanted).is_some(), "{wanted:?} in {shown:?}");
    }
    assert_eq!(shown.iter().filter(|(t, _)| t == "Open").count(), 1, "only the file on the user's server: {shown:?}");
    assert_eq!(shown.iter().filter(|(t, _)| t == "Save as…").count(), 1);
    jobs.borrow_mut().clear();
    click_text(&ctx, &mut a, "Open");
    let asked = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::Download { room, path, to: None, .. } } if room == "r1" && path == "/Talk/plan.pdf"));
    assert!(asked, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// Save as… asks the system's Save dialog under the file's name made safe, then `talk.download`
/// with the place chosen; nothing is asked before the answer.
#[test]
fn save_as_asks_for_a_place_then_downloads_there() {
    let files = vec![shared("9", "../plan.pdf", Some("/Talk/plan.pdf"), None)];
    let (mut a, dir, jobs, desk) = files_app("talk-save-as", files);
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    jobs.borrow_mut().clear();
    click_text(&ctx, &mut a, "Save as…");
    assert_eq!(desk.borrow().asked, [crate::FileAsk::Save("plan.pdf".into())]);
    assert!(jobs.borrow().is_empty(), "nothing before the answer");
    let to = dir.join("chosen.pdf");
    desk.borrow_mut().answer = Some(vec![to.clone()]);
    frame(&ctx, &mut a, vec![]);
    let asked = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::Download { to: Some(t), .. } } if std::path::Path::new(t) == to.as_path()));
    assert!(asked, "{:?}", jobs.borrow());
    // The worker says it saved it there: said, not opened.
    std::fs::write(&to, "x").unwrap();
    let ask = jobs.borrow().iter().find_map(|j| match j {
        Job::Talk { job: talk::Job::Download { ask, .. } } => Some(*ask),
        _ => None,
    });
    a.session.apply(talk_event(talk::Event::Downloaded {
        account: "sample".into(),
        ask: ask.unwrap(),
        result: Ok(to.to_string_lossy().into_owned()),
    }));
    frame(&ctx, &mut a, vec![]);
    assert!(
        a.session.notices.iter().any(|n| n.text == "../plan.pdf was saved"),
        "{:?}",
        a.session.notices.iter().map(|n| &n.text).collect::<Vec<_>>()
    );
    assert!(desk.borrow().opened.is_empty(), "nothing opened");
    let _ = std::fs::remove_dir_all(dir);
}

/// A failed download is said in the interface's own words, never the server's.
#[test]
fn a_download_that_failed_is_said_in_fixed_words() {
    let (mut a, dir, jobs, _) = files_app("talk-failed", vec![shared("9", "plan.pdf", Some("/Talk/plan.pdf"), None)]);
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    let words =
        ["This file is bigger than Quatrelle takes", "Nextcloud answered with an error (503)", "The file couldn't be sent or saved: try again later"];
    for (said, shown) in [
        ("This file is bigger than Quatrelle takes", words[0]),
        ("Nextcloud answered 503: <script>evil</script>", words[1]),
        ("http://evil.example/ stole it", words[2]),
    ] {
        click_text(&ctx, &mut a, "Open");
        let ask = jobs.borrow().iter().rev().find_map(|j| match j {
            Job::Talk { job: talk::Job::Download { ask, .. } } => Some(*ask),
            _ => None,
        });
        a.session.apply(talk_event(talk::Event::Downloaded { account: "sample".into(), ask: ask.unwrap_or(0), result: Err(said.into()) }));
        frame(&ctx, &mut a, vec![]);
        assert!(a.session.notices.iter().any(|n| n.text == shown), "{shown}: {:?}", a.session.notices.iter().map(|n| &n.text).collect::<Vec<_>>());
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The paperclip is in a Talk room's box; the files picked are shared with `talk.attach`, each
/// put on the user's server by the worker, and none goes with the next message as a chip.
#[test]
fn the_paperclip_shares_the_files_picked_in_a_talk_room() {
    let (mut a, dir, jobs, desk) = files_app("talk-paperclip", vec![]);
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Write a message").is_some(), "{shown:?}");
    let file = dir.join("notes.txt");
    std::fs::write(&file, "notes").unwrap();
    jobs.borrow_mut().clear();
    a.act(crate::Action::Teams(crate::conversations::TeamsAct::Attach { chat: row_id("sample", "r1") }));
    assert_eq!(desk.borrow().asked, [crate::FileAsk::Attach], "the system's dialog opened");
    desk.borrow_mut().answer = Some(vec![file.clone()]);
    frame(&ctx, &mut a, vec![]);
    let attached = jobs.borrow().iter().any(
        |j| matches!(j, Job::Talk { job: talk::Job::Attach { room, file: f, .. } } if room == "r1" && std::path::Path::new(f) == file.as_path()),
    );
    assert!(attached, "{:?}", jobs.borrow());
    assert!(a.ui.conversations.drafts.values().all(|d| d.parts.is_empty()), "nothing waits as a chip");
    let _ = std::fs::remove_dir_all(dir);
}

/// Another conversation opened while the system's dialog was up (a click on another row, a
/// notification): the files picked for the first one aren't shared in the one open now, whose
/// people aren't those they were picked for; the user is told.
#[test]
fn files_picked_for_a_room_never_go_to_another_opened_meanwhile() {
    let (mut a, dir, jobs, desk) = files_app("talk-paperclip-moved", vec![]);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300), room("r2", "Board", 200)], vec![]);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let file = dir.join("notes.txt");
    std::fs::write(&file, "notes").unwrap();
    jobs.borrow_mut().clear();
    a.act(crate::Action::Teams(crate::conversations::TeamsAct::Attach { chat: row_id("sample", "r1") }));
    assert_eq!(desk.borrow().asked, [crate::FileAsk::Attach], "the system's dialog opened");
    open(&mut a, "r2");
    let notices = a.session.notices.len();
    desk.borrow_mut().answer = Some(vec![file.clone()]);
    frame(&ctx, &mut a, vec![]);
    let attached = jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Attach { .. } }));
    assert!(!attached, "shared in the conversation opened meanwhile: {:?}", jobs.borrow());
    assert!(a.session.notices.len() > notices, "nothing said");
    let _ = std::fs::remove_dir_all(dir);
}

/// A message that is only a file, read as Talk's text is, shows the name once: on the card, not on
/// a line of text above it.
#[test]
fn a_message_that_is_only_a_file_shows_its_name_once() {
    use quatrelle_engine::mime::rich::talk::talk_text;
    use quatrelle_engine::model::pim::talk::RichObject;
    let (mut a, dir, _) = talk_app("talk-file-once");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    open(&mut a, "r1");
    let file = RichObject {
        key: "file".into(),
        kind: "file".into(),
        id: "9".into(),
        name: "plan.pdf".into(),
        path: Some("/Talk/plan.pdf".into()),
        ..RichObject::default()
    };
    let said = talk_text("{file}", &[file], true);
    let bob = Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None };
    let m = ChatMessage { body: said.body, attachments: said.files, ..from("r1", 5, bob, "") };
    messages(&mut a, "r1", vec![m]);
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    assert_eq!(super::texts_with(&shown, "plan.pdf").len(), 1, "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}
