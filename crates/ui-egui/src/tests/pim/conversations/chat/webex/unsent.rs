// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: nothing written in Webex is lost without its writer seeing it: what no conversation leads to is
//! over the list, with what can be done of it; a conversation where something isn't sent says so there;
//! closing asks; and what one person was writing doesn't stay for the next. With `QUATRELLE_FRAME_PNG` set
//! to a folder, the list is painted there, light, dark, right to left and in French.

use quatrelle_engine::model::pim::teams::{OutKind, OutState, Outgoing, Unsent};

use super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::super::{off_ribbon, settled_at, texts_with};
use super::list::{picture_fonts, says};
use super::*;
use crate::conversations::writing;

const WINDOW: (usize, usize) = (1280, 800);
const GARDEN: &str = "Uk9PTTI";

fn seen(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    let drawn = settled_at(ctx, a, WINDOW);
    off_ribbon(a, drawn)
}

fn click(ctx: &egui::Context, a: &mut MailApp, text: &str) {
    let size = egui::vec2(WINDOW.0 as f32, WINDOW.1 as f32);
    let at = settled_text_at(ctx, a, text, size).unwrap_or_else(|| panic!("no {text:?} in {:?}", seen(ctx, a)));
    click_at(ctx, a, at, 1, size);
}

fn out(seq: u64, local: &str, chat: &str, words: &str, state: OutState) -> Outgoing {
    let body = if words.is_empty() { ChatText::default() } else { para(vec![super::words(words)]) };
    Outgoing { seq, local: local.into(), chat: chat.into(), body, state, ..Outgoing::default() }
}

fn why(reason: Unsent) -> OutState {
    OutState::NotSent { reason, code: None }
}

/// The module, two spaces listed, and going out: a first message to Bruno in `state`, one of a space that is
/// gone, and one not sent in the garden.
fn app_with(name: &str, state: OutState) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir, jobs) = webex_app(name);
    says(&mut a, &jobs, webex::Event::Chats { rows: vec![space(ROOF, "Roof", 0), space(GARDEN, "Garden", 0)], whole: true });
    let outgoing = vec![
        out(3, "webex-1", "", "Shall we meet tomorrow?", state),
        out(4, "webex-2", "Uk9PTTk", "The last word", why(Unsent::Left)),
        out(5, "webex-3", GARDEN, "Thirty-five percent", why(Unsent::Refused)),
    ];
    let first = webex::First { local: "webex-1".into(), name: "Bruno Lemaire".into(), address: "bruno@studio.example".into() };
    says(&mut a, &jobs, webex::Event::Outbox { outgoing, firsts: vec![first] });
    (a, dir, jobs)
}

fn asked_of(jobs: &Shared<Job>, a: &mut MailApp) -> Vec<webex::Job> {
    a.flush_jobs();
    let mut jobs = jobs.borrow_mut();
    let start = |j: &Job| matches!(j, Job::WebexChat { job: webex::Job::Start { .. } });
    let (kept, rest): (Vec<Job>, Vec<Job>) = jobs.drain(..).partition(start);
    *jobs = kept;
    rest.into_iter().filter_map(|j| if let Job::WebexChat { job } = j { Some(job) } else { None }).collect()
}

