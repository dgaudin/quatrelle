// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a mail merge. Each person of the list gets a message of their own, filled in with
//! what's known of them; nobody sees anybody else's address, nobody gets it twice, and nobody is
//! left out without it being said.

use quatrelle_model::merge::Why;

use super::*;
use crate::MergeSummary;

mod drafts;
mod going;
mod held;
mod written;

/// A session on an account that sends through a server (`kind`: "imap", "ews"), its contacts
/// Claire Martin (Studio), Bob (no first name of his own) and Dan, who has no address.
fn session(name: &str, kind: &str) -> (Session, String) {
    session_in(temp(name), kind)
}

/// [`session`] in a cache of its own.
fn session_in(store: Store, kind: &str) -> (Session, String) {
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id && kind == "ews") {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    let folder = |path: &str, role| quatrelle_model::Folder { account: id.clone(), path: path.into(), role, selectable: true, ..Default::default() };
    let folders = vec![folder("INBOX", FolderRole::Inbox), folder("Sent", FolderRole::Sent), folder("Drafts", FolderRole::Drafts)];
    s.store.as_ref().unwrap().save_folders(&id, &folders).unwrap();
    s.apply(Event::Folders { account: id.clone(), folders });
    contact(&mut s, "Claire", "Martin", "claire@studio.example");
    contact(&mut s, "", "", "bob@studio.example");
    contact(&mut s, "Dan", "Roy", "");
    s.take_jobs();
    s.notices.clear();
    (s, id)
}

/// A contact made here: its uid.
fn contact(s: &mut Session, given: &str, family: &str, email: &str) -> String {
    let typed = |v: &str| quatrelle_model::vcard::Typed { value: v.into(), kind: String::new() };
    let name = if given.is_empty() { email.split('@').next().unwrap_or_default().to_string() } else { format!("{given} {family}") };
    let card = quatrelle_model::vcard::Card {
        name,
        given: given.into(),
        family: family.into(),
        emails: Some(email).filter(|e| !e.is_empty()).map(typed).into_iter().collect(),
        ..Default::default()
    };
    s.create_card(None, card).unwrap()["uid"].as_str().unwrap().to_string()
}

/// The refusal that begins so.
fn why(begins: &str) -> &'static str {
    crate::MERGE_REFUSALS.iter().find(|w| w.starts_with(begins)).unwrap()
}

/// A message to `to`, begun as a mail merge.
fn merge(s: &mut Session, to: &str, subject: &str, body: &str) {
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": to, "subject": subject, "body": body})).unwrap();
    s.run("compose.merge", &json!({})).unwrap();
}

/// What Send says before anything goes.
fn summary(s: &mut Session) -> MergeSummary {
    let said = s.run("compose.send", &json!({"allowEmptySubject": true})).unwrap();
    serde_json::from_value(said["merge"].clone()).unwrap_or_else(|e| panic!("{e}: {said}"))
}

/// Sent, once its summary was read.
fn send(s: &mut Session) -> Value {
    let accept = summary(s).accept;
    s.run("compose.send", &json!({"allowEmptySubject": true, "merge": accept})).unwrap()
}

/// The messages waiting in the Outbox: who each goes to, and its source.
fn waiting(s: &Session) -> Vec<(Vec<String>, String)> {
    let store = s.store.as_ref().unwrap();
    s.outbox.iter().map(|(a, i)| (i.recipients.clone(), String::from_utf8(store.outbox_raw(a, i.id).unwrap()).unwrap())).collect()
}

fn read(raw: &str) -> quatrelle_mime::Parsed {
    quatrelle_mime::parse(raw.as_bytes()).unwrap()
}

const THREE: &str = "claire@studio.example; bob@studio.example; ana@contoso.example";

