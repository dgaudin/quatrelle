// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a file for someone outside, not sent and its ways out; whom the files in the box go to, and
//! files kept inside; and a file on another organisation's OneDrive. With `QUATRELLE_FRAME_PNG` set to a
//! folder, each is painted there: light, dark, in a narrow pane, in Arabic and in Russian.

use std::path::{Path, PathBuf};

use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage, ChatRow, OutPart, OutState, Outgoing, Person, Unsent};

use super::super::super::writing::{SIZE, asked, enter, sends};
use super::super::*;
use crate::conversations::{NEW, add_files, add_picture, draft};
use crate::{Action, i18n};

const ANA: &str = "ana@client.example";
const PAGE: &str = "https://contoso-my.sharepoint.com/personal/riley/offer.pdf?web=1";
const SHARE: &str = "Share it in OneDrive";
const MAIL: &str = "Send it by e-mail";
const ONCE: &str = "Share it there once, then choose Retry: OneDrive may add them to your organization as a guest";
const KEPT: &str = "Files aren't sent to people outside your organization (File › Options › Teams)";

/// The support chat, someone outside among its people: Sam, by an address.
fn client_app(name: &str, messages: Vec<ChatMessage>) -> (MailApp, PathBuf) {
    let (mut a, dir, _) = chat_app(name, ChatRow { external: true, ..group_row() }, TEAMS_LINK, messages);
    let mut people = members();
    people[3].address = "sam@client.example".into();
    a.session.teams_apply(teams::Event::Members { chat: CHAT.into(), members: people, web_url: None, first: true });
    (a, dir)
}

/// The offer, not sent for `reason`, refused to `who`.
fn unsent(seq: u64, reason: Unsent, who: &[&str], page: Option<&str>) -> Outgoing {
    Outgoing {
        seq,
        local: format!("l-{seq}"),
        chat: CHAT.into(),
        body: para(vec![words("Our offer")]),
        parts: vec![OutPart { name: "offer.pdf".into(), size: 48_000, picture: false, sent: 0 }],
        state: OutState::NotSent { reason, code: None },
        refused: who.iter().map(|a| a.to_string()).collect(),
        page: page.map(str::to_string),
        ..Outgoing::default()
    }
}

fn shown(ctx: &egui::Context, a: &mut MailApp, items: Vec<Outgoing>) -> Vec<(String, egui::Rect)> {
    a.session.teams_apply(teams::Event::Outbox { chat: CHAT.into(), items, took: None });
    settled_at(ctx, a, SIZE);
    alone(ctx, a)
}

/// The texts of the pane alone, once it is settled at that size.
fn alone(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    (0..4).for_each(|_| drop(pane(ctx, a, vec![], SIZE)));
    pane(ctx, a, vec![], SIZE).1
}

fn at(texts: &[(String, egui::Rect)], text: &str) -> egui::Pos2 {
    rect_of(texts, |t| t == text).unwrap_or_else(|| panic!("{text}: {texts:?}")).center()
}

fn with_file(name: &str, url: &str) -> ChatMessage {
    let mut m = said("m1", user("u-sam", "Sam Okafor"), NOW, para(vec![words("Our answer")]));
    m.attachments = vec![Attachment::File { id: "f1".into(), name: name.into(), url: url.into(), size: Some(48 * 1024) }];
    m
}

fn file(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, vec![b'x'; 2048]).unwrap();
    path
}

