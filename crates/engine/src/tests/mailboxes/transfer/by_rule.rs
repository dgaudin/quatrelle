// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a rule or a Quick Step that moves mail between any two accounts goes by the
//! carnet: nothing lost nor doubled when it's cut short, nothing announced nor on Undo for a
//! rule, and mail never passed round by two rules.

use quatrelle_model::job::transfer::TRANSFER_STEP_MESSAGES;

use super::*;

mod brought;

/// `from`'s mail with that subject goes to `folder` of `to`.
fn rule(from: &str, subject: &str, to: &str, folder: &str) -> Value {
    json!({"name": format!("{from} {subject}"), "enabled": true, "account": from, "conditions": [{"if": "subject", "value": subject}],
        "actions": [{"do": "moveToAccount", "value": {"account": to, "folder": folder}}]})
}

fn ruled(name: &str, rules: &[Value]) -> Session {
    let store = temp(name);
    let here = AccountConfig { id: "a3".into(), name: "Old mail".into(), email: "Old mail".into(), ..Default::default() };
    let web = AccountConfig { ews: Some("https://mail.home.example/EWS/Exchange.asmx".into()), ..imap("a4", "Office", "me@office.example") };
    store.save_accounts(&[imap("a1", "Studio", "me@studio.example"), imap("a2", "Home", "me@home.example"), here, web]).unwrap();
    keep(&store, "a1", "INBOX", &["Plans", "Budget"]);
    for a in ["a2", "a3", "a4"] {
        keep(&store, a, "INBOX", &["Older"]);
        keep(&store, a, "Work", &[]);
    }
    for a in ["a1", "a2", "a3", "a4"] {
        let mut folders = store.load_folders(a).unwrap();
        folders[0].role = quatrelle_model::FolderRole::Inbox;
        store.save_folders(a, &folders).unwrap();
    }
    let mut s = open(store);
    if !rules.is_empty() {
        s.run("rules.set", &json!({ "rules": rules })).unwrap();
    }
    s.take_jobs();
    s
}

fn run_now(s: &mut Session) -> Vec<Job> {
    s.run("rules.run", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    s.take_jobs()
}

/// A message the server of `account` has now in its Inbox, as a sync brings it in.
fn arrives(s: &mut Session, account: &str, uid: u32, like: &Summary) {
    let store = s.store.clone().unwrap();
    let mut inbox = store.load_folder(account, "INBOX").unwrap();
    let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: 1, uid };
    inbox.messages.push(Summary { key, ..like.clone() });
    store.save_folder(account, "INBOX", &inbox).unwrap();
    s.apply(Event::FolderChanged { account: account.into(), folder: "INBOX".into() });
}

fn plans(s: &Session) -> Summary {
    s.store.as_ref().unwrap().load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Plans").cloned().unwrap()
}

/// Whatever the two accounts are: IMAP, on this computer, or a web API.
#[test]
fn a_rule_moves_mail_between_any_two_accounts() {
    for to in ["a2", "a3", "a4"] {
        let mut s = ruled("by-rule-any", &[rule("a1", "Plans", to, "Work")]);
        let jobs = run_now(&mut s);
        assert_eq!(steps(&jobs), ["read 1"], "{to}");
        let l = lot(&s, 1).unwrap();
        assert!(l.by_rule && !l.copy, "{to}");
        assert_eq!((l.to_account.as_str(), l.to_folder.as_str(), l.entries.len()), (to, "Work", 1));
        assert!(!s.list.iter().any(|m| m.subject == "Plans"), "on its way");
        // Asked again meanwhile: it isn't sent twice.
        assert!(steps(&run_now(&mut s)).is_empty());
        play(&mut s, jobs);
        assert!(s.undo.is_empty(), "not the user's doing");
        assert!(!said(&s).iter().any(|t| t.contains("moved to")), "{:?}", said(&s));
        assert!(s.list.iter().any(|m| m.subject == "Budget"));
        done(s);
    }
}

/// One that can't go is back in the list, and said.
#[test]
fn what_a_rule_cant_move_stays_and_is_said() {
    let mut s = ruled("by-rule-kept", &[rule("a1", "Plans", "a2", "Work")]);
    let jobs = run_now(&mut s);
    net(&mut s, &jobs[0], 0, Some((1, TRANSFER_TOO_BIG)), None);
    assert!(s.list.iter().any(|m| m.subject == "Plans"));
    assert!(s.notices.iter().any(|n| n.error && n.text.ends_with(TRANSFER_TOO_BIG)), "{:?}", s.notices);
    done(s);
}

