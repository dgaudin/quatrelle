// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a rule, or a Quick Step, that moves one account's mail into another account's
//! folder (archived into Archives, put back from it), and one within its own account, written
//! and run as before.

use quatrelle_model::organize::{ACROSS_ON_SERVER, RULE_ACROSS_NOT_YET, Rule, RuleAction};

use super::*;

/// Two IMAP accounts (`a1` with Plans, Budget and Rushes in its Inbox and a Projects folder,
/// `a2` with Recipes) and Archives (`a9`, with a Projects folder); `a1`'s Inbox on view.
fn three(name: &str) -> Session {
    let store = temp(name);
    let archives =
        AccountConfig { id: "a9".into(), name: "Archives".into(), email: "Archives".into(), role: Some(AccountRole::Archives), ..Default::default() };
    store.save_accounts(&[imap("a1", "Studio", "me@studio.example"), imap("a2", "Home", "me@home.example"), archives]).unwrap();
    keep(&store, "a1", "INBOX", &["Plans", "Budget", "Rushes"]);
    keep(&store, "a1", "Projects", &[]);
    keep(&store, "a2", "INBOX", &["Recipes"]);
    keep(&store, "a9", "Projects", &[]);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    s.run("folder.open", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    s
}

/// A rule for `a1`'s mail with that subject, doing `actions`.
fn rule(subject: &str, actions: Value) -> Value {
    json!({"rule": {"name": subject, "account": "a1", "conditions": [{"if": "subject", "value": subject}], "actions": actions}})
}

fn run_on_inbox(s: &mut Session) {
    s.run("rules.run", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
}

fn archived_into(jobs: &[Job]) -> Vec<(String, Vec<MessageKey>, String, Option<String>)> {
    jobs.iter()
        .filter_map(|j| match j {
            Job::Archive { account, keys, to_account, to_folder } => Some((account.clone(), keys.clone(), to_account.clone(), to_folder.clone())),
            _ => None,
        })
        .collect()
}

/// A rule for one account's mail files it into a folder of Archives, as Outlook's rules move
/// mail into another mailbox: copied and checked before it leaves its account, so a copy that
/// fails leaves it where it was.
#[test]
fn a_rule_files_one_accounts_mail_into_a_folder_of_archives() {
    let mut s = three("rule-into-archives");
    let across = json!([{"do": "flag"}, {"do": "moveToAccount", "value": {"account": "a9", "folder": "Projects"}}]);
    s.run("rules.add", &rule("Plans", across)).unwrap();
    assert_eq!(s.rules[0].account.as_deref(), Some("a1"), "for a1's mail");
    s.take_jobs();
    run_on_inbox(&mut s);
    let jobs = s.take_jobs();
    let archived = archived_into(&jobs);
    assert_eq!(archived.len(), 1, "{jobs:?}");
    let (from, keys, to, folder) = archived[0].clone();
    assert_eq!((from.as_str(), to.as_str(), folder.as_deref()), ("a1", "a9", Some("Projects")), "into the folder chosen");
    assert_eq!(keys.len(), 1);
    assert!(!s.list.iter().any(|m| m.subject == "Plans"), "on its way");
    assert!(s.list.iter().any(|m| m.subject == "Budget"), "the rest stays");
    // The copy didn't read back the same: nothing was taken from a1, and the mail is back.
    s.apply(Event::Archived {
        account: "a1".into(),
        moved: Vec::new(),
        kept: vec![(keys[0].clone(), "the archived copy didn't read back the same".into())],
    });
    assert!(s.list.iter().any(|m| m.subject == "Plans"), "back where it was");
    done(s);
}

/// Archived mail a rule (or *Run rules now* on Archives) sends to an IMAP account's folder is
/// put back there: it leaves Archives once the server has it.
#[test]
fn a_rule_puts_archived_mail_back_into_an_accounts_folder() {
    let store = temp("rule-put-back");
    let archives =
        AccountConfig { id: "a9".into(), name: "Archives".into(), email: "Archives".into(), role: Some(AccountRole::Archives), ..Default::default() };
    store.save_accounts(&[imap("a1", "Studio", "me@studio.example"), archives]).unwrap();
    keep(&store, "a1", "INBOX", &[]);
    keep(&store, "a9", "Old", &["Plans"]);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let back = json!({"rule": {"name": "Back", "account": "a9", "conditions": [{"if": "subject", "value": "Plans"}],
        "actions": [{"do": "moveToAccount", "value": {"account": "a1", "folder": "INBOX"}}]}});
    s.run("rules.add", &back).unwrap();
    s.take_jobs();
    s.run("rules.run", &json!({"account": "a9", "folder": "Old"})).unwrap();
    let put: Vec<(String, String)> = s
        .take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::PutBack { account, to_folder, .. } => Some((account, to_folder)),
            _ => None,
        })
        .collect();
    assert_eq!(put, vec![("a1".to_string(), "INBOX".to_string())]);
    done(s);
}

