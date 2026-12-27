// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Webex's messaging in File › Options: its switch and what is kept, the one sign-in it shares
//! with the meetings, the question before its copy goes (switched off, or signed out, with how many
//! messages never went), a refusal by the organisation, and its card among the notifications. With
//! `QUATRELLE_FRAME_PNG` set to a folder, the card and the questions are painted there.

use quatrelle_engine::model::WebexError;
use quatrelle_engine::model::pim::teams::{OutKind, OutState, Outgoing, Unsent};

use super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::super::texts_with;
use super::*;

/// A window tall enough for the whole section.
const PAGE: (usize, usize) = (1280, 1900);

fn size() -> egui::Vec2 {
    egui::vec2(PAGE.0 as f32, PAGE.1 as f32)
}

fn seen(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    for _ in 0..6 {
        frame_sized(ctx, a, vec![], size());
    }
    texts_of(&frame_shapes(ctx, a, vec![], size()))
}

fn click(ctx: &egui::Context, a: &mut MailApp, text: &str) {
    let at = settled_text_at(ctx, a, text, size()).unwrap_or_else(|| panic!("no {text:?} in {:?}", seen(ctx, a)));
    click_at(ctx, a, at, 1, size());
}

/// A click on the switch named `name`, which a screen reader is told of.
fn switch(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    ctx.enable_accesskit();
    seen(ctx, a);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size())), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let at = nodes.iter().find(|(_, n)| n.toggled().is_some() && n.label() == Some(name)).and_then(|(_, n)| n.bounds());
    let at = at.unwrap_or_else(|| panic!("the switch {name:?}"));
    click_at(ctx, a, egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32), 1, size());
}

/// The card on screen, the messaging on; what Webex was asked for is forgotten.
fn card(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs) = webex_app(name);
    a.session.module = quatrelle_engine::Module::Mail;
    a.act(Action::WebexOptions);
    let ctx = egui::Context::default();
    seen(&ctx, &mut a);
    // What started the worker is kept: what it reports is told by it.
    jobs.borrow_mut().retain(|j| matches!(j, Job::WebexChat { job: webex::Job::Start { .. } }));
    (a, dir, jobs, ctx)
}

/// How the copy was let go since: `forget` of each stop, and whether Webex was signed out of.
fn ended(jobs: &Shared<Job>) -> (Vec<bool>, bool) {
    let jobs = jobs.borrow();
    let stops = jobs.iter().filter_map(|j| match j {
        Job::WebexChat { job: webex::Job::Stop { forget, .. } } => Some(*forget),
        _ => None,
    });
    (stops.collect(), jobs.iter().any(|j| matches!(j, Job::WebexSignOut)))
}

