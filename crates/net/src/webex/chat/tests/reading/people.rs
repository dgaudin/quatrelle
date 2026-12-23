// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The names: the members', the directory's, and never those a message gives.

use quatrelle_model::pim::teams::{Person, Sender};

use super::*;

fn found(told: &[Event]) -> Vec<(u64, Vec<Person>, bool)> {
    told.iter().filter_map(|e| if let Event::People { ask, people, failed } = e { Some((*ask, people.clone(), *failed)) } else { None }).collect()
}

fn names(told: &[Event]) -> Vec<String> {
    let all = told.iter().filter_map(|e| match e {
        Event::Messages { messages, .. } | Event::Changed { messages, .. } => Some(messages.clone()),
        _ => None,
    });
    all.flatten().filter_map(|m| if let Sender::User { name, .. } = m.sender { Some(name) } else { None }).collect()
}

/// By a name's beginning, or a whole address; never the user, and a guest said to be one.
#[test]
fn someone_is_found_by_name_or_address() {
    let mut h = harness(account(1));
    h.read_first();
    for (ask, query, who) in [(1, " bru ", "bruno"), (2, "karim@fabrikam.example", "karim")] {
        h.job(Job::People { ask, query: query.into() });
        h.settle();
        let all = found(&h.told());
        assert_eq!((all.len(), all[0].0, all[0].1.len(), all[0].2), (1, ask, 1, false), "{query}");
        assert_eq!((all[0].1[0].id.clone(), all[0].1[0].guest), (id("PEOPLE", who), who == "karim"));
    }
    h.job(Job::People { ask: 3, query: "ana".into() });
    h.settle();
    h.job(Job::People { ask: 4, query: " ".into() });
    assert_eq!(found(&h.told()), [(3, vec![], false), (4, vec![], false)]);
    // Another before the first was asked: the first is let go.
    h.job(Job::People { ask: 5, query: "bru".into() });
    h.job(Job::People { ask: 6, query: "bruno lem".into() });
    h.settle();
    let all = found(&h.told());
    assert_eq!(all.iter().map(|(ask, p, failed)| (*ask, p.len(), *failed)).collect::<Vec<_>>(), [(5, 0, true), (6, 1, false)]);
    // Hostile typing stays one value of the address.
    h.job(Job::People { ask: 7, query: "x&email=y#/../me".into() });
    h.settle();
    assert!(h.asked().last().unwrap().contains("displayName=x%26email%3Dy%23%2F..%2Fme&max="), "{:?}", h.asked().last());
    h.w.hear(Msg::Offline(true));
    h.told();
    h.job(Job::People { ask: 8, query: "bru".into() });
    assert_eq!(found(&h.told()), [(8, vec![], true)]);
}

/// Until the members are read, an address says who wrote; then the name they have there.
#[test]
fn a_name_is_said_once_the_members_are_read() {
    let mut h = harness(account(40));
    h.read_first();
    h.fake(|c| c.instead = vec![("GET /v1/memberships", 500, json!({}))]);
    h.open("s35", true);
    h.settle();
    let told = names(&h.told());
    assert_eq!(told, ["karim@studio.example", "Ana Exemple", "bruno@studio.example"]);
    h.fake(|c| c.instead.clear());
    h.during(60);
    let told = names(&h.told());
    assert_eq!(told[told.len() - 3..], ["Karim Exemple", "Ana Exemple", "Bruno Lemaire"]);
}

/// Someone new writes: the members are read again, once. Someone who left: the directory says their name,
/// once, for all of them together.
#[test]
fn a_stranger_is_a_new_member_or_someone_who_left() {
    let mut h = harness(account(3));
    let zoe = person("zoe", "Zoe Exemple", "studio");
    h.fake(|c| {
        c.people.extend([zoe.clone(), person("left", "Lea Partie", "studio"), person("gone", "Guy Parti", "studio")]);
        c.spaces[1].messages.insert(0, message("bye", "left", T0 + 5, "Bye"));
        c.spaces[1].messages.insert(0, message("bye2", "gone", T0 + 6, "Bye"));
    });
    h.read_first();
    h.during(20);
    let asks = |h: &Harness, what: &str| h.asked().iter().filter(|c| c.contains(what)).count();
    assert_eq!(asks(&h, "/people?id="), 1);
    h.open("s1", true);
    h.settle();
    let told = names(&h.told());
    assert!(told.contains(&"Lea Partie".to_string()) && told.contains(&"Guy Parti".to_string()), "{told:?}");
    let before = asks(&h, "/memberships?");
    h.fake(|c| c.spaces[1].members.push(member(&zoe)));
    h.write("s1", "hi", "zoe", 0, true);
    h.write("s1", "nobody", "nobody", 0, true);
    h.during(60);
    assert_eq!(names(&h.told()).iter().filter(|n| *n == "Zoe Exemple").count(), 1);
    h.write("s1", "again", "nobody", 0, true);
    h.during(300);
    assert_eq!((asks(&h, "/memberships?") - before, asks(&h, "/people?id=")), (1, 2), "nobody knows that one: asked once");
    // An hour later, opened.
    h.clock.advance(Duration::from_secs(3_600));
    h.open("s1", true);
    h.during(30);
    assert_eq!(asks(&h, "/memberships?") - before, 2);
}

/// Hostile: a mention says a colleague's name in its tag, or mentions someone Webex doesn't say it does.
#[test]
fn a_mention_says_the_members_name() {
    use quatrelle_model::pim::teams::{Block, ChatText, Mention, Run};
    let mut h = harness(account(1));
    h.read_first();
    let members = h.w.copy.members(&space_id("s0"));
    let run = |text: &str, mention: Option<u32>| Run { text: text.into(), mention, ..Run::default() };
    let of = |n: u32, who: &str| Mention { id: n, text: "Ana Exemple".into(), user_id: Some(id("PEOPLE", who)) };
    let m = ChatMessage {
        body: ChatText {
            blocks: vec![Block {
                runs: vec![run("@Ana ", Some(0)), run("Exemple", Some(0)), run(" and ", None), run("Ana", Some(1))],
                ..Block::default()
            }],
        },
        mentions: vec![of(0, "karim"), of(1, "nobody")],
        ..ChatMessage::default()
    };
    let shown = crate::webex::chat::sync::dressed(&h.w, &members, m);
    assert_eq!(shown.body.plain(), "@Karim Exemple and …");
    assert_eq!(shown.mentions[0].text, "Karim Exemple");
}

/// What mentions the user says so when it is announced.
#[test]
fn a_mention_of_mine_is_announced_as_one() {
    let mut h = harness(account(3));
    h.read_first();
    for (m, field, value) in [
        ("one", "mentionedPeople", json!([me().id])),
        ("two", "mentionedGroups", json!(["all"])),
        ("three", "mentionedPeople", json!([id("PEOPLE", "bruno")])),
    ] {
        h.write("s1", m, "karim", 0, true);
        h.fake(|c| c.spaces[1].messages[0][field] = value);
        h.during(20);
    }
    assert_eq!(news(&h.told()).iter().map(|n| n.mentions_me).collect::<Vec<_>>(), [true, true, false]);
}
