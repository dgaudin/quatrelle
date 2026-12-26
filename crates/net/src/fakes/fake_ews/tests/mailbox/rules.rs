// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Inbox rules over EWS, through the worker: Outlook's own copy of them told, and replaced
//! before a change once the user agreed (issue #214).

use super::*;

/// The account `a1` on the fake server at `url`, online.
fn start_at(url: &str, store: &Store) -> crate::worker::Pool {
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(url.to_string()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool
}

fn turn_off(id: &str) -> Job {
    Job::SetServerRuleEnabled { account: "a1".into(), id: id.into(), enabled: false, ours: Vec::new(), categories: Vec::new(), change: 1 }
}

/// Issue #214: the list of the rules says whether Outlook keeps its own copy of them, so the
/// dialog asks before a change; a change is refused while it's there, and made once the user
/// agreed to the copy being replaced, its own request removing the copy; the list read back
/// says it's gone.
#[test]
fn outlooks_copy_of_the_rules_is_told_and_replaced_with_the_change() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.rules = vec![("R1".into(), "From Ben".into())];
    d.outlook_rules = true;
    let server = serve(d);
    let store = crate::fake::tests_store("ews-outlook-rules-copy");
    let mut pool = start_at(&server.url, &store);

    pool.submit(Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: Vec::new() });
    until(&pool, "told the copy is there", |e| matches!(e, Event::OutlookRulesCopy { kept: true, .. }));

    // Not agreed: refused, nothing changed.
    pool.submit(turn_off("R1"));
    let seen = until(&pool, "refused", |e| matches!(e, Event::ServerRules { error: Some(_), .. }));
    let Some(Event::ServerRules { error: Some(why), .. }) = seen.last() else { panic!("{seen:?}") };
    assert!(why.contains("Outlook keeps its own copy"), "{why}");
    assert!(server.data.lock().unwrap().outlook_rules);

    // Agreed: the copy goes with the change, which is made.
    pool.submit(Job::ReplaceOutlookRules { account: "a1".into() });
    pool.submit(turn_off("R1"));
    let seen = until(&pool, "changed", |e| matches!(e, Event::ServerRules { error: None, .. }));
    assert!(seen.iter().any(|e| matches!(e, Event::OutlookRulesCopy { kept: false, .. })), "told it's gone: {seen:?}");
    assert!(!server.data.lock().unwrap().outlook_rules, "the copy removed");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A rule moving mail matching `word` to the folder `id`, as the server lists it.
fn to_folder(id: &str, name: &str, word: &str, folder: &str) -> String {
    format!(
        "<t:RuleId Id=\"{id}\"/><t:DisplayName>{name}</t:DisplayName><t:Priority>1</t:Priority><t:IsEnabled>true</t:IsEnabled>\
         <t:Conditions><t:ContainsSubjectStrings><t:String>{word}</t:String></t:ContainsSubjectStrings></t:Conditions>\
         <t:Actions><t:MoveToFolder><t:FolderId Id=\"{folder}\"/></t:MoveToFolder></t:Actions>"
    )
}

/// The rules the server keeps, read through the worker: the foreign ones and the watch's.
fn read_rules(pool: &mut crate::worker::Pool) -> (Vec<quatrelle_model::organize::ForeignRule>, Vec<quatrelle_model::organize::rulewatch::Rule>) {
    pool.submit(Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: Vec::new() });
    let seen = until(pool, "the rules read", |e| matches!(e, Event::ServerRules { .. }));
    match seen.last() {
        Some(Event::ServerRules { others, watch, error: None, .. }) => (others.clone(), watch.clone()),
        other => panic!("{other:?}"),
    }
}

