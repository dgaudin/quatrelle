// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a new conversation of Webex's, written in the open space's place. "To:" takes one person,
//! whom the directory finds or whose whole address is typed; Enter asks for the conversation with its
//! first message, everything staying until it is there; a failure says why, and a lost answer that it may
//! be there. Esc, or a space opened, sets it aside, apart from Teams' and Talk's. With
//! `QUATRELLE_FRAME_PNG` set to a folder, it is painted there, light, dark and in Arabic.

use quatrelle_engine::model::pim::teams::{NotCreated, Person};
use quatrelle_engine::{WebexFound, WebexStarting};

use super::*;
use crate::conversations::new_chat::{escape_webex, leave_webex, webex_found_there};
use crate::conversations::{ChatView, NEW_WEBEX, NewWebex, draft, open_new_webex};

fn person(id: &str, name: &str, address: &str, guest: bool) -> Person {
    Person { id: id.into(), name: name.into(), address: address.into(), guest, ..Default::default() }
}

fn bruno() -> Person {
    person(BRUNO, "Bruno Lemaire", "bruno@studio.example", false)
}

fn karim() -> Person {
    person(KARIM, "Karim Exemple", "karim@fabrikam.example", true)
}

/// What the directory last answered.
fn answered(a: &mut MailApp, query: &str, people: Vec<Person>, waiting: bool) {
    a.session.webex_chats.found = Some(WebexFound { ask: 1, query: query.into(), people, failed: false, waiting });
}

/// The new conversation opened, the keyboard in "To:"; no space open under it.
fn opened(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir, ctx) = roof(name, vec![]);
    open_new_webex(&a.session, &mut a.ui.conversations);
    pane(&ctx, &mut a, vec![]);
    (a, dir, ctx)
}

fn pane_of(a: &MailApp) -> &NewWebex {
    a.ui.conversations.new_webex.as_ref().expect("the new conversation's pane")
}

fn in_box(a: &mut MailApp) -> String {
    draft(&mut a.ui.conversations, NEW_WEBEX).text.clone()
}

/// "To:"'s text put there, looked up as if it was typed.
fn to(a: &mut MailApp, text: &str) {
    let n = a.ui.conversations.new_webex.as_mut().expect("open");
    n.to = text.into();
    n.look_again();
}

/// With no space open, a button begins one; what is typed in "To:" is looked up once, after a pause; the
/// person picked with Enter is alone, and the keyboard goes to the box, where Enter asks for the
/// conversation with its first message and its looks.
#[test]
fn someone_found_is_written_to() {
    let (mut a, dir, ctx) = roof("webex-new-found", vec![]);
    a.session.webex_chats.open = None;
    let at = pane(&ctx, &mut a, vec![]).text("New conversation").center();
    click(&ctx, &mut a, at);
    let seen = pane(&ctx, &mut a, vec![]);
    for wanted in ["Cancel", "To:", "A name or an address", "Write a message"] {
        assert!(seen.has(wanted), "{wanted}: {:?}", seen.texts);
    }
    let mut acts = typed(&ctx, &mut a, vec![text("bru")]);
    assert!(asked(&acts, "webex.people").is_empty(), "not at once");
    for _ in 0..60 {
        acts.extend(pane(&ctx, &mut a, vec![]).acts);
    }
    assert_eq!(asked(&acts, "webex.people"), [json!({"query": "bru"})]);
    answered(&mut a, "bru", vec![bruno(), person("", "No id", "x@studio.example", false)], false);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("Bruno Lemaire") && seen.has("bruno@studio.example") && !seen.has("No id"), "{:?}", seen.texts);
    typed(&ctx, &mut a, vec![enter()]);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("Bruno Lemaire") && !seen.has("A name or an address") && !seen.has("At most 20 people"), "one alone: {:?}", seen.texts);
    let acts = typed(&ctx, &mut a, vec![text("Hello "), key(Key::B, Modifiers::COMMAND), text("you"), enter()]);
    assert_eq!(asked(&acts, "webex.startWith"), [json!({"person": BRUNO, "text": "Hello you", "bold": [[6, 9]], "italic": []})]);
    assert_eq!(in_box(&mut a), "Hello you", "kept until it is there");
    assert!(pane_of(&a).sending);
    // Taken away: "To:" is back, with the keyboard.
    let cross = pane(&ctx, &mut a, vec![]).control("Remove: Bruno Lemaire").expect("its cross").center();
    click(&ctx, &mut a, cross);
    typed(&ctx, &mut a, vec![text("ka")]);
    assert_eq!((pane_of(&a).to.as_str(), pane_of(&a).picked.len()), ("ka", 0));
    let _ = std::fs::remove_dir_all(dir);
}