/// On, the card says what is kept and what Webex doesn't tell; not allowed yet, its one button asks for the
/// messaging's permissions, the meetings' sign-in staying what it is.
#[test]
fn the_card_asks_for_the_permissions() {
    let (mut a, dir, jobs, ctx) = card("webex-card-allow");
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "Use Webex messaging") && shown(&texts, "Signed in as ana@studio.example"), "{texts:?}");
    assert!(!texts_with(&texts, "what is read is this computer's own").is_empty(), "{texts:?}");
    assert!(!shown(&texts, "Allow messaging") && !shown(&texts, "Sign in to Webex"), "nothing to ask for: {texts:?}");
    // The meetings' sign-in alone.
    a.session.prefs.webex_chat.allowed = false;
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "Allow messaging") && shown(&texts, "Sign out"), "{texts:?}");
    click(&ctx, &mut a, "Allow messaging");
    let asked = |jobs: &Shared<Job>| jobs.borrow().iter().filter(|j| matches!(j, Job::WebexSignIn { chat: true, .. })).count();
    assert_eq!(asked(&jobs), 1, "{:?}", jobs.borrow());
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "Waiting for the browser…") && !shown(&texts, "Allow messaging"), "{texts:?}");
    assert!(a.session.prefs.webex_signed_in, "the meetings' stays");
    // Signed out altogether: one button still, for both, and why Webex's button at the window's edge
    // leads here, which nothing said (it looked as if the settings had been lost).
    a.session.webex.signing_in = false;
    a.session.prefs.webex_signed_in = false;
    let why = "Sign in to see your Webex conversations: until then, the Webex button opens this page.";
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "Sign in to Webex") && !shown(&texts, "Allow messaging") && !shown(&texts, "Sign out"), "{texts:?}");
    assert!(shown(&texts, "Not signed in") && shown(&texts, why), "{texts:?}");
    // Its sign-in lost: said, with the way back, and the copy stays.
    a.session.prefs.webex_signed_in = true;
    a.session.prefs.webex_chat.allowed = true;
    a.session.webex_chats.status = Status::SignInAgain;
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "Webex: sign in again to go on") && shown(&texts, "Sign in to Webex"), "{texts:?}");
    // Without an integration there is nothing to sign in with.
    a.session.prefs.webex_client_id.clear();
    jobs.borrow_mut().clear();
    click(&ctx, &mut a, "Sign in to Webex");
    assert_eq!(asked(&jobs), 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// Hostile: a refusal by the organisation is said with its code, in Quatrelle's words; nothing else of
/// Webex's is.
#[test]
fn a_refusal_by_the_organisation_has_its_code() {
    let (mut a, dir, _, ctx) = card("webex-card-refused");
    a.session.prefs.webex_chat.allowed = false;
    a.session.apply(MailEvent::WebexSignedIn { user: None, me: None, error: Some(WebexError::NotAllowed { code: "policy_denied".into() }) });
    for (code, said) in [
        ("en", "Your organization doesn't allow this integration (policy_denied). Ask your Webex administrator: Management › Apps › Integrations."),
        (
            "fr",
            "Votre organisation n’autorise pas cette intégration (policy_denied). Demandez à votre administrateur Webex : Management › Apps › Integrations.",
        ),
    ] {
        a.ui.language = code.into();
        let texts = seen(&ctx, &mut a);
        assert!(shown(&texts, said), "{code}: {texts:?}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}

/// Switched off, it asks whether the copy goes too, saying what in it never went; Escape leaves it all as
/// it is, the page too.
#[test]
fn switching_it_off_asks_about_the_copy() {
    for (answer, forget) in [("Keep", false), ("Delete", true)] {
        let (mut a, dir, jobs, ctx) = card("webex-card-off");
        a.session.webex_chats.unsent = 2;
        switch(&ctx, &mut a, "Use Webex messaging");
        let texts = seen(&ctx, &mut a);
        assert!(shown(&texts, "Delete the copy of the messages too?") && shown(&texts, "2 messages not sent yet are in that copy"), "{texts:?}");
        assert!(a.session.prefs.webex_chat.on && ended(&jobs) == (vec![], false), "nothing before the answer: {:?}", jobs.borrow());
        frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], size());
        assert!(!shown(&seen(&ctx, &mut a), "Keep") && a.ui.backstage.is_some() && a.session.prefs.webex_chat.on, "Escape is Cancel");
        switch(&ctx, &mut a, "Use Webex messaging");
        click(&ctx, &mut a, "Cancel");
        assert!(!shown(&seen(&ctx, &mut a), "Keep") && a.session.prefs.webex_chat.on);
        switch(&ctx, &mut a, "Use Webex messaging");
        click(&ctx, &mut a, answer);
        a.flush_jobs();
        assert_eq!((a.session.prefs.webex_chat.on, ended(&jobs)), (false, (vec![forget], false)), "{answer}: {:?}", jobs.borrow());
        assert!(!shown(&seen(&ctx, &mut a), "Keep"), "answered once");
        assert!(a.session.prefs.webex_signed_in, "the meetings' sign-in stays");
        let _ = std::fs::remove_dir_all(dir);
    }
    // Nothing was ever copied: nothing to ask.
    let (mut a, dir, _, ctx) = card("webex-card-off-none");
    a.session.prefs.webex_chat.allowed = false;
    a.session.prefs.webex_chat.me = WebexMe::default();
    switch(&ctx, &mut a, "Use Webex messaging");
    assert!(!a.session.prefs.webex_chat.on);
    let _ = std::fs::remove_dir_all(dir);
}

/// Signing out deletes the copy and what waits in it: asked first, with how many messages never went; for
/// the meetings alone, it is done at once.
#[test]
fn signing_out_says_what_is_lost() {
    let (mut a, dir, jobs, ctx) = card("webex-card-out");
    a.session.webex_chats.unsent = 3;
    let question = "The copy of your messages kept on this computer is deleted too, with your favorites and what you have read.";
    let left_alone = |a: &mut MailApp, how: &str| {
        a.flush_jobs();
        assert!(!shown(&seen(&ctx, a), question), "{how}");
        assert!(a.session.prefs.webex_signed_in && a.ui.backstage.is_some() && ended(&jobs) == (vec![], false), "{how}: {:?}", jobs.borrow());
    };
    click(&ctx, &mut a, "Sign out");
    let texts = seen(&ctx, &mut a);
    for said in ["Sign out of Webex", question, "3 messages not sent yet will be lost"] {
        assert!(shown(&texts, said), "{said}: {texts:?}");
    }
    assert!(a.session.prefs.webex_signed_in, "nothing before the answer");
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], size());
    left_alone(&mut a, "Escape");
    click(&ctx, &mut a, "Sign out");
    click(&ctx, &mut a, "Cancel");
    left_alone(&mut a, "Cancel");
    // The page left with the question asked: it doesn't come back with it.
    click(&ctx, &mut a, "Sign out");
    a.ui.backstage = None;
    seen(&ctx, &mut a);
    a.act(Action::WebexOptions);
    left_alone(&mut a, "the page left");
    // All sent: no number, still asked.
    a.session.webex_chats.unsent = 0;
    click(&ctx, &mut a, "Sign out");
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, question) && texts_with(&texts, "not sent yet").is_empty(), "{texts:?}");
    // The one drawn over the page.
    click(&ctx, &mut a, "Sign out");
    a.flush_jobs();
    assert_eq!((a.session.prefs.webex_signed_in, ended(&jobs)), (false, (vec![true], true)), "{:?}", jobs.borrow());
    assert!(!shown(&seen(&ctx, &mut a), question));
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir, jobs, ctx) = card("webex-card-out-meetings");
    a.session.prefs.webex_chat = webex::WebexChatSettings::default();
    click(&ctx, &mut a, "Sign out");
    a.flush_jobs();
    assert_eq!((a.session.prefs.webex_signed_in, ended(&jobs)), (false, (vec![], true)), "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// How many are lost is how many messages wait, in every space, those that weren't sent among them: an edit
/// or a deletion on its way isn't a message.
#[test]
fn only_messages_are_counted_as_lost() {
    let (mut a, dir, jobs, ctx) = card("webex-card-counted");
    let going = |local: &str, chat: &str, what: OutKind, state: OutState| Outgoing {
        seq: 1,
        local: local.into(),
        chat: chat.into(),
        body: Default::default(),
        mentions: Vec::new(),
        what,
        parts: Vec::new(),
        state,
        thread: None,
        title: None,
        ..Default::default()
    };
    let refused = OutState::NotSent { reason: Unsent::Refused, code: None };
    let outgoing = vec![
        going("l1", "Uk9PTTE", OutKind::Send, OutState::Waiting),
        going("l2", "Uk9PTTI", OutKind::Send, refused),
        going("l3", "Uk9PTTE", OutKind::Edit { message: "TT1".into(), created: 0 }, OutState::Waiting),
        going("l4", "Uk9PTTE", OutKind::Delete { message: "TT2".into(), created: 0 }, OutState::Waiting),
    ];
    super::list::says(&mut a, &jobs, webex::Event::Outbox { outgoing, firsts: vec![] });
    click(&ctx, &mut a, "Sign out");
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "2 messages not sent yet will be lost"), "{texts:?}");
    click(&ctx, &mut a, "Cancel");
    // Switched off, its copy kept: they are in it still, and signing out says so.
    a.run("webex.chat", json!({"on": false}));
    click(&ctx, &mut a, "Sign out");
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "2 messages not sent yet will be lost"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the worker couldn't take is in memory alone: it isn't said to be in the copy, and is lost even if the
/// copy is kept, which is said apart. One message is said as one.
#[test]
fn what_isnt_in_the_copy_is_said_apart() {
    let (mut a, dir, jobs, ctx) = card("webex-card-not-kept");
    let out = |seq: u64, local: &str, state: OutState| Outgoing { seq, local: local.into(), chat: "Uk9PTTE".into(), state, ..Default::default() };
    let refused = || OutState::NotSent { reason: Unsent::Refused, code: None };
    let ask = |a: &mut MailApp, outgoing: Vec<Outgoing>, how: &str| {
        super::list::says(a, &jobs, webex::Event::Outbox { outgoing, firsts: vec![] });
        if how == "Sign out" {
            click(&ctx, a, how)
        } else {
            switch(&ctx, a, how)
        }
        let texts = seen(&ctx, a);
        click(&ctx, a, "Cancel");
        texts
    };
    let (in_it, lost) = (
        "1 message not sent yet is in that copy",
        "1 message not sent isn't in the copy: it is held in memory only and will be lost. Copy its text first to keep it.",
    );
    let texts = ask(&mut a, vec![out(1, "l1", OutState::Waiting), out(0, "l2", refused())], "Use Webex messaging");
    assert!(shown(&texts, in_it) && shown(&texts, lost), "{texts:?}");
    let texts = ask(&mut a, vec![out(0, "l2", refused()), out(0, "l3", refused())], "Use Webex messaging");
    let two = "2 messages not sent aren't in the copy: they are held in memory only and will be lost. Copy their text first to keep it.";
    assert!(shown(&texts, two) && texts_with(&texts, "in that copy").is_empty(), "{texts:?}");
    // Signed out, all of it goes: one number.
    let texts = ask(&mut a, vec![out(0, "l2", refused())], "Sign out");
    assert!(shown(&texts, "1 message not sent yet will be lost") && texts_with(&texts, "in the copy").is_empty(), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Its card among the notifications, once it is used: its switches are its own.
#[test]
fn its_notifications_have_a_card() {
    let (mut a, dir, _, ctx) = card("webex-card-notices");
    let about = "What a conversation is set to in Quatrelle comes before what is chosen here: its bell changes it.";
    click(&ctx, &mut a, "Notifications settings");
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "Webex") && shown(&texts, about), "{texts:?}");
    let own = |a: &MailApp| a.session.prefs.chat_notify(quatrelle_engine::ChatService::Webex);
    let teams = a.session.prefs.chat_notify(quatrelle_engine::ChatService::Teams);
    assert!(own(&a).show);
    switch(&ctx, &mut a, "Show a notification for new messages");
    assert!(!own(&a).show && a.session.prefs.chat_notify(quatrelle_engine::ChatService::Teams) == teams);
    a.session.prefs.webex_chat.on = false;
    let texts = seen(&ctx, &mut a);
    // Its name is left in the column of the sections.
    let named = texts.iter().filter(|(t, _)| t == "Webex").count();
    assert!(named == 1 && !shown(&texts, about), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The page drawn with its textures kept, to be painted.
struct Painted {
    ctx: egui::Context,
    tex: Textures,
}

impl Painted {
    fn frame(&mut self, a: &mut MailApp, events: Vec<Event>, png: Option<std::path::PathBuf>) -> Vec<(String, egui::Rect)> {
        texts_of(&frame_with_size(&self.ctx, a, &mut self.tex, events, png, PAGE).1)
    }

    /// The page once it has settled, painted as `name` when pictures are asked for.
    fn settled(&mut self, a: &mut MailApp, name: &str) -> Vec<(String, egui::Rect)> {
        for _ in 0..12 {
            self.frame(a, vec![], None);
        }
        let png = std::env::var_os("QUATRELLE_FRAME_PNG").map(|d| std::path::Path::new(&d).join(format!("webex-{name}.png")));
        self.frame(a, vec![], png)
    }

    fn click(&mut self, a: &mut MailApp, pos: egui::Pos2) {
        let press = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(pos)], vec![press(true)], vec![press(false)]] {
            self.frame(a, events, None);
        }
    }
}