/// A folder made in another program since the folders were listed, and a rule moving mail to it:
/// read here, the rule names it by its path (the folders listed again), so it can be changed here
/// and the watch knows where it files mail. A rule to a folder that isn't there has the folders
/// listed again once, not at each read.
#[test]
fn a_rule_to_a_folder_made_elsewhere_names_it() {
    use quatrelle_model::organize::{RuleAction, rulewatch::Action};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-rule-folder-made-elsewhere");
    let mut pool = start_at(&server.url, &store);
    let listings = || server.data.lock().unwrap().calls.iter().filter(|c| *c == "FindFolder").count();
    assert!(listings() > 0, "the folders listed before the one made elsewhere");
    {
        let mut d = server.data.lock().unwrap();
        let clients = d.folder("Clients", None, None, "IPF.Note");
        d.rules_raw = vec![to_folder("R1", "Clients", "client", &clients), to_folder("R2", "Old", "old", "F-gone")];
    }
    let before = listings();
    let (others, watch) = read_rules(&mut pool);
    assert!(listings() > before, "the folders listed again");
    let moves = |name: &str| others.iter().find(|r| r.name == name).and_then(|r| r.rule.as_ref()).map(|r| r.actions.clone());
    assert_eq!(moves("Clients"), Some(vec![RuleAction::MoveTo("Clients".into())]), "{others:?}");
    assert_eq!(moves("Old"), Some(vec![RuleAction::MoveTo("id:F-gone".into())]), "a folder not there stays unknown");
    assert!(watch.iter().any(|r| r.actions.contains(&Action::MoveTo("Clients".into()))), "{watch:?}");

    // Read again: the folder not there isn't looked for again.
    let before = listings();
    let (others, _) = read_rules(&mut pool);
    assert_eq!(listings(), before, "no listing for a folder already looked for");
    assert!(others.iter().any(|r| r.name == "Clients" && r.rule.as_ref().is_some_and(|r| r.actions == [RuleAction::MoveTo("Clients".into())])));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server rule changed to move mail into another account is refused before anything goes to
/// the server: the server files mail in its own mailbox alone, and the rule written without its
/// move would do something else.
#[test]
fn a_server_rule_into_another_account_is_never_sent() {
    use quatrelle_model::organize::{ACROSS_ON_SERVER, Condition, Rule, RuleAction};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.rules = vec![("R1".into(), "From Ben".into())];
    let server = serve(d);
    let store = crate::fake::tests_store("ews-rule-across");
    let mut pool = start_at(&server.url, &store);
    let rule = Rule {
        name: "From Ben".into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: vec![Condition::From("ben@contoso.example".into())],
        match_all: true,
        actions: vec![RuleAction::MoveToAccount { account: "a2".into(), folder: "INBOX".into() }],
        stop: false,
        server: true,
        remote_id: Some("R1".into()),
        priority: None,
        refused: None,
        ..Default::default()
    };
    pool.submit(Job::SetServerRule { account: "a1".into(), id: "R1".into(), rule, ours: Vec::new(), categories: Vec::new(), change: 1 });
    let seen = until(&pool, "refused", |e| matches!(e, Event::ServerRules { error: Some(_), .. }));
    let Some(Event::ServerRules { error: Some(why), .. }) = seen.last() else { panic!("{seen:?}") };
    assert!(why.contains(ACROSS_ON_SERVER), "{why}");
    assert!(server.data.lock().unwrap().rule_updates.is_empty(), "nothing asked of the server");
    assert_eq!(server.data.lock().unwrap().rules, vec![("R1".to_string(), "From Ben".to_string())], "the rule as it was");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A rule of Quatrelle's deleted elsewhere (in Outlook, on the web), then changed here: the
/// server no longer has its id, so it's made anew with what it says now. Written over the id
/// that isn't there, the request was refused whole (`ErrorRuleNotFound`), and nothing changed;
/// deleting it again asks nothing of the server.
#[test]
fn a_rule_gone_from_the_server_is_made_anew_with_what_it_says_now() {
    use quatrelle_model::organize::{Condition, Rule, RuleAction};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-rule-gone-made-anew");
    let mut pool = start_at(&server.url, &store);
    let rule = Rule {
        name: "Invoices".into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: vec![Condition::Subject("invoice due".into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        stop: false,
        server: true,
        remote_id: Some("R-gone".into()),
        priority: None,
        refused: None,
        ..Default::default()
    };
    let job = Job::SetServerRules {
        account: "a1".into(),
        rules: vec![rule],
        delete: vec!["R-old-gone".into()],
        categories: Vec::new(),
        order: Vec::new(),
        change: 1,
    };
    pool.submit(job);
    let seen = until(&pool, "answered", |e| matches!(e, Event::ServerRules { read: false, .. }));
    let Some(Event::ServerRules { ids, error, .. }) = seen.last() else { panic!("{seen:?}") };
    assert_eq!(error, &None);
    let d = server.data.lock().unwrap();
    assert_eq!(d.rules.len(), 1, "{:?}", d.rules);
    let (id, name) = &d.rules[0];
    assert_eq!(name, "Invoices");
    assert_ne!(id, "R-gone");
    assert_eq!(ids, &vec![("Invoices".to_string(), id.clone())], "its new id kept");
    let conditions = d.rule_conditions.iter().find(|(r, _)| r == id).map(|(_, c)| c.clone()).unwrap_or_default();
    assert!(conditions.contains("invoice due"), "what it says now: {conditions}");
    drop(d);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A rule that can't be written over (given a part in Outlook that Quatrelle doesn't know), or
/// that says nothing, is refused by its name; the others of the change go all the same.
#[test]
fn a_rule_that_cant_be_written_keeps_no_other_from_going() {
    use quatrelle_model::organize::{Condition, Rule, RuleAction};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.rules = vec![("R1".into(), "Theirs now".into())];
    d.rule_conditions = vec![("R1".into(), "<t:Conditions><t:IsVoicemail>true</t:IsVoicemail></t:Conditions>".into())];
    let server = serve(d);
    let store = crate::fake::tests_store("ews-rule-cant-be-written");
    let mut pool = start_at(&server.url, &store);
    let rule = |name: &str, word: &str, id: Option<&str>| Rule {
        name: name.into(),
        account: Some("a1".into()),
        conditions: vec![Condition::Subject(word.into())],
        actions: vec![RuleAction::MarkRead],
        server: true,
        remote_id: id.map(str::to_string),
        ..Default::default()
    };
    let rules = vec![rule("Theirs now", "x", Some("R1")), rule("Nothing", "", None), rule("Invoices", "invoice", None)];
    pool.submit(Job::SetServerRules { account: "a1".into(), rules, delete: Vec::new(), categories: Vec::new(), order: Vec::new(), change: 1 });
    let seen = until(&pool, "answered", |e| matches!(e, Event::ServerRules { read: false, .. }));
    let Some(Event::ServerRules { error: Some(why), now: Some(now), .. }) = seen.last() else { panic!("{seen:?}") };
    assert!(why.contains("“Theirs now”") && why.contains("“Nothing”") && !why.contains("Invoices"), "{why}");
    let names: Vec<&str> = now.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Theirs now", "Invoices"]);
    assert!(server.data.lock().unwrap().rule_conditions[0].1.contains("IsVoicemail"), "as it was there");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Exchange: a new rule goes after the one it follows here and is made beside one like it; one
/// whose folder isn't there waits, said so without an id, and one deleted there is made anew.
#[test]
fn a_change_done_in_part_says_what_waits() {
    use quatrelle_model::organize::{Condition, Rule, RuleAction, RuleOrder};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let word = |w: &str| format!("<t:Conditions><t:ContainsSubjectStrings><t:String>{w}</t:String></t:ContainsSubjectStrings></t:Conditions>");
    d.rules = [("T", "Theirs"), ("A", "Invoices"), ("B", "News")].map(|(i, n)| (i.into(), n.into())).to_vec();
    d.rule_conditions = [("T", "x"), ("A", "invoice"), ("B", "news")].map(|(i, w)| (i.into(), word(w))).to_vec();
    let server = serve(d);
    let store = crate::fake::tests_store("ews-rules-in-part");
    let mut pool = start_at(&server.url, &store);
    let rule = |name: &str, word: &str, id: Option<&str>| Rule {
        name: name.into(),
        account: Some("a1".into()),
        conditions: vec![Condition::Subject(word.into())],
        actions: vec![RuleAction::MarkRead],
        server: true,
        remote_id: id.map(str::to_string),
        ..Default::default()
    };
    let nowhere = Rule { actions: vec![RuleAction::MoveTo("Gone".into())], ..rule("Invoices", "invoice due", Some("A")) };
    let rules = vec![nowhere, rule("News", "news", None), rule("Old", "old", Some("Z"))];
    let at = |id: Option<&str>, sent| RuleOrder { id: id.map(str::to_string), sent, moved: false };
    let order = vec![at(Some("A"), Some(0)), at(Some("B"), None), at(None, Some(1)), at(Some("Z"), Some(2))];
    pool.submit(Job::SetServerRules { account: "a1".into(), rules, delete: Vec::new(), categories: Vec::new(), order, change: 1 });
    let seen = until(&pool, "answered", |e| matches!(e, Event::ServerRules { read: false, .. }));
    let Some(Event::ServerRules { ids, cleared, error: None, .. }) = seen.last() else { panic!("{seen:?}") };
    let d = server.data.lock().unwrap();
    assert_eq!(d.rules.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["Theirs", "Invoices", "News", "News", "Old"]);
    let made = |i: usize| d.rules[i].0.clone();
    assert_eq!(*ids, [("Invoices".to_string(), String::new()), ("News".to_string(), made(3)), ("Old".to_string(), made(4))]);
    assert_eq!(cleared, &["Z"]);
    let sent = d.rule_updates.last().cloned().unwrap_or_default();
    assert!(sent.contains("<t:Priority>4</t:Priority>") && sent.contains("<t:Priority>5</t:Priority>"), "after the one before each: {sent}");
    drop(d);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