/// A rule saved before rules could name another account's folder reads and runs as it did, and
/// one naming a folder of its own account is a plain move.
#[test]
fn a_rule_saved_before_moves_within_its_account_as_ever() {
    let store = temp("rule-saved-before");
    let old = json!([{"name": "Budget", "enabled": true, "account": "a1", "conditions": [{"if": "subject", "value": "Budget"}],
        "matchAll": true, "actions": [{"do": "moveTo", "value": "Projects"}], "stop": false, "server": false}]);
    std::fs::write(store.root().join("rules.json"), serde_json::to_vec(&old).unwrap()).unwrap();
    store.save_accounts(&[imap("a1", "Studio", "me@studio.example"), imap("a2", "Home", "me@home.example")]).unwrap();
    keep(&store, "a1", "INBOX", &["Plans", "Budget", "Rushes"]);
    keep(&store, "a1", "Projects", &[]);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.open", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    assert_eq!(s.rules.len(), 1, "read");
    assert_eq!(s.rules[0].actions, vec![RuleAction::MoveTo("Projects".into())]);
    assert_eq!(serde_json::to_value(&s.rules).unwrap(), old, "written as it was");
    // A rule naming its own account's folder: the same move.
    s.run("rules.add", &rule("Rushes", json!([{"do": "moveToAccount", "value": {"account": "a1", "folder": "Projects"}}]))).unwrap();
    s.take_jobs();
    run_on_inbox(&mut s);
    let jobs = s.take_jobs();
    assert!(archived_into(&jobs).is_empty(), "no archiving");
    let moved: Vec<(String, u32)> = jobs
        .iter()
        .filter_map(|j| match j {
            Job::Apply { account, op: Op::Move { keys, to } } if account == "a1" && to == "Projects" => keys.first().map(|k| (to.clone(), k.uid)),
            _ => None,
        })
        .collect();
    assert_eq!(moved, vec![("Projects".to_string(), 2), ("Projects".to_string(), 3)], "Budget and Rushes moved within a1: {jobs:?}");
    assert!(s.list.iter().any(|m| m.subject == "Plans"));
    assert!(!s.list.iter().any(|m| m.subject == "Budget" || m.subject == "Rushes"));
    done(s);
}

/// Between two IMAP accounts the mail stays where it is (Quatrelle doesn't move mail between
/// them yet), said once a session rather than on every message, for a rule saved so (it's refused
/// when made: the accounts changed since).
#[test]
fn a_rule_between_two_imap_accounts_leaves_the_mail_and_says_so_once() {
    let mut s = three("rule-not-between");
    let across = json!([{"do": "moveToAccount", "value": {"account": "a2", "folder": "INBOX"}}]);
    s.rules = vec![serde_json::from_value(rule("Plans", across)["rule"].clone()).unwrap()];
    s.take_jobs();
    run_on_inbox(&mut s);
    run_on_inbox(&mut s);
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::Archive { .. } | Job::PutBack { .. })));
    assert!(s.list.iter().any(|m| m.subject == "Plans"), "it stays");
    let told = s.notices.iter().filter(|n| n.text.contains("not between these accounts yet")).count();
    assert_eq!(told, 1, "{:?}", s.notices);
    assert!(s.notices.iter().any(|n| n.text.contains("INBOX (me@home.example)")), "names the folder and its account");
    done(s);
}

