// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! New mail's notifications against a notification server of the tests' own, which speaks the
//! freedesktop specification over a socket pair (no bus, no desktop: it runs anywhere).

use std::os::unix::net::UnixStream;
use std::time::Instant;

use quatrelle_engine::model::MessageKey;
use quatrelle_engine::{MailButton, Told};

use super::*;

/// What the server was asked to show.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    title: String,
    body: String,
    actions: Vec<String>,
    sound: Option<String>,
}

#[derive(Default)]
struct Seen {
    shown: Vec<Asked>,
    closed: Vec<u32>,
    /// It keeps the numbers to itself for now.
    slow: bool,
}

/// A notification server: it numbers what it's shown from 1.
struct Server {
    bus: zbus::Connection,
    seen: Arc<Mutex<Seen>>,
}

impl Server {
    /// One that can do `can` (nothing: one still starting, which says so once it has shown a
    /// notification), and the connection to it. `hasty`: a number is told only once the
    /// notification's action `hasty` has been said to be pressed.
    fn start(can: &'static [&'static str], hasty: Option<&'static str>) -> (Server, zbus::Connection) {
        let (here, there) = UnixStream::pair().unwrap();
        let guid = zbus::Guid::generate();
        let (server, client) = zbus::block_on(async {
            let server = zbus::connection::Builder::unix_stream(here).server(guid).p2p().build();
            let client = zbus::connection::Builder::unix_stream(there).p2p().build();
            futures_lite::future::zip(server, client).await
        });
        let (server, client) = (server.unwrap(), client.unwrap());
        let seen = Arc::new(Mutex::new(Seen::default()));
        let (bus, kept) = (server.clone(), seen.clone());
        let mut calls = zbus::MessageStream::from(&server);
        std::thread::spawn(move || {
            while let Some(Ok(m)) = zbus::block_on(calls.next()) {
                let h = m.header();
                match h.member().map(|n| n.to_string()).as_deref() {
                    Some("GetCapabilities") if can.is_empty() && held(&kept).shown.is_empty() => {
                        zbus::block_on(bus.reply_error(&h, "org.freedesktop.DBus.Error.NoReply", &"starting")).unwrap();
                    }
                    Some("GetCapabilities") if can.is_empty() => zbus::block_on(bus.reply(&h, &["actions"].as_slice())).unwrap(),
                    Some("GetCapabilities") => zbus::block_on(bus.reply(&h, &can)).unwrap(),
                    Some("Notify") => {
                        type Notify = (String, u32, String, String, String, Vec<String>, HashMap<String, zbus::OwnedVariant>, i32);
                        let (app, replaces, _, title, body, actions, hints, _) = m.body().deserialize::<Notify>().unwrap();
                        let hint = |name: &str| hints.get(name).and_then(|v| v.downcast_ref::<&str>().ok().map(str::to_string));
                        assert_eq!((app.as_str(), replaces, hint("desktop-entry").as_deref()), ("Quatrelle", 0, Some("ai.storyteller.quatrelle")));
                        let sound = hint("sound-name");
                        let id = {
                            let mut seen = held(&kept);
                            seen.shown.push(Asked { title, body, actions, sound });
                            u32::try_from(seen.shown.len()).unwrap()
                        };
                        if let Some(action) = hasty {
                            say(&bus, None, "ActionInvoked", &(id, action));
                        }
                        while held(&kept).slow {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        zbus::block_on(bus.reply(&h, &id)).unwrap();
                    }
                    Some("CloseNotification") => {
                        let id = m.body().deserialize::<u32>().unwrap();
                        held(&kept).closed.push(id);
                        zbus::block_on(bus.reply(&h, &())).unwrap();
                        say(&bus, None, "NotificationClosed", &(id, 3u32));
                    }
                    _ => {}
                }
            }
        });
        (Server { bus: server, seen }, client)
    }

    fn press(&self, id: u32, action: &str) {
        say(&self.bus, None, "ActionInvoked", &(id, action));
    }

    fn shown(&self) -> Vec<Asked> {
        held(&self.seen).shown.clone()
    }

