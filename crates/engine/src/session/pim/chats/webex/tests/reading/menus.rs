// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of what a space and a message offer.

use super::*;
use crate::{ChatAction, ChatActionId as A};

fn offered(actions: &[ChatAction]) -> Vec<A> {
    actions.iter().filter(|a| a.possible).map(|a| a.id).collect()
}

/// A space's menu says what it is now; what Webex doesn't know of is marked as kept on this computer.
/// Opening and calling in Webex: a conversation of two whose address is known alone.
#[test]
fn a_space_offers_what_it_can() {
    let mut s = listed("webex-menu-space");
    let link = app_link(AppLink::Im, "karim@fabrikam.example");
    let two = |link: Option<String>| ChatRow { kind: ChatKind::OneOnOne, link, ..at(GARDEN, "Karim", 1, 3) };
    says(&mut s, Said::Chats { rows: vec![two(link.clone())], whole: false });
    let of = |s: &Session, chat: &str| s.chat_actions(ChatService::Webex, Some(chat));
    assert_eq!(
        offered(&of(&s, GARDEN)),
        [A::NewChat, A::MarkRead, A::Favorite, A::Notifications, A::Mute, A::OpenInWebex, A::CallInWebex, A::Filter]
    );
    assert_eq!(offered(&of(&s, ROOF)), [A::NewChat, A::MarkUnread, A::Favorite, A::Notifications, A::Mute, A::Filter]);
    says(&mut s, Said::Chats { rows: vec![two(None), ChatRow { link, ..at(ROOF, "Roof", 2, 0) }], whole: false });
    for chat in [ROOF, GARDEN] {
        assert!(!offered(&of(&s, chat)).iter().any(|a| matches!(a, A::OpenInWebex | A::CallInWebex)), "{chat}");
    }
    let here: Vec<A> = of(&s, ROOF).iter().filter(|a| a.local).map(|a| a.id).collect();
    assert_eq!(here, [A::MarkUnread, A::Favorite, A::Notifications, A::Mute]);
    s.run("webex.setFavorite", &json!({"chat": ROOF, "on": true})).unwrap();
    s.run("webex.setNotify", &json!({"chat": ROOF, "level": "mentions"})).unwrap();
    s.run("webex.mute", &json!({"chat": ROOF, "until": s.clock.now + 60})).unwrap();
    let said = |s: &Session, id: A| of(s, ROOF).into_iter().find(|a| a.id == id).map(|a| (a.command, a.params));
    assert_eq!(said(&s, A::Unfavorite), Some((Some("webex.setFavorite"), json!({"chat": ROOF, "on": false}))));
    assert_eq!(said(&s, A::Notifications), Some((Some("webex.setNotify"), json!({"chat": ROOF, "level": "mentions"}))));
    assert_eq!(said(&s, A::Unmute), Some((Some("webex.mute"), json!({"chat": ROOF, "until": 0}))));
    // Nothing aimed at, or nothing allowed.
    assert_eq!(offered(&s.chat_actions(ChatService::Webex, None)), [A::NewChat, A::Filter]);
    s.prefs.webex_chat.allowed = false;
    assert_eq!(offered(&of(&s, GARDEN)), []);
    done(s);
}

/// A message's: one's own is edited and deleted; one deleted, that can't be shown, of the system or
/// being deleted offers nothing.
#[test]
fn a_message_offers_what_it_can() {
    let mut s = listed("webex-menu-message");
    s.webex_show(Some(ROOF.into()));
    let mine = ChatMessage { sender: Sender::User { id: me().id, name: me().name, identity_type: None, tenant_id: None }, ..message(ROOF, 2) };
    let all = vec![
        message(ROOF, 1),
        mine.clone(),
        ChatMessage { deleted: Some(AT), ..message(ROOF, 3) },
        ChatMessage { unshowable: true, ..message(ROOF, 4) },
        ChatMessage { kind: quatrelle_model::pim::teams::MessageKind::System, ..message(ROOF, 5) },
    ];
    says(&mut s, Said::Messages { chat: ROOF.into(), messages: all, fresh: true, older: false });
    let of = |s: &Session, chat: &str, n: i64| offered(&s.message_actions(ChatService::Webex, chat, &format!("TQ{n:05}")));
    assert_eq!(of(&s, ROOF, 1), [A::Reply, A::CopyText]);
    assert_eq!(of(&s, ROOF, 2), [A::Reply, A::CopyText, A::Edit, A::Delete]);
    for n in 3..7 {
        assert_eq!(of(&s, ROOF, n), [], "{n}");
    }
    assert_eq!(of(&s, GARDEN, 1), [], "not the open one");
    s.webex_chats.may_write = MayWrite::Moderators;
    assert_eq!((of(&s, ROOF, 1), of(&s, ROOF, 2)), (vec![A::CopyText], vec![A::CopyText, A::Delete]));
    let what = OutKind::Delete { message: mine.id, created: mine.created };
    says(&mut s, Said::Outbox { outgoing: vec![Outgoing { local: "d".into(), chat: ROOF.into(), what, ..Outgoing::default() }], firsts: vec![] });
    assert_eq!(of(&s, ROOF, 2), [], "being deleted");
    done(s);
}
