// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: someone outside who writes for the first time. The barrier in the place of the box (who they
//! are by their address, what is wrong with them, Accept, Ignore, and Teams to block them), their links and
//! files off until then. With
//! `QUATRELLE_FRAME_PNG` set to a folder, the barrier is painted there: light and dark, from right to left,
//! and in a narrow window.

use super::super::*;

const THEIRS: &str = "99999999-0000-0000-0000-000000000009";
const SIZE: (usize, usize) = (1280, 800);
const BARRIER: &str = "This person is outside your organization";
const BOX: &str = "Write a message";

fn zoe() -> Sender {
    Sender::User { id: "u-zoe".into(), name: "Support informatique".into(), identity_type: Some("aadUser".into()), tenant_id: Some(THEIRS.into()) }
}

fn zoe_member(address: &str) -> Member {
    Member { address: address.into(), ..member("u-zoe", "Support informatique", THEIRS) }
}

/// The user's conversation with Zoe, not accepted yet when a `stranger`'s.
fn with_zoe(stranger: bool) -> ChatRow {
    ChatRow { name: "Support informatique".into(), kind: ChatKind::OneOnOne, members: 2, external: true, stranger, ..row(CHAT, 0) }
}

/// A message of Zoe's with everything a stranger can have the user click on.
fn bait() -> ChatMessage {
    let mut m = said(
        "z1",
        zoe(),
        NOW - 600,
        para(vec![
            words("Hello, open "),
            Run { text: "this page".into(), link: Some("https://bad.example/login".into()), ..Default::default() },
            Run { outside: Some("https://images.example/pixel.gif".into()), ..Default::default() },
        ]),
    );
    m.attachments = vec![
        Attachment::File { id: "f1".into(), name: "invoice.pdf".into(), url: "https://files.bad.example/invoice.pdf".into(), size: Some(2048) },
        Attachment::Card,
    ];
    m
}

fn opened(name: &str, row: ChatRow, members: Vec<Member>, messages: Vec<ChatMessage>) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir, jobs) = chat_app(name, row, TEAMS_LINK, messages);
    a.session.teams_apply(teams::Event::Members { chat: CHAT.into(), members, web_url: Some(TEAMS_LINK.into()), first: true });
    (a, dir, jobs)
}

fn both(address: &str) -> Vec<Member> {
    vec![member(ME, "Riley Moreno", TENANT_ID), zoe_member(address)]
}

/// The texts of the pane alone, settled.
fn drawn(ctx: &egui::Context, a: &mut MailApp, size: (usize, usize)) -> Vec<(String, egui::Rect)> {
    settled_at(ctx, a, size);
    pane(ctx, a, vec![], size);
    pane(ctx, a, vec![], size).1
}

fn at(texts: &[(String, egui::Rect)], text: &str) -> egui::Pos2 {
    rect_of(texts, |t| t == text).unwrap_or_else(|| panic!("no {text}: {texts:?}")).center()
}

