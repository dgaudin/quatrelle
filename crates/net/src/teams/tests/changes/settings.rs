// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A chat's settings through Graph, against the fake: each reaches its route (read, unread, read
//! up to a time, hidden, renamed, pinned and unpinned) and a message of the user's deleted comes
//! back; what is set offline goes once, its last value, kept across a restart; leaving reads the
//! membership then removes it, and is never kept to go later; a message's and a row's link are
//! Teams' own or nothing; at most 50 pins are read; leaving without its permission is said, and
//! not asked again.

use quatrelle_model::pim::teams::{ChatSetting, Outcome, PinnedMessage, Removal, Status};

use super::super::sync::{GROUP, group};
use super::super::worker::said;
use super::*;
use crate::fake_graph::{FakeMessage, FakeTeams, membership_id};
use crate::oauth::{TEAMS_LEAVE_SCOPE, TEAMS_SCOPE};
use crate::teams::graph::{membership_ok, message_of, pinned_of};
use crate::teams::store::Copy;

/// An organisation named by its GUID: the rows' links are built.
const GUID: &str = "00000000-0000-0000-0000-00000000c1c1";

impl Run {
    fn set(&mut self, chat: &str, setting: ChatSetting) {
        self.w.job(Job::Setting { chat: chat.into(), setting });
    }

    fn leave(&mut self, chat: &str, what: Removal) {
        self.w.job(Job::Remove { chat: chat.into(), what });
    }

    /// The settings said done or not after event number `from`, of `chat`.
    fn settings_said(&self, from: usize, chat: &str) -> Vec<(ChatSetting, Outcome)> {
        let said = self.events().into_iter().skip(from);
        said.filter_map(|e| match e {
            model::Event::SettingDone { chat: c, setting, outcome } if c == chat => Some((setting, outcome)),
            _ => None,
        })
        .collect()
    }

    /// The leaves said after event number `from`, of `chat`.
    fn leaves_said(&self, from: usize, chat: &str) -> Vec<Outcome> {
        let said = self.events().into_iter().skip(from);
        said.filter_map(|e| match e {
            model::Event::RemovalDone { chat: c, what: Removal::Leave, outcome } if c == chat => Some(outcome),
            _ => None,
        })
        .collect()
    }

    /// The pins said of `chat` after event number `from`.
    fn pins_said(&self, from: usize, chat: &str) -> Vec<Vec<PinnedMessage>> {
        let said = self.events().into_iter().skip(from);
        said.filter_map(|e| match e {
            model::Event::Pinned { chat: c, messages } if c == chat => Some(messages),
            _ => None,
        })
        .collect()
    }

    /// `setting` set, turns for two seconds: what was said of it.
    fn setting_made(&mut self, chat: &str, setting: ChatSetting) -> Vec<Outcome> {
        let from = self.events().len();
        self.set(chat, setting.clone());
        self.turns(Duration::from_secs(2));
        self.settings_said(from, chat).into_iter().filter(|(s, _)| *s == setting).map(|(_, o)| o).collect()
    }

    fn fake_chat<T>(&self, chat: &str, f: impl FnOnce(&crate::fake_graph::FakeChat) -> T) -> T {
        self.fake(|t| f(t.chat(chat).unwrap()))
    }
}

fn plans() -> FakeTeams {
    teams_with(vec![chat(CHAT, T0, 4), group(GROUP, Some("Plans"), T0)])
}