/// A whole address is offered at once, whatever the directory does, on a row that says what it is for;
/// what isn't one isn't. When the directory has it, the person is offered, not the address.
#[test]
fn a_whole_address_is_written_to() {
    let (mut a, dir, ctx) = opened("webex-new-address");
    for not in ["ana@studio", "ana@studio.example&sip=c", "Ana ana@studio.example", "@studio.example", "ana@studio.example\u{202E}"] {
        to(&mut a, not);
        pane(&ctx, &mut a, vec![]);
        let seen = pane(&ctx, &mut a, vec![]);
        assert!(!seen.texts.iter().any(|(t, _)| t.starts_with("Write to")), "{not}: {:?}", seen.texts);
    }
    to(&mut a, "karim@fabrikam.example");
    answered(&mut a, "karim@fabrikam.example", vec![], true);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.text("Write to karim@fabrikam.example").bottom() <= seen.text("Searching…").top());
    answered(&mut a, "karim@fabrikam.example", vec![karim()], false);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("Karim Exemple") && seen.has("External") && !seen.has("Write to karim@fabrikam.example"), "{:?}", seen.texts);
    answered(&mut a, "karim@fabrikam.example", vec![], false);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(!seen.has("No one found"), "{:?}", seen.texts);
    click(&ctx, &mut a, seen.text("Write to karim@fabrikam.example").center());
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("karim@fabrikam.example"), "{:?}", seen.texts);
    let acts = typed(&ctx, &mut a, vec![text("Hello"), enter()]);
    let asked = asked(&acts, "webex.startWith");
    assert_eq!(asked, [json!({"address": "karim@fabrikam.example", "text": "Hello", "bold": [], "italic": []})]);
    let _ = std::fs::remove_dir_all(dir);
}

/// An address longer than a directory's query isn't cut to another one: it is taken whole, and the
/// directory isn't asked for it.
#[test]
fn a_long_address_is_never_cut_to_another() {
    let (mut a, dir, ctx) = opened("webex-new-long");
    let long = format!("ana@{}.example.com", "studio".repeat(9));
    assert!(long.chars().count() > quatrelle_engine::model::pim::teams::PEOPLE_QUERY_CHARS);
    let mut acts = typed(&ctx, &mut a, vec![text(&long)]);
    for _ in 0..60 {
        acts.extend(pane(&ctx, &mut a, vec![]).acts);
    }
    assert!(asked(&acts, "webex.people").is_empty());
    assert_eq!(pane_of(&a).to, long);
    let acts = typed(&ctx, &mut a, vec![enter(), text("Hello"), enter()]);
    assert_eq!(asked(&acts, "webex.startWith")[0]["address"], json!(long));
    let _ = std::fs::remove_dir_all(dir);
}