/// Three people, three messages: each has their address alone, the others' nowhere in it, and a
/// `Message-ID` of its own. Nothing goes before the summary was read.
#[test]
fn three_people_get_three_messages() {
    let (mut s, id) = session("merge-three", "imap");
    merge(&mut s, THREE, "Hello", "See you soon");
    let said = summary(&mut s);
    assert_eq!((said.count, said.from.as_str()), (3, "zoe <zoe@studio.example>"));
    assert!(waiting(&s).is_empty() && s.take_jobs().is_empty(), "nothing yet");
    assert!(s.run("compose.send", &json!({"merge": "not what was said"})).unwrap()["merge"].is_object());
    assert!(waiting(&s).is_empty());
    let done = send(&mut s);
    assert_eq!(done["messages"], 3);
    assert!(s.compose.is_none(), "the message is done with");
    let all = waiting(&s);
    let addresses: Vec<&str> = THREE.split("; ").collect();
    assert_eq!(all.iter().flat_map(|(to, _)| to.iter().map(String::as_str)).collect::<Vec<_>>(), addresses);
    let mut ids = std::collections::HashSet::new();
    for (n, (to, raw)) in all.iter().enumerate() {
        assert_eq!(to.len(), 1);
        let p = read(raw);
        assert_eq!(p.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), [addresses[n]]);
        assert!(p.cc.is_empty() && p.bcc.is_empty());
        for other in addresses.iter().filter(|a| **a != addresses[n]) {
            assert!(!raw.contains(other), "{other} in the message to {}: {raw}", addresses[n]);
        }
        assert!(ids.insert(p.message_id.clone()) && !p.message_id.is_empty());
    }
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::FlushOutbox { account } if *account == id)), "{jobs:?}");
    assert!(!jobs.iter().any(|j| matches!(j, Job::Send { .. })), "{jobs:?}");
    done_with(s);
}

fn done_with(s: Session) {
    super::done(s);
}

/// What's agreed to is what goes: a list or a text changed since is said again.
#[test]
fn a_change_after_the_summary_is_said_again() {
    let (mut s, _) = session("merge-changed", "imap");
    merge(&mut s, THREE, "Hello «First name»", "Hi");
    let changes: [&dyn Fn(&mut Session); 5] = [
        &|s| drop(s.run("compose.update", &json!({"body": "Hi all"}))),
        &|s| drop(s.run("compose.update", &json!({"to": "claire@studio.example; bob@studio.example"}))),
        &|s| drop(s.run("compose.mergeFallback", &json!({"field": "First name", "text": "you"}))),
        &|s| {
            let uid = s.people("claire")[0].card.uid.clone();
            s.update_card(&uid, |c| c.given = "Clara".into()).unwrap();
        },
        &|s| drop(s.run("compose.update", &json!({"replyTo": "ops@studio.example"}))),
    ];
    for change in changes {
        let accept = summary(&mut s).accept;
        change(&mut s);
        let again = s.run("compose.send", &json!({"merge": accept})).unwrap();
        assert!(again["merge"].is_object(), "{again}");
        assert!(waiting(&s).is_empty());
    }
    done_with(s);
}

/// Copies to everyone, a signature or encryption, a reply: refused, each in its words.
#[test]
fn what_a_mail_merge_cant_be() {
    let (mut s, _) = session("merge-refused", "imap");
    let refused = |s: &mut Session, stop: &'static str| {
        assert_eq!(s.merge_now().unwrap().stop, Some(stop));
        let e = s.run("compose.send", &json!({"allowEmptySubject": true})).unwrap_err();
        assert_eq!(e, CmdError::Params(stop.into()));
        assert!(waiting(s).is_empty() && !s.compose.as_ref().unwrap().sending);
    };
    merge(&mut s, THREE, "Hello", "Hi");
    for field in ["cc", "bcc"] {
        s.run("compose.update", &json!({field: "boss@studio.example"})).unwrap();
        refused(&mut s, why("empty Cc"));
        s.run("compose.update", &json!({field: ""})).unwrap();
    }
    s.compose.as_mut().unwrap().sign = true;
    refused(&mut s, why("a mail merge can't be signed"));
    s.compose.as_mut().unwrap().sign = false;
    s.compose.as_mut().unwrap().encrypt = true;
    refused(&mut s, why("a mail merge can't be signed"));
    s.compose.as_mut().unwrap().encrypt = false;
    s.run("compose.update", &json!({"to": "Dan"})).unwrap();
    refused(&mut s, why("the mail merge has no one"));
    s.run("compose.update", &json!({"to": (0..1001).map(|n| format!("p{n}@studio.example; ")).collect::<String>()})).unwrap();
    refused(&mut s, why("a mail merge writes to 1,000 people at most"));
    s.run("compose.update", &json!({"to": THREE})).unwrap();
    s.run("compose.attach", &json!({"name": "film.bin", "data": vec![1u8; 1 << 20]})).unwrap();
    s.run("compose.update", &json!({"to": (0..300).map(|n| format!("p{n}@studio.example; ")).collect::<String>()})).unwrap();
    refused(&mut s, why("the messages of the mail merge come"));
    s.run("compose.discard", &json!({})).unwrap();
    // A reply: not offered, and not one if it's asked for all the same.
    let id = s.accounts[0].config.id.clone();
    sending::put_in_inbox(
        &mut s,
        &id,
        1,
        b"From: Ana <ana@contoso.example>\r\nTo: zoe@studio.example\r\nSubject: Hello\r\nMessage-ID: <h@x>\r\n\r\nHi\r\n",
    );
    s.run("mail.reply", &json!({})).unwrap();
    assert_eq!(s.run("compose.merge", &json!({})).unwrap_err(), CmdError::Params(why("a reply or a forward").into()));
    s.compose.as_mut().unwrap().merge = Some(Default::default());
    refused(&mut s, why("a reply or a forward"));
    done_with(s);
}

