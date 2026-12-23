// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Talk with threads as it is seen: one beside its conversation, their list, in a narrow
//! window, those followed, one renamed, light and dark. With `QUATRELLE_FRAME_PNG` set to a folder they
//! are painted there, to be looked at.

use quatrelle_engine::model::pim::talk::TalkPerson;
use quatrelle_engine::model::pim::teams::{Fresh, NotifyLevel, Reaction};

use super::*;

fn who(id: &str, name: &str) -> Sender {
    Sender::User { id: id.into(), name: name.into(), identity_type: None, tenant_id: None }
}

/// "Budget 2027" with its thread "Delivery", another, and conversations around it.
fn furnished(name: &str) -> (MailApp, std::path::PathBuf) {
    let (mut a, dir, _) = threaded(name, true, true);
    let caps = NextcloudCaps {
        talk: true,
        chat: true,
        threads: true,
        polls: true,
        reactions: true,
        shared_items: true,
        chat_read_status: true,
        notification_levels: true,
        edit_messages: true,
        delete_messages: true,
        ..Default::default()
    };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let (lea, bruno, ana) = (who("lea", "Léa Modèle"), who("bruno", "Bruno Modèle"), who("ana", "Ana Exemple"));
    let last = |sender: &Sender, text: &str, thread| Some(Preview { sender: sender.clone(), text: text.into(), at: 0, expires: None, thread });
    rooms(
        &mut a,
        "sample",
        vec![
            TalkRoom { preview: last(&ana, "Ana: noted, thank you", true), favorite: true, ..room("r1", "Budget 2027", NOW - 300) },
            TalkRoom { preview: last(&lea, "Léa: see you on Monday", false), unread: 2, ..room("r2", "Site meetings", NOW - 4000) },
            TalkRoom {
                kind: ChatKind::OneOnOne,
                preview: last(&bruno, "The keys are at the desk", false),
                ..room("r3", "Bruno Modèle", NOW - 90_000)
            },
        ],
        vec![],
    );
    let summary = |root: &str, title: &str, replies, ago: i64, fresh, followed| ThreadSummary {
        root: root.into(),
        title: Some(title.into()),
        replies,
        last_at: (NOW - ago) * 1000,
        last_from: ana.clone(),
        last_line: "Noted, thank you.".into(),
        fresh,
        own: followed,
        level: if followed { NotifyLevel::All } else { NotifyLevel::Default },
        followed,
    };
    let threads = vec![summary("5", "Delivery", 4, 300, Fresh::No, true), summary("2", "Purchases of the spring", 12, 7200, Fresh::Some, false)];
    a.session.talk_chats.followed.list =
        vec![(r1(), threads[0].clone()), (row_id("sample", "r2"), summary("3", "Parking", 1, 90_000, Fresh::Some, true))];
    a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads, up_to: 12 }));
    a.session.apply(talk_event(talk::Event::Threads {
        account: "sample".into(),
        room: "r2".into(),
        threads: vec![summary("3", "Parking", 1, 90_000, Fresh::Some, true)],
        up_to: 3,
    }));
    let at = |id: i64, sender: &Sender, text: &str| ChatMessage { replyable: true, ..from("r1", id, sender.clone(), text) };
    let begins = |m: ChatMessage, title: &str, replies| ChatMessage {
        thread: Some(ThreadMark { root: m.id.clone(), title: Some(title.into()), replies: Some(replies) }),
        ..m
    };
    let head = begins(at(5, &ana, "Where is the March delivery? The site needs it before the frost."), "Delivery", 4);
    messages(
        &mut a,
        "r1",
        vec![
            at(1, &lea, "Good morning, the figures of the first quarter are in the folder."),
            begins(at(2, &bruno, "Everything we buy this spring, one message each."), "Purchases of the spring", 12),
            at(4, &ana, "Thank you, I read them this afternoon."),
            head.clone(),
            at(9, &lea, "The meeting is moved to ten o'clock."),
        ],
    );
    let there = |id: i64, sender: &Sender, text: &str| ChatMessage {
        thread: Some(ThreadMark { root: "5".into(), ..Default::default() }),
        ..at(id, sender, text)
    };
    let thumbs = Reaction { emoji: "\u{1F44D}".into(), users: vec!["ana".into()], count: 1, ..Default::default() };
    let replies = vec![
        there(6, &lea, "It left yesterday, two pallets."),
        ChatMessage { reactions: vec![thumbs], ..there(7, &bruno, "They are at the gate, someone has to sign for them.") },
        there(8, &ana, "I go."),
        there(10, &lea, "Signed? The driver leaves at noon."),
    ];
    let page =
        ThreadPage { summary: a.session.talk_chats.threads_of(&r1())[0].clone(), head: Some(head), messages: replies, ..ThreadPage::default() };
    let mut t = OpenThread::default();
    t.root = 5;
    a.session.talk_chats.thread = Some(t);
    a.session.apply(talk_event(talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: 5, page: Ok(Box::new(page)) }));
    a.session.talk_chats.people = Some((r1(), vec![TalkPerson { who: lea, status: None }; 12]));
    a.session.talk_chats.people_count = 12;
    (a, dir)
}