/// A first message whose answer was lost, as the next start finds it: for whom, its words, that it may be
/// there; sent again, or let go. One of a space that is gone can be copied and let go, not sent.
#[test]
fn what_no_conversation_leads_to_is_over_the_list() {
    let (mut a, dir, jobs) = app_with("webex-unsent", why(Unsent::Unconfirmed));
    let ctx = egui::Context::default();
    let texts = seen(&ctx, &mut a);
    for wanted in ["First message to Bruno Lemaire (bruno@studio.example)", "Shall we meet tomorrow?", "Not confirmed: it may be in Webex"] {
        assert!(shown(&texts, wanted), "{wanted}: {texts:?}");
    }
    for wanted in ["In a conversation that is no longer listed", "The last word", "You're no longer in this conversation"] {
        assert!(shown(&texts, wanted), "{wanted}: {texts:?}");
    }
    let count = |texts: &[(String, egui::Rect)], text: &str| texts.iter().filter(|(t, _)| t == text).count();
    assert_eq!((count(&texts, "Retry"), count(&texts, "Delete"), count(&texts, "Copy")), (1, 2, 2), "{texts:?}");
    asked_of(&jobs, &mut a);
    click(&ctx, &mut a, "Retry");
    assert_eq!(asked_of(&jobs, &mut a), [webex::Job::Retry { local: "webex-1".into() }]);
    // On its way again, it is neither sent once more nor let go as if it weren't.
    let texts = seen(&ctx, &mut a);
    assert_eq!((count(&texts, "Retry"), count(&texts, "Sending…")), (0, 1), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What waited for a day or more says when it was written, or asked for, and leaves it to its writer: over
/// the list, and in its conversation.
#[test]
fn what_waited_for_days_says_since_when() {
    let old = || why(Unsent::Old { made: (NOW - 3 * 86_400) * 1_000 });
    let (mut a, dir, jobs) = app_with("webex-unsent-old", old());
    let ctx = egui::Context::default();
    let written = "Written on Sun 2026-10-11 and not gone yet: send it again?";
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, written), "{texts:?}");
    let edit = Outgoing { what: OutKind::Edit { message: "TQ".into(), created: 0 }, ..out(7, "webex-7", ROOF, "New words", old()) };
    let outgoing = vec![out(6, "webex-6", ROOF, "On my way", old()), edit];
    says(&mut a, &jobs, webex::Event::Outbox { outgoing, firsts: vec![] });
    a.run("webex.open", json!({"chat": ROOF}));
    let texts = seen(&ctx, &mut a);
    for wanted in ["Not sent", written, "Not edited", "Asked for on Sun 2026-10-11 and not done yet: ask again?"] {
        assert!(shown(&texts, wanted), "{wanted}: {texts:?}");
    }
    asked_of(&jobs, &mut a);
    click(&ctx, &mut a, "Retry");
    assert_eq!(asked_of(&jobs, &mut a), [webex::Job::Retry { local: "webex-7".into() }], "the last one's");
    let _ = std::fs::remove_dir_all(dir);
}