/// An AI agent neither makes nor sends one, asked about or not.
#[test]
fn an_agent_is_refused() {
    let (mut s, _) = session("merge-agent", "imap");
    s.prefs.agents_run = true;
    assert!(s.agent_may_run("compose.send", &json!({})).is_ok(), "an ordinary message is asked about");
    let ids: Vec<&'static str> =
        s.registry().all().iter().map(|c| c.id).filter(|id| id.starts_with("compose.merge") || *id == "outbox.stopMerge").collect();
    assert!(ids.len() >= 9, "{ids:?}");
    for id in ids {
        assert!(s.agent_may_run(id, &json!({})).is_err_and(|e| e.contains("whole list")), "{id}");
    }
    merge(&mut s, THREE, "Hello", "Hi");
    let accept = summary(&mut s).accept;
    for params in [json!({}), json!({"merge": accept})] {
        assert!(s.agent_may_run("compose.send", &params).is_err_and(|e| e.contains("whole list")));
    }
    done_with(s);
}

/// Who's left out and why, who's there twice, what's empty: all of it in the summary.
#[test]
fn the_summary_says_who_is_left_out_and_what_is_empty() {
    let (mut s, _) = session("merge-summary", "imap");
    let uids: Vec<String> = s.people("").iter().map(|p| p.card.uid.clone()).collect();
    let answer = s.run("compose.merge", &json!({"contacts": uids})).unwrap();
    assert_eq!(answer["people"], 2);
    s.run("compose.update", &json!({"subject": "Hello", "body": "«First name», «Case» « quoted »"})).unwrap();
    let to = s.compose.as_ref().unwrap().to.clone();
    s.run("compose.update", &json!({"to": format!("{to}; claire@studio.example")})).unwrap();
    let said = summary(&mut s);
    assert_eq!(said.count, 2, "Claire is written to once");
    assert_eq!((said.twice.clone(), said.each_time), (vec!["claire@studio.example".to_string()], false));
    assert_eq!(said.left_out.iter().map(|l| (l.who.as_str(), l.why)).collect::<Vec<_>>(), [("Dan Roy", Why::NoAddress)]);
    assert_eq!(said.empty.iter().map(|u| (u.name.as_str(), u.missing)).collect::<Vec<_>>(), [("First name", 1)]);
    assert_eq!(said.strays, ["Case"]);
    assert!(said.bytes > 0);
    done_with(s);
}

/// The checks of any message, over the whole list: an address that imitates a known one, a file
/// said and not there. Not that they'd see each other: nobody does.
#[test]
fn the_checks_are_made_over_the_whole_list() {
    let (mut s, _) = session("merge-checks", "imap");
    let many: String = (0..12).map(|n| format!("p{n}@d{n}.example; ")).collect();
    merge(&mut s, &format!("{many}ana@studi0.example"), "Hello", "Please find attached the plan");
    let checks = summary(&mut s).checks;
    assert!(checks.iter().any(|c| matches!(c, crate::SendCheck::Lookalike { address, .. } if address == "ana@studi0.example")), "{checks:?}");
    assert!(checks.contains(&crate::SendCheck::MissingAttachment), "{checks:?}");
    assert!(!checks.iter().any(|c| matches!(c, crate::SendCheck::Exposed { .. })), "{checks:?}");
    done_with(s);
}