#[test]
fn each_teams_setting_reaches_graph() {
    let mut r = run(plans());
    let done = vec![Outcome::Done];
    // Unread: from its last message; then read up to a time; then read.
    assert_eq!(r.setting_made(CHAT, ChatSetting::Unread), done);
    assert_eq!(r.hits("markChatUnreadForUser"), 1);
    assert_eq!(r.fake_chat(CHAT, |c| c.read_time.clone()), rfc3339(T0 + 3 * MINUTE - 1));
    let up_to = ChatSetting::ReadUpTo { message: OWN.into(), at: T0 + MINUTE };
    assert_eq!(r.setting_made(CHAT, up_to), done);
    assert_eq!(r.fake_chat(CHAT, |c| c.read_time.clone()), rfc3339(T0 + MINUTE));
    assert_eq!(r.record(CHAT).chat.last_read, Some(T0 + MINUTE), "kept as Graph has it");
    let reads = r.hits("markChatReadForUser");
    assert_eq!(r.setting_made(CHAT, ChatSetting::Read), done);
    assert_eq!(r.hits("markChatReadForUser"), reads + 1);
    // Hidden, then shown again.
    assert_eq!(r.setting_made(CHAT, ChatSetting::Hidden(true)), done);
    assert!(r.fake_chat(CHAT, |c| c.hidden) && r.record(CHAT).chat.hidden);
    assert_eq!(r.setting_made(CHAT, ChatSetting::Hidden(false)), done);
    assert!(!r.fake_chat(CHAT, |c| c.hidden));
    assert_eq!((r.hits("hideForUser"), r.hits("unhideForUser")), (1, 1));
    // A group renamed; a one-on-one chat, or a name Graph won't take, refused before any request.
    assert_eq!(r.setting_made(GROUP, ChatSetting::Name("Weekly plans".into())), done);
    assert_eq!(r.fake_chat(GROUP, |c| c.topic.clone()).as_deref(), Some("Weekly plans"));
    assert_eq!(r.row(GROUP).name, "Weekly plans");
    let refused = vec![Outcome::Refused { code: 0 }];
    assert_eq!(r.setting_made(CHAT, ChatSetting::Name("Ana and me".into())), refused);
    assert_eq!(r.setting_made(GROUP, ChatSetting::Name("Plans: 2027".into())), refused);
    assert_eq!(r.setting_made(GROUP, ChatSetting::Name("x".repeat(251))), refused);
    assert_eq!(r.setting_made(GROUP, ChatSetting::Favorite(true)), refused, "Teams keeps no favourite");
    assert_eq!(r.hits("updateChat"), 1);
    // Pinned, its pins read again; unpinned by the pin's own id.
    let from = r.events().len();
    assert_eq!(r.setting_made(CHAT, ChatSetting::Pin { message: OWN.into(), on: true }), done);
    assert_eq!(r.fake_chat(CHAT, |c| c.pinned.clone()), [OWN]);
    let pins = r.pins_said(from, CHAT);
    assert_eq!(pins.last().map(|p| p.iter().map(|m| m.id.clone()).collect::<Vec<_>>()), Some(vec![OWN.to_string()]));
    assert_eq!(r.setting_made(CHAT, ChatSetting::Pin { message: OWN.into(), on: false }), done);
    assert!(r.fake_chat(CHAT, |c| c.pinned.is_empty()));
    assert_eq!((r.hits("pin"), r.hits("unpin")), (1, 1));
    // A message of the user's deleted, then brought back by the user's own path.
    r.op(delete(CHAT, "1-1", OWN, T0 + MINUTE));
    r.turns(Duration::from_secs(3));
    assert!(r.kept(CHAT, OWN, T0 + MINUTE).deleted.is_some());
    r.op(Op::Undelete { chat: CHAT.into(), local: "1-2".into(), message: OWN.into(), created: T0 + MINUTE });
    r.turns(Duration::from_secs(3));
    assert_eq!(r.routes(), ["softDelete", "undoSoftDelete"]);
    assert!(r.fake_chat(CHAT, |c| c.messages.iter().any(|m| m.id == OWN && m.deleted.is_none())), "Teams has it back");
    assert!(r.kept(CHAT, OWN, T0 + MINUTE).deleted.is_none());
    assert!(r.ops().is_empty());
}