/// Found in review: a rule moving one account's mail into another account's folder was saved
/// whatever the two accounts, though only IMAP mail into Archives, and archived mail back into an
/// IMAP account, can go yet: from an Exchange account, or between two IMAP accounts, it set its
/// marks on each message (read, which keeps it out of the new mail announced) and left it where it
/// was, said once a session. Such a rule is refused when made, with why; one the two accounts can
/// run is saved as before.
#[test]
fn a_rule_into_an_account_its_mail_cant_go_to_is_refused() {
    let mut s = three("rule-across-refused");
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "a2") {
        a.config.ews = Some("https://mail.home.example/EWS/Exchange.asmx".into());
    }
    let into = |account: &str, folder: &str| json!([{"do": "markRead"}, {"do": "moveToAccount", "value": {"account": account, "folder": folder}}]);
    let of = |account: &str, actions: Value| json!({"rule": {"name": "Plans", "account": account, "conditions": [{"if": "subject", "value": "Plans"}], "actions": actions}});
    for (from, to, folder) in [("a1", "a2", "INBOX"), ("a2", "a9", "Projects"), ("a9", "a2", "INBOX")] {
        let r = s.run("rules.add", &of(from, into(to, folder)));
        assert!(matches!(&r, Err(CmdError::Disabled(m)) if m == RULE_ACROSS_NOT_YET), "{from} into {to}: {r:?}");
        assert!(s.rules.is_empty(), "{from} into {to}: saved");
    }
    // IMAP mail into Archives, and archived mail back into an IMAP account: saved.
    s.run("rules.add", &of("a1", into("a9", "Projects"))).unwrap();
    s.run("rules.add", &of("a9", into("a1", "Projects"))).unwrap();
    assert_eq!(s.rules.len(), 2);
    done(s);
}

/// A move into another account read from a damaged file — an account not here, no folder,
/// names far too long — moves nothing and breaks nothing; such a rule isn't saved either.
#[test]
fn a_damaged_move_into_another_account_moves_nothing() {
    let store = temp("rule-damaged-across");
    let huge = "x".repeat(100_000);
    let moves = [
        json!({"account": "nobody", "folder": "INBOX"}),
        json!({"account": "a9", "folder": ""}),
        json!({"account": huge, "folder": "Projects"}),
        json!({"account": "a9", "folder": huge}),
    ];
    let rules: Vec<Value> = moves
        .iter()
        .map(|m| json!({"name": "Odd", "account": "a1", "conditions": [{"if": "subject", "value": "Plans"}], "actions": [{"do": "moveToAccount", "value": m}]}))
        .collect();
    std::fs::write(store.root().join("rules.json"), serde_json::to_vec(&rules).unwrap()).unwrap();
    let archives =
        AccountConfig { id: "a9".into(), name: "Archives".into(), email: "Archives".into(), role: Some(AccountRole::Archives), ..Default::default() };
    store.save_accounts(&[imap("a1", "Studio", "me@studio.example"), archives]).unwrap();
    keep(&store, "a1", "INBOX", &["Plans"]);
    keep(&store, "a9", "Projects", &[]);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.open", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    assert_eq!(s.rules.len(), 4, "read, as they are");
    s.take_jobs();
    run_on_inbox(&mut s);
    assert!(archived_into(&s.take_jobs()).is_empty());
    assert!(s.list.iter().any(|m| m.subject == "Plans"), "it stays");
    // Saved anew, names out of bounds are refused; a short one not here is kept (it moves nothing).
    let r = s.run("rules.set", &json!({"rules": rules}));
    assert!(matches!(&r, Err(CmdError::Params(m)) if m.contains("too long")), "{r:?}");
    assert!(s.run("rules.set", &json!({"rules": rules[..2]})).is_ok());
    assert!(!(RuleAction::MoveToAccount { account: "a9".into(), folder: huge }).within_bounds());
    done(s);
}

/// The folder of another account a rule or a Quick Step moves mail into follows its rename, in
/// whichever account's rule it is.
#[test]
fn the_folder_of_another_account_follows_its_rename() {
    let mut s = three("rule-across-renamed");
    let across = json!([{"do": "moveToAccount", "value": {"account": "a9", "folder": "Projects"}}]);
    s.run("rules.add", &rule("Plans", across.clone())).unwrap();
    s.run("quickStep.create", &json!({"name": "File", "actions": across})).unwrap();
    s.run("folder.rename", &json!({"account": "a9", "folder": "Projects", "name": "Work"})).unwrap();
    let to = RuleAction::MoveToAccount { account: "a9".into(), folder: "Work".into() };
    assert_eq!(s.rules[0].actions, vec![to.clone()]);
    assert_eq!(s.prefs.quick_steps.iter().find(|q| q.name == "File").map(|q| q.actions.clone()), Some(vec![to]));
    // A folder of the same name in the rule's own account isn't it.
    s.run("folder.rename", &json!({"account": "a1", "folder": "Projects", "name": "Other"})).unwrap();
    assert!(matches!(&s.rules[0].actions[0], RuleAction::MoveToAccount { folder, .. } if folder == "Work"));
    done(s);
}