/// With no one picked, the box says to choose first; "@" and a file are nothing there.
#[test]
fn no_one_picked_nothing_goes() {
    let (mut a, dir, ctx) = opened("webex-new-no-one");
    let at = pane(&ctx, &mut a, vec![]).text("Write a message").center();
    click(&ctx, &mut a, at);
    let acts = typed(&ctx, &mut a, vec![text("@"), enter()]);
    assert!(asked(&acts, "webex.startWith").is_empty());
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("Choose who to write to first") && !seen.has("Everyone"), "{:?}", seen.texts);
    let t = a.ui.tokens;
    let seen = pane_with(&ctx, &mut a, vec![], |s, u, ui, acts| {
        let mut view = ChatView::of_webex(s);
        view.can.attach = true;
        crate::conversations::writing::writing(s, &view, &mut u.conversations, ui, &t, NEW_WEBEX, acts);
    });
    assert!(seen.control("Emoji").is_some() && seen.control("Attach a file").is_none(), "no file with a first message: {:?}", seen.named);
    let _ = std::fs::remove_dir_all(dir);
}

/// While it is made everything waits; a failure says why, with all that was typed still there; a lost
/// answer isn't said to be a failure; one left from before isn't this pane's.
#[test]
fn a_failure_says_why_and_keeps_everything() {
    let (mut a, dir, ctx) = opened("webex-new-failed");
    a.session.webex_chats.starting = Some(WebexStarting::Failed { why: NotCreated::Refused });
    assert!(!pane(&ctx, &mut a, vec![]).has("Webex didn't create the conversation"), "not this one's");
    to(&mut a, "karim@fabrikam.example");
    typed(&ctx, &mut a, vec![enter(), text("Hello"), enter()]);
    a.session.webex_chats.starting = Some(WebexStarting::Waiting { local: "w-1".into() });
    let acts = typed(&ctx, &mut a, vec![enter(), text("more")]);
    assert!(asked(&acts, "webex.startWith").is_empty() && in_box(&mut a) == "Hello", "it waits");
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("Creating the conversation…"));
    click(&ctx, &mut a, seen.text("Cancel").center());
    assert_eq!(in_box(&mut a), "Hello", "Cancel waits too");
    for (why, says) in [
        (NotCreated::Refused, ["Webex didn't create the conversation", "Webex refused it"]),
        (NotCreated::Offline, ["Webex didn't create the conversation", "Webex can't be reached: a conversation is created online"]),
        (NotCreated::TooMany, ["Webex didn't create the conversation", "Another conversation is being created"]),
    ] {
        a.session.webex_chats.starting = Some(WebexStarting::Failed { why });
        let seen = pane(&ctx, &mut a, vec![]);
        assert!(says.iter().all(|s| seen.has(s)), "{why:?}: {:?}", seen.texts);
    }
    a.session.webex_chats.starting = Some(WebexStarting::Failed { why: NotCreated::Unconfirmed });
    let seen = pane(&ctx, &mut a, vec![]);
    let may_be = "The conversation may have been created: look at the list before trying again";
    assert!(seen.has(may_be) && !seen.has("Webex didn't create the conversation"), "{:?}", seen.texts);
    assert_eq!((in_box(&mut a).as_str(), pane_of(&a).picked.len()), ("Hello", 1));
    let cancel = seen.text("Cancel").center();
    click(&ctx, &mut a, cancel);
    assert!(a.ui.conversations.new_webex.is_none() && in_box(&mut a).is_empty(), "Cancel lets it go");
    let _ = std::fs::remove_dir_all(dir);
}