#[test]
fn a_teams_setting_offline_leaves_once_with_its_last_value() {
    let mut r = run(plans());
    r.w.work_offline(true);
    let from = r.events().len();
    r.set(GROUP, ChatSetting::Name("First".into()));
    r.set(GROUP, ChatSetting::Name("Second".into()));
    r.set(CHAT, ChatSetting::Unread);
    r.turns(Duration::from_secs(3));
    assert_eq!((r.hits("updateChat"), r.hits("markChatUnreadForUser")), (0, 0), "nothing goes offline");
    assert!(r.settings_said(from, GROUP).is_empty(), "nothing said done or refused");
    assert_eq!(r.row(GROUP).name, "Second", "the row shows what is wanted");
    assert!(r.row(CHAT).unread >= 1);
    // Kept in the copy: Quatrelle started again, they go, the last name only, once each.
    let mut r = restart(r);
    r.turns(Duration::from_secs(10));
    assert_eq!((r.hits("updateChat"), r.hits("markChatUnreadForUser")), (1, 1));
    assert_eq!(r.fake_chat(GROUP, |c| c.topic.clone()).as_deref(), Some("Second"));
    assert_eq!(r.settings_said(0, GROUP), [(ChatSetting::Name("Second".into()), Outcome::Done)]);
    r.turns(Duration::from_secs(10));
    assert_eq!(r.hits("updateChat"), 1, "not again");
    assert!(r.w.copy.as_ref().unwrap().read("pending-settings.json").is_none(), "nothing waits");
    // Offline then back, the same worker: it goes when Teams can be asked.
    r.w.work_offline(true);
    r.set(CHAT, ChatSetting::Hidden(true));
    r.turns(Duration::from_secs(2));
    assert_eq!(r.hits("hideForUser"), 0);
    r.w.work_offline(false);
    r.turns(Duration::from_secs(3));
    assert_eq!(r.hits("hideForUser"), 1);
}

#[test]
fn leaving_reads_the_membership_then_removes_it_never_queued() {
    let mut r = run(plans());
    // Offline: said so at once, and never asked later.
    r.w.work_offline(true);
    let from = r.events().len();
    r.leave(GROUP, Removal::Leave);
    assert_eq!(r.leaves_said(from, GROUP), [Outcome::Offline]);
    r.w.work_offline(false);
    r.turns(Duration::from_secs(5));
    assert_eq!(r.hits("removeMember"), 0, "a leave isn't kept to go later");
    // A one-on-one chat can't be left; Teams can't delete a chat or clear its history.
    let from = r.events().len();
    r.leave(CHAT, Removal::Leave);
    assert_eq!(r.leaves_said(from, CHAT), [Outcome::Refused { code: 0 }]);
    r.leave(GROUP, Removal::Delete);
    r.leave(GROUP, Removal::ClearHistory);
    let refused = r.events().into_iter().skip(from).filter(|e| matches!(e, model::Event::RemovalDone { outcome: Outcome::Refused { code: 0 }, .. }));
    assert_eq!(refused.count(), 3);
    // Online: the membership read, then removed by its id; the chat stays, read-only.
    let (members, from) = (r.hits("members"), r.events().len());
    r.leave(GROUP, Removal::Leave);
    r.turns(Duration::from_secs(2));
    assert!(r.hits("members") > members, "the membership is read when leaving");
    assert_eq!(r.hits("removeMember"), 1);
    assert_eq!(r.leaves_said(from, GROUP), [Outcome::Done]);
    assert!(r.fake_chat(GROUP, |c| c.members.iter().all(|u| u.id != ME)), "no longer a member");
    assert!(r.record(GROUP).chat.left, "left in the copy");
    assert!(r.events().into_iter().skip(from).any(|e| matches!(e, model::Event::Removed { chat } if chat == GROUP)));
    // Asked, then "Work offline" before its turn: not left, said so, not asked once back.
    let mut r = run(plans());
    let from = r.events().len();
    r.leave(GROUP, Removal::Leave);
    r.w.work_offline(true);
    assert_eq!(r.leaves_said(from, GROUP), [Outcome::Offline]);
    r.w.work_offline(false);
    r.turns(Duration::from_secs(5));
    assert_eq!(r.hits("removeMember"), 0);
    // The network away when its turn comes: said, never tried again.
    let mut r = run(teams_with(vec![group(GROUP, Some("Plans"), T0), group(OTHER, Some("More"), T0)]));
    r.fake(|t| t.fail_next.insert("members".into(), 1));
    let from = r.events().len();
    r.leave(OTHER, Removal::Leave);
    r.turns(Duration::from_secs(10));
    assert_eq!(r.leaves_said(from, OTHER), [Outcome::Offline]);
    assert_eq!(r.hits("removeMember"), 0);
}