    fn closed(&self) -> Vec<u32> {
        held(&self.seen).closed.clone()
    }
}

/// A signal of the notifications' interface, `from` in its header where a bus writes the sender.
fn say(bus: &zbus::Connection, from: Option<&str>, name: &str, body: &(impl serde::Serialize + zbus::DynamicType)) {
    let mut m = zbus::Message::signal(PATH, SERVER, name);
    if let Some(from) = from {
        m = m.sender(from);
    }
    zbus::block_on(bus.send(&m.build(body).unwrap())).unwrap();
}

fn told(uid: u32) -> Told {
    let account = if uid.is_multiple_of(2) { "even" } else { "odd" };
    let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: 1, uid };
    Told { key, message_id: format!("<{uid}@x.example>"), date: 1_000 + i64::from(uid) }
}

fn note(uid: u32) -> MailNote {
    let buttons = [(MailButton::Read, "Mark as read"), (MailButton::Delete, "Delete"), (MailButton::Flag, "Flag")];
    MailNote {
        title: format!("Sender {uid}"),
        body: "<b>Hello</b>".into(),
        opens: Some(told(uid)),
        buttons: buttons.map(|(b, w)| (b, w.to_string())).into(),
        sound: true,
    }
}

/// The notifications with a server, and what the window is left.
fn with(can: &'static [&'static str], opens: bool, hasty: Option<&'static str>, locked: Locked) -> (Shared, Link, Server, Clicks) {
    let (server, client) = Server::start(can, hasty);
    let (me, clicks) = (Shared { opens, ..Default::default() }, Clicks::default());
    let link = me.link(|| Ok(client), &clicks, locked).unwrap();
    (me, link, server, clicks)
}

/// Shown now, from this thread.
fn show(me: &Shared, link: &Link, note: &MailNote, clicks: &Clicks, locked: Locked) -> Result<(), String> {
    me.show(link, note, me.leaves(note), "Open", clicks, locked)
}

fn unlocked() -> Option<bool> {
    Some(false)
}

