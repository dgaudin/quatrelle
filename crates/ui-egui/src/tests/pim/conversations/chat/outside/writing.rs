// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a conversation begun with someone outside, from "To:" to the ways out of a refusal: how each is
//! marked, the address typed alone, a personal one, what Teams refuses with everything typed kept, and Teams
//! itself or a mail instead. With `QUATRELLE_FRAME_PNG` set to a folder, each is painted there: light, dark,
//! narrow and in Arabic.

use std::path::PathBuf;

use quatrelle_engine::model::pim::teams::{ChatRow, NotCreated, Person, typed_person};
use quatrelle_engine::{TeamsCreating, TeamsPage};

use super::super::*;
use crate::conversations::NEW;
use crate::tests::list::follow_up::{Textures, frame_with_size};
use crate::tests::pim::conversations::new_chat::{Win, ana, creates, in_new_box, pane_of, person, picked};
use crate::tests::pim::conversations::writing::{SIZE, asked, enter};

const VERA: &str = "00000000-0000-4000-8000-0000000000f1";
const AWAY: &str = "00000000-0000-4000-8000-00000000fafa";
const HERS: &str = "vera@client.example";
const OTTO: &str = "otto@quillworks.example";
const SWITCH: &str = "They must switch to your organization in Teams to see this conversation";
const CAUSES: &str = "Either no one uses Teams at this address, or one of the two organizations doesn't allow it.";

fn vera() -> Person {
    Person { tenant: Some(AWAY.into()), ..person(VERA, "Vera Marzipan", HERS, false) }
}

/// The same, as a guest of the directory.
fn guest() -> Person {
    person("0000000a-0000-4000-8000-0000000000f1", "Vera Marzipan", HERS, true)
}

fn otto() -> Person {
    typed_person(OTTO, &[]).expect("an address")
}

/// The conversation asked for isn't created, because of `why`.
fn refused(a: &mut MailApp, why: NotCreated, code: Option<&str>) {
    let Some(TeamsCreating::Waiting { local }) = a.session.teams.creating.clone() else { panic!("waiting") };
    a.session.teams_apply(teams::Event::NotCreated { local, why, code: code.map(Into::into) });
}

/// Otto's address typed and picked, "Hello, Otto" written, sent, and refused by Teams.
fn otto_refused(name: &str) -> (MailApp, PathBuf, Win) {
    let (mut a, dir, mut w, _) = Win::app(name, vec![], true);
    w.look_up(&mut a, OTTO, vec![otto()]);
    w.settled(&mut a);
    w.typed(&mut a, vec![enter()]);
    w.write(&mut a, "Hello, Otto");
    assert_eq!(w.send(&mut a), [json!({"people": [OTTO], "text": "Hello, Otto", "bold": [], "italic": []})]);
    refused(&mut a, NotCreated::Outside, Some("HTTP 403 Forbidden"));
    (a, dir, w)
}

/// On the line of `text`, what is drawn from the left to the right.
fn on_line(texts: &[(String, egui::Rect)], text: &str) -> Vec<String> {
    let of = rect_of(texts, |t| t == text).unwrap_or_else(|| panic!("{text}: {texts:?}"));
    let mut line: Vec<_> = texts.iter().filter(|(_, r)| (r.center().y - of.center().y).abs() < 6.0).collect();
    line.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    line.into_iter().map(|(t, _)| t.clone()).collect()
}

/// Someone in their own Teams is "External", with their address or, known by it alone, where they are; the
/// guest they also are is "Guest", and what that means is said in a tip. Neither passes for the other.
#[test]
fn each_is_marked_as_they_are_reached() {
    let (mut a, dir, mut w, _) = Win::app("teams-out-marks", vec![], true);
    w.look_up(&mut a, "e", vec![otto(), ana(), vera()]);
    let texts = w.texts(&mut a);
    assert_eq!(on_line(&texts, OTTO), ["External", OTTO, "In their own Teams"]);
    assert_eq!(on_line(&texts, HERS), ["External", "Vera Marzipan", HERS]);
    assert_eq!(on_line(&texts, "Ana Exemple"), ["Ana Exemple", "ana@contoso.example"]);
    a.session.teams_apply(teams::Event::People { query: "e".into(), people: vec![], failed: false });
    a.ui.conversations.new_chat.as_mut().expect("open").to.clear();
    w.look_up(&mut a, "ve", vec![guest()]);
    let texts = w.texts(&mut a);
    assert_eq!(on_line(&texts, HERS), ["Guest", "Vera Marzipan", HERS]);
    let at = rect_of(&texts, |t| t == HERS).expect("her row").center();
    w.pane(&mut a, 0.02, vec![Event::PointerMoved(at)]);
    let tip = |w: &mut Win, a: &mut MailApp| {
        w.pane(a, 1.5, vec![]);
        texts_of(&w.pane(a, 0.1, vec![]).1).iter().any(|(t, _)| t.contains(SWITCH))
    };
    assert!(tip(&mut w, &mut a), "said on their row");
    w.typed(&mut a, vec![enter()]);
    let chip = rect_of(&w.texts(&mut a), |t| t == "Vera Marzipan").expect("the chip").center();
    w.pane(&mut a, 0.02, vec![Event::PointerMoved(chip)]);
    assert!(tip(&mut w, &mut a), "and on their chip");
    let _ = std::fs::remove_dir_all(dir);
}