/// A message of Ana's as Graph gives it, `id`, saying `html`.
fn anas(id: &str, html: &str) -> serde_json::Value {
    json!({
        "id": id, "createdDateTime": rfc3339(T0), "lastModifiedDateTime": rfc3339(T0), "messageType": "message",
        "from": {"user": {"id": "u-ana", "displayName": "Ana Exemple"}},
        "body": {"contentType": "html", "content": html},
    })
}

#[test]
fn a_web_url_of_another_host_is_dropped() {
    let message = |url: serde_json::Value| {
        let mut v = anas(ANAS, "<p>Hi</p>");
        v["webUrl"] = url;
        message_of(CHAT, &v).web_url
    };
    let teams = format!("https://teams.microsoft.com/l/message/{CHAT}/{ANAS}?context=%7B%7D");
    assert_eq!(message(json!(teams)).as_deref(), Some(teams.as_str()), "Teams' own is kept");
    assert_eq!(message(json!(format!("https://evil.example/l/message/{CHAT}/{ANAS}"))), None, "another host");
    assert_eq!(message(json!(format!("http://teams.microsoft.com/l/message/{CHAT}/{ANAS}"))), None, "not https");
    assert_eq!(message(json!("https://teams.microsoft.com/l/meetup-join/x")), None, "not a chat's");
    assert_eq!(message(json!("https://teams.microsoft.com:8443/l/message/x/1")), None, "another port");
    let long = format!("{teams}&x={}", "a".repeat(2_048));
    assert_eq!(message(json!(long)), None, "past 2 048 bytes");
    assert_eq!((message(json!(null)), message(json!(7))), (None, None));
}

#[test]
fn a_row_link_is_the_checked_web_url_or_built() {
    let mut elsewhere = group(OTHER, Some("Elsewhere"), T0);
    elsewhere.link = Some(Some(format!("https://evil.example/l/chat/{OTHER}/0?tenantId={TENANT}")));
    let r = run(teams_with(vec![chat(CHAT, T0, 4), elsewhere]));
    // The organisation isn't named by a GUID: nothing is built, Graph's Teams link is kept.
    let graphs = format!("https://teams.microsoft.com/l/chat/{CHAT}/0?tenantId={TENANT}");
    assert_eq!(r.row(CHAT).link.as_deref(), Some(graphs.as_str()));
    assert_eq!(r.row(OTHER).link, None, "another host's is dropped");
    // Named by its GUID: built, Graph's set aside.
    let teams = FakeTeams { chats: vec![chat(CHAT, T0, 4)], ..FakeTeams::new(super::super::me(), GUID) };
    let r = super::super::sync::run_as(teams, GUID, |_| {});
    let built = format!(
        "https://teams.microsoft.com/l/chat/19%3Aa1b2%40thread.v2/conversations?context=%7B%22contextType%22%3A%22chat%22%7D&tenantId={GUID}"
    );
    assert_eq!(r.row(CHAT).link.as_deref(), Some(built.as_str()));
}

