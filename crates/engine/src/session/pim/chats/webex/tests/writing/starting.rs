// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: the directory searched, and a new conversation.

use quatrelle_model::pim::teams::NotCreated;
use quatrelle_model::pim::webex::DirectTo;

use super::*;
use crate::{WEBEX_NEEDS_NETWORK, WebexFound, WebexStarting};

fn bruno() -> Person {
    Person { id: BRUNO.into(), name: "Bruno Exemple".into(), address: "bruno@studio.example".into(), guest: false, ..Default::default() }
}

fn ask_of(s: &mut Session) -> u64 {
    match &asked(s)[..] {
        [Asked::People { ask, .. }] => *ask,
        other => panic!("{other:?}"),
    }
}

fn start(s: &mut Session, to: Value) -> Result<Value, CmdError> {
    let mut params = to;
    params["text"] = json!("Bonjour");
    run(s, "webex.startWith", params)
}

/// The same search isn't asked twice; an answer to one before is let go; emptied, nothing is found.
#[test]
fn the_last_search_is_the_one_answered() {
    let mut s = writing("webex-write-people");
    run(&mut s, "webex.people", json!({"query": "br"})).unwrap();
    let first = ask_of(&mut s);
    assert_eq!(run(&mut s, "webex.people", json!({"query": "br"})).unwrap(), json!({"ask": first}));
    assert_eq!(asked(&mut s), []);
    run(&mut s, "webex.people", json!({"query": "bru"})).unwrap();
    let ask = ask_of(&mut s);
    says(&mut s, Said::People { ask: first, people: vec![bruno()], failed: false });
    assert!(s.webex_chats.found.as_ref().unwrap().waiting);
    let myself = Person { id: me().id, ..bruno() };
    says(&mut s, Said::People { ask, people: vec![myself, Person { id: "a/b".into(), ..bruno() }, bruno()], failed: false });
    assert_eq!(s.webex_chats.found, Some(WebexFound { ask, query: "bru".into(), people: vec![bruno()], failed: false, waiting: false }));
    assert_eq!(run(&mut s, "webex.people", json!({"query": ""})).unwrap(), json!({"ask": 0}));
    assert_eq!((asked(&mut s), s.webex_chats.found.clone()), (vec![], None));
    done(s);
}

/// An agent's search never shows in the window's box, nor takes the place of the user's.
#[test]
fn an_agents_search_is_apart() {
    let mut s = writing("webex-write-people-agent");
    let search = |s: &mut Session, q: &str| s.run_for_agent("webex.people", &json!({"query": q}));
    search(&mut s, "br").unwrap();
    let ask = ask_of(&mut s);
    assert_eq!(s.webex_chats.found, None);
    assert!(search(&mut s, "kar").is_err(), "one at a time");
    says(&mut s, Said::People { ask, people: vec![bruno()], failed: false });
    assert_eq!(s.webex_chats.found, None);
    run(&mut s, "webex.people", json!({"query": "ka"})).unwrap();
    assert!(search(&mut s, "kar").is_err(), "the user's is waited for");
    asked(&mut s);
    // Whom it found can be written to.
    start(&mut s, json!({"person": BRUNO})).unwrap();
    assert!(matches!(&asked(&mut s)[..], [Asked::StartDirect { to: DirectTo::Person(id), .. }] if id == BRUNO));
    done(s);
}

/// The conversation with someone is there: it is opened and written to, not made again.
#[test]
fn a_conversation_there_already_is_opened() {
    for (n, to) in [json!({"person": karim().id}), json!({"address": "Karim@Fabrikam.example"})].into_iter().enumerate() {
        let mut s = writing(&format!("webex-write-start-there-{n}"));
        s.webex_chats.status = Status::Offline;
        let said = start(&mut s, to.clone()).unwrap();
        assert_eq!((said["chat"].as_str(), s.webex_chats.open.as_deref()), (Some(DIRECT), Some(DIRECT)), "{to}");
        let jobs = asked(&mut s);
        assert!(
            matches!(&jobs[..], [Asked::Send { chat, local, .. }, Asked::Open { .. }] if chat == DIRECT && Some(local.as_str()) == said["local"].as_str())
        );
        assert_eq!((states(&s), s.webex_chats.starting.clone()), (vec![OutState::Waiting], None));
        done(s);
    }
}

/// Made with its first message, one at a time, and shown once it is there.
#[test]
fn a_new_one_is_made_with_its_first_message() {
    let mut s = writing("webex-write-start-new");
    let said = start(&mut s, json!({"address": "bruno@studio.example"})).unwrap();
    let local = said["creating"].as_str().unwrap().to_string();
    let jobs = asked(&mut s);
    assert!(
        matches!(&jobs[..], [Asked::StartDirect { local: l, to: DirectTo::Address(a), text }] if *l == local && a == "bruno@studio.example" && text.body.plain() == "Bonjour")
    );
    assert!(matches!(start(&mut s, json!({"address": "bruno@studio.example"})), Err(CmdError::Disabled(_))), "one at a time");
    says(&mut s, Said::Started { local: local.clone(), result: Err(NotCreated::Unconfirmed) });
    assert_eq!(s.webex_chats.starting, Some(WebexStarting::Failed { why: NotCreated::Unconfirmed }));
    asked(&mut s);
    let said = start(&mut s, json!({"address": "bruno@studio.example"})).unwrap();
    says(&mut s, Said::Started { local, result: Ok("Uk9PTTk".into()) });
    assert_eq!(s.take_webex_started(), None, "the one before");
    says(&mut s, Said::Started { local: said["creating"].as_str().unwrap().into(), result: Ok("Uk9PTTk".into()) });
    assert_eq!((s.take_webex_started().as_deref(), s.take_webex_started(), s.webex_chats.starting.clone()), (Some("Uk9PTTk"), None, None));
    done(s);
}

/// Someone nobody gave, oneself, what isn't an address, and offline: nothing is asked.
#[test]
fn who_cant_be_written_to_is_refused() {
    let mut s = writing("webex-write-start-refused");
    let wrong = [
        json!({"person": BRUNO}),
        json!({"person": me().id}),
        json!({"address": "ANA@studio.example"}),
        json!({"address": "bruno@studio.example&sip=x@evil.example"}),
        json!({"address": "bruno @studio.example"}),
        json!({"address": "bruno@studio.example\nx"}),
        json!({"address": "bruno"}),
    ];
    for to in wrong {
        assert!(matches!(start(&mut s, to.clone()), Err(CmdError::Params(_))), "{to}");
    }
    let mentions = json!({"address": "bruno@studio.example", "text": "Bruno", "mentions": [[0, 5, BRUNO]]});
    assert!(matches!(run(&mut s, "webex.startWith", mentions), Err(CmdError::Params(_))));
    s.webex_chats.status = Status::Offline;
    assert_eq!(start(&mut s, json!({"address": "bruno@studio.example"})), disabled(WEBEX_NEEDS_NETWORK));
    assert_eq!((asked(&mut s), s.webex_chats.starting.clone()), (vec![], None));
    done(s);
}
