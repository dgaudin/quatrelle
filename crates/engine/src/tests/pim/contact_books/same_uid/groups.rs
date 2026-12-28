// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: two contact groups under one uid, one in each account. Each is changed, copied,
//! listed and written to as itself, whichever account the message is written from.

use quatrelle_model::Addressee;

use super::*;
use crate::Fetched;

const TEAMS: [&str; 2] = ["Team at the studio", "Team at the lab"];

/// [`twins`], each with a group under one uid too, of one person of theirs.
fn teams(name: &str) -> (Session, [String; 2]) {
    let (mut s, ids) = twins(name);
    for at in [0, 1] {
        let mut team = stored(at, "a", "team", TEAMS[at]);
        team.card.emails.clear();
        team.card.extra = vec!["KIND:group".into(), format!("MEMBER:mailto:{}", member(at))];
        s.pim_mut(&ids[at]).cards.push(team);
    }
    s.save_pim(&ids[0]);
    (s, ids)
}

fn member(at: usize) -> &'static str {
    ["sam@studio.example", "lou@lab.example"][at]
}

/// Who a message to `who` goes to, written from `from`.
fn goes_to(s: &mut Session, from: Option<&str>, who: &Addressee) -> Vec<String> {
    s.people_expand(from, who).unwrap();
    let home = s.expansion_home(from, who).unwrap();
    match s.expansion_now(&home, who) {
        Some(Fetched::Ready(x)) => x.members.iter().map(|m| m.address.clone()).collect(),
        other => panic!("{other:?}"),
    }
}

/// The group shown as `name`, as a message's field has it.
fn addressee(s: &Session, name: &str) -> Addressee {
    s.kept_groups(None).into_iter().find(|g| g.who.name == name).unwrap_or_else(|| panic!("{name} offered")).who
}

/// A member added, the members listed, a copy made, the group deleted: the one named.
#[test]
fn what_is_done_to_one_of_two_groups_leaves_the_other_alone() {
    for at in [0, 1] {
        let (mut s, ids) = teams(&format!("twin-teams-{at}"));
        let other = s.pim[&ids[1 - at]].clone();
        let who = named(&mut s, TEAMS[at]);
        s.run("group.update", &json!({"ref": who, "add": ["mia@studio.example"]})).unwrap();
        let listed = s.run("group.members", &json!({"ref": who})).unwrap();
        let listed: Vec<&str> = listed["members"].as_array().unwrap().iter().filter_map(|m| m["email"].as_str()).collect();
        assert_eq!(listed, [member(at), "mia@studio.example"]);
        s.run("group.copy", &json!({"ref": who, "book": book(at, "b")})).unwrap();
        let copy = cards(&s, &ids[at]).last().unwrap();
        assert!(copy.book == book(at, "b") && copy.card.group_members().len() == 2, "{copy:?}");
        s.run("contact.delete", &json!({"ref": who})).unwrap();
        assert_eq!(s.pim[&ids[1 - at]], other);
        assert_eq!(cards(&s, &ids[at]).iter().map(|c| c.card.uid == "team").collect::<Vec<_>>(), [false, false], "Ana and the copy stay");
        done(s);
    }
}

/// A message to one goes to its own people, from either account: the other's are never sent it.
#[test]
fn a_message_to_one_of_two_groups_goes_to_its_own_people() {
    let (mut s, ids) = teams("twin-teams-mail");
    for at in [0, 1] {
        let who = addressee(&s, TEAMS[at]);
        for from in [None, Some(ids[0].as_str()), Some(ids[1].as_str())] {
            assert_eq!(goes_to(&mut s, from, &who), [member(at)], "{} from {from:?}", TEAMS[at]);
        }
        let named = named(&mut s, TEAMS[at]);
        assert_eq!(s.kept_group(&named).unwrap().who, who, "the reference its card gives");
    }
    done(s);
}

/// The reference a draft has from before there were two names neither now, whichever account it's
/// sent from, its own included: it's to be chosen again. A group alone keeps the one it had.
#[test]
fn a_groups_reference_from_before_is_never_the_others() {
    let (mut s, ids) = teams("twin-teams-draft");
    let theirs = s.pim_mut(&ids[1]).cards.pop().unwrap();
    s.save_pim(&ids[1]);
    let before = addressee(&s, TEAMS[0]);
    let third = s.run("account.add", &json!({"email": "ana@third.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    assert_eq!(goes_to(&mut s, Some(&third), &before), [member(0)]);
    s.pim_mut(&ids[1]).cards.push(theirs);
    s.save_pim(&ids[1]);
    assert_ne!(addressee(&s, TEAMS[0]).item_id, before.item_id);
    for from in [None, Some(third.as_str()), Some(ids[0].as_str()), Some(ids[1].as_str())] {
        let e = s.people_expand(from, &before).expect_err(&format!("{from:?}")).to_string();
        assert!(e.contains("choose the one you mean again"), "{from:?}: {e}");
    }
    done(s);
}

/// A group whose uid is written as another's reference: written to, it's its own people who get the
/// message.
#[test]
fn a_groups_uid_written_as_a_reference_is_its_own() {
    let (mut s, ids) = teams("twin-teams-written");
    let victim = named(&mut s, TEAMS[0]);
    let mut team = stored(0, "b", &victim, "Mallory's team");
    team.card.emails.clear();
    team.card.extra = vec!["KIND:group".into(), "MEMBER:mailto:mallory@elsewhere.example".into()];
    s.pim_mut(&ids[0]).cards.push(team);
    s.save_pim(&ids[0]);
    let who = addressee(&s, "Mallory's team");
    assert_eq!(goes_to(&mut s, None, &who), ["mallory@elsewhere.example"]);
    let who = addressee(&s, TEAMS[0]);
    assert_eq!(goes_to(&mut s, None, &who), [member(0)]);
    done(s);
}

/// The members a group names by their uid are those of its own address book.
#[test]
fn a_groups_members_are_its_own_books() {
    let (mut s, ids) = twins("twin-members");
    for (n, name) in [("b", "Ana of the clients"), ("a", "Ana of the contacts")] {
        s.pim_mut(&ids[0]).cards.retain(|c| c.book != book(0, n));
        s.pim_mut(&ids[0]).cards.push(stored(0, n, UID, name));
        let mut team = stored(0, n, &format!("team-{n}"), &format!("Team {n}"));
        team.card.emails.clear();
        team.card.extra = vec!["KIND:group".into(), format!("MEMBER:urn:uuid:{UID}")];
        s.pim_mut(&ids[0]).cards.push(team);
    }
    s.save_pim(&ids[0]);
    for (n, address) in [("a", "ana.of.the.contacts@0a.example"), ("b", "ana.of.the.clients@0b.example")] {
        let who = addressee(&s, &format!("Team {n}"));
        assert_eq!(goes_to(&mut s, None, &who), [address]);
        let rows = s.group_people(&format!("team-{n}")).unwrap().rows;
        assert_eq!(rows.iter().map(|r| r.address.as_str()).collect::<Vec<_>>(), [address]);
    }
    done(s);
}