#[test]
fn at_most_50_pinned_are_read() {
    let mut g = group(GROUP, Some("Plans"), T0);
    for n in 1..=60 {
        let at = T0 + n * MINUTE;
        g.messages.push(FakeMessage::new(&at.to_string(), Some("u-ana"), &rfc3339(at), &format!("<p>Pinned {n}</p>")));
        g.pinned.push(at.to_string());
    }
    let mut r = run(teams_with(vec![g]));
    let from = r.events().len();
    r.w.job(Job::Pinned { chat: GROUP.into() });
    r.turns(Duration::from_secs(2));
    let said = r.pins_said(from, GROUP);
    assert_eq!(said.len(), 1, "read once");
    let pins = &said[0];
    assert_eq!(pins.len(), 50);
    assert!(pins.windows(2).all(|p| p[0].at >= p[1].at), "newest first");
    assert_eq!((pins[0].author.as_str(), pins[0].excerpt.as_str()), ("Ana Exemple", "Pinned 60"));
    assert_eq!(r.hits("pins"), 1);
    // A chat the copy doesn't have: nothing asked.
    r.w.job(Job::Pinned { chat: "19:none@thread.v2".into() });
    r.turns(Duration::from_secs(2));
    assert_eq!(r.hits("pins"), 1);
}

#[test]
fn a_missing_scope_is_said_and_nothing_retried() {
    assert!(!TEAMS_SCOPE.contains("ChatMember"), "never asked with the rest");
    let missing = Status::PermissionMissing { scope: TEAMS_LEAVE_SCOPE.into() };
    // The sign-in said nothing of what it granted: Graph's 403 says it.
    let mut teams = plans();
    teams.missing_scope = Some("ChatMember.ReadWrite");
    let mut r = run(teams);
    let from = r.events().len();
    r.leave(GROUP, Removal::Leave);
    r.turns(Duration::from_secs(2));
    assert_eq!(r.hits("removeMember"), 1);
    assert_eq!(r.leaves_said(from, GROUP), [Outcome::Refused { code: 403 }]);
    assert!(said(&r.events(), &missing), "the status says what is missing");
    r.leave(GROUP, Removal::Leave);
    r.turns(Duration::from_secs(5));
    assert_eq!(r.hits("removeMember"), 1, "not asked again");
    assert_eq!(r.leaves_said(from, GROUP), [Outcome::Refused { code: 403 }, Outcome::Refused { code: 403 }]);
    assert!(!r.record(GROUP).chat.left);
    // The sign-in said what it granted, without it: refused before any request.
    let mut r = run(plans());
    r.w.tokens.as_mut().unwrap().granted = "https://graph.microsoft.com/Chat.ReadWrite offline_access".into();
    let (members, from) = (r.hits("members"), r.events().len());
    r.leave(GROUP, Removal::Leave);
    r.turns(Duration::from_secs(2));
    assert_eq!((r.hits("members"), r.hits("removeMember")), (members, 0));
    assert_eq!(r.leaves_said(from, GROUP), [Outcome::Refused { code: 403 }]);
    assert!(said(&r.events(), &missing));
    // Granted, by its short name too: it goes.
    let mut r = run(plans());
    r.w.tokens.as_mut().unwrap().granted = "Chat.ReadWrite ChatMember.ReadWrite".into();
    r.leave(GROUP, Removal::Leave);
    r.turns(Duration::from_secs(2));
    assert_eq!(r.hits("removeMember"), 1);
    assert!(r.record(GROUP).chat.left);
}

