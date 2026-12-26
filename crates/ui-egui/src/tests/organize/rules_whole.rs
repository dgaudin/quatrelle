// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: every part of a rule in its editor (exceptions, the text, mail that leaves), and the
//! question asked before anything leaves by itself.

use std::cell::RefCell;
use std::rc::Rc;

use quatrelle_engine::model::{MessageKey, Sensitivity};

use super::*;
use crate::dialogs::{RuleAct, RuleDo, RuleForm};

const BOSS: &str = "boss@studio.example";

/// Every test a rule may have.
fn every_test() -> Vec<Condition> {
    let v = |x: &[&str]| x.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    vec![
        Condition::From("Zoe Park".into()),
        Condition::FromAny(v(&["zoe@studio.example", "Doe, John"])),
        Condition::To("team".into()),
        Condition::ToAny(v(&["team@studio.example"])),
        Condition::ToMe,
        Condition::CcMe,
        Condition::ToOrCcMe,
        Condition::OnlyToMe,
        Condition::NotToMe,
        Condition::Subject("a, b; c".into()),
        Condition::SubjectAny(v(&["one, two", "three"])),
        Condition::Body(v(&["unsubscribe", "\"quoted\", then"])),
        Condition::SubjectOrBody(v(&["invoice"])),
        Condition::AnyText("print".into()),
        Condition::Header { name: "X-Priority".into(), any: v(&["1"]) },
        Condition::Header { name: String::new(), any: v(&["mailer"]) },
        Condition::ListId("team.studio.example".into()),
        Condition::Bulk,
        Condition::HasAttachment,
        Condition::MeetingRequest,
        Condition::Importance(1),
        Condition::Importance(-1),
        Condition::Sensitivity(Sensitivity::Confidential),
        Condition::Category("Work".into()),
        Condition::Size { min: Some(10), max: None },
        Condition::Size { min: Some(10), max: Some(4000) },
        // To the second, which the fields don't show.
        Condition::Received { after: Some(NOW - 86_411), before: Some(NOW + 7) },
        Condition::Received { after: None, before: Some(NOW) },
    ]
}

/// Every action a rule may have.
fn every_action() -> Vec<RuleAction> {
    let to = || vec![BOSS.to_string(), "zoe@studio.example".to_string()];
    vec![
        RuleAction::MoveTo("Projects".into()),
        RuleAction::CopyTo("Projects".into()),
        RuleAction::MoveToRole(quatrelle_engine::model::FolderRole::Archive),
        RuleAction::MoveToRole(quatrelle_engine::model::FolderRole::Junk),
        RuleAction::Delete,
        RuleAction::DeleteForGood,
        RuleAction::Categorize("Work".into()),
        RuleAction::MarkRead,
        RuleAction::Flag,
        RuleAction::Pin,
        RuleAction::SetImportance(1),
        RuleAction::Forward(to()),
        RuleAction::ForwardAsAttachment(to()),
        RuleAction::Redirect(to()),
        RuleAction::Reply("Received".into()),
        RuleAction::Notify("The boss wrote".into()),
        RuleAction::Notify(String::new()),
    ]
}

fn whole() -> Rule {
    Rule {
        name: "Whole".into(),
        account: Some("sample".into()),
        conditions: every_test(),
        exceptions: every_test(),
        actions: every_action(),
        ..Default::default()
    }
}

