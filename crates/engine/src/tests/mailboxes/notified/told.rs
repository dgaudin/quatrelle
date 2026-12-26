// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: which new mail is told, and the message of a notification acted on from it: that
//! one whatever the window shows, to Deleted Items and no further, nothing once it's gone.

use super::*;
use crate::CmdResult;
use quatrelle_model::{EmailAddress, MessageKey, Summary};

const INBOX: &str = "INBOX";

fn letter(account: &str, uid: u32, from: &str, subject: &str) -> Summary {
    Summary {
        key: MessageKey { account: account.into(), folder: INBOX.into(), validity: 9, uid },
        subject: subject.into(),
        message_id: format!("<{uid}@{account}.example>"),
        from: EmailAddress::new("", from),
        date: NOW - 60,
        ..Default::default()
    }
}

/// `new` come to `account`'s Inbox, on top of what it has.
fn comes(s: &mut Session, account: &str, new: Vec<Summary>) {
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder(account, INBOX).unwrap();
    for mut m in new {
        m.key.validity = st.validity;
        st.messages.insert(0, m);
    }
    store.save_folder(account, INBOX, &st).unwrap();
    s.apply(Event::FolderChanged { account: account.into(), folder: INBOX.into() });
}

fn told(s: &mut Session) -> Vec<String> {
    let mut out: Vec<String> = s.take_new_mail().into_iter().map(|m| m.subject).collect();
    out.sort();
    out
}

fn act(s: &mut Session, key: &MessageKey, action: &str) -> CmdResult {
    s.run("mail.fromNotification", &json!({"key": key.to_id(), "action": action}))
}

/// The message with `subject` in `folder` of the sample account.
fn find(s: &mut Session, folder: &str, subject: &str) -> Option<Summary> {
    s.folder_state("sample", folder).messages.iter().find(|m| m.subject == subject).map(|m| Summary::clone(m))
}

fn folder_of(s: &Session, role: FolderRole) -> String {
    s.account("sample").unwrap().folder(role).unwrap().path.clone()
}

/// A sample session where `subject` just came, and its key.
fn with_news(name: &str, subject: &str) -> (Session, MessageKey) {
    let mut s = sample_session(name);
    comes(&mut s, "sample", vec![letter("sample", 900, "ana@contoso.example", subject)]);
    let key = s.take_new_mail().into_iter().find(|m| m.subject == subject).unwrap().key;
    (s, key)
}

/// Something in Deleted Items, as the list's own Delete puts it: its key there.
fn deleted_before(s: &mut Session) -> MessageKey {
    let some = find(s, INBOX, "Character turnarounds").unwrap().key;
    s.run("folder.open", &json!({"account": "sample", "folder": INBOX})).unwrap();
    s.run("list.select", &json!({"key": some.to_id()})).unwrap();
    s.run("mail.delete", &json!({})).unwrap();
    let trash = folder_of(s, FolderRole::Trash);
    find(s, &trash, "Character turnarounds").unwrap().key
}

/// Each choice tells of its own mail; one account's choice changes nothing of the others'; what a
/// rule files is told only when all the mail is.
#[test]
fn only_the_mail_chosen_is_told() {
    let mut s = sample_session("told-of");
    s.run(
        "rules.add",
        &json!({"rule": {"name": "Shop", "conditions": [{"if": "from", "value": "shop@"}], "actions": [{"do": "moveToRole", "value": "archive"}]}}),
    )
    .unwrap();
    s.prefs.favorite_people = vec!["bo@studio.example".into()];
    let mut uid = 900;
    let mut round = |s: &mut Session| {
        uid += 10;
        let mut bulk = letter("sample", uid, "news@letters.example", "Bulk");
        bulk.bulk = true;
        let one = |n: u32, from: &str, subject: &str| letter("sample", uid + n, from, subject);
        let news =
            vec![bulk, one(1, "shop@print.example", "Filed"), one(2, "Bo@Studio.example", "Favorite"), one(3, "stranger@x.example", "Stranger")];
        comes(s, "sample", news);
        told(s)
    };
    assert_eq!(round(&mut s), ["Bulk", "Favorite", "Filed", "Stranger"], "as before unless something is chosen");
    for (of, wanted) in [
        ("inbox", vec!["Bulk", "Favorite", "Stranger"]),
        ("focused", vec!["Favorite", "Stranger"]),
        ("people", vec!["Favorite"]),
        ("none", vec![]),
        ("all", vec!["Bulk", "Favorite", "Filed", "Stranger"]),
    ] {
        s.run("notify.mail", &json!({"of": of})).unwrap();
        assert_eq!(round(&mut s), wanted, "{of}");
    }
    // One account apart, then as the others again.
    s.run("notify.mail", &json!({"account": "sample", "of": "none"})).unwrap();
    assert_eq!(round(&mut s), [""; 0]);
    assert_eq!(s.prefs.notifying.mail_of("another"), crate::MailOf::All);
    assert_eq!(s.run("notify.mail", &json!({"account": "sample", "of": "default"})).unwrap()["accounts"], json!({}));
    assert_eq!(round(&mut s).len(), 4);
    done(s);
}