/// A window that is painted when asked for.
#[derive(Default)]
struct Painted {
    ctx: egui::Context,
    tex: Textures,
}

impl Painted {
    /// The texts drawn in a window of `size`, in English on a dark ground, in Arabic, then in French on a
    /// light one: these last.
    fn look(&mut self, a: &mut MailApp, name: &str, size: (usize, usize)) -> Vec<(String, egui::Rect)> {
        let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
        let mut last = Vec::new();
        for (dark, theme, language) in [(true, "dark", "en"), (false, "arabic", "ar"), (false, "light", "fr")] {
            (a.ui.dark, a.ui.language) = (Some(dark), language.into());
            for _ in 0..8 {
                frame_with_size(&self.ctx, a, &mut self.tex, vec![], None, size);
            }
            let png = pictures.as_ref().map(|d| d.join(format!("fils-{name}-{theme}.png")));
            last = texts_of(&frame_with_size(&self.ctx, a, &mut self.tex, vec![], png, size).1);
        }
        a.ui.language = "en".into();
        crate::i18n::set_current(crate::i18n::Lang::EN);
        last
    }
}

/// Everything of a thread is there in both themes and in every room: nothing is left out for want of it.
#[test]
fn threads_as_they_are_seen() {
    let (mut a, dir) = furnished("talk-threads-seen");
    let mut w = Painted::default();
    if let Some(font) = std::env::var_os("QUATRELLE_FRAME_RTL_FONT").and_then(|p| std::fs::read(p).ok()) {
        crate::theme::install_fonts_with(&w.ctx, None, None, Vec::new(), Some(font));
        a.ui.fonts_ready = true;
    }
    let wide = w.look(&mut a, "beside", (1600, 900));
    for wanted in ["Budget 2027", "dans Budget 2027", "4 réponses", "Purchases of the spring", "Fils suivis"] {
        assert!(!where_is(&wide, wanted).is_empty(), "{wanted:?} in {wide:?}");
    }
    assert_eq!(where_is(&wide, "Écrivez un message").len(), 2, "{wide:?}");
    w.look(&mut a, "tight", (1120, 800));
    let narrow = w.look(&mut a, "narrow", (860, 800));
    assert_eq!((where_is(&narrow, "Écrivez un message").len(), where_is(&narrow, "dans Budget 2027").len()), (1, 1), "{narrow:?}");
    let crate::Action::Dialog(d) = crate::panes::talk::threads::renaming::open(&r1(), &a.session.talk_chats.threads_of(&r1())[0]) else {
        panic!("its window")
    };
    a.ui.dialog = Some(d);
    assert_eq!(where_is(&w.look(&mut a, "rename", (1280, 800)), "Renommer le fil").len(), 1);
    a.ui.dialog = None;
    a.session.talk_chats.thread = None;
    a.ui.conversations.threads.listed = Some(r1());
    let listed = w.look(&mut a, "list", (1440, 860));
    assert_eq!(where_is(&listed, "Ouvrir un fil…").len(), 1, "{listed:?}");
    w.look(&mut a, "list-narrow", (860, 800));
    a.ui.conversations.threads.listed = None;
    a.session.talk_chats.followed.shown = true;
    let followed = w.look(&mut a, "followed", (1280, 800));
    assert!(
        where_is(&followed, "Budget 2027 · 4 réponses").len() == 1 && where_is(&followed, "Site meetings · 1 réponse").len() == 1,
        "{followed:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