/// A conversation where something isn't sent is named over the list, and opens on a click, where it says what
/// and why; then it says it itself.
#[test]
fn a_conversation_where_something_isnt_sent_is_named() {
    let (mut a, dir, jobs) = app_with("webex-unsent-there", OutState::Sending);
    let ctx = egui::Context::default();
    let texts = seen(&ctx, &mut a);
    assert!(shown(&texts, "Garden: 1 message not sent"), "{texts:?}");
    asked_of(&jobs, &mut a);
    click(&ctx, &mut a, "Garden: 1 message not sent");
    assert_eq!(a.session.webex_chats.open.as_deref(), Some(GARDEN));
    let texts = seen(&ctx, &mut a);
    assert!(texts_with(&texts, "message not sent").is_empty() && shown(&texts, "Thirty-five percent") && shown(&texts, "Not sent"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Closing asks first about what the worker hasn't said it has, and about what it couldn't keep.
#[test]
fn closing_says_what_it_would_lose() {
    let (mut a, dir, jobs) = app_with("webex-unsent-closing", OutState::Waiting);
    assert!(!a.ask_about_lost(false), "on the disk, all of it goes at the next start");
    a.run("webex.open", json!({"chat": ROOF}));
    a.run("webex.send", json!({"chat": ROOF, "text": "Just now"}));
    assert!(a.ask_about_lost(false) && matches!(a.ui.dialog, Some(Dialog::LostOnClose { sending: 1, .. })), "{:?}", a.ui.dialog);
    a.ui.dialog = None;
    let going = a.session.webex_chats.outgoing[0].clone();
    says(&mut a, &jobs, webex::Event::Outbox { outgoing: vec![Outgoing { state: why(Unsent::NotKept), ..going }], firsts: vec![] });
    assert!(a.ask_about_lost(false));
    let ctx = egui::Context::default();
    let texts = settled_at(&ctx, &mut a, WINDOW);
    assert!(!texts_with(&texts, "Webex messages not sent, held in memory only: 1").is_empty(), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Someone else signs in: what the one before was writing in a space, which the two may share, isn't there to
/// go under the other's name. The same person again finds it.
#[test]
fn what_was_being_written_goes_with_its_writer() {
    let (mut a, dir, ctx) = roof("webex-unsent-drafts", vec![]);
    let written = |a: &mut MailApp| writing::draft(&mut a.ui.conversations, ROOF).text.clone();
    let frames = |a: &mut MailApp| {
        a.logic(&ctx);
        texts(&ctx, a);
    };
    frames(&mut a);
    focus(&ctx, &mut a);
    typed(&ctx, &mut a, vec![text("Between us")]);
    assert_eq!(written(&mut a), "Between us");
    let signs_in = |a: &mut MailApp, who: WebexMe| {
        a.session.apply(MailEvent::WebexSignedIn { user: Some(who.address.clone()), me: Some(who), error: None });
        a.logic(&ctx);
        texts(&ctx, a);
    };
    signs_in(&mut a, me());
    assert_eq!(written(&mut a), "Between us");
    a.run("webex.signOut", json!({}));
    frames(&mut a);
    signs_in(&mut a, WebexMe { id: KARIM.into(), name: "Karim Exemple".into(), address: "karim@fabrikam.example".into(), org: "T1JH".into() });
    assert_eq!(written(&mut a), "");
    let _ = std::fs::remove_dir_all(dir);
}

/// What an edit going out of a gone space would be, and a message without words, are drawn too.
#[test]
fn every_kind_is_drawn() {
    let (mut a, dir, jobs) = webex_app("webex-unsent-kinds");
    let edit = Outgoing { what: OutKind::Edit { message: "TQ".into(), created: 0 }, ..out(1, "webex-1", "Uk9PTTk", "New words", OutState::Waiting) };
    let delete = Outgoing { what: OutKind::Delete { message: "TQ".into(), created: 0 }, ..out(2, "webex-2", "Uk9PTTk", "", why(Unsent::Refused)) };
    let many = (3..9).map(|n| out(n, &format!("webex-{n}"), "Uk9PTTk", "x", why(Unsent::Left)));
    says(&mut a, &jobs, webex::Event::Outbox { outgoing: [edit, delete].into_iter().chain(many).collect(), firsts: vec![] });
    let texts = seen(&egui::Context::default(), &mut a);
    for wanted in ["New words", "Editing…", "Webex refused it", "And 4 more"] {
        assert!(shown(&texts, wanted), "{wanted}: {texts:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Painted light, dark, right to left and in French.
#[test]
fn the_unsent_render() {
    let (mut a, dir, _) = app_with("webex-unsent-render", why(Unsent::Unconfirmed));
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    frame_with_size(&ctx, &mut a, &mut tex, vec![], None, WINDOW);
    picture_fonts(&ctx);
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (code, dark, name) in [("en", false, "light"), ("en", true, "dark"), ("ar", false, "ar"), ("fr", false, "fr")] {
        a.ui.dark = Some(dark);
        a.ui.language = code.into();
        for _ in 0..6 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, WINDOW);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("webex-unsent-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, WINDOW);
        let drawn = texts_of(&shapes);
        for wanted in ["Retry", "Delete", "In a conversation that is no longer listed", "Not confirmed: it may be in Webex"] {
            let wanted = crate::i18n::t(wanted);
            let at = texts_with(&drawn, wanted);
            assert!(!at.is_empty(), "{name}: {wanted:?} in {drawn:?}");
            assert!(at.iter().all(|r| r.left() >= 0.0 && r.right() <= WINDOW.0 as f32), "{name}: {wanted:?} at {at:?}");
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