/// An address is asked for as it is, and picked as anyone; one longer than any address isn't cut to
/// another, nor asked for.
#[test]
fn an_address_is_picked_whole_or_not_at_all() {
    let (mut a, dir, mut w, _) = Win::app("teams-out-address", vec![], true);
    w.look_up(&mut a, OTTO, vec![otto()]);
    w.settled(&mut a);
    for act in w.typed(&mut a, vec![enter()]) {
        a.act(act);
    }
    assert_eq!(picked(&a), [OTTO]);
    // Twice isn't twice.
    w.look_up(&mut a, OTTO, vec![otto()]);
    assert!(has_text(&w.texts(&mut a), "No one found"));
    a.ui.conversations.new_chat.as_mut().expect("open").to.clear();
    let long = format!("ana@client.example{}.evil.example", ".a".repeat(140));
    let mut acts = w.typed(&mut a, vec![Event::Paste(long.clone())]);
    acts.extend(w.pane(&mut a, 0.5, vec![]).0);
    assert_eq!(pane_of(&a).to, long, "not cut");
    assert!(asked(&acts, "teams.people").is_empty() && has_text(&w.texts(&mut a), "No one found"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Hostile: an address made to read as a colleague's once it is cut keeps its end, which says whose it is.
#[test]
fn an_address_that_doesnt_fit_keeps_its_end() {
    let (mut a, dir, mut w, _) = Win::app("teams-out-cut", vec![], true);
    let trap = format!("ana@contoso.example{}.evil.example", ".aaaaaaaa".repeat(9));
    let eve = Person { address: trap.clone(), name: "Ana Exemple".into(), ..vera() };
    w.look_up(&mut a, "ana", vec![eve]);
    let texts = w.texts(&mut a);
    let line = on_line(&texts, "Ana Exemple");
    assert!(line.first().is_some_and(|t| t == "External"), "{line:?}");
    let drawn = line.last().expect("her address");
    assert!(drawn.starts_with('…') && trap.ends_with(drawn.trim_start_matches('…')) && drawn.ends_with(".evil.example"), "{line:?}");
    // All of it in the tip.
    let at = rect_of(&texts, |t| t == drawn).expect("her row").center();
    w.pane(&mut a, 0.02, vec![Event::PointerMoved(at)]);
    w.pane(&mut a, 1.5, vec![]);
    let texts = texts_of(&w.pane(&mut a, 0.1, vec![]).1);
    assert!(texts.iter().any(|(t, _)| t.contains(&trap)), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The directory not reached: those known without it are offered, and it is said under them.
#[test]
fn people_outside_are_offered_without_the_directory() {
    let (mut a, dir, mut w, _) = Win::app("teams-out-failed-directory", vec![], true);
    w.look_up(&mut a, "ve", vec![]);
    a.run("teams.people", json!({"query": "ve"}));
    a.session.teams_apply(teams::Event::People { query: "ve".into(), people: vec![vera()], failed: true });
    let texts = w.texts(&mut a);
    let (her, said) = (rect_of(&texts, |t| t == HERS), rect_of(&texts, |t| t == "The directory couldn't be searched"));
    assert!(her.zip(said).is_some_and(|(h, s)| s.top() >= h.bottom()), "{texts:?}");
    w.typed(&mut a, vec![enter()]);
    assert_eq!(picked(&a), ["Vera Marzipan"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Teams' refusal says who, and its two causes; the people, the text and the files stay. Teams itself opens
/// with that address; a mail takes it and the text; nothing is asked of Teams again until the user sends.
#[test]
fn a_refusal_keeps_everything_and_offers_two_ways_out() {
    let (mut a, dir, mut w) = otto_refused("teams-out-refused");
    let kept = |a: &MailApp| (picked(a), in_new_box(a));
    let texts = w.texts(&mut a);
    for t in ["Teams didn't let you write to otto@quillworks.example", CAUSES, "Open in Teams", "Write an e-mail instead", OTTO, "Hello, Otto"] {
        assert!(has_text(&texts, t), "{t}: {texts:?}");
    }
    assert!(!has_text(&texts, "Teams didn't create the conversation"));
    let (acts, _) = w.settled(&mut a);
    assert!(acts.is_empty(), "nothing by itself: {}", acts.len());
    let before = kept(&a);
    let acts = w.click_text(&mut a, "Open in Teams");
    assert_eq!(asked(&acts, "teams.newInTeams"), [json!({"people": [OTTO]})]);
    assert!(creates(&acts).is_empty());
    let v = a.session.run("teams.newInTeams", &json!({"people": [OTTO]})).expect("its link");
    assert!(matches!(a.session.take_teams_page(), Some(TeamsPage::Chat(url)) if v["url"] == json!(url)));
    let acts = w.click_text(&mut a, "Write an e-mail instead");
    assert_eq!(asked(&acts, "teams.mailInstead"), [json!({"people": [OTTO], "text": "Hello, Otto"})]);
    for act in acts {
        a.act(act);
    }
    let c = a.session.compose.as_ref().expect("a new mail");
    assert!(c.to.starts_with(OTTO) && c.body.starts_with("Hello, Otto"), "{:?} {:?}", c.to, c.body);
    assert_eq!(kept(&a), before, "the pane as it was");
    // Someone else picked since: the refusal is still about whom it was.
    a.ui.conversations.new_chat.as_mut().expect("open").picked = vec![ana()];
    assert!(has_text(&w.texts(&mut a), "Teams didn't let you write to otto@quillworks.example"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The conversation Teams gives back is one they began, not accepted yet: nothing is sent, it is shown at its
/// barrier, and the text and the file wait in its box, there once they are accepted.
#[test]
fn someone_who_wrote_first_is_shown_and_nothing_typed_is_lost() {
    let (mut a, dir, mut w, _) = Win::app("teams-out-wrote-first", vec![], true);
    w.look_up(&mut a, OTTO, vec![otto()]);
    w.settled(&mut a);
    w.typed(&mut a, vec![enter()]);
    let offer = dir.join("offer.pdf");
    std::fs::write(&offer, b"offer").expect("a file");
    crate::conversations::add_files(crate::conversations::draft(&mut a.ui.conversations, NEW), vec![offer.clone()]);
    w.write(&mut a, "Hello, Otto");
    assert_eq!(w.send(&mut a).len(), 1);
    let Some(TeamsCreating::Waiting { local }) = a.session.teams.creating.clone() else { panic!("waiting") };
    let theirs = ChatRow {
        name: "Otto Quill".into(),
        kind: ChatKind::OneOnOne,
        members: 2,
        external: true,
        stranger: true,
        members_said: true,
        ..row(CHAT, 0)
    };
    a.session.teams_apply(teams::Event::Chats { rows: vec![theirs] });
    a.session.take_jobs();
    a.session.teams_apply(teams::Event::Created { local, chat: CHAT.into() });
    let sent = |a: &mut MailApp| a.session.take_jobs().iter().any(|j| matches!(j, Job::Teams { job: teams::Job::Op { op: teams::Op::Send { .. } } }));
    assert!(!sent(&mut a), "nothing goes");
    let members = vec![member(ME, "Riley Moreno", TENANT_ID), Member { address: OTTO.into(), ..member("u-otto", "Otto Quill", AWAY) }];
    a.session.teams_apply(teams::Event::Members { chat: CHAT.into(), members, web_url: None, first: true });
    settled_at(&w.ctx, &mut a, SIZE);
    let texts = w.texts(&mut a);
    assert!(a.ui.conversations.new_chat.is_none() && a.session.teams.open.as_deref() == Some(CHAT));
    assert!(has_text(&texts, "Accept") && !texts_with(&texts, OTTO).is_empty() && !has_text(&texts, "Hello, Otto"), "{texts:?}");
    assert!(a.session.notices.iter().any(|n| n.text.contains("accept them")), "{:?}", a.session.notices);
    a.run("teams.accept", json!({"chat": CHAT}));
    let texts = w.texts(&mut a);
    assert!(has_text(&texts, "Hello, Otto") && has_text(&texts, "offer.pdf"), "in its box: {texts:?}");
    assert!(!sent(&mut a), "for the user to send");
    let _ = std::fs::remove_dir_all(dir);
}

/// Refused, then another conversation a command asks for refused too: the pane says nothing of that one, which it
/// didn't ask for, but still why its own was; and what was written in it stays to be sent again.
#[test]
fn a_refusal_of_what_someone_else_asked_isnt_the_panes() {
    let (mut a, dir, mut w) = otto_refused("teams-out-another");
    a.run("teams.people", json!({"query": "ana"}));
    a.session.teams_apply(teams::Event::People { query: "ana".into(), people: vec![ana()], failed: false });
    a.run("teams.create", json!({"people": [ana().id], "text": "Hello, Ana"}));
    refused(&mut a, NotCreated::Refused, Some("HTTP 400 BadRequest"));
    let texts = w.texts(&mut a);
    assert!(texts_with(&texts, "HTTP 400").is_empty() && !has_text(&texts, "Teams didn't create the conversation"), "{texts:?}");
    assert!(has_text(&texts, "Teams didn't let you write to otto@quillworks.example"), "{texts:?}");
    assert_eq!((picked(&a), in_new_box(&a)), (vec![OTTO.to_string()], "Hello, Otto".to_string()));
    w.click_text(&mut a, "Hello, Otto");
    assert_eq!(w.send(&mut a).len(), 1);
    refused(&mut a, NotCreated::Outside, None);
    assert!(has_text(&w.texts(&mut a), "Teams didn't let you write to otto@quillworks.example"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A refusal that isn't about them is said as any other, Teams' code with it, and the ways out are there;
/// no answer at all, or colleagues alone, offers none.
#[test]
fn other_failures_are_said_as_they_are() {
    for (why, code, people, ways) in [
        (NotCreated::Refused, Some("HTTP 400 BadRequest"), vec![ana(), vera()], true),
        (NotCreated::Offline, None, vec![vera()], false),
        (NotCreated::Refused, Some("HTTP 403 Forbidden"), vec![ana()], false),
    ] {
        let (mut a, dir, mut w, _) = Win::app("teams-out-others", vec![], true);
        a.run("teams.people", json!({"query": "e"}));
        a.session.teams_apply(teams::Event::People { query: "e".into(), people: people.clone(), failed: false });
        a.ui.conversations.new_chat.as_mut().expect("open").picked = people.clone();
        w.write(&mut a, "Hello");
        w.send(&mut a);
        refused(&mut a, why, code);
        let texts = w.texts(&mut a);
        assert!(has_text(&texts, "Teams didn't create the conversation"), "{texts:?}");
        if let Some(code) = code {
            assert!(has_text(&texts, &format!("Teams refused it ({code})")), "{texts:?}");
        }
        assert_eq!((has_text(&texts, "Open in Teams"), has_text(&texts, "Write an e-mail instead")), (ways, ways), "{why:?}: {texts:?}");
        if ways {
            let acts = w.click_text(&mut a, "Open in Teams");
            assert_eq!(asked(&acts, "teams.newInTeams"), [json!({"people": ["ana@contoso.example", HERS]})], "all of them");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A file for someone outside while the user keeps files inside, refused by the engine whatever the box let
/// through: why is said, in the words the box has for it, and nothing typed goes.
#[test]
fn files_kept_inside_are_why_it_isnt_begun() {
    let (mut a, dir, mut w, _) = Win::app("teams-out-files-stay", vec![], true);
    w.look_up(&mut a, OTTO, vec![otto()]);
    w.settled(&mut a);
    w.typed(&mut a, vec![enter()]);
    w.write(&mut a, "Hello, Otto");
    a.session.prefs.teams.files_outside = false;
    let offer = dir.join("offer.pdf").to_string_lossy().into_owned();
    a.act(Action::Run("teams.create", json!({"people": [OTTO], "text": "Hello, Otto", "files": [offer]})));
    let texts = w.texts(&mut a);
    assert!(has_text(&texts, "Files aren't sent to people outside your organization (File › Options › Teams)"), "{texts:?}");
    assert!(!has_text(&texts, "Teams didn't create the conversation") && has_text(&texts, "Hello, Otto"), "{texts:?}");
    assert!(a.session.teams.creating.is_none() && picked(&a) == [OTTO]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A personal address is nobody Teams lets be written to from here: it can't be picked, and Teams itself or a
/// mail is offered at once, with the people picked already.
#[test]
fn a_personal_address_is_offered_elsewhere() {
    let (mut a, dir, mut w, _) = Win::app("teams-out-personal", vec![], true);
    a.ui.conversations.new_chat.as_mut().expect("open").picked = vec![vera()];
    w.write(&mut a, "Hello, Pia");
    w.look_up(&mut a, "pia@gmail.com", vec![]);
    let texts = w.texts(&mut a);
    assert!(has_text(&texts, "A personal address can be reached from Teams only") && !has_text(&texts, "No one found"), "{texts:?}");
    let acts = w.typed(&mut a, vec![enter()]);
    assert!(creates(&acts).is_empty() && picked(&a) == ["Vera Marzipan"], "not picked");
    let people = json!([HERS, "pia@gmail.com"]);
    let acts = w.click_text(&mut a, "Open in Teams");
    assert_eq!(asked(&acts, "teams.newInTeams"), [json!({"people": people})]);
    let acts = w.click_text(&mut a, "Write an e-mail instead");
    assert_eq!(asked(&acts, "teams.mailInstead"), [json!({"people": people, "text": "Hello, Pia"})]);
    // No account to write a mail from: only Teams.
    a.session.accounts.clear();
    let texts = w.texts(&mut a);
    assert!(has_text(&texts, "Open in Teams") && !has_text(&texts, "Write an e-mail instead"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A private reply to someone outside begins the new conversation with them as they are, not as a colleague.
#[test]
fn a_private_reply_outside_says_who_it_is_to() {
    let (mut a, dir, mut w, _) = Win::app("teams-out-private", vec![], false);
    let result = json!({"newChat": {"person": VERA, "name": "Vera Marzipan", "address": HERS, "guest": false, "tenant": AWAY}, "text": "> Hi\n\n"});
    crate::conversations::begin_private_chat(&a.session, &mut a.ui.conversations, &result);
    assert_eq!(pane_of(&a).picked, [vera()]);
    let texts = w.texts(&mut a);
    assert_eq!(on_line(&texts, "Vera Marzipan").first().map(String::as_str), Some("To:"));
    assert!(on_line(&texts, "Vera Marzipan").contains(&"External".to_string()), "{texts:?}");
    assert!(a.ui.conversations.drafts.get(NEW).is_some_and(|d| d.text.contains("> Hi")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Each state in light and dark, narrow, and in Arabic: nothing is drawn past the pane's edges.
#[test]
fn every_state_stays_in_the_pane() {
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(PathBuf::from);
    let long = typed_person(&format!("{}@quillworks.example", "very.long.name.".repeat(12).trim_end_matches('.')), &[]).expect("an address");
    type Ready = fn(&mut Win, &mut MailApp, Person);
    let states: [(&str, Ready); 3] = [
        ("people", |w, a, long| w.look_up(a, "ve", vec![otto(), long, vera(), ana(), guest()])),
        ("refused", |w, a, long| {
            a.run("teams.people", json!({"query": "e"}));
            a.session.teams_apply(teams::Event::People { query: "e".into(), people: vec![otto(), long.clone(), ana()], failed: false });
            a.ui.conversations.new_chat.as_mut().expect("open").picked = vec![otto(), long, ana()];
            w.write(a, "Hello");
            w.send(a);
            refused(a, NotCreated::Outside, None);
        }),
        ("personal", |w, a, _| w.look_up(a, "pia@gmail.com", vec![])),
    ];
    for (name, ready) in states {
        let (mut a, dir, mut w, _) = Win::app(&format!("teams-out-frames-{name}"), vec![], true);
        ready(&mut w, &mut a, long.clone());
        for (look, dark, language, size) in
            [("light", false, "en", SIZE), ("dark", true, "en", SIZE), ("narrow", false, "de", (700, 700)), ("arabic", false, "ar", SIZE)]
        {
            a.ui.dark = Some(dark);
            a.ui.language = language.into();
            // A window of its own for each size: its fonts painted with it.
            let (ctx, mut tex) = (egui::Context::default(), Textures::default());
            for _ in 0..8 {
                frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
            }
            let png = pictures.as_ref().map(|d| d.join(format!("teams-out-{name}-{look}.png")));
            let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, size);
            for (text, r) in texts_of(&shapes) {
                assert!(r.right() <= size.0 as f32 + 1.0 && r.left() >= -1.0, "{name}, {look}: {text} at {r:?}");
            }
        }
        a.ui.language = "en".into();
        settled_at(&w.ctx, &mut a, SIZE);
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}