/// Exported, a move into another account names it by its address, never by the id this computer
/// gave it; imported, it's the account here with that address, and with none the rule is off.
#[test]
fn exported_rules_name_the_other_account_by_its_address() {
    let mut s = three("rule-across-export");
    s.run("rules.add", &rule("Plans", json!([{"do": "moveToAccount", "value": {"account": "a9", "folder": "Projects"}}]))).unwrap();
    let file = s.rules_file().unwrap();
    let doc: Value = serde_json::from_slice(&file).unwrap();
    let to = &doc["rules"][0]["actions"][0]["value"];
    assert_eq!((to["account"].as_str(), to["accountEmail"].as_str()), (Some(""), Some("Archives")), "{doc}");
    // Elsewhere, the same address under another id.
    let archives = |id: &str| AccountConfig {
        id: id.into(),
        name: "Archives".into(),
        email: "Archives".into(),
        role: Some(AccountRole::Archives),
        ..Default::default()
    };
    let store = temp("rule-across-import");
    store.save_accounts(&[imap("b1", "Studio", "me@studio.example"), archives("b7")]).unwrap();
    let mut other = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    other.import_rules(&file, true).unwrap();
    assert_eq!(other.rules[0].account.as_deref(), Some("b1"));
    assert_eq!(other.rules[0].actions, vec![RuleAction::MoveToAccount { account: "b7".into(), folder: "Projects".into() }]);
    assert!(other.rules[0].enabled);
    // No account with that address: off, and it names none.
    let store = temp("rule-across-import-none");
    store.save_accounts(&[imap("b1", "Studio", "me@studio.example")]).unwrap();
    let mut none = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let r = none.import_rules(&file, true).unwrap();
    assert_eq!(r["turnedOff"], 1);
    assert!(!none.rules[0].enabled);
    assert_eq!(none.rules[0].actions, vec![RuleAction::MoveToAccount { account: String::new(), folder: "Projects".into() }]);
    // The account here whose mail it's for can't send mail there (an Exchange one): off too.
    let store = temp("rule-across-import-cant");
    let exchange = AccountConfig { ews: Some("https://mail.studio.example/EWS/Exchange.asmx".into()), ..imap("b1", "Studio", "me@studio.example") };
    store.save_accounts(&[exchange, archives("b7")]).unwrap();
    let mut cant = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let r = cant.import_rules(&file, true).unwrap();
    assert_eq!(r["turnedOff"], 1);
    assert!(!cant.rules[0].enabled);
    done(s);
    done(other);
    done(none);
    done(cant);
}

/// A rule the server keeps can't move mail into another account: saving one that would says
/// so, and nothing goes to the server.
#[test]
fn a_server_rule_into_another_account_is_refused_before_the_server() {
    use quatrelle_model::organize::{Condition, ForeignRule};
    let mut s = Session::open(Some(temp("server-rule-across")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let known = Rule {
        name: "Clients".into(),
        enabled: true,
        account: Some(id.clone()),
        conditions: vec![Condition::From("@client.example".into())],
        match_all: true,
        actions: vec![RuleAction::MoveTo("INBOX/Clients".into())],
        stop: false,
        server: true,
        remote_id: Some("R3".into()),
        priority: Some(7),
        refused: None,
    };
    let summary = quatrelle_model::organize::RuleSummary::default();
    s.foreign_rules.push(ForeignRule {
        account: id.clone(),
        id: "R3".into(),
        name: "Clients".into(),
        enabled: true,
        runnable: true,
        rule: Some(known.clone()),
        summary,
    });
    let across = Rule { actions: vec![RuleAction::MoveToAccount { account: "elsewhere".into(), folder: "INBOX".into() }], ..known };
    assert!(across.server_blockers_for(quatrelle_model::organize::ServerKind::Exchange).contains(&"moving mail into another account"));
    let r = s.run("rules.server.save", &json!({"account": id, "id": "R3", "rule": across}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m == ACROSS_ON_SERVER), "{r:?}");
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::SetServerRule { .. })), "nothing sent");
    done(s);
}