/// A rule with every part there is, opened, drawn in every width and direction, and saved
/// untouched, is the same rule: a part left out would make it do something else. Each is said in
/// words too.
#[test]
fn a_rule_with_every_part_is_saved_as_it_was() {
    let (mut a, dir) = app("rule-whole");
    let ctx = egui::Context::default();
    let rule = whole();
    assert_eq!(RuleForm::from_rule(0, &rule).to_rule().unwrap(), rule);
    for lang in ["en", "ar", "de"] {
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap());
        a.ui.language = lang.into();
        a.ui.dialog = Some(Dialog::EditRule(Box::new(RuleForm::from_rule(0, &rule))));
        for size in [SIZE, egui::vec2(420.0, 600.0)] {
            for _ in 0..3 {
                frame_sized(&ctx, &mut a, vec![], size);
            }
        }
        assert_eq!(rule_of(&a).unwrap(), rule, "{lang}: drawn, and left alone");
        let said = crate::dialogs::describe(&a.session, &rule);
        assert!(!said.contains('{') && said.contains(BOSS), "{said}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let few = Rule { conditions: vec![Condition::ToMe], exceptions: vec![Condition::Importance(1)], ..whole() };
    let few = Rule { actions: vec![RuleAction::Forward(vec![BOSS.into()])], ..few };
    let said = crate::dialogs::describe(&a.session, &few);
    assert_eq!(said, "If it has me in To, unless it is of high importance: forward to boss@studio.example");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the fields lack is said, and nothing wrong is saved in its place.
#[test]
fn what_a_rule_lacks_is_said() {
    let (a, dir) = app("rule-lacks");
    let form = |c: RuleCond, x: RuleAct| {
        let mut f = rule_form(rule_with(vec![c]));
        f.actions = vec![x];
        f.to_rule()
    };
    let flag = || RuleAct { action: RuleDo::Flag, ..Default::default() };
    let test = |test: RuleTest| RuleCond { test, ..Default::default() };
    for c in [
        test(RuleTest::Body),
        cond(RuleTest::SubjectAny, " , ; "),
        test(RuleTest::Category),
        test(RuleTest::Size),
        RuleCond { least: "ten".into(), ..test(RuleTest::Size) },
        RuleCond { least: "9".into(), most: "3".into(), ..test(RuleTest::Size) },
        test(RuleTest::Received),
        RuleCond { header: "X Bad".into(), ..cond(RuleTest::Header, "x") },
        test(RuleTest::ListId),
    ] {
        assert!(form(c.clone(), flag()).is_err(), "{c:?}");
    }
    let sends = |to: &str| form(test(RuleTest::ToMe), RuleAct { action: RuleDo::Forward, target: to.into(), ..Default::default() });
    for bad in ["", " ; ", "Zoe", "Zoe Park; boss@studio.example"] {
        assert!(sends(bad).is_err(), "{bad}");
    }
    assert_eq!(sends("The Boss <boss@studio.example>, boss@studio.example").unwrap().actions, [RuleAction::Forward(vec![BOSS.into()])]);
    assert!(form(test(RuleTest::ToMe), RuleAct { action: RuleDo::Reply, ..Default::default() }).is_err());
    // An exception alone is a rule for every other message.
    let mut f = rule_form(rule_with(vec![]));
    assert!(f.to_rule().is_err());
    f.exceptions = vec![test(RuleTest::ToMe)];
    assert!(f.to_rule().unwrap().is_complete());
    drop(a);
    let _ = std::fs::remove_dir_all(dir);
}

/// A form for a rule that forwards everything in the Inbox to `BOSS`, run at once.
fn forwarding(a: &MailApp) -> RuleForm {
    let mut f = rule_form(Dialog::rule_from("", Some("sample"), false, None));
    f.name = "Out".into();
    f.conditions = vec![RuleCond { test: RuleTest::Size, least: "0".into(), ..Default::default() }];
    f.actions = vec![RuleAct { action: RuleDo::Forward, target: BOSS.into(), ..Default::default() }];
    assert!(a.session.rules.is_empty());
    f
}

fn asked(a: &MailApp) -> crate::dialogs::RuleAsk {
    match &a.ui.dialog {
        Some(Dialog::RuleAsk(f)) => (**f).clone(),
        _ => panic!("the question is asked"),
    }
}

/// A rule that sends is kept only once the person has seen the address, whole; Escape and Enter
/// are a no, and the rule's form comes back. Run at once on the mail there, what would leave is
/// asked about in its turn.
#[test]
fn nothing_leaves_by_itself_before_the_address_is_seen() {
    let (mut a, dir) = app("rule-ask");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let save = |a: &mut MailApp, f: &RuleForm| {
        a.ui.dialog = Some(Dialog::EditRule(Box::new(f.clone())));
        for act in f.save_actions(&a.session).unwrap() {
            a.act(act);
        }
    };
    let f = forwarding(&a);
    save(&mut a, &f);
    asked(&a);
    assert!(a.session.rules.is_empty(), "not kept yet");
    for said in [BOSS, "Let mail leave by itself?"] {
        assert!(settled_text_at(&ctx, &mut a, said, SIZE).is_some(), "{said}");
    }
    for no in [Key::Escape, Key::Enter] {
        frame_sized(&ctx, &mut a, vec![], SIZE);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        frame_sized(&ctx, &mut a, vec![key(no, Modifiers::NONE)], SIZE);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        assert!(matches!(&a.ui.dialog, Some(Dialog::EditRule(f)) if f.name == "Out"), "{no:?}: its form is back");
        assert!(a.session.rules.is_empty(), "{no:?} is a no");
        save(&mut a, &f);
    }
    let yes = asked(&a);
    a.ui.dialog = None;
    a.act(crate::Action::AgreeRules(Box::new(yes)));
    assert_eq!(a.session.rules.len(), 1, "kept");
    // Now the run: how many would leave, and where to.
    asked(&a);
    assert!(settled_text_at(&ctx, &mut a, "Run the rules on this mail?", SIZE).is_some() && settled_text_at(&ctx, &mut a, BOSS, SIZE).is_some());
    assert!(a.session.outbox.is_empty(), "nothing left");
    let _ = std::fs::remove_dir_all(dir);
}

/// Each address is shown to its last letter, however long: the end is what tells one domain from
/// another. A character nobody would see is drawn.
#[test]
fn a_long_address_is_shown_whole() {
    let (mut a, dir) = app("rule-ask-long");
    let ctx = egui::Context::default();
    let long = format!("{}@accounting.studio.example.{}elsewhere.example", "a-long-name-".repeat(9), "department.".repeat(9));
    let mut f = forwarding(&a);
    f.actions[0].target = format!("{long}; bo\u{202E}ss@studio.example");
    let rule = f.to_rule().unwrap();
    a.run("rules.set", json!({"rules": [rule]}));
    asked(&a);
    for size in [SIZE, egui::vec2(420.0, 700.0)] {
        frame_sized(&ctx, &mut a, vec![], size);
        frame_sized(&ctx, &mut a, vec![], size);
        let mut texts = Vec::new();
        fn drawn(s: &egui::Shape, out: &mut Vec<(String, bool)>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| drawn(s, out)),
                egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.galley.elided)),
                _ => {}
            }
        }
        frame_shapes(&ctx, &mut a, vec![], size).iter().for_each(|s| drawn(s, &mut texts));
        assert!(texts.iter().any(|(t, cut)| *t == long && !cut), "{texts:?}");
        assert!(texts.iter().any(|(t, _)| t == "bo\u{FFFD}ss@studio.example"), "{texts:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Turning a sending rule on in the list asks too; the list is back after it.
#[test]
fn turning_on_a_rule_that_sends_asks() {
    let (mut a, dir) = app("rule-ask-on");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let off = Rule { enabled: false, ..forwarding(&a).to_rule().unwrap() };
    a.run("rules.set", json!({"rules": [off.clone()]}));
    assert_eq!(a.session.rules.len(), 1, "off, it sends nothing");
    a.ui.dialog = Some(Dialog::Rules);
    a.run("rules.set", json!({"rules": [Rule { enabled: true, ..off }]}));
    let yes = asked(&a);
    assert!(!a.session.rules[0].enabled);
    frame(&ctx, &mut a, vec![]);
    a.ui.dialog = None;
    a.act(crate::Action::AgreeRules(Box::new(yes)));
    assert!(a.session.rules[0].enabled);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::Rules)), "the list is back");
    let _ = std::fs::remove_dir_all(dir);
}