/// Quatrelle stopped once the copy was filed, its original not deleted yet; or before it was
/// handed over: taken up from the carnet, the original is deleted once, and nothing is sent anew.
#[test]
fn a_rules_move_cut_short_neither_loses_nor_doubles() {
    for filed in [true, false] {
        let mut s = ruled("by-rule-cut", &[rule("a1", "Plans", "a2", "Work")]);
        let jobs = run_now(&mut s);
        net(&mut s, &jobs[0], TRANSFER_STEP_MESSAGES, None, None);
        let store = s.store.clone().unwrap();
        if filed {
            store.update_transfer_lot("a1", 1, |l| l.entries[0].state = TransferState::Filed { id: "7".into() }).unwrap();
        }
        drop(s);
        let mut s = open(store);
        s.follow_transfers();
        assert!(!s.list.iter().any(|m| m.subject == "Plans"), "still on its way");
        let mut jobs = s.take_jobs();
        assert_eq!(steps(&jobs), if filed { vec!["expunge 1", "settle 1 1"] } else { vec!["file 1"] }, "filed {filed}");
        assert!(steps(&run_now(&mut s)).is_empty(), "the rule run again takes nothing of it");
        if !filed {
            net(&mut s, &jobs.remove(0), 1, None, None);
            assert_eq!(steps(&s.take_jobs()), ["expunge 1", "settle 1 1"]);
        }
        assert!(s.undo.is_empty() && !said(&s).iter().any(|t| t.contains("moved to")), "{:?}", said(&s));
        done(s);
    }
}

/// Two rules that would pass a message round for ever: what a move between accounts brings in
/// isn't new mail there, so no rule takes it on; nor after a restart.
#[test]
fn two_rules_never_pass_a_message_round() {
    for restarted in [false, true] {
        let mut s = ruled("by-rule-loop", &[rule("a1", "Plans", "a2", "INBOX"), rule("a2", "Plans", "a1", "INBOX")]);
        let copy = plans(&s);
        let jobs = run_now(&mut s);
        play(&mut s, jobs);
        if restarted {
            let store = s.store.clone().unwrap();
            drop(s);
            s = open(store);
            s.follow_transfers();
        }
        s.new_mail.clear();
        arrives(&mut s, "a2", 7, &copy);
        assert!(steps(&s.take_jobs()).is_empty(), "restarted {restarted}: sent back");
        assert!(s.new_mail.is_empty(), "nor announced a second time");
        // One that comes by itself is new, the same Message-ID or not.
        arrives(&mut s, "a2", 10, &copy);
        assert_eq!(steps(&s.take_jobs()).len(), 1, "restarted {restarted}");
        done(s);
    }
}

/// The user's own moves too: a message put by hand where a rule would take it away stays there.
#[test]
fn a_message_moved_by_hand_is_left_by_the_rules_there() {
    let mut s = ruled("by-rule-hand", &[rule("a2", "Plans", "a1", "INBOX")]);
    let copy = plans(&s);
    let key = copy.key.to_id();
    s.run("mail.move", &json!({"account": "a2", "folder": "INBOX", "keys": [key]})).unwrap();
    let jobs = s.take_jobs();
    play(&mut s, jobs);
    arrives(&mut s, "a2", 7, &copy);
    assert!(steps(&s.take_jobs()).is_empty());
    done(s);
}

/// One that stayed was never brought there: the same message arriving there by itself is new.
#[test]
fn a_message_that_stayed_is_not_expected_there() {
    let mut s = ruled("by-rule-stayed", &[rule("a1", "Plans", "a2", "INBOX"), rule("a2", "Plans", "a3", "Work")]);
    let copy = plans(&s);
    let jobs = run_now(&mut s);
    net(&mut s, &jobs[0], 0, Some((1, TRANSFER_TOO_BIG)), None);
    s.take_jobs();
    arrives(&mut s, "a2", 7, &copy);
    assert_eq!(steps(&s.take_jobs()).len(), 1);
    done(s);
}