/// Whom the file was refused to is named, what sharing it on OneDrive's page does is said, and each way asks
/// for the message by its number alone.
#[test]
fn a_file_refused_to_someone_outside_names_them_and_offers_two_ways() {
    let (mut a, dir) = client_app("teams-outside-refused", vec![]);
    let ctx = egui::Context::default();
    let texts = shown(&ctx, &mut a, vec![unsent(7, Unsent::OutsideNotShared, &[ANA], Some(PAGE))]);
    for w in ["Not sent", "OneDrive didn't let you share it with ana@client.example yet", ONCE, SHARE, MAIL, "Retry", "Delete", "offer.pdf"] {
        assert!(has_text(&texts, w), "{w}: {texts:?}");
    }
    let order: Vec<f32> = [SHARE, MAIL, "Retry", "Delete"].iter().map(|b| at(&texts, b).x).collect();
    assert!(order.is_sorted(), "{order:?}");
    for (button, id) in [(SHARE, "teams.shareInOneDrive"), (MAIL, "teams.mailInstead"), ("Retry", "teams.retry"), ("Delete", "teams.discard")] {
        let acts = click_pane(&ctx, &mut a, at(&texts, button), SIZE);
        assert_eq!(asked(&acts, id), [json!({"seq": 7})], "{button}");
        assert_eq!(acts.iter().filter(|x| matches!(x, Action::Run(i, _) if i.starts_with("teams."))).count(), 1, "{button}");
    }
    // Four of them: three named, the other counted.
    let many = ["a@client.example", "b@client.example", "c@client.example", "d@client.example"];
    let texts = shown(&ctx, &mut a, vec![unsent(7, Unsent::OutsideNotShared, &many, None)]);
    assert!(has_text(&texts, "OneDrive didn't let you share it with a@client.example, b@client.example, c@client.example +1 yet"), "{texts:?}");
    // Its page isn't known: the mail alone, and nothing about the page.
    assert!(has_text(&texts, MAIL) && !has_text(&texts, SHARE) && !has_text(&texts, ONCE), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// After a restart it isn't known whom, and the message has no number: its files are attached again, or a mail
/// is written. Who is there not known: said so, with the mail. Any other reason has neither way, nor has
/// a message without files; and without a mail account there is no mail.
#[test]
fn each_reason_has_the_ways_that_go_with_it() {
    let (mut a, dir) = client_app("teams-outside-reasons", vec![]);
    let ctx = egui::Context::default();
    let texts = shown(&ctx, &mut a, vec![unsent(0, Unsent::OutsideNotShared, &[], None)]);
    for w in ["OneDrive didn't share the file with everyone in this conversation", "Attach the files again to send it", MAIL, "Delete"] {
        assert!(has_text(&texts, w), "{w}: {texts:?}");
    }
    assert!(!has_text(&texts, "Retry") && !has_text(&texts, SHARE), "{texts:?}");
    assert_eq!(asked(&click_pane(&ctx, &mut a, at(&texts, MAIL), SIZE), "teams.mailInstead"), [json!({"seq": 0, "local": "l-0"})]);
    a.run("teams.discard", json!({"seq": 0, "local": "l-0"}));
    // Refused as it was taken, nobody known there: the same files would be refused again.
    let texts = shown(&ctx, &mut a, vec![unsent(0, Unsent::MembersUnknown, &[], None)]);
    assert!(has_text(&texts, MAIL) && !has_text(&texts, "Attach the files again to send it") && !has_text(&texts, "Retry"), "{texts:?}");
    a.run("teams.discard", json!({"seq": 0, "local": "l-0"}));
    let texts = shown(&ctx, &mut a, vec![unsent(8, Unsent::MembersUnknown, &[], None)]);
    for w in ["Teams doesn't say who is in this conversation: the file can't be shared here", MAIL, "Retry", "Delete"] {
        assert!(has_text(&texts, w), "{w}: {texts:?}");
    }
    assert!(!has_text(&texts, SHARE), "{texts:?}");
    // With no file, it isn't said of one.
    let texts = shown(&ctx, &mut a, vec![Outgoing { parts: Vec::new(), ..unsent(9, Unsent::MembersUnknown, &[], None) }]);
    assert!(has_text(&texts, "Teams doesn't say who else is here") && has_text(&texts, "Retry"), "{texts:?}");
    for o in [
        unsent(9, Unsent::NotShared, &[], Some(PAGE)),
        unsent(9, Unsent::Refused, &[ANA], Some(PAGE)),
        Outgoing { parts: Vec::new(), ..unsent(9, Unsent::MembersUnknown, &[], None) },
    ] {
        let texts = shown(&ctx, &mut a, vec![o]);
        assert!(has_text(&texts, "Retry") && !has_text(&texts, MAIL) && !has_text(&texts, SHARE), "{texts:?}");
    }
    a.session.accounts.clear();
    let texts = shown(&ctx, &mut a, vec![unsent(7, Unsent::OutsideNotShared, &[ANA], Some(PAGE))]);
    assert!(has_text(&texts, SHARE) && !has_text(&texts, MAIL), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What a click does, all the way: the page opens in the browser's window, the mail in front of the user.
#[test]
fn the_ways_open_a_page_and_a_mail() {
    let (mut a, dir) = client_app("teams-outside-ways", vec![]);
    let ctx = egui::Context::default();
    shown(&ctx, &mut a, vec![unsent(7, Unsent::OutsideNotShared, &[ANA], Some(PAGE))]);
    a.act(Action::Run("teams.shareInOneDrive", json!({"seq": 7})));
    assert_eq!(a.session.take_teams_page(), Some(quatrelle_engine::TeamsPage::File(PAGE.into())));
    a.act(Action::Run("teams.mailInstead", json!({"seq": 7})));
    let c = a.session.compose.as_ref().expect("a mail");
    assert_eq!((c.to.as_str(), c.attachments.len()), (ANA, 0));
    // Sent by another run: its file isn't known here, which is said.
    assert!(a.session.notices.iter().any(|n| n.text == "Not attached, to be attached again: offer.pdf"), "{:?}", a.session.notices);
    let _ = std::fs::remove_dir_all(dir);
}

/// Under the chips, whom outside the organisation the files go to; nothing for a picture, which goes in the
/// message, nor among colleagues.
#[test]
fn whom_a_file_goes_to_outside_is_said_under_the_chips() {
    let (mut a, dir) = client_app("teams-outside-chips", vec![]);
    let ctx = egui::Context::default();
    let line = |t: &[(String, egui::Rect)]| rect_of(t, |t| t.starts_with("Shared with "));
    add_picture(draft(&mut a.ui.conversations, CHAT), &quatrelle_engine::sample::sample_png());
    assert!(line(&settled_at(&ctx, &mut a, SIZE)).is_none(), "a picture");
    add_files(draft(&mut a.ui.conversations, CHAT), vec![file(&dir, "offer.pdf")]);
    let texts = settled_at(&ctx, &mut a, SIZE);
    let said = rect_of(&texts, |t| t == "Shared with sam@client.example, outside your organization").unwrap_or_else(|| panic!("{texts:?}"));
    let (chip, hint) = (rect_of(&texts, |t| t == "offer.pdf").unwrap(), rect_of(&texts, |t| t == "Write a message").unwrap());
    assert!(chip.bottom() <= said.top() && said.bottom() <= hint.top(), "{chip:?} {said:?} {hint:?}");
    // An address made to be cut where it looks like someone else's: whose it is, its end, is said.
    let mut people = members();
    people[3].address = format!("sam@contoso.example.{}.evil.example", "a".repeat(60));
    a.session.teams_apply(teams::Event::Members { chat: CHAT.into(), members: people, web_url: None, first: true });
    let texts = settled_at(&ctx, &mut a, SIZE);
    let said = texts.iter().map(|(t, _)| t).find(|t| t.starts_with("Shared with ")).unwrap_or_else(|| panic!("{texts:?}"));
    assert!(said.contains('…') && said.ends_with("aa.evil.example, outside your organization"), "{said}");
    // Everyone of the organisation.
    a.session.teams_apply(teams::Event::Chats { rows: vec![group_row()] });
    a.session.teams_apply(teams::Event::Members { chat: CHAT.into(), members: members()[..3].to_vec(), web_url: None, first: true });
    assert!(line(&settled_at(&ctx, &mut a, SIZE)).is_none(), "colleagues");
    let _ = std::fs::remove_dir_all(dir);
}

/// Whom it goes to isn't here yet, or has no address: that people outside are there is said all the same, and a
/// name is never taken for an address.
#[test]
fn a_file_for_people_not_named_yet_says_it_goes_outside() {
    let (mut a, dir) = client_app("teams-outside-unnamed", vec![]);
    let ctx = egui::Context::default();
    add_files(draft(&mut a.ui.conversations, CHAT), vec![file(&dir, "offer.pdf")]);
    a.session.teams_apply(teams::Event::Members { chat: CHAT.into(), members: vec![], web_url: None, first: true });
    let texts = settled_at(&ctx, &mut a, SIZE);
    assert!(has_text(&texts, "Shared with people outside your organization"), "{texts:?}");
    let mut people = members();
    (people[3].name, people[3].address) = (format!("ana@client.example {}", "x".repeat(200)), String::new());
    a.session.teams_apply(teams::Event::Members { chat: CHAT.into(), members: people, web_url: None, first: true });
    let texts = settled_at(&ctx, &mut a, SIZE);
    let said = texts.iter().map(|(t, _)| t).find(|t| t.starts_with("Shared with ")).unwrap_or_else(|| panic!("{texts:?}"));
    assert!(said.starts_with("Shared with ana@client.example") && said.ends_with("(address not known), outside your organization"), "{said}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Someone outside came since: all those the file goes to are said, and Retry is the way; after a restart, it is
/// said without them.
#[test]
fn others_outside_than_was_said_are_named_before_a_retry() {
    let (mut a, dir) = client_app("teams-outside-changed", vec![]);
    let ctx = egui::Context::default();
    let texts = shown(&ctx, &mut a, vec![unsent(7, Unsent::OutsideChanged, &[ANA, "sam@client.example"], None)]);
    let said = "Someone outside your organization joined since: Retry shares the file with ana@client.example, sam@client.example";
    assert!(has_text(&texts, said) && !has_text(&texts, MAIL) && !has_text(&texts, SHARE), "{texts:?}");
    assert_eq!(asked(&click_pane(&ctx, &mut a, at(&texts, "Retry"), SIZE), "teams.retry"), [json!({"seq": 7})]);
    let texts = shown(&ctx, &mut a, vec![unsent(0, Unsent::OutsideChanged, &[], None)]);
    for w in ["Someone outside your organization joined before the file was shared", "Attach the files again to send it", "Delete"] {
        assert!(has_text(&texts, w), "{w}: {texts:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Kept back because whoever is there isn't accepted yet: said so, its files with it, and nothing to send it again
/// by until they are; then Retry sends it, and it is no longer said that they aren't.
#[test]
fn a_message_kept_from_a_stranger_waits_for_them_to_be_accepted() {
    const WHY: &str = "You haven't accepted this person yet";
    let (mut a, dir) = client_app("teams-outside-not-accepted", vec![]);
    let ctx = egui::Context::default();
    let row = |stranger: bool| ChatRow { external: true, stranger, members_said: true, ..group_row() };
    a.session.teams_apply(teams::Event::Chats { rows: vec![row(true)] });
    let texts = shown(&ctx, &mut a, vec![unsent(7, Unsent::NotAccepted, &[], None)]);
    for w in ["Not sent", WHY, "offer.pdf", "Delete", "Accept"] {
        assert!(has_text(&texts, w), "{w}: {texts:?}");
    }
    assert!(!has_text(&texts, "Retry") && !has_text(&texts, "Attach the files again to send it"), "{texts:?}");
    a.session.teams_apply(teams::Event::Chats { rows: vec![row(false)] });
    settled_at(&ctx, &mut a, SIZE);
    let texts = alone(&ctx, &mut a);
    assert!(has_text(&texts, "Not sent") && has_text(&texts, "offer.pdf") && !has_text(&texts, WHY), "{texts:?}");
    assert_eq!(asked(&click_pane(&ctx, &mut a, at(&texts, "Retry"), SIZE), "teams.retry"), [json!({"seq": 7})]);
    let _ = std::fs::remove_dir_all(dir);
}

/// In the box of a new conversation, by the people picked: a client by their address, a guest too.
#[test]
fn a_new_conversations_box_says_whom_its_files_go_to() {
    let (mut a, dir) = client_app("teams-outside-new", vec![]);
    let ctx = egui::Context::default();
    settled_at(&ctx, &mut a, SIZE);
    crate::conversations::new_chat::open(&a.session, &mut a.ui.conversations);
    let person = |address: &str, guest: bool, tenant: Option<&str>| Person {
        name: address.into(),
        address: address.into(),
        guest,
        tenant: tenant.map(str::to_string),
        ..Person::default()
    };
    let people = [person("zoe@contoso.example", false, None), person("gil@partner.example", true, None), person(ANA, false, Some("client.example"))];
    a.ui.conversations.new_chat.as_mut().unwrap().picked = people.to_vec();
    add_files(draft(&mut a.ui.conversations, NEW), vec![file(&dir, "offer.pdf")]);
    let texts = settled_at(&ctx, &mut a, SIZE);
    assert!(has_text(&texts, "Shared with gil@partner.example, ana@client.example, outside your organization"), "{texts:?}");
    // Files kept inside: the client picked, the file goes from the box, and why is said.
    a.session.prefs.teams.files_outside = false;
    let texts = settled_at(&ctx, &mut a, SIZE);
    assert!(has_text(&texts, KEPT) && !has_text(&texts, "offer.pdf"), "{texts:?}");
    a.ui.conversations.new_chat.as_mut().unwrap().picked.truncate(1);
    settled_at(&ctx, &mut a, SIZE);
    add_files(draft(&mut a.ui.conversations, NEW), vec![file(&dir, "offer.pdf")]);
    assert!(has_text(&settled_at(&ctx, &mut a, SIZE), "offer.pdf"), "to a colleague alone, it goes");
    let _ = std::fs::remove_dir_all(dir);
}

/// Whether the pane has a control named `label`.
fn has_control(ctx: &egui::Context, a: &mut MailApp, label: &str) -> bool {
    ctx.enable_accesskit();
    let size = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| crate::panes::conversations::chat(&a.session, &mut a.ui, ui, &mut Vec::new()));
    });
    out.textures_delta.clear();
    out.platform_output.accesskit_update.is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(label)))
}

/// Files kept inside: no paperclip in a conversation with someone outside, a file dropped or given back isn't
/// taken and why is said, those there already are let go; a screenshot still goes in its message. In a
/// conversation of colleagues nothing changes.
#[test]
fn files_kept_inside_leave_the_box_without_its_paperclip() {
    let (mut a, dir) = client_app("teams-outside-kept", vec![]);
    let ctx = egui::Context::default();
    settled_at(&ctx, &mut a, SIZE);
    assert!(has_control(&ctx, &mut a, "Attach a file"));
    let held = |a: &MailApp| a.ui.conversations.drafts.get(CHAT).map_or(0, |d| d.parts.len());
    add_files(draft(&mut a.ui.conversations, CHAT), vec![file(&dir, "offer.pdf")]);
    settled_at(&ctx, &mut a, SIZE);
    assert_eq!(held(&a), 1);
    a.run("teams.settings", json!({"filesOutside": false}));
    let texts = settled_at(&ctx, &mut a, SIZE);
    assert!(!has_control(&ctx, &mut a, "Attach a file") && held(&a) == 0 && has_text(&texts, KEPT), "{texts:?}");
    // Dropped on the conversation, by whatever way it comes to the box.
    add_files(draft(&mut a.ui.conversations, CHAT), vec![file(&dir, "plan.pdf")]);
    let texts = settled_at(&ctx, &mut a, SIZE);
    assert!(held(&a) == 0 && has_text(&texts, KEPT), "{texts:?}");
    // A screenshot.
    super::super::super::writing::focus_box(&ctx, &mut a);
    let shot = egui::ColorImage::filled([4, 3], egui::Color32::RED);
    let (acts, _) = pane(&ctx, &mut a, vec![Event::PasteImage(std::sync::Arc::new(shot))], SIZE);
    acts.into_iter().filter(|x| matches!(x, Action::Teams(_))).for_each(|x| a.act(x));
    assert_eq!(held(&a), 1, "the picture");
    let sent = sends(&pane(&ctx, &mut a, vec![enter()], SIZE).0);
    assert!(sent.len() == 1 && sent[0].get("files").is_none() && sent[0]["pictures"].as_array().is_some_and(|p| p.len() == 1), "{sent:?}");
    // Colleagues.
    a.session.teams_apply(teams::Event::Chats { rows: vec![group_row()] });
    settled_at(&ctx, &mut a, SIZE);
    assert!(has_control(&ctx, &mut a, "Attach a file"));
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Teams: the switch, on at first, turns it off by the command.
#[test]
fn files_outside_are_switched_off_in_the_options() {
    let (mut a, dir) = client_app("teams-outside-option", vec![]);
    let ctx = egui::Context::default();
    crate::tests::open_at(&mut a, crate::backstage::Page::Options, "teams");
    let size = egui::vec2(1280.0, 1600.0);
    let label = "Send files to people outside my organization";
    let at = settled_text_at(&ctx, &mut a, label, size).expect(label);
    let row = texts_of(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(has_text(&row, label), "{row:?}");
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let switch = nodes.iter().filter(|(_, n)| n.label() == Some(label)).filter_map(|(_, n)| n.bounds()).next().expect("the switch");
    assert!(switch.y0 <= f64::from(at.y) && f64::from(at.y) <= switch.y1, "on its line: {switch:?} {at:?}");
    assert!(a.session.prefs.teams.files_outside);
    click_at(&ctx, &mut a, egui::pos2(((switch.x0 + switch.x1) / 2.0) as f32, ((switch.y0 + switch.y1) / 2.0) as f32), 1, size);
    assert!(!a.session.prefs.teams.files_outside);
    let _ = std::fs::remove_dir_all(dir);
}

/// A file on another organisation's OneDrive: said so, and the browser alone, at once; it is said neither to be
/// another site's, nor to be shown in its folder. A name that only looks like one is another site's.
#[test]
fn a_file_on_another_organisations_onedrive_opens_in_the_browser_alone() {
    const FOREIGN: &str = "In another organization's OneDrive";
    let url = "https://client-my.sharepoint.com/personal/sam/answer.docm";
    let (mut a, dir) = client_app("teams-outside-card", vec![with_file("answer.docm", url)]);
    let ctx = egui::Context::default();
    settled_at(&ctx, &mut a, SIZE);
    let texts = alone(&ctx, &mut a);
    assert!(has_text(&texts, FOREIGN) && has_text(&texts, "48 KB · client-my.sharepoint.com"), "{texts:?}");
    assert!(!has_text(&texts, "Open") && !has_text(&texts, "Link to another site"), "{texts:?}");
    assert!(!texts.iter().any(|(t, _)| t.contains("shown in its folder")), "{texts:?}");
    let acts = click_pane(&ctx, &mut a, at(&texts, "Open in browser"), SIZE);
    assert!(acts.iter().any(|x| matches!(x, Action::OpenUrl(u) if u == url)));
    let _ = std::fs::remove_dir_all(dir);
    for url in ["https://client-my.sharepoint.com.evil.example/a.pdf", "https://sharepoint.com/a.pdf", "https://client-my-sharepoint.com/a.pdf"] {
        let (mut a, dir) = client_app("teams-outside-card", vec![with_file("answer.pdf", url)]);
        let texts = settled_at(&ctx, &mut a, SIZE);
        assert!(!has_text(&texts, FOREIGN) && has_text(&texts, "Link to another site") && has_text(&texts, "Open"), "{url}: {texts:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A stranger's file has no button until they are accepted, wherever it is.
#[test]
fn a_strangers_file_has_no_button() {
    let ctx = egui::Context::default();
    for url in ["https://client-my.sharepoint.com/a.pdf", "https://contoso-my.sharepoint.com/a.pdf", "https://evil.example/a.pdf"] {
        for stranger in [true, false] {
            let (mut a, dir) = client_app("teams-outside-stranger", vec![with_file("a.pdf", url)]);
            a.session.teams_apply(teams::Event::Chats { rows: vec![ChatRow { external: true, stranger, ..group_row() }] });
            let texts = settled_at(&ctx, &mut a, SIZE);
            assert!(has_text(&texts, "a.pdf"), "{texts:?}");
            assert_eq!(has_text(&texts, "Open in browser"), !stranger, "{url}: {texts:?}");
            assert!(!stranger || !has_text(&texts, "Open"), "{url}: {texts:?}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Each of them light and dark, in the narrowest pane, and in languages longer or written from the right:
/// every button is there, whole in the window, none over another.
#[test]
fn the_ways_out_in_every_look() {
    let messages = vec![
        said("m0", user("u-ana", "Ana Exemple"), NOW - 600, para(vec![words("Can you send the offer?")])),
        with_file("answer.xlsx", "https://client-my.sharepoint.com/personal/sam/answer.xlsx"),
    ];
    let (mut a, dir) = client_app("teams-outside-frames", messages);
    let two =
        [unsent(7, Unsent::OutsideNotShared, &[ANA, "paul.dupont-lefevre@client.example"], Some(PAGE)), unsent(8, Unsent::MembersUnknown, &[], None)];
    a.session.teams_apply(teams::Event::Outbox { chat: CHAT.into(), items: two.to_vec(), took: None });
    add_files(draft(&mut a.ui.conversations, CHAT), vec![file(&dir, "offer with a rather long name, second version.pdf")]);
    let ctx = egui::Context::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(PathBuf::from);
    let mut tex = Textures::default();
    for (look, dark, language, size) in [
        ("light", false, "en", SIZE),
        ("dark", true, "en", SIZE),
        ("narrow", false, "en", (640, 900)),
        ("french-narrow", false, "fr", (640, 900)),
        ("russian-narrow", false, "ru", (640, 900)),
        ("arabic", true, "ar", SIZE),
        ("arabic-narrow", false, "ar", (640, 900)),
    ] {
        a.ui.dark = Some(dark);
        a.ui.language = language.into();
        for _ in 0..8 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("teams-outside-files-{look}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, size);
        let texts = texts_of(&shapes);
        let mut buttons: Vec<egui::Rect> = Vec::new();
        for (button, times) in [(SHARE, 1), (MAIL, 2), ("Retry", 2), ("Delete", 2)] {
            let there: Vec<egui::Rect> = off_ribbon(&a, texts.clone()).iter().filter(|(t, _)| t == i18n::t(button)).map(|(_, r)| *r).collect();
            assert_eq!(there.len(), times, "{look}: {button}: {texts:?}");
            buttons.extend(there);
        }
        for (i, b) in buttons.iter().enumerate() {
            assert!(b.left() >= 0.0 && b.right() <= size.0 as f32, "{look}: out of the window at {b:?}");
            assert!(buttons.iter().skip(i + 1).all(|o| !o.intersects(*b)), "{look}: over another at {b:?}: {buttons:?}");
        }
    }
    a.ui.language = "en".into();
    i18n::set_current(i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