/// The card and its two questions, painted light, dark and right to left.
#[test]
fn the_card_renders() {
    let (mut a, dir, _) = webex_app("webex-card-render");
    a.session.module = quatrelle_engine::Module::Mail;
    a.act(Action::WebexOptions);
    a.session.webex_chats.unsent = 3;
    a.session.webex_chats.again = Some(NOW - NOW.rem_euclid(86_400) + 10 * 3_600 + 46 * 60);
    let mut page = Painted { ctx: egui::Context::default(), tex: Textures::default() };
    page.frame(&mut a, vec![], None);
    super::list::picture_fonts(&page.ctx);
    for (code, dark, name) in [("en", false, "light"), ("en", true, "dark"), ("fr", false, "fr"), ("ar", false, "ar")] {
        a.ui.dark = Some(dark);
        a.ui.language = code.into();
        // Where the last text that says it is, all of them within the page.
        let at = |texts: &[(String, egui::Rect)], text: &str| {
            let text = crate::i18n::t(text);
            let all = texts_with(texts, text);
            assert!(!all.is_empty(), "{name}: {text:?} in {texts:?}");
            assert!(all.iter().all(|r| r.left() >= 0.0 && r.right() <= PAGE.0 as f32), "{name}: {text:?} at {all:?}");
            all[all.len() - 1]
        };
        let texts = page.settled(&mut a, &format!("options-{name}"));
        let (label, out) = (at(&texts, "Use Webex messaging"), at(&texts, "Sign out"));
        // The switch is at the end of its row, over the button that signs out.
        let switch = egui::pos2(out.right() - 12.0, label.center().y + 10.0);
        let gone = "The copy of your messages kept on this computer is deleted too, with your favorites and what you have read.";
        for (what, on, said) in [
            ("off", switch, ["Stop using Webex messaging", "Delete the copy of the messages too?", "Keep"]),
            ("sign-out", out.center(), ["Sign out of Webex", gone, "Sign out"]),
        ] {
            page.click(&mut a, on);
            let texts = page.settled(&mut a, &format!("{what}-{name}"));
            for text in said {
                at(&texts, text);
            }
            page.click(&mut a, at(&texts, "Cancel").center());
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