/// Probe: the settings waiting read back from the copy are a file anyone could have written. One
/// under another chat's or setting's key, of a setting Teams doesn't keep, naming an id that
/// climbs, or not a record, is passed over; a file that isn't JSON is no more than none.
#[test]
fn the_settings_kept_are_read_back_as_hostile() {
    let r = run(plans());
    let write =
        |copy: &Copy, bytes: Vec<u8>| copy.store.write_account_files(model::TEAMS_ACCOUNT, &[("pending-settings.json".into(), bytes)]).unwrap();
    let record = |chat: &str, s: ChatSetting| json!({"chat": chat, "setting": s});
    let mut all = serde_json::Map::new();
    all.insert(format!("{GROUP}/name"), record(GROUP, ChatSetting::Name("Kept".into())));
    all.insert(format!("{CHAT}/hidden"), record(GROUP, ChatSetting::Hidden(true)));
    all.insert(format!("{GROUP}/favorite"), record(GROUP, ChatSetting::Favorite(true)));
    all.insert(format!("{GROUP}/pin:../x"), record(GROUP, ChatSetting::Pin { message: "../x".into(), on: true }));
    all.insert("../x/hidden".into(), record("../x", ChatSetting::Hidden(true)));
    all.insert(format!("{CHAT}/read"), json!({"chat": 7}));
    write(r.w.copy.as_ref().unwrap(), serde_json::to_vec(&all).unwrap());
    let mut r = restart(r);
    r.turns(Duration::from_secs(10));
    assert_eq!(r.hits("updateChat"), 1, "the sound one goes");
    assert_eq!(r.fake_chat(GROUP, |c| c.topic.clone()).as_deref(), Some("Kept"));
    assert_eq!((r.hits("hideForUser"), r.hits("pin"), r.hits("markChatReadForUser")), (0, 0, 0), "the others are passed over");
    // Not JSON: none waits, and settings go as before.
    write(r.w.copy.as_ref().unwrap(), b"{not json".to_vec());
    let mut r = restart(r);
    r.turns(Duration::from_secs(5));
    assert_eq!(r.setting_made(CHAT, ChatSetting::Hidden(true)), [Outcome::Done]);
}

/// Probe: a membership's or a pin's id comes from Graph, and goes into an address only as one
/// segment or Graph's base64: one that climbs, or carries a query, is never sent.
#[test]
fn an_id_from_graph_that_climbs_never_goes_into_an_address() {
    assert!(membership_ok(&membership_id(GROUP, ME)), "Graph's base64");
    for bad in ["", "..", "a/../b", "../x", "a?b", "a#b", "a\\b", "x/.."] {
        assert!(!membership_ok(bad), "{bad}");
    }
    let pin = |id: &str, message: &str| pinned_of(&json!({"id": id, "message": anas(message, "<p>Hi</p>")}));
    assert!(pin(ANAS, ANAS).is_some());
    assert!(pin("../x", ANAS).is_none() && pin("a/b", ANAS).is_none(), "a pin's id that climbs");
    assert!(pin(ANAS, "a/b").is_none(), "a message's id that climbs");
    // Its text on one line, cut.
    let long = pinned_of(&json!({"id": ANAS, "message": anas(ANAS, &format!("<p>{}</p><p>end</p>", "w ".repeat(300)))})).unwrap();
    assert!(long.1.excerpt.chars().count() <= 200 && !long.1.excerpt.contains('\n'));
}

