// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: the people met in the copy's conversations, how many are kept, and what finds them. The rest is
//! tried with the worker (`teams/tests/people/outside.rs`).

use quatrelle_model::pim::teams::ChatKind;

use super::*;

const ME: &str = "00000000-0000-4000-8000-0000000000e1";
const OURS: &str = "00000000-0000-4000-8000-00000000c0c0";
const THEIRS: &str = "00000000-0000-4000-8000-00000000fafa";

fn id(i: usize) -> String {
    format!("00000000-0000-4000-9000-{i:012x}")
}

fn member(id: &str, name: &str, address: &str, tenant: Option<&str>) -> Member {
    Member {
        user_id: id.into(),
        name: name.into(),
        address: address.into(),
        kind: "aadUserConversationMember".into(),
        tenant_id: tenant.map(Into::into),
        roles: vec!["owner".into()],
    }
}

fn chat(at: i64, members: Vec<Member>) -> Chat {
    Chat {
        id: format!("19:{at}@thread.v2"),
        kind: ChatKind::Group,
        topic: None,
        members,
        last_read: None,
        hidden: false,
        left: false,
        unreadable: None,
        preview: None,
        last_activity: Some(at),
        updated: None,
        web_url: None,
        tenant_id: None,
        join_url: None,
    }
}

fn met_in(chats: &[Chat]) -> Met {
    let mut met = Met::default();
    chats.iter().for_each(|c| note(&mut met.people, c, ME, OURS));
    met
}

fn names(met: &Met, query: &str) -> Vec<String> {
    met.found(query).into_iter().map(|p| p.name).collect()
}

/// Only whom Graph proves to be of another organisation: the others are the directory's, or nobody's.
#[test]
fn only_people_of_other_organisations_are_kept() {
    let vera = member(&id(1), "Vera Marzipan", "vera@client.example", Some(THEIRS));
    let members = vec![
        member(ME, "Quixote Morgan", "quixote@contoso.example", Some(THEIRS)),
        member(&id(2), "Zoe Exemple", "zoe@contoso.example", Some(OURS)),
        member(&id(3), "Nobody Said", "nobody@client.example", None),
        member(&id(4), "No Address", "", Some(THEIRS)),
        member("x')/me", "No Id", "no.id@client.example", Some(THEIRS)),
        Member { roles: vec!["guest".into()], ..member(&id(5), "Their Guest", "guest@client.example", Some(THEIRS)) },
        Member { kind: "microsoftAccountUserConversationMember".into(), ..member(&id(6), "Personal", "p@client.example", Some(THEIRS)) },
        vera.clone(),
    ];
    let met = met_in(&[chat(1, members.clone())]);
    assert_eq!(met.people.values().map(|e| e.person.name.as_str()).collect::<Vec<_>>(), ["Vera Marzipan"]);
    // The user's own organisation not known: nobody is said to be of another.
    let mut none = HashMap::new();
    note(&mut none, &chat(1, members), ME, "");
    assert!(none.is_empty());
    // As their most recent conversation has them, whatever the order they are read in.
    let renamed = Member { name: "Vera Praline".into(), user_id: vera.user_id.to_uppercase(), ..vera.clone() };
    for chats in [[chat(1, vec![vera.clone()]), chat(2, vec![renamed.clone()])], [chat(2, vec![renamed]), chat(1, vec![vera])]] {
        assert_eq!(names(&met_in(&chats), "vera"), ["Vera Praline"]);
    }
}

#[test]
fn the_most_recent_five_thousand_are_kept() {
    let crowd = |at: i64, from: usize, n: usize| {
        chat(at, (from..from + n).map(|i| member(&id(i), &format!("Person {i}"), &format!("p{i}@client.example"), Some(THEIRS))).collect())
    };
    let met = met_in(&[crowd(1, 0, 4_000), crowd(3, 10_000, 3_000), crowd(2, 20_000, 1_500)]);
    assert_eq!(met.people.len(), MET_MAX);
    let kept = |at: i64| met.people.values().filter(|e| e.at == at).count();
    assert_eq!((kept(3), kept(2), kept(1)), (3_000, 1_500, 500), "the least recent go");
    assert_eq!(met.found("person").len(), PEOPLE_FOUND);
}

#[test]
fn people_met_are_found_by_name_or_address() {
    let met = met_in(&[
        chat(1, vec![member(&id(1), "Véra O'Neil", "vera.oneil+work@fabrikam.example", Some(THEIRS))]),
        chat(2, vec![member(&id(2), "Otto Quill", "otto@quillworks.example", Some(THEIRS))]),
    ]);
    for q in
        ["vera", "VÉR", "o'neil ver", "oneil", "vera.o", "vera.oneil+work@fab", "fabrikam", "fabrikam.example", "VERA.ONEIL+WORK@FABRIKAM.EXAMPLE"]
    {
        assert_eq!(names(&met, q), ["Véra O'Neil"], "{q}");
    }
    assert_eq!(names(&met, "example"), ["Otto Quill", "Véra O'Neil"], "the most recent first");
    for q in ["", "  ", "era", "vera quill", "otto@fabrikam", "vera@fabrikam.example", "@", "\"", "zoe"] {
        assert_eq!(names(&met, q), Vec::<String>::new(), "{q}");
    }
}