/// Made, or there already, the conversation takes the pane's place, what was written gone with it. Asked
/// of an engine that refuses, what was written stays, and why is said in the box.
#[test]
fn the_conversation_there_takes_its_place() {
    let (mut a, dir, ctx) = opened("webex-new-there");
    to(&mut a, "karim@fabrikam.example");
    typed(&ctx, &mut a, vec![enter(), text("Hello"), enter()]);
    // As the window runs it, refused: no such person is known here.
    a.act(Action::Run("webex.startWith", json!({"address": "not an address", "text": "Hello"})));
    assert_eq!(draft(&mut a.ui.conversations, NEW_WEBEX).said(), Some("Webex didn't create the conversation"));
    assert_eq!(in_box(&mut a), "Hello");
    assert!(!pane_of(&a).sending && !pane_of(&a).asked);
    webex_found_there(&mut a.ui.conversations);
    assert!(a.ui.conversations.new_webex.is_none() && a.ui.conversations.new_webex_aside.is_none() && in_box(&mut a).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// As the engine says it: the conversation made is shown as soon as the list has it, the pane gone with
/// what was written; one the pane didn't ask for is shown too, the pane set aside; and one the user went
/// elsewhere from meanwhile isn't.
#[test]
fn the_conversation_made_is_shown_once_it_is_listed() {
    for (asked_here, elsewhere) in [(true, false), (false, false), (true, true)] {
        let (mut a, dir, jobs) = webex_app("webex-new-made");
        let ctx = egui::Context::default();
        texts(&ctx, &mut a);
        let run = jobs.borrow().iter().find_map(|j| match j {
            Job::WebexChat { job: webex::Job::Start { run, .. } } => Some(*run),
            _ => None,
        });
        let run = run.expect("started");
        a.session.webex_apply(run, webex::Event::Chats { rows: vec![space(ROOF, "Roof", 0)], whole: true });
        a.run("webex.open", json!({"chat": ROOF}));
        open_new_webex(&a.session, &mut a.ui.conversations);
        pane(&ctx, &mut a, vec![]);
        to(&mut a, "karim@fabrikam.example");
        typed(&ctx, &mut a, vec![enter(), text("Hello")]);
        if asked_here {
            typed(&ctx, &mut a, vec![enter()]);
        }
        a.session.webex_chats.starting = Some(WebexStarting::Waiting { local: "w-1".into() });
        frame(&ctx, &mut a, vec![]);
        assert!(a.ui.conversations.new_webex.is_some(), "it waits");
        a.session.webex_apply(run, webex::Event::Started { local: "w-1".into(), result: Ok("TkVXMQ".into()) });
        frame(&ctx, &mut a, vec![]);
        let c = &a.ui.conversations;
        assert_eq!((c.new_webex.is_none(), c.new_webex_aside.is_none()), (true, asked_here));
        assert_eq!(a.session.webex_chats.open.as_deref(), Some(ROOF), "not listed yet");
        assert_eq!(in_box(&mut a), if asked_here { "" } else { "Hello" });
        if elsewhere {
            a.act(Action::Run("webex.open", json!({"chat": ROOF})));
        }
        a.session.webex_apply(run, webex::Event::Chats { rows: vec![space("TkVXMQ", "Karim Exemple", 0)], whole: false });
        frame(&ctx, &mut a, vec![]);
        frame(&ctx, &mut a, vec![]);
        assert_eq!(a.session.webex_chats.open.as_deref(), Some(if elsewhere { ROOF } else { "TkVXMQ" }));
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The ribbon's New conversation opens it.
#[test]
fn the_ribbon_opens_it() {
    let (mut a, dir, ctx) = roof("webex-new-ribbon", vec![]);
    a.ui.tab = crate::RibbonTab::Home;
    let at = texts(&ctx, &mut a).into_iter().find(|(t, _)| t == "New conversation").expect("in the ribbon").1.center();
    click_at(&ctx, &mut a, at, 1, size());
    assert!(a.ui.conversations.new_webex.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Esc empties "To:", then sets the pane aside, as does a space opened in the list; New conversation
/// brings it back, the keyboard in the box once someone is picked. Teams' and Talk's are others.
#[test]
fn it_is_set_aside_and_comes_back() {
    let (mut a, dir, ctx) = opened("webex-new-aside");
    typed(&ctx, &mut a, vec![text("bru")]);
    assert!(escape_webex(&ctx, &a.session, &mut a.ui.conversations) && pane_of(&a).to.is_empty(), "Esc empties To: first");
    to(&mut a, "karim@fabrikam.example");
    typed(&ctx, &mut a, vec![enter(), text("Hello")]);
    assert!(escape_webex(&ctx, &a.session, &mut a.ui.conversations) && a.ui.conversations.new_webex.is_none());
    assert!(!escape_webex(&ctx, &a.session, &mut a.ui.conversations), "no longer its Esc");
    open_new_webex(&a.session, &mut a.ui.conversations);
    typed(&ctx, &mut a, vec![text(" again")]);
    assert_eq!((in_box(&mut a).as_str(), pane_of(&a).picked.len()), ("Hello again", 1));
    let row = texts(&ctx, &mut a).into_iter().find(|(t, _)| t == "Garden").expect("in the list").1.center();
    click_at(&ctx, &mut a, row, 1, size());
    assert_eq!(a.session.webex_chats.open.as_deref(), Some("Uk9PTTI"));
    let c = &a.ui.conversations;
    assert!(c.new_webex.is_none() && c.new_webex_aside.is_some() && c.new_chat.is_none() && c.new_talk.is_none());
    leave_webex(&mut a.ui.conversations);
    assert!(a.ui.conversations.new_webex_aside.is_some(), "nothing to put in its place");
    let _ = std::fs::remove_dir_all(dir);
}

/// Hostile: a directory's person is of whoever is signed in. With someone else signed in, the person
/// picked goes, not what was written; and with nobody, the pane is set aside.
#[test]
fn the_person_picked_goes_with_the_sign_in() {
    let (mut a, dir, ctx) = opened("webex-new-other");
    to(&mut a, "bru");
    answered(&mut a, "bru", vec![bruno()], false);
    typed(&ctx, &mut a, vec![enter(), text("Hello")]);
    assert_eq!(pane_of(&a).picked.len(), 1);
    let other = WebexMe { id: "UEVPUExFL290aGVy".into(), address: "sam@fabrikam.example".into(), ..me() };
    a.session.apply(MailEvent::WebexSignedIn { user: Some(other.address.clone()), me: Some(other), error: None });
    a.session.module = quatrelle_engine::Module::Webex;
    frame(&ctx, &mut a, vec![]);
    assert_eq!((pane_of(&a).picked.len(), in_box(&mut a).as_str()), (0, "Hello"));
    a.session.prefs.webex_chat.allowed = false;
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.conversations.new_webex.is_none() && a.ui.conversations.new_webex_aside.is_some());
    open_new_webex(&a.session, &mut a.ui.conversations);
    assert!(a.ui.conversations.new_webex.is_none(), "nothing opens it now");
    let _ = std::fs::remove_dir_all(dir);
}

/// The pane with people found, someone picked, then failed, light, dark and in Arabic.
#[test]
fn the_new_conversation_in_light_dark_and_arabic() {
    let (mut a, dir, ctx) = opened("webex-new-frames");
    let mut looks = Looks::default();
    to(&mut a, "karim@fabrikam.example");
    answered(&mut a, "karim@fabrikam.example", vec![bruno()], false);
    looks.all(&ctx, &mut a, "new-address", |seen| assert!(shown(seen, "Write to karim@fabrikam.example"), "{seen:?}"));
    to(&mut a, "ex");
    answered(&mut a, "ex", vec![bruno(), karim()], false);
    looks.all(&ctx, &mut a, "new-found", |seen| assert!(shown(seen, "karim@fabrikam.example"), "{seen:?}"));
    let picked = settled_text_at(&ctx, &mut a, "Karim Exemple", size()).expect("found");
    click_at(&ctx, &mut a, picked, 1, size());
    draft(&mut a.ui.conversations, NEW_WEBEX).text = "Shall we meet on the roof?".into();
    if let Some(n) = a.ui.conversations.new_webex.as_mut() {
        n.asked = true;
    }
    a.session.webex_chats.starting = Some(WebexStarting::Failed { why: NotCreated::Refused });
    looks.all(&ctx, &mut a, "new-failed", |seen| assert!(shown(seen, "Webex didn't create the conversation"), "{seen:?}"));
    let _ = std::fs::remove_dir_all(dir);
}