/// Waited for: the server and the thread that listens have their own pace.
fn soon(what: &str, mut f: impl FnMut() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Long enough for what was said to have been taken in: said after it, and seen.
fn settled(me: &Shared, server: &Server, link: &Link, clicks: &Clicks) {
    let marker = 900;
    show(me, link, &note(marker), clicks, unlocked).unwrap();
    let id = u32::try_from(server.shown().len()).unwrap();
    server.press(id, "default");
    soon("the marker", || clicks.take() == Some(Some(told(marker))));
}

/// The buttons in their order and words, a click on the notification, its sound, and a sender's
/// markup shown as it was written; no button where the server draws none, no click asked for
/// where the window couldn't come forward.
#[test]
fn a_notification_has_its_buttons_where_the_server_draws_some() {
    let (me, link, server, clicks) = with(&["body", "actions"], true, None, unlocked);
    show(&me, &link, &note(1), &clicks, unlocked).unwrap();
    let all = ["default", "Open", "read", "Mark as read", "delete", "Delete", "flag", "Flag"];
    let shown = server.shown().pop().unwrap();
    assert_eq!(shown.actions, all);
    assert_eq!((shown.title.as_str(), shown.body.as_str()), ("Sender 1", "&lt;b&gt;Hello&lt;/b&gt;"));
    assert_eq!(shown.sound.as_deref(), Some("message-new-email"));
    show(&me, &link, &MailNote { buttons: Vec::new(), opens: None, sound: false, ..note(2) }, &clicks, unlocked).unwrap();
    let shown = server.shown().pop().unwrap();
    assert_eq!((shown.actions.len(), shown.sound), (0, None));

    let (me, link, server, clicks) = with(&["body"], true, None, unlocked);
    show(&me, &link, &note(1), &clicks, unlocked).unwrap();
    assert_eq!(server.shown()[0].actions, ["default", "Open"]);
    let (me, link, server, clicks) = with(&["actions"], false, None, unlocked);
    show(&me, &link, &note(1), &clicks, unlocked).unwrap();
    assert_eq!(server.shown()[0].actions, all[2..]);
}

/// A server that couldn't say yet what it draws is asked again: the next one has its buttons.
#[test]
fn a_server_still_starting_is_asked_again() {
    let (me, link, server, clicks) = with(&[], true, None, unlocked);
    show(&me, &link, &note(1), &clicks, unlocked).unwrap();
    show(&me, &link, &note(2), &clicks, unlocked).unwrap();
    assert_eq!(server.shown().iter().map(|a| a.actions.len()).collect::<Vec<_>>(), [2, 8]);
}

/// Each button is about its own notification's message, whichever was shown last; pressed, it's
/// answered once and taken back; a click opens the message.
#[test]
fn a_button_is_about_its_own_notification() {
    let (me, link, server, clicks) = with(&["actions"], true, None, unlocked);
    for uid in 1..=3 {
        show(&me, &link, &note(uid), &clicks, unlocked).unwrap();
    }
    server.press(1, "delete");
    server.press(1, "read");
    server.press(2, "flag");
    server.press(3, "default");
    soon("the click", || clicks.take() == Some(Some(told(3))));
    assert_eq!(clicks.take_mail(), [(told(1), MailButton::Delete), (told(2), MailButton::Flag)]);
    soon("taken back", || server.closed() == [1, 2, 3]);
    assert!(held(&me.up).list.is_empty());
    assert!(clicks.take_mail().is_empty(), "once");
}

/// A signal another program sends with the number of a notification, a button the notification
/// doesn't have, a number of no notification, and one of junk: nothing is done.
#[test]
fn only_the_server_and_only_its_buttons_are_believed() {
    let (me, link, server, clicks) = with(&["actions"], true, None, unlocked);
    let only_read = MailNote { buttons: vec![(MailButton::Read, "Read".into())], ..note(1) };
    show(&me, &link, &only_read, &clicks, unlocked).unwrap();
    say(&server.bus, Some(":1.666"), "ActionInvoked", &(1u32, "read"));
    say(&server.bus, Some(":1.666"), "NotificationClosed", &(1u32, 2u32));
    server.press(77, "read");
    say(&server.bus, None, "ActionInvoked", &("1", 1u32));
    say(&server.bus, None, "Something", &(1u32, "read"));
    settled(&me, &server, &link, &clicks);
    assert!(clicks.take_mail().is_empty());
    assert_eq!(held(&me.up).list.len(), 1, "still up");
    // One it doesn't have ends it without doing anything.
    server.press(1, "delete");
    settled(&me, &server, &link, &clicks);
    assert!(clicks.take_mail().is_empty());
    assert_eq!(server.closed().first(), Some(&2), "the markers alone were clicked: {:?}", server.closed());
}

/// No buttons while the computer is locked, nor when it can't be told, whatever is shown; and one
/// shown before does nothing if it's pressed then. A click still opens the message.
#[test]
fn a_locked_computer_answers_nothing() {
    static LOCKED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    fn locked() -> Option<bool> {
        match LOCKED.load(std::sync::atomic::Ordering::SeqCst) {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    let set = |n| LOCKED.store(n, std::sync::atomic::Ordering::SeqCst);
    let (me, link, server, clicks) = with(&["actions"], true, None, locked);
    show(&me, &link, &note(1), &clicks, locked).unwrap();
    assert_eq!(server.shown()[0].actions.len(), 8, "unlocked");
    for state in [1, 2] {
        set(state);
        show(&me, &link, &note(2), &clicks, locked).unwrap();
        assert_eq!(server.shown().pop().unwrap().actions, ["default", "Open"], "{state}");
    }
    server.press(1, "delete");
    settled(&me, &server, &link, &clicks);
    assert!(clicks.take_mail().is_empty(), "locked since");
    set(0);
    show(&me, &link, &note(5), &clicks, locked).unwrap();
    server.press(u32::try_from(server.shown().len()).unwrap(), "delete");
    soon("unlocked again", || clicks.take_mail() == [(told(5), MailButton::Delete)]);
}

/// A click's word is in the window's language, though another thread shows the notification.
#[test]
fn a_clicks_word_is_in_the_users_language() {
    let (server, client) = Server::start(&["actions"], None);
    let (me, clicks) = (Shared { opens: true, ..Default::default() }, Clicks::default());
    quatrelle_ui_egui::i18n::set_current(quatrelle_ui_egui::i18n::Lang::from_pref("fr"));
    me.send(&note(1), &clicks, || Ok(client), unlocked);
    soon("shown", || !server.shown().is_empty());
    assert_eq!(server.shown()[0].actions[..2], ["default", "Ouvrir"]);
    soon("on its way no more", || !held(&me.up).leaving.any());
}

/// What reading one signal breaks costs that one alone. If it's the reading itself, those up are
/// taken back, as nothing answers them any more, and the next notification has a connection, and
/// buttons that answer, again.
#[test]
fn a_breakdown_costs_no_more_than_what_broke() {
    static BREAKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn breaks() -> Option<bool> {
        assert!(!BREAKS.load(std::sync::atomic::Ordering::SeqCst), "broken on purpose");
        Some(false)
    }
    let (me, link, server, clicks) = with(&["actions"], true, None, breaks);
    for uid in 1..=2 {
        show(&me, &link, &note(uid), &clicks, unlocked).unwrap();
    }
    BREAKS.store(true, std::sync::atomic::Ordering::SeqCst);
    server.press(1, "read");
    settled(&me, &server, &link, &clicks);
    BREAKS.store(false, std::sync::atomic::Ordering::SeqCst);
    server.press(2, "read");
    soon("the next one", || clicks.take_mail() == [(told(2), MailButton::Read)]);

    show(&me, &link, &note(7), &clicks, unlocked).unwrap();
    let up = u32::try_from(server.shown().len()).unwrap();
    me.listen(|| panic!("broken on purpose"), &clicks, unlocked);
    assert!(server.closed().contains(&up) && held(&me.up).list.is_empty() && held(&me.link).is_none());
    let (again, client) = Server::start(&["actions"], None);
    let link = me.link(|| Ok(client), &clicks, unlocked).unwrap();
    show(&me, &link, &note(8), &clicks, unlocked).unwrap();
    again.press(1, "flag");
    soon("answered again", || clicks.take_mail() == [(told(8), MailButton::Flag)]);
}

/// While a number is awaited, a stranger's signals are kept in case they are its answer: a few of
/// them, and no more of each than a button's name.
#[test]
fn a_strangers_words_are_not_kept_whole() {
    let (me, _, _server, clicks) = with(&["actions"], true, None, unlocked);
    let way = me.leaves(&note(1));
    let says = |id: u32, action: &str| {
        let m = zbus::Message::signal(PATH, SERVER, "ActionInvoked").build(&(id, action)).unwrap();
        me.signal(&m, &clicks, unlocked);
    };
    says(1, &"x".repeat(1 << 20));
    assert!(held(&me.up).early.is_empty());
    for id in 2..100 {
        says(id, "delete");
    }
    assert_eq!(held(&me.up).early.len(), EARLY_MAX);
    held(&me.up).leaving.comes(way);
}

/// Sent as the window sends it, by a thread of its own, the server slower than the window: it stays
/// up, and is on its way no more. (Said to have come as soon as the window had sent it, it was
/// closed the moment it showed: its sound was heard and nothing seen.)
#[test]
fn one_sent_from_the_window_stays_up() {
    let (me, _link, server, clicks) = with(&["actions"], true, None, unlocked);
    held(&server.seen).slow = true;
    me.send(&note(1), &clicks, || Err(zbus::Error::Unsupported), unlocked);
    soon("asked for", || server.shown().len() == 1);
    assert!(held(&me.up).leaving.any(), "on its way until its number is known");
    held(&server.seen).slow = false;
    soon("come", || !held(&me.up).leaving.any());
    soon("up", || held(&me.up).list.len() == 1);
    assert_eq!(server.closed(), Vec::<u32>::new());
    // One that can't be shown is on its way no more either.
    let nowhere = Shared::default();
    nowhere.send(&note(2), &clicks, || Err(zbus::Error::Unsupported), unlocked);
    soon("given up", || !held(&nowhere.up).leaving.any());
}

/// Taken back (its mail read, its account taken off, the window closed) before the server gave its
/// number: closed as the number comes, not left up. Another account's stays.
#[test]
fn one_taken_back_on_its_way_goes_as_it_comes() {
    let (me, link, server, clicks) = with(&["actions"], true, None, unlocked);
    let notes = MailNotes(me.clone());
    let on_its_way = |uid: u32, take_back: &dyn Fn(&MailNotes)| {
        held(&server.seen).slow = true;
        let (me, link, clicks, before) = (me.clone(), link.clone(), clicks.clone(), server.shown().len());
        let number = me.leaves(&note(uid));
        let shown = std::thread::spawn(move || me.show(&link, &note(uid), number, "Open", &clicks, unlocked));
        soon("asked for", || server.shown().len() > before);
        take_back(&notes);
        held(&server.seen).slow = false;
        shown.join().unwrap().unwrap();
        before + 1
    };
    let first = on_its_way(1, &MailNotes::withdraw);
    soon("closed", || server.closed() == [u32::try_from(first).unwrap()]);
    let second = on_its_way(2, &|n| n.withdraw_of("even"));
    soon("its account's", || server.closed().last() == Some(&u32::try_from(second).unwrap()));
    on_its_way(3, &|n| n.withdraw_of("even"));
    assert_eq!(held(&me.up).list.len(), 1, "another account's");
    assert_eq!(server.closed().len(), 2);
    // The window closes meanwhile.
    held(&server.seen).slow = true;
    let (me2, link2, clicks2) = (me.clone(), link.clone(), clicks.clone());
    let number = me.leaves(&note(4));
    std::thread::spawn(move || me2.show(&link2, &note(4), number, "Open", &clicks2, unlocked));
    soon("asked for", || server.shown().len() == 4);
    let seen = server.seen.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        held(&seen).slow = false;
    });
    drop(notes);
    soon("all closed", || server.closed().len() == 4);
    assert!(held(&me.up).list.is_empty() && !held(&me.up).leaving.any());
}

/// Pressed before the server's answer with its number has come: done all the same.
#[test]
fn a_button_pressed_before_the_number_is_known_counts() {
    let (me, link, _server, clicks) = with(&["actions"], true, Some("read"), unlocked);
    for uid in 1..=3 {
        show(&me, &link, &note(uid), &clicks, unlocked).unwrap();
        soon("pressed", || clicks.take_mail() == [(told(uid), MailButton::Read)]);
    }
    let notes = held(&me.up);
    assert!(notes.list.is_empty() && notes.early.is_empty());
}

/// Taken back together once the mail is read, the oldest past the bound as they come, and all as
/// the window goes; the server gone, nothing is waited for.
#[test]
fn they_are_taken_back() {
    let (me, link, server, clicks) = with(&["actions"], true, None, unlocked);
    let notes = MailNotes(me.clone());
    for uid in 1..=2 {
        show(&me, &link, &note(uid), &clicks, unlocked).unwrap();
    }
    notes.withdraw_of("odd");
    soon("one account's", || server.closed() == [1]);
    notes.withdraw();
    soon("taken back", || server.closed() == [1, 2]);
    let more = u32::try_from(UP_MAX).unwrap() + 2;
    for uid in 1..=more {
        show(&me, &link, &note(uid), &clicks, unlocked).unwrap();
    }
    assert_eq!(held(&me.up).list.len(), UP_MAX);
    soon("the oldest", || server.closed()[2..] == [3, 4]);
    drop(notes);
    assert!(held(&me.up).list.is_empty());
    soon("gone with the window", || server.closed().len() == 4 + UP_MAX);

    zbus::block_on(server.bus.close()).unwrap();
    soon("the connection forgotten", || held(&me.link).is_none());
    assert!(show(&me, &link, &note(9), &clicks, unlocked).is_err());
}