/// The barrier says who they are by their address, in the place of the box; each button does its own thing.
#[test]
fn a_strangers_conversation_has_the_barrier_in_the_boxs_place() {
    let ctx = egui::Context::default();
    let (mut a, dir, _) = opened("teams-stranger-barrier", with_zoe(true), both("support@contoso-help.onmicrosoft.com"), vec![bait()]);
    let texts = drawn(&ctx, &mut a, SIZE);
    for said in [
        BARRIER,
        "support@contoso-help.onmicrosoft.com",
        "Their organization has no domain of its own",
        "Links and files stay off until you accept",
        "Accept",
        "Ignore",
        "Block or report in Teams",
    ] {
        assert!(!texts_with(&texts, said).is_empty(), "{said}: {texts:?}");
    }
    assert!(!has_text(&texts, BOX), "no box to write in: {texts:?}");
    let run =
        |acts: &[Action]| acts.iter().filter_map(|x| if let Action::Run(id, v) = x { Some((*id, v.clone())) } else { None }).collect::<Vec<_>>();
    let accept = click_pane(&ctx, &mut a, at(&texts, "Accept"), SIZE);
    assert!(run(&accept).contains(&("teams.accept", json!({"chat": CHAT}))), "{:?}", run(&accept));
    let ignore = click_pane(&ctx, &mut a, at(&texts, "Ignore"), SIZE);
    assert!(run(&ignore).contains(&("teams.hide", json!({"chat": CHAT, "on": true}))), "{:?}", run(&ignore));
    let block = click_pane(&ctx, &mut a, at(&texts, "Block or report in Teams"), SIZE);
    assert!(run(&block).iter().any(|(id, _)| *id == "teams.openInTeams"), "{:?}", run(&block));

    // Accepted: the barrier goes, the box comes back.
    a.run("teams.accept", json!({"chat": CHAT}));
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(texts_with(&texts, BARRIER).is_empty(), "{texts:?}");
    assert!(has_text(&texts, BOX), "the box: {texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Their words are read; nothing in them can be clicked until they are accepted, then everything can.
#[test]
fn a_strangers_links_files_and_pictures_are_off_until_accepted() {
    let ctx = egui::Context::default();
    let (mut a, dir, jobs) = opened("teams-stranger-inert", with_zoe(true), both("zoe@other.example"), vec![bait()]);
    let texts = drawn(&ctx, &mut a, SIZE);
    let words = texts_with(&texts, "this page").first().copied().expect("the words");
    assert!(!texts_with(&texts, "invoice.pdf").is_empty(), "the file's name: {texts:?}");
    assert!(!texts_with(&texts, "files.bad.example").is_empty(), "and where it is: {texts:?}");
    for off in ["Show picture", "Open", "Open in browser", "Call"] {
        assert!(!has_text(&texts, off), "{off}: {texts:?}");
    }
    // Everywhere over the words: no link.
    for i in 0..12 {
        let x = words.left() + words.width() * (i as f32 + 0.5) / 12.0;
        let acts = click_pane(&ctx, &mut a, egui::pos2(x, words.top() + 8.0), SIZE);
        assert!(!acts.iter().any(|x| matches!(x, Action::OpenUrl(_))), "a link at {i}");
    }
    assert_eq!(picture_jobs(&jobs, |p| matches!(p, Picture::Outside { .. })), 0);

    a.run("teams.accept", json!({"chat": CHAT}));
    let texts = drawn(&ctx, &mut a, SIZE);
    for on in ["Show picture", "Open", "Open in browser"] {
        assert!(has_text(&texts, on), "{on}: {texts:?}");
    }
    let words = texts_with(&texts, "this page").first().copied().expect("the words");
    let opened = (0..12).any(|i| {
        let x = words.left() + words.width() * (i as f32 + 0.5) / 12.0;
        let acts = click_pane(&ctx, &mut a, egui::pos2(x, words.top() + 8.0), SIZE);
        acts.iter().any(|x| matches!(x, Action::OpenUrl(u) if u == "https://bad.example/login"))
    });
    assert!(opened, "the link, once accepted");
    let _ = std::fs::remove_dir_all(dir);
}

/// A colleague's name at another address is said, and a name never stands alone: without a sound address
/// the barrier gives none, and says no more than that they are outside.
#[test]
fn the_barrier_says_what_is_wrong_and_never_an_unsound_address() {
    let ctx = egui::Context::default();
    let (mut a, dir, _) = opened("teams-stranger-name", with_zoe(true), both("zoe@other.example"), vec![bait()]);
    let colleague = ChatRow { name: "Support informatique".into(), kind: ChatKind::OneOnOne, members: 2, ..row("19:colleague@unq.gbl.spaces", 0) };
    a.session.teams_apply(teams::Event::Chats { rows: vec![with_zoe(true), colleague] });
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(!texts_with(&texts, "They have the name of someone you know, at another address").is_empty(), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir, _) = opened("teams-stranger-unsound", with_zoe(true), both("zoe@other.example\u{202E} <boss@contoso.example>"), vec![bait()]);
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(!texts_with(&texts, BARRIER).is_empty(), "{texts:?}");
    assert!(texts_with(&texts, "contoso.example").is_empty(), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A conversation Teams won't let be read has the barrier too: it's accepted or ignored there all the same.
#[test]
fn an_unreadable_strangers_conversation_has_the_barrier() {
    let ctx = egui::Context::default();
    let row = ChatRow { unreadable: true, ..with_zoe(true) };
    let (mut a, dir, _) = opened("teams-stranger-unreadable", row, both("zoe@other.example"), vec![]);
    let texts = drawn(&ctx, &mut a, SIZE);
    assert!(!texts_with(&texts, BARRIER).is_empty() && has_text(&texts, "Accept"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// In a narrow and a low window the three buttons stay in the pane, one under the other if need be.
#[test]
fn the_barrier_stays_in_a_narrow_pane() {
    let ctx = egui::Context::default();
    let (mut a, dir, _) = opened("teams-stranger-narrow", with_zoe(true), both("support@contoso-help.onmicrosoft.com"), vec![bait()]);
    settled_at(&ctx, &mut a, SIZE);
    for size in [(300, 600), (420, 300)] {
        for _ in 0..3 {
            pane(&ctx, &mut a, vec![], size);
        }
        let (_, texts) = pane(&ctx, &mut a, vec![], size);
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0 as f32, size.1 as f32));
        for said in ["Accept", "Ignore", "Block or report in Teams"] {
            let r = rect_of(&texts, |t| t == said).unwrap_or_else(|| panic!("{size:?}: {said}: {texts:?}"));
            assert!(window.contains_rect(r), "{size:?}: {said} at {r:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The barrier painted, to be looked at: light and dark, from right to left, narrow.
#[test]
fn the_barrier_is_painted() {
    let folder = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (name, dark, lang, size) in
        [("light", false, "en", SIZE), ("dark", true, "en", SIZE), ("rtl", false, "he", SIZE), ("narrow", false, "fr", (760, 620))]
    {
        let ctx = egui::Context::default();
        let (mut a, dir, _) = opened(&format!("teams-stranger-{name}"), with_zoe(true), both("support@contoso-help.onmicrosoft.com"), vec![bait()]);
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        let mut tex = Textures::default();
        for _ in 0..6 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
        }
        let png = folder.as_ref().map(|d| d.join(format!("teams-stranger-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, size);
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert!(!texts_with(&texts_of(&shapes), "contoso-help").is_empty(), "{name}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