/// A yes is to what was shown: rules changed while the question waited (by an agent, say) are
/// asked about again.
#[test]
fn a_yes_is_to_what_was_shown() {
    let (mut a, dir) = app("rule-ask-moved");
    let boss = forwarding(&a).to_rule().unwrap();
    let mut other = boss.clone();
    other.actions = vec![RuleAction::Forward(vec!["else@elsewhere.example".into()])];
    a.session.run("rules.set", &json!({"rules": [boss, other], "confirmed": true})).unwrap();
    a.run("rules.run", json!({"index": 0, "inbox": true}));
    let yes = asked(&a);
    // The two change places: what's known already isn't asked about.
    let mut turned = a.session.rules.clone();
    turned.swap(0, 1);
    a.session.run("rules.set", &json!({"rules": turned})).unwrap();
    a.ui.dialog = None;
    a.act(crate::Action::AgreeRules(Box::new(yes)));
    assert!(format!("{:?}", asked(&a)).contains("else@elsewhere.example"), "asked again, whom it goes to now");
    assert!(a.session.outbox.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// An agent's rule that sends is asked of the person even when agents may do anything.
#[test]
fn an_agents_sending_rule_is_asked_of_the_person() {
    let (mut a, dir) = app("rule-ask-agent");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    for (id, p) in
        [("options.agents", json!({"on": true})), ("options.agentsRun", json!({"on": true})), ("options.agentsAlwaysAll", json!({"on": true}))]
    {
        a.run(id, p);
    }
    let rule = forwarding(&a).to_rule().unwrap();
    let ask = |more: &str| {
        let mut p = json!({"rules": [rule.clone()]});
        if !more.is_empty() {
            p[more] = true.into();
        }
        json!({"command": "rules.set", "params": p})
    };
    // Neither the person's yes nor a run after it is an agent's to give.
    for more in ["confirmed", "thenRun"] {
        assert!(matches!(a.agent_request("engine.execute", &ask(more)), crate::AgentAnswer::Now(Err(_))), "{more}");
    }
    assert!(a.session.rules.is_empty() && a.ui.dialog.is_none());
    if let crate::AgentAnswer::Now(Err(e)) = a.agent_request("engine.execute", &ask("")) {
        panic!("{e}");
    }
    if let Some(x) = a.ui.agents.asks.first().map(|x| x.ticket) {
        a.agent_decide(x, true, false);
    }
    assert!(a.session.rules.is_empty(), "allowed to ask, not to send");
    asked(&a);
    let _ = std::fs::remove_dir_all(dir);
}

/// A rule a later version made is listed, said to be so, and can't be opened or turned on.
#[test]
fn a_later_versions_rule_is_only_listed() {
    let (mut a, dir) = app("rule-aside");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.session.rules = vec![Rule { name: "Later".into(), enabled: false, aside: Some("{}".into()), ..Default::default() }];
    a.ui.dialog = Some(Dialog::Rules);
    ctx.enable_accesskit();
    let input = || RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut names: Vec<String> = Vec::new();
    for _ in 0..3 {
        let mut out = ctx.run_ui(input(), |ui| a.ui(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        names = nodes.iter().filter_map(|(_, n)| n.label().or(n.value()).map(str::to_string)).collect();
    }
    assert!(names.iter().any(|n| n.contains("Made by a later version")), "{names:?}");
    assert!(!names.iter().any(|n| n == "Edit" || n == "Run now"), "{names:?}");
    let _ = std::fs::remove_dir_all(dir);
}

type Told = Rc<RefCell<Vec<(String, String)>>>;

/// Services that remember what they were told to show.
struct Telling(Told);

impl crate::Services for Telling {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn notify_mail(&mut self, title: &str, body: &str, _: Option<MessageKey>, _: bool) {
        self.0.borrow_mut().push((title.into(), body.into()));
    }
}

/// A rule's notification says its words, from whom and about what; for an account kept online
/// only, neither (the system keeps what it shows).
#[test]
fn a_rules_notification_says_no_more_than_new_mails() {
    let (mut a, dir) = app("rule-notify");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let told = Told::default();
    a.services = Box::new(Telling(told.clone()));
    let rule = Rule {
        name: "Zoe".into(),
        account: Some("sample".into()),
        conditions: vec![Condition::From("zoe@studio.example".into())],
        actions: vec![RuleAction::Notify("She wrote".into())],
        ..Default::default()
    };
    a.run("rules.set", json!({"rules": [rule]}));
    a.run("rules.run", json!({"index": 0, "inbox": true}));
    frame(&ctx, &mut a, vec![]);
    let first = told.borrow().first().cloned().expect("told");
    assert!(first.0 == "She wrote" && first.1.starts_with("Zoe Park"), "{first:?}");
    told.borrow_mut().clear();
    a.session.accounts[0].config.online_only = true;
    a.session.accounts[0].config.imap.host = "imap.studio.example".into();
    assert!(a.session.accounts[0].config.keeps_online());
    a.run("rules.run", json!({"index": 0, "inbox": true}));
    frame(&ctx, &mut a, vec![]);
    let first = told.borrow().first().cloned().expect("told");
    assert_eq!(first, ("New message".to_string(), "Open Quatrelle to read it.".to_string()));
    let _ = std::fs::remove_dir_all(dir);
}

/// A rule that would delete for good what isn't the person's isn't saved: the form says why, and
/// what to choose instead.
#[test]
fn the_form_refuses_to_delete_for_good_what_is_not_mine() {
    let (mut a, dir) = app("rule-not-mine");
    let ctx = egui::Context::default();
    let gone = Rule { name: "Gone".into(), conditions: vec![Condition::NotToMe], actions: vec![RuleAction::DeleteForGood], ..Default::default() };
    let form = RuleForm { index: None, ..RuleForm::from_rule(0, &gone) };
    let why = form.save_actions(&a.session).err().unwrap_or_default();
    assert!(why.contains("Delete instead (Deleted Items)"), "{why}");
    a.ui.dialog = Some(Dialog::EditRule(Box::new(RuleForm { error: Some(why.clone()), ..form })));
    assert!(settled_text_at(&ctx, &mut a, &why, SIZE).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Deleting for good is asked about in its own words; the form says which addresses are "me", and
/// that a rule the server won't send for is off.
#[test]
fn what_deletes_for_good_and_who_me_is_are_said() {
    let (mut a, dir) = app("rule-ask-gone");
    let ctx = egui::Context::default();
    let gone = Rule { name: "Gone".into(), conditions: vec![Condition::ToMe], actions: vec![RuleAction::DeleteForGood], ..Default::default() };
    a.run("rules.set", json!({"rules": [gone]}));
    asked(&a);
    for said in ["Let mail be deleted for good by itself?", "deletes each message it matches for good", "Let it delete"] {
        assert!(settled_text_at(&ctx, &mut a, said, SIZE).is_some(), "{said}");
    }
    a.ui.dialog = Some(Dialog::EditRule(Box::new(RuleForm::from_rule(0, &gone))));
    let ids: Vec<String> = a.session.accounts.iter().map(|x| x.config.id.clone()).collect();
    let mine = ids.iter().flat_map(|id| a.session.addresses_of(id)).collect::<Vec<_>>().join(", ");
    let said = format!("Addresses that count as yours: {mine}");
    assert!(mine.contains('@') && settled_text_at(&ctx, &mut a, &said, SIZE).is_some(), "{said}");
    let refused = Rule { enabled: false, server: true, refused: Some("no".into()), actions: vec![RuleAction::Redirect(vec![BOSS.into()])], ..gone };
    a.ui.dialog = Some(Dialog::EditRule(Box::new(RuleForm::from_rule(0, &refused))));
    let said = "The server refused this rule (no), so it's off. To run it on this computer instead, take it off the server, then turn it on: you'll be asked first.";
    assert!(settled_text_at(&ctx, &mut a, said, SIZE).is_some());
    let _ = std::fs::remove_dir_all(dir);
}