/// Read up to a message (a notification's "Mark as read"): what came after stays unread; never
/// back, nor less than the whole chat already waiting to be marked read.
#[test]
fn read_up_to_a_message_leaves_what_came_after() {
    let mut r = run(plans());
    assert_eq!(r.setting_made(CHAT, ChatSetting::Read), [Outcome::Done]);
    let at = [NOW + MINUTE, NOW + 2 * MINUTE, NOW + 3 * MINUTE];
    for t in at {
        r.fake(|f| {
            f.clock = Some(t + 1000);
            f.chat_mut(CHAT).unwrap().messages.push(FakeMessage::new(&t.to_string(), Some("u-ana"), &rfc3339(t), "<p>Hi</p>"));
        });
    }
    r.turns(Duration::from_secs(11));
    assert_eq!(r.row(CHAT).unread, 3);
    let to = |t: i64| ChatSetting::ReadTo { message: t.to_string() };
    let (reads, unreads) = (r.hits("markChatReadForUser"), r.hits("markChatUnreadForUser"));
    assert_eq!(r.setting_made(CHAT, to(at[1])), [Outcome::Done]);
    assert_eq!((r.hits("markChatReadForUser"), r.hits("markChatUnreadForUser")), (reads, unreads + 1));
    assert_eq!(r.fake_chat(CHAT, |c| c.read_time.clone()), rfc3339(at[1]));
    assert_eq!((r.row(CHAT).unread, r.record(CHAT).chat.last_read), (1, Some(at[1])));
    // An older notification, answered after: nothing is asked, nothing unread again.
    assert_eq!(r.setting_made(CHAT, to(at[0])), [Outcome::Done]);
    assert_eq!((r.hits("markChatUnreadForUser"), r.row(CHAT).unread), (unreads + 1, 1));
    // Offline: shown at once, and the whole chat's stays the one wanted.
    r.w.work_offline(true);
    r.set(CHAT, to(at[2]));
    r.turns(Duration::from_secs(1));
    assert_eq!(r.row(CHAT).unread, 0);
    r.set(CHAT, ChatSetting::Read);
    r.set(CHAT, to(at[2]));
    r.w.work_offline(false);
    r.turns(Duration::from_secs(10));
    assert_eq!((r.hits("markChatReadForUser"), r.hits("markChatUnreadForUser")), (reads + 1, unreads + 1));
}

/// Probe: all of it read on another device since, which the copy doesn't know yet: a notification left
/// on screen, answered, makes nothing unread again there, and what was read further is known here. Read
/// less far than the message, it is read up to it. An answer that doesn't say marks nothing.
#[test]
fn read_up_to_a_message_never_unreads_what_was_read_elsewhere() {
    let mut r = run(plans());
    assert_eq!(r.setting_made(CHAT, ChatSetting::Read), [Outcome::Done]);
    let at = [NOW + MINUTE, NOW + 2 * MINUTE, NOW + 3 * MINUTE];
    for t in at {
        r.fake(|f| {
            f.clock = Some(t + 1000);
            f.chat_mut(CHAT).unwrap().messages.push(FakeMessage::new(&t.to_string(), Some("u-ana"), &rfc3339(t), "<p>Hi</p>"));
        });
    }
    r.turns(Duration::from_secs(11));
    assert_eq!(r.row(CHAT).unread, 3);
    let to = |t: i64| ChatSetting::ReadTo { message: t.to_string() };
    let unreads = r.hits("markChatUnreadForUser");
    let elsewhere = |r: &mut Run, t: &str| r.fake(|f| f.chat_mut(CHAT).unwrap().read_time = t.to_string());
    elsewhere(&mut r, "some day");
    assert_eq!(r.setting_made(CHAT, to(at[0])), [Outcome::Refused { code: 0 }]);
    assert_eq!((r.hits("markChatUnreadForUser"), r.row(CHAT).unread), (unreads, 3));
    elsewhere(&mut r, &rfc3339(at[0]));
    assert_eq!(r.setting_made(CHAT, to(at[1])), [Outcome::Done]);
    assert_eq!((r.hits("markChatUnreadForUser"), r.fake_chat(CHAT, |c| c.read_time.clone())), (unreads + 1, rfc3339(at[1])));
    let more = [at[2] + MINUTE, at[2] + 2 * MINUTE];
    elsewhere(&mut r, &rfc3339(more[1]));
    assert_eq!(r.setting_made(CHAT, to(at[2])), [Outcome::Done]);
    assert_eq!((r.hits("markChatUnreadForUser"), r.fake_chat(CHAT, |c| c.read_time.clone())), (unreads + 1, rfc3339(more[1])));
    assert_eq!((r.row(CHAT).unread, r.record(CHAT).chat.last_read), (0, Some(more[1])));
}