/// A Quick Step takes mail into another account's folder as a rule does; one whose mail can't
/// go there is refused before it marks anything.
#[test]
fn a_quick_step_moves_mail_into_another_accounts_folder() {
    let mut s = three("quick-step-across");
    let into = |account: &str, folder: &str| json!([{"do": "markRead"}, {"do": "moveToAccount", "value": {"account": account, "folder": folder}}]);
    s.run("quickStep.create", &json!({"name": "File", "actions": into("a9", "Projects")})).unwrap();
    s.run("quickStep.create", &json!({"name": "Home", "actions": into("a2", "INBOX")})).unwrap();
    assert!(s.run("quickStep.create", &json!({"name": "Gone", "actions": into("a9", "Nowhere")})).is_err(), "no such folder");
    s.run("list.select", &key_of(&s, "Budget")).unwrap();
    let r = s.run("quickStep.run", &json!({"name": "Home"}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m.contains("not between these accounts yet")), "{r:?}");
    assert!(s.list.iter().any(|m| m.subject == "Budget" && !m.flags.seen), "left as it was");
    s.take_jobs();
    s.run("list.select", &key_of(&s, "Plans")).unwrap();
    s.run("quickStep.run", &json!({"name": "File"})).unwrap();
    let archived = archived_into(&s.take_jobs());
    assert_eq!(archived.len(), 1);
    assert_eq!((archived[0].2.as_str(), archived[0].3.as_deref()), ("a9", Some("Projects")));
    assert!(!s.list.iter().any(|m| m.subject == "Plans"));
    done(s);
}

/// Mail a rule files into Archives is Quatrelle's doing, not the user's: it doesn't go on Undo
/// (Ctrl+Z still undoes the user's last move, never the rule's) and nothing is said when it went
/// well; a message that stayed where it was is still told of.
#[test]
fn a_rules_archiving_is_not_on_undo_nor_announced() {
    let mut s = three("rule-archive-not-undo");
    s.run("rules.add", &rule("Plans", json!([{"do": "moveToAccount", "value": {"account": "a9", "folder": "Projects"}}]))).unwrap();
    s.run("list.select", &key_of(&s, "Budget")).unwrap();
    s.run("mail.move", &json!({"folder": "Projects"})).unwrap();
    let before = s.undo.clone();
    assert_eq!(before.len(), 1, "the user's move");
    s.notices.clear();
    s.take_jobs();
    run_on_inbox(&mut s);
    let archived = archived_into(&s.take_jobs());
    assert_eq!(archived.len(), 1);
    let key = archived[0].1[0].clone();
    let copy = MessageKey { account: "a9".into(), folder: "Projects".into(), validity: 1, uid: 1 };
    s.apply(Event::Archived { account: "a1".into(), moved: vec![(key, copy)], kept: Vec::new() });
    assert_eq!(s.undo, before, "Undo still undoes the user's move");
    assert!(s.notices.iter().all(|n| !n.undo && !n.text.contains("archived")), "{:?}", s.notices);
    // One that stayed where it was is still said.
    s.run("rules.add", &rule("Rushes", json!([{"do": "moveToAccount", "value": {"account": "a9", "folder": "Projects"}}]))).unwrap();
    s.take_jobs();
    run_on_inbox(&mut s);
    let archived = archived_into(&s.take_jobs());
    let key = archived[0].1[0].clone();
    s.apply(Event::Archived { account: "a1".into(), moved: Vec::new(), kept: vec![(key, "the copy failed".into())] });
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("the copy failed")), "{:?}", s.notices);
    assert_eq!(s.undo, before);
    done(s);
}

/// The same for archived mail a rule puts back on the server: not on Undo, not announced.
#[test]
fn a_rules_put_back_is_not_on_undo_nor_announced() {
    let store = temp("rule-put-back-not-undo");
    let archives =
        AccountConfig { id: "a9".into(), name: "Archives".into(), email: "Archives".into(), role: Some(AccountRole::Archives), ..Default::default() };
    store.save_accounts(&[imap("a1", "Studio", "me@studio.example"), archives]).unwrap();
    keep(&store, "a1", "INBOX", &[]);
    keep(&store, "a9", "Old", &["Plans"]);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let back = json!({"rule": {"name": "Back", "account": "a9", "conditions": [{"if": "subject", "value": "Plans"}],
        "actions": [{"do": "moveToAccount", "value": {"account": "a1", "folder": "INBOX"}}]}});
    s.run("rules.add", &back).unwrap();
    s.take_jobs();
    s.notices.clear();
    s.run("rules.run", &json!({"account": "a9", "folder": "Old"})).unwrap();
    let keys: Vec<MessageKey> = s
        .take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::PutBack { keys, .. } => Some(keys),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(keys.len(), 1);
    s.apply(Event::PutBack { account: "a1".into(), back: vec![(keys[0].clone(), Some(7))], kept: Vec::new() });
    assert!(s.undo.is_empty(), "{:?}", s.undo);
    assert!(s.notices.iter().all(|n| !n.undo && !n.text.contains("put back")), "{:?}", s.notices);
    done(s);
}