/// Someone in the user's contacts is one of theirs, whatever the case of the address.
#[test]
fn a_contacts_mail_is_told_as_ones_own_people() {
    let mut s = sample_session("told-people");
    s.run("notify.mail", &json!({"of": "people"})).unwrap();
    let known = s.pim.values().flat_map(|p| &p.cards).find_map(|c| c.card.emails.first()).unwrap().value.to_uppercase();
    let news = vec![letter("sample", 910, &known, "Known"), letter("sample", 911, "", "Nobody"), letter("sample", 912, "no@one.example", "Stranger")];
    comes(&mut s, "sample", news);
    assert_eq!(told(&mut s), ["Known"]);
    done(s);
}

/// The settings kept are read word by word: a word of another version is as at first, and costs
/// none of the others. An account that goes takes its choice with it.
#[test]
fn choices_are_read_one_by_one_and_go_with_their_account() {
    let odd: crate::Prefs = serde_json::from_str(
        r#"{"notifying": {"mailText": false, "mailOf": "starred", "mailAccounts": {"a": "none", "b": "starred", "c": 4}, "mailButtons": ["flag", "shred", 1]}}"#,
    )
    .unwrap();
    let n = &odd.notifying;
    assert!(!n.mail_text && n.mail_of == crate::MailOf::All);
    assert_eq!((n.mail_of("a"), n.mail_of("b"), n.mail_accounts.len()), (crate::MailOf::None, crate::MailOf::All, 1));
    assert_eq!(n.mail_buttons, [crate::MailButton::Flag].into());
    let again: crate::Prefs = serde_json::from_value(serde_json::to_value(&odd).unwrap()).unwrap();
    assert_eq!(again.notifying, odd.notifying);
    let before: crate::Prefs = serde_json::from_str(r#"{"notifying": {"mailText": false}}"#).unwrap();
    assert_eq!(before.notifying.mail_buttons.len(), 3, "a file from before has them all");

    let mut s = sample_session("told-prefs");
    for bad in [
        json!({"of": "starred"}),
        json!({"of": "default"}),
        json!({"account": "sample"}),
        json!({"account": "nobody", "of": "none"}),
        json!({"of": "none", "buttons": ["shred"]}),
        json!({"of": "none", "buttons": "read"}),
    ] {
        assert!(s.run("notify.mail", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.prefs.notifying, crate::Notifying::default(), "a refused one changes nothing");
    let said = s.run("notify.mail", &json!({"account": "sample", "of": "focused", "buttons": ["flag", "read"]})).unwrap();
    assert_eq!(said, json!({"of": "all", "accounts": {"sample": "focused"}, "buttons": ["read", "flag"]}));
    s.run("account.remove", &json!({"account": "sample"})).unwrap();
    assert!(s.prefs.notifying.mail_accounts.is_empty());
    done(s);
}

/// Pressed while another message is selected and open, with another folder shown (Deleted Items,
/// where the list's Delete is for good): the message told is the one marked, flagged, deleted, and
/// nothing else changes.
#[test]
fn a_button_acts_on_the_message_told_whatever_is_shown() {
    let (mut s, key) = with_news("told-key", "Told");
    let trash = folder_of(&s, FolderRole::Trash);
    let shown = deleted_before(&mut s);
    s.run("folder.open", &json!({"account": "sample", "folder": trash})).unwrap();
    s.run("list.open", &json!({"key": shown.to_id()})).unwrap();
    let (selection, reading) = (s.selection.clone(), s.reading.as_ref().map(|r| r.key.clone()));
    assert_eq!(selection, std::slice::from_ref(&shown));
    assert_eq!(act(&mut s, &key, "read").unwrap()["changed"], json!(true));
    assert_eq!(act(&mut s, &key, "flag").unwrap()["changed"], json!(true));
    let m = find(&mut s, INBOX, "Told").unwrap();
    assert!(m.flags.seen && m.flags.flagged);
    // Again: set, not switched.
    assert_eq!(act(&mut s, &key, "flag").unwrap()["changed"], json!(false));
    assert_eq!(act(&mut s, &key, "read").unwrap()["changed"], json!(false));
    assert!(find(&mut s, INBOX, "Told").is_some_and(|m| m.flags.flagged && m.flags.seen));
    let there = s.folder_state("sample", INBOX).messages.len();
    act(&mut s, &key, "delete").unwrap();
    assert_eq!(s.folder_state("sample", INBOX).messages.len(), there - 1, "that one alone");
    assert!(find(&mut s, INBOX, "Told").is_none());
    assert!(find(&mut s, &trash, "Told").is_some(), "in Deleted Items, not gone for good");
    assert!(s.folder_state("sample", &trash).messages.iter().any(|m| m.key == shown), "the one shown wasn't deleted for good");
    assert_eq!((s.selection.clone(), s.reading.as_ref().map(|r| r.key.clone())), (selection, reading), "what's selected and read stays");
    // Said, with Undo beside it, and Undo brings it back.
    assert!(s.notices.last().is_some_and(|n| n.undo && !n.error && n.text.ends_with(": Told")), "{:?}", s.notices.last());
    s.run("edit.undo", &json!({})).unwrap();
    assert!(find(&mut s, INBOX, "Told").is_some());
    done(s);
}

/// Its conversation's other messages stay when it's deleted.
#[test]
fn the_rest_of_its_conversation_stays() {
    let mut s = sample_session("told-thread");
    let first = find(&mut s, INBOX, "Character turnarounds").unwrap();
    let mut reply = letter("sample", 901, "ana@contoso.example", "Re: Character turnarounds");
    reply.in_reply_to = first.message_id.clone();
    comes(&mut s, "sample", vec![reply]);
    let key = s.take_new_mail().pop().unwrap().key;
    s.run("folder.open", &json!({"account": "sample", "folder": INBOX})).unwrap();
    act(&mut s, &key, "delete").unwrap();
    assert!(find(&mut s, INBOX, "Character turnarounds").is_some());
    assert!(find(&mut s, INBOX, "Re: Character turnarounds").is_none());
    done(s);
}

/// Pressed once the message was moved, deleted, or its account taken away: nothing is done, to it
/// or to another, and that is what's said.
#[test]
fn nothing_is_done_once_the_message_has_gone() {
    let (mut s, key) = with_news("told-gone", "Told");
    let archive = folder_of(&s, FolderRole::Archive);
    s.run("folder.open", &json!({"account": "sample", "folder": INBOX})).unwrap();
    s.run("list.select", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.archive", &json!({})).unwrap();
    // The next one is selected now: it's not what the button is about.
    let count = |s: &mut Session, f: &str| s.folder_state("sample", f).messages.iter().map(|m| (m.key.clone(), m.flags.clone())).collect::<Vec<_>>();
    let before = (count(&mut s, INBOX), count(&mut s, &archive));
    assert!(!s.told_can_be_acted_on(&key));
    for action in ["read", "flag", "delete"] {
        let said = act(&mut s, &key, action).unwrap_err().to_string();
        assert!(said.contains(crate::TOLD_IS_GONE), "{said}");
    }
    assert_eq!((count(&mut s, INBOX), count(&mut s, &archive)), before);
    // Another life of the folder (its numbers given again), or a folder and an account not here.
    let live = find(&mut s, INBOX, "Character turnarounds").unwrap().key;
    let undone = s.undo.len();
    for bad in [
        MessageKey { validity: live.validity + 1, ..live.clone() },
        MessageKey { folder: "Nowhere".into(), ..live.clone() },
        MessageKey { account: "nobody".into(), ..live.clone() },
    ] {
        assert!(act(&mut s, &bad, "delete").is_err(), "{bad:?}");
    }
    assert!(act(&mut s, &live, "shred").is_err());
    assert!(s.run("mail.fromNotification", &json!({"action": "delete"})).is_err(), "no message named: not the one selected");
    assert_eq!((count(&mut s, INBOX), s.undo.len()), (before.0, undone));
    done(s);
}

/// Where Delete would be for good (the message is in Deleted Items already), it does nothing.
#[test]
fn a_notification_never_deletes_for_good() {
    let (mut s, _) = with_news("told-trash", "Told");
    let trash = folder_of(&s, FolderRole::Trash);
    let key = deleted_before(&mut s);
    let said = act(&mut s, &key, "delete").unwrap_err().to_string();
    assert!(said.contains(crate::TOLD_HAS_NO_TRASH), "{said}");
    assert!(s.folder_state("sample", &trash).messages.iter().any(|m| m.key == key));
    done(s);
}
