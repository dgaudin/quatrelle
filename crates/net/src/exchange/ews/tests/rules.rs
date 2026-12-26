// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: rules made in Outlook from people, or with several words, read and changed here (issue
//! #214): the people a rule names keep the entries the server wrote, and what wasn't changed goes
//! back as it was.

use super::*;
use proptest::prelude::*;
use quatrelle_model::organize::{Condition, Rule, RuleAction};

mod whole;

/// Ben, named by a directory path as Exchange names its own users, with his name beside it.
const BEN: &str = "<t:Address><t:Name>Ben Chan</t:Name><t:EmailAddress>/o=Contoso/ou=Exchange Administrative Group/cn=Recipients/cn=ben</t:EmailAddress><t:RoutingType>EX</t:RoutingType><t:MailboxType>Mailbox</t:MailboxType></t:Address>";

/// Ann, named by her address.
const ANN: &str = "<t:Address><t:Name>Ann Lee</t:Name><t:EmailAddress>ann@example.org</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType><t:MailboxType>OneOff</t:MailboxType></t:Address>";

/// A rule as Outlook makes "from people": Ben and Ann, marked read, moved to a folder.
fn people_rule(people: &str, extra: &str) -> String {
    format!(
        "<t:RuleId Id=\"R7\"/><t:DisplayName>Team</t:DisplayName><t:Priority>2</t:Priority><t:IsEnabled>true</t:IsEnabled>\
         <t:Conditions><t:FromAddresses>{people}</t:FromAddresses></t:Conditions>{extra}\
         <t:Actions><t:MoveToFolder><t:FolderId Id=\"F-team\" ChangeKey=\"CK1\"/></t:MoveToFolder><t:MarkAsRead>true</t:MarkAsRead></t:Actions>"
    )
}

fn element(inner: &str) -> El {
    parse(&format!("<t:Rule>{inner}</t:Rule>")).kids.into_iter().next().unwrap_or_default()
}

/// What a `GetInboxRules` holding `rule` (written, `<t:Rule>…</t:Rule>`) lists.
fn read_back(rule: &str) -> Vec<quatrelle_model::organize::ForeignRule> {
    rules_listed(&parse(&format!(
        "<soap:Envelope><soap:Body><m:ResponseMessages><m:GetInboxRulesResponseMessage>\
         <m:ResponseCode>NoError</m:ResponseCode><m:InboxRules>{rule}</m:InboxRules>\
         </m:GetInboxRulesResponseMessage></m:ResponseMessages></soap:Body></soap:Envelope>"
    )))
}

/// `r` from these people (one: `From`, as the rule reads).
fn with_senders(r: &Rule, people: &[&str]) -> Rule {
    let mut r = r.clone();
    r.conditions = match people {
        [one] => vec![Condition::From(one.to_string())],
        _ => vec![Condition::FromAny(people.iter().map(|p| p.to_string()).collect())],
    };
    r
}

/// A person Exchange names by a directory path is read by their name, as Outlook shows them; one
/// said by neither, in its conditions or its exceptions, is left as the server has it: run here
/// without them, it would file other mail.
#[test]
fn people_are_read_by_their_address_or_their_name() {
    let r = server_rule(&element(&people_rule(&format!("{BEN}{ANN}"), "")));
    assert!(r.runnable, "{:?}", r.summary);
    let rule = r.rule.unwrap_or_else(|| panic!("read"));
    assert_eq!(rule.conditions, vec![Condition::FromAny(vec!["Ben Chan".into(), "ann@example.org".into()])]);
    assert_eq!(rule.actions, vec![RuleAction::MoveTo("id:F-team".into()), RuleAction::MarkRead]);

    let nobody = "<t:Address><t:EmailAddress>/o=Contoso/cn=Recipients/cn=x</t:EmailAddress><t:RoutingType>EX</t:RoutingType></t:Address>";
    let r = server_rule(&element(&people_rule(&format!("{ANN}{nobody}"), "")));
    assert!(!r.runnable && r.rule.is_none(), "a person said by neither");

    let except = "<t:Exceptions><t:ContainsSubjectStrings><t:String>urgent</t:String></t:ContainsSubjectStrings></t:Exceptions>";
    let r = server_rule(&element(&people_rule(ANN, except)));
    assert_eq!(r.rule.unwrap().exceptions, [Condition::Subject("urgent".into())]);
    let except = format!("<t:Exceptions><t:FromAddresses>{nobody}</t:FromAddresses></t:Exceptions>");
    let r = server_rule(&element(&people_rule(ANN, &except)));
    assert!(!r.runnable && r.rule.is_none(), "an exception not read");
}