/// The same for all: its files, its importance, its receipts, its confidentiality.
#[test]
fn the_files_and_the_options_go_with_each() {
    let (mut s, _) = session("merge-options", "imap");
    merge(&mut s, THREE, "Hello", "Hi");
    s.run("compose.attach", &json!({"name": "plan.txt", "data": b"the plan".to_vec()})).unwrap();
    s.run(
        "compose.update",
        &json!({"importance": "high", "readReceipt": true, "sensitivity": "confidential", "deliveryReceipt": true, "sentCopy": "none"}),
    )
    .unwrap();
    send(&mut s);
    for (_, raw) in waiting(&s) {
        let p = read(&raw);
        assert_eq!(p.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["plan.txt"]);
        assert_eq!(p.sensitivity, quatrelle_model::Sensitivity::Confidential);
        assert_eq!(quatrelle_mime::sending_options(raw.as_bytes()).0, 1);
        assert!(quatrelle_mime::sending_options(raw.as_bytes()).1);
        assert!(!raw.contains("X-Quatrelle"), "{raw}");
    }
    assert!(s.outbox.iter().all(|(_, i)| i.options.delivery_receipt && i.options.copy == quatrelle_model::SentCopy::None));
    done_with(s);
}

/// The people of a contact group are written to each on their own; contacts chosen past the most
/// are refused whole.
#[test]
fn a_group_is_its_people() {
    let (mut s, _) = session("merge-group", "imap");
    let made = s.run("group.create", &json!({"name": "Team", "members": ["claire@studio.example", "eve@studio.example"]})).unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let claire = s.people("claire")[0].card.uid.clone();
    assert_eq!(s.run("compose.merge", &json!({"contacts": [uid, claire]})).unwrap()["people"], 2, "Claire once");
    assert_eq!(summary(&mut s).count, 2);
    s.run("compose.discard", &json!({})).unwrap();
    let e = s.run("compose.merge", &json!({"contacts": []})).unwrap_err();
    assert!(matches!(e, CmdError::Failed(_)), "{e}");
    done_with(s);
}

/// A contact deleted between the picking and the click: the others are written to, and that's said.
#[test]
fn a_contact_gone_meanwhile_is_said() {
    let (mut s, _) = session("merge-contact-gone", "imap");
    let claire = s.people("claire")[0].card.uid.clone();
    s.run("compose.merge", &json!({"contacts": [claire, "gone-1", "gone-2"]})).unwrap();
    assert_eq!(s.merge_now().unwrap().list.people.len(), 1);
    let said: Vec<String> = s.notices.iter().map(|n| n.text.clone()).collect();
    assert_eq!(said, ["2 of the contacts picked aren't there any more: nobody writes to them"]);
    done_with(s);
}

/// Two contacts with one address, the user's own and a colleague's in a shared book: the message
/// says what the one picked says, whichever comes first by name. Picked by its reference among two
/// of one uid, it's that one; by the uid they share, which is meant isn't known.
#[test]
fn the_contact_picked_is_the_one_the_message_speaks_of() {
    use quatrelle_model::pim::StoredCard;
    let (mut s, _) = session("merge-picked", "imap");
    let shared = |name: &str, given: &str| quatrelle_model::vcard::Card {
        uid: "zoe-1".into(),
        name: name.into(),
        given: given.into(),
        emails: vec![quatrelle_model::vcard::Typed { value: "zoe@studio.example".into(), kind: String::new() }],
        ..Default::default()
    };
    let account = s.people("claire")[0].account.clone();
    for (book, name, given) in [("shared-book:ana@studio.example", "Alien Park", "Alien"), ("https://dav.example.org/card/own/", "Zoe Park", "Zoe")] {
        s.pim_mut(&account).cards.push(StoredCard { book: book.into(), href: format!("{book}z"), card: shared(name, given), ..Default::default() });
    }
    s.pim_revision += 1;
    for (name, given) in [("Zoe Park", "Zoe"), ("Alien Park", "Alien")] {
        let who = s.people("zoe@studio.example").into_iter().find(|p| p.card.name == name).unwrap().who;
        assert_eq!(s.run("compose.merge", &json!({"refs": [who]})).unwrap()["people"], 1);
        s.run("compose.update", &json!({"subject": "Hello", "body": "Hello "})).unwrap();
        s.run("compose.mergeField", &json!({"field": "First name"})).unwrap();
        let shown = s.run("compose.mergePreview", &json!({"person": 0})).unwrap();
        assert!(shown["to"].as_str().unwrap().contains(name) && shown["body"].as_str().unwrap().contains(&format!("Hello {given}")), "{shown}");
        s.run("compose.discard", &json!({})).unwrap();
    }
    assert!(s.run("compose.merge", &json!({"contacts": ["zoe-1"]})).is_err());
    assert!(s.run("compose.merge", &json!({"refs": ["zoe-1"]})).is_err(), "a uid isn't a reference");
    done_with(s);
}