/// A damaged list of what was brought costs nothing else, and is bounded.
#[test]
fn a_damaged_list_of_what_was_brought_is_set_aside() {
    let mut s = ruled("by-rule-damaged", &[rule("a1", "Plans", "a2", "INBOX")]);
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    std::fs::write(root.join("brought.json"), b"[{\"account\": 3").unwrap();
    let jobs = run_now(&mut s);
    assert_eq!(steps(&jobs), ["read 1"]);
    assert!(std::fs::read_to_string(root.join("brought.json")).unwrap().contains("a2"));
    done(s);
}

/// A Quick Step into any account's folder: the user's own move, on Undo as one gesture.
#[test]
fn a_quick_step_moves_mail_into_any_account() {
    let mut s = ruled("quick-step-any", &[]);
    for to in ["a2", "a3", "a4"] {
        let step = json!({"name": to, "actions": [{"do": "moveToAccount", "value": {"account": to, "folder": "Work"}}]});
        s.run("quickStep.create", &step).unwrap();
    }
    s.run("list.select", &json!({"key": plans(&s).key.to_id()})).unwrap();
    s.run("quickStep.run", &json!({"name": "a4"})).unwrap();
    let jobs = s.take_jobs();
    let l = lot(&s, 1).unwrap();
    assert_eq!((l.by_rule, l.to_account.as_str(), l.entries.len()), (false, "a4", 1));
    play(&mut s, jobs);
    assert!(said(&s).iter().any(|t| t.contains("moved to Office")), "{:?}", said(&s));
    assert_eq!(s.undo.len(), 1);
    done(s);
}

/// The same message written to both of the user's addresses: the one the other account got by itself
/// is new there, whichever comes first; the copy a rule brought is the one that isn't.
#[test]
fn a_message_of_the_same_id_is_new_beside_the_copy_brought() {
    for (to, own_first) in [("a2", true), ("a2", false), ("a4", true), ("a4", false)] {
        let mut s = ruled("by-rule-both-addresses", &[rule("a1", "Plans", to, "INBOX")]);
        let copy = Summary { date: NOW, ..plans(&s) };
        let jobs = run_now(&mut s);
        play(&mut s, jobs);
        s.new_mail.clear();
        // The copy was filed as 7, as `play` says.
        let (own, brought) = if own_first { (6, 7) } else { (8, 7) };
        let mut order = [own, brought];
        order.sort_unstable();
        for uid in order {
            arrives(&mut s, to, uid, &copy);
            assert_eq!(s.new_mail.iter().filter(|m| m.key.uid == uid).count(), usize::from(uid == own), "{to}, own first {own_first}: {uid}");
            s.new_mail.clear();
        }
        done(s);
    }
}

/// A Gmail account whose Trash isn't shown keeps the original: the rule run again sends no other
/// copy of a message the folder has.
#[test]
fn a_rule_run_again_sends_nothing_the_folder_has() {
    let mut s = ruled("by-rule-gmail", &[rule("a1", "Plans", "a2", "Work")]);
    s.accounts.iter_mut().filter(|a| a.config.id == "a1").for_each(|a| a.config.imap.host = "imap.gmail.com".into());
    let copy = plans(&s);
    let jobs = run_now(&mut s);
    assert_eq!(steps(&jobs), ["read 1"]);
    play(&mut s, jobs);
    assert!(s.list.iter().any(|m| m.subject == "Plans"), "it stays in Gmail too");
    let store = s.store.clone().unwrap();
    let mut work = store.load_folder("a2", "Work").unwrap();
    work.messages.push(Summary { key: MessageKey { account: "a2".into(), folder: "Work".into(), validity: 1, uid: 7 }, ..copy });
    store.save_folder("a2", "Work", &work).unwrap();
    s.apply(Event::FolderChanged { account: "a2".into(), folder: "Work".into() });
    assert!(steps(&run_now(&mut s)).is_empty(), "sent again");
    assert!(s.list.iter().any(|m| m.subject == "Plans"));
    // Gone from there since, it goes again.
    work.messages.clear();
    store.save_folder("a2", "Work", &work).unwrap();
    s.apply(Event::FolderChanged { account: "a2".into(), folder: "Work".into() });
    assert_eq!(steps(&run_now(&mut s)).len(), 1);
    done(s);
}