/// Changed here, a rule of people goes back written over the server's own: a change of its
/// actions leaves its people as they were; a person changed keeps the others' entries as the
/// server wrote them, in their places, the new one by their address; a person changed to a word
/// makes the condition the sender's words; and what wasn't changed (the folder, with its change
/// key) goes back as it was.
#[test]
fn a_rule_of_people_changed_here_keeps_what_wasnt_changed() {
    let was = element(&people_rule(&format!("{BEN}{ANN}"), ""));
    let rule = server_rule(&was).rule.unwrap_or_else(|| panic!("read"));

    // The actions changed: the people as they came.
    let mut marked = rule.clone();
    marked.actions.push(RuleAction::Categorize("Team".into()));
    let xml = rule_written_over(&was, &marked, Some("F-team")).unwrap();
    assert!(xml.contains(&format!("<t:Conditions><t:FromAddresses>{BEN}{ANN}</t:FromAddresses></t:Conditions>")), "{xml}");
    assert!(xml.contains("<t:AssignCategories><t:String>Team</t:String></t:AssignCategories>"), "{xml}");

    // A person changed: Ben as he came, in his place; Carl by his address.
    let xml = rule_written_over(&was, &with_senders(&rule, &["Ben Chan", "carl@example.org"]), Some("F-team")).unwrap();
    let carl = "<t:Address><t:EmailAddress>carl@example.org</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Address>";
    assert!(xml.contains(&format!("<t:FromAddresses>{BEN}{carl}</t:FromAddresses>")), "{xml}");
    assert!(!xml.contains("ann@example.org") && !xml.contains("ContainsSenderStrings"), "{xml}");
    // The actions weren't changed: as the server wrote them, the folder's change key with it.
    assert!(xml.contains("<t:FolderId Id=\"F-team\" ChangeKey=\"CK1\">"), "{xml}");
    let again = read_back(&xml);
    let back = again.first().and_then(|r| r.rule.clone()).unwrap_or_else(|| panic!("read back: {xml}"));
    assert_eq!(back.conditions, vec![Condition::FromAny(vec!["Ben Chan".into(), "carl@example.org".into()])]);

    // Swapped: each keeps their own entry.
    let xml = rule_written_over(&was, &with_senders(&rule, &["ann@example.org", "Ben Chan"]), Some("F-team")).unwrap();
    assert!(xml.contains(&format!("<t:FromAddresses>{ANN}{BEN}</t:FromAddresses>")), "{xml}");

    // A word among them: the sender's words, as "from contains" says.
    let xml = rule_written_over(&was, &with_senders(&rule, &["Ben Chan", "newsletter"]), Some("F-team")).unwrap();
    assert!(xml.contains("<t:ContainsSenderStrings><t:String>Ben Chan</t:String><t:String>newsletter</t:String></t:ContainsSenderStrings>"), "{xml}");
    assert!(!xml.contains("FromAddresses"), "{xml}");

    // A rule of words stays one of words, addresses or not.
    let words = element(
        "<t:RuleId Id=\"R8\"/><t:DisplayName>Words</t:DisplayName><t:IsEnabled>true</t:IsEnabled>\
         <t:Conditions><t:ContainsSenderStrings><t:String>ann@example.org</t:String></t:ContainsSenderStrings></t:Conditions>\
         <t:Actions><t:MarkAsRead>true</t:MarkAsRead></t:Actions>",
    );
    let rule = server_rule(&words).rule.unwrap_or_else(|| panic!("read"));
    let xml = rule_written_over(&words, &with_senders(&rule, &["ann@example.org", "carl@example.org"]), None).unwrap();
    assert!(xml.contains("<t:ContainsSenderStrings>") && !xml.contains("FromAddresses"), "{xml}");
}

/// Through the client: a rule made in Outlook, changed here, is sent written over what the
/// server listed, with no request more than before (one list, one update, one list back).
#[test]
fn a_rule_changed_here_is_sent_written_over_the_servers_own() {
    let mut d = crate::fakes::fake_ews::Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.rules = vec![("R7".into(), "Team".into())];
    d.rules_raw = vec![people_rule(&format!("{BEN}{ANN}"), "")];
    let server = crate::fakes::fake_ews::serve(d);
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let c = Client::connect(&server.url, &user, crate::fakes::fake_ews::PASSWORD, "riley@contoso.example").unwrap_or_else(|e| panic!("{e}"));
    let listed = c.inbox_rules().unwrap_or_else(|e| panic!("{e}"));
    let rule = listed.first().and_then(|r| r.rule.clone()).unwrap_or_else(|| panic!("read as Quatrelle's own"));
    let calls = server.data.lock().unwrap_or_else(|e| e.into_inner()).calls.len();
    c.set_inbox_rules(&[(with_senders(&rule, &["Ben Chan", "carl@example.org"]), Some("F-team".into()))], &[]).unwrap_or_else(|e| panic!("{e}"));
    let d = server.data.lock().unwrap_or_else(|e| e.into_inner());
    let sent = d.rule_updates.last().cloned().unwrap_or_default();
    assert!(sent.contains("<t:SetRuleOperation>"), "{sent}");
    assert!(sent.contains("cn=Recipients/cn=ben</t:EmailAddress><t:RoutingType>EX</t:RoutingType>"), "Ben as the server wrote him: {sent}");
    assert!(sent.contains("<t:EmailAddress>carl@example.org</t:EmailAddress>"), "{sent}");
    let asked: Vec<&String> = d.calls.iter().skip(calls).collect();
    assert_eq!(asked, ["GetInboxRules", "UpdateInboxRules", "GetInboxRules"], "no request more");
}

/// One person as a server writes them: by a directory path with a name, or by an address.
fn person() -> impl Strategy<Value = (String, String)> {
    prop_oneof![
        "[A-Z][a-z]{1,6}".prop_map(|n| {
            let path = format!("/o=Contoso/cn=Recipients/cn={}", n.to_lowercase());
            (
                n.clone(),
                format!("<t:Address><t:Name>{n}</t:Name><t:EmailAddress>{path}</t:EmailAddress><t:RoutingType>EX</t:RoutingType></t:Address>"),
            )
        }),
        "[a-z]{1,8}".prop_map(|u| {
            let a = format!("{u}@example.org");
            (a.clone(), format!("<t:Address><t:EmailAddress>{a}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Address>"))
        }),
    ]
}

proptest! {
    /// A rule of people (some said alike), one of them changed here: the others go back as the
    /// server wrote them, byte for byte and in their places, and the rule reads back as edited.
    #[test]
    fn people_not_changed_go_back_as_they_came(people in prop::collection::vec(person(), 1..6), at in 0usize..6) {
        let at = at % people.len();
        let entries: String = people.iter().map(|(_, e)| e.as_str()).collect();
        let was = element(&people_rule(&entries, ""));
        let rule = server_rule(&was).rule.unwrap_or_else(|| panic!("read"));
        let mut said: Vec<String> = people.iter().map(|(t, _)| t.clone()).collect();
        said[at] = "someone-new@example.com".into();
        let edited = with_senders(&rule, &said.iter().map(String::as_str).collect::<Vec<_>>());
        let xml = rule_written_over(&was, &edited, Some("F-team")).unwrap();
        let new = "<t:Address><t:EmailAddress>someone-new@example.com</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Address>";
        let expected: String = people.iter().enumerate().map(|(i, (_, e))| if i == at { new } else { e.as_str() }).collect();
        prop_assert!(xml.contains(&format!("<t:FromAddresses>{expected}</t:FromAddresses>")), "{}", xml);
        let back = read_back(&xml).first().and_then(|r| r.rule.clone());
        prop_assert_eq!(back.map(|r| r.conditions), Some(edited.conditions.clone()));
    }
}

/// What the fuzz run found: damaged tags (a quote in one) give an element a name with a `>` in
/// it. What wasn't changed in an edit goes back as it was (`xml_of`), and such a name written as
/// it came reads otherwise then (the rule stops no more; its folder is lost), so a rule edited
/// here would be sent as another. Such a rule isn't offered as Quatrelle's own; one that is
/// reads back edited, as the fuzz target checks.
#[test]
fn a_rule_that_reads_otherwise_written_back_is_kept_as_it_is() {
    let damaged = "<t:RuleId Id=\"x\"/><t:IsEnabled>true</t:IsEnabled>\
        <t:Conditions><t:ContainsSubjectStrings><t:String>invoice</t:String></t:ContainsSubjectStrings></t:Conditions>\
        <t:Actions><t:MarkAsRead>true</t:MarkAsRead><t:StopProcessingRules>true<x\"?><s:E</t:Actions>\"/></t:StopProcessingRules></t:Actions>";
    let r = server_rule(&element(damaged));
    assert!(r.rule.is_none(), "a damaged rule isn't offered as Quatrelle's own: {:?}", r.summary);

    // A rule that is offered as Quatrelle's own reads back edited: written over the server's
    // element with one condition changed, the answer reads the change.
    let wrapped = format!(
        "<soap:Envelope><soap:Body><m:ResponseMessages><m:GetInboxRulesResponseMessage>\
         <m:ResponseCode>NoError</m:ResponseCode><m:InboxRules><t:Rule>{damaged}</t:Rule></m:InboxRules>\
         </m:GetInboxRulesResponseMessage></m:ResponseMessages></soap:Body></soap:Envelope>"
    );
    for answer in [wrapped, include_str!("../../../../../../fuzz/seeds/ews/rules-damaged.xml").to_string()] {
        let root = parse(&answer);
        for doc in messages(&root).into_iter().chain([&root]) {
            let Some(list) = doc.find("InboxRules") else { continue };
            for el in list.children("Rule") {
                let Some(mut changed) = server_rule(el).rule else { continue };
                let Some(first) = changed.conditions.iter_mut().find(|c| !matches!(c, Condition::HasAttachment)) else { continue };
                *first = match first {
                    Condition::From(_) => Condition::From("new@fuzz.example".into()),
                    Condition::To(_) => Condition::To("new@fuzz.example".into()),
                    _ => Condition::Subject("new".into()),
                };
                let written = rule_written_over(el, &changed, None).unwrap();
                let back = read_back(&written).into_iter().next().and_then(|r| r.rule);
                assert_eq!(back.map(|b| b.conditions), Some(changed.conditions), "{written}");
            }
        }
    }
}
