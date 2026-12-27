// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mailbox's delegates: what a change to them is, what the server didn't keep of it, and the
//! same change made again on a list someone else changed meanwhile.

use super::*;
use DelegateFolder::*;
use MeetingDelivery::*;

fn at(address: &str, calendar: DelegateLevel, copies: bool) -> Delegate {
    Delegate { address: address.into(), levels: DelegateLevels { calendar, ..Default::default() }, copies, ..Default::default() }
}

fn list(people: Vec<Delegate>, delivery: Option<MeetingDelivery>) -> Delegates {
    Delegates { people, delivery, ..Default::default() }
}

const ANNE: &str = "anne@contoso.example";
const BO: &str = "bo@contoso.example";
const CY: &str = "cy@contoso.example";

#[test]
fn a_new_delegate_has_outlooks_defaults() {
    let d = Delegate::new(ANNE);
    assert_eq!((d.levels.calendar, d.levels.tasks), (DelegateLevel::Editor, DelegateLevel::Editor));
    assert!([Inbox, Contacts, Notes, Journal].into_iter().all(|f| d.levels.get(f) == DelegateLevel::None));
    assert!(d.copies && !d.private);
}

#[test]
fn levels_read_as_exchange_writes_them_and_an_unknown_one_is_never_given() {
    for l in DelegateLevel::ALL {
        assert_eq!(DelegateLevel::from_ews(l.ews()), l);
    }
    for odd in ["Owner", "", "editor", "PublishingEditor"] {
        assert_eq!(DelegateLevel::from_ews(odd), DelegateLevel::Custom, "{odd:?}: more than Quatrelle names, kept as it is");
    }
    assert!(!DelegateLevel::GIVEN.contains(&DelegateLevel::Custom));
    for d in MeetingDelivery::ALL {
        assert_eq!(MeetingDelivery::from_ews(d.ews()), Some(d));
    }
    assert_eq!(MeetingDelivery::from_ews("Everyone"), None);
}

#[test]
fn a_delegate_is_known_by_their_address_whatever_its_case_then_by_their_sid() {
    assert_eq!(at("Anne@Contoso.example", DelegateLevel::None, false).key(), at(ANNE, DelegateLevel::Editor, true).key());
    let gone = Delegate { sid: "S-1-5-21-7".into(), name: "Old".into(), ..Default::default() };
    assert!(gone.nameable() && gone.key().starts_with("sid:"));
    let nobody = Delegate { name: "Old".into(), ..Default::default() };
    assert!(!nobody.nameable());
}

#[test]
fn a_change_is_said_person_by_person_and_an_untouched_one_isnt() {
    let read = list(vec![at(ANNE, DelegateLevel::Editor, true), at(BO, DelegateLevel::Reviewer, false)], Some(DelegatesAndInform));
    assert!(delegate_changes(&read, &read).is_empty());
    let mut anne = at("ANNE@contoso.example", DelegateLevel::Author, false);
    anne.private = true;
    let wanted = list(vec![anne.clone(), Delegate::new(CY)], Some(DelegatesAndMe));
    let changes = delegate_changes(&read, &wanted);
    assert_eq!(
        changes,
        [
            DelegateChange::Changed { who: anne, was: read.people[0].clone() },
            DelegateChange::Added { who: Delegate::new(CY) },
            DelegateChange::Removed { who: read.people[1].clone() },
            DelegateChange::Delivery { from: Some(DelegatesAndInform), to: DelegatesAndMe },
        ]
    );
    // A server that doesn't say where requests go isn't told, unless something is asked.
    assert!(delegate_changes(&list(vec![], None), &list(vec![], None)).is_empty());
}

#[test]
fn the_first_to_receive_copies_brings_outlooks_choice_and_nobody_leaves_it_alone() {
    // Nothing said, or nothing forwarded: Outlook's default as someone starts receiving copies.
    for said in [None, Some(NoForward)] {
        let read = list(vec![], said);
        let mut wanted = list(vec![Delegate::new(ANNE)], said);
        wanted.settle(&read);
        assert_eq!(wanted.delivery, Some(DelegatesAndInform));
    }
    // One already chosen stays.
    let read = list(vec![], Some(DelegatesAndMe));
    let mut wanted = list(vec![Delegate::new(ANNE)], Some(DelegatesAndMe));
    wanted.settle(&read);
    assert_eq!(wanted.delivery, Some(DelegatesAndMe));
    // Copies already sent, by a server that doesn't say where: left as it is.
    let read = list(vec![Delegate::new(ANNE)], None);
    let mut wanted = read.clone();
    wanted.people[0].private = true;
    wanted.settle(&read);
    assert_eq!(wanted.delivery, None);
    // Nobody receives any: the choice changes nothing, so it isn't written.
    let read = list(vec![Delegate::new(ANNE)], Some(DelegatesOnly));
    let mut wanted = list(vec![], Some(DelegatesAndMe));
    wanted.settle(&read);
    assert_eq!(wanted.delivery, Some(DelegatesOnly));
}

#[test]
fn copies_go_to_an_editor_of_the_calendar_only() {
    let mut d = Delegate::new(ANNE);
    d.set_level(Tasks, DelegateLevel::None);
    assert!(d.copies, "the tasks have nothing to do with it");
    d.set_level(Calendar, DelegateLevel::Author);
    assert!(!d.copies, "no longer an editor of the calendar");
    d.set_level(Calendar, DelegateLevel::Editor);
    assert!(!d.copies, "asked for again, never given back by itself");
}

#[test]
fn a_list_that_cant_be_told_apart_or_isnt_whole_cant_be_changed() {
    let ok = list(vec![at(ANNE, DelegateLevel::Editor, true)], None);
    assert_eq!(ok.unwritable(), None);
    assert!(Delegates { cut: true, ..ok.clone() }.unwritable().is_some());
    let twice = list(vec![at(ANNE, DelegateLevel::Editor, true), at("Anne@contoso.example", DelegateLevel::None, false)], None);
    assert!(twice.unwritable().is_some());
    // Those nobody can name leave the others to be changed, and are never changed nor taken off
    // themselves, however alike they are.
    let old = |copies| Delegate { copies, ..Default::default() };
    let nobody = list(vec![at(ANNE, DelegateLevel::Editor, true), old(false), old(true)], None);
    assert_eq!(nobody.unwritable(), None);
    assert!(delegate_changes(&nobody, &nobody).is_empty() && delegate_gaps(&nobody, &nobody, &nobody).is_empty());
    let anne = delegate_changes(&nobody, &list(vec![], None));
    assert!(matches!(anne.as_slice(), [DelegateChange::Removed { who }] if who.address == ANNE), "{anne:?}");
}

#[test]
fn the_same_list_is_the_same_rights_in_any_order() {
    let a = list(vec![at(ANNE, DelegateLevel::Editor, true), at(BO, DelegateLevel::Reviewer, false)], Some(DelegatesOnly));
    let mut b = list(vec![a.people[1].clone(), a.people[0].clone()], a.delivery);
    b.people[1].name = "Anne Lee".into();
    assert!(a.same_as(&b), "a name isn't a right");
    for other in [
        list(a.people.clone(), Some(DelegatesAndMe)),
        list(vec![a.people[0].clone()], a.delivery),
        list(vec![at(ANNE, DelegateLevel::Editor, false), a.people[1].clone()], a.delivery),
        Delegates { unread: 1, ..a.clone() },
        Delegates { cut: true, ..a.clone() },
    ] {
        assert!(!a.same_as(&other), "{other:?}");
    }
}

#[test]
fn what_the_server_didnt_keep_is_said() {
    let before = list(vec![at(BO, DelegateLevel::Reviewer, false)], None);
    let mut anne = Delegate::new(ANNE);
    anne.private = true;
    let asked = list(vec![anne.clone(), at(CY, DelegateLevel::Editor, false)], Some(DelegatesAndInform));
    // Anne without her copies nor what's private, and less on the calendar; Cy not listed; Bo
    // still there; someone nobody asked for; where the requests go not said.
    let mut got_anne = anne.clone();
    (got_anne.copies, got_anne.private, got_anne.levels.calendar) = (false, false, DelegateLevel::Author);
    let got = list(vec![got_anne, before.people[0].clone(), at("eve@contoso.example", DelegateLevel::Editor, false)], None);
    let gaps = delegate_gaps(&asked, &before, &got);
    assert_eq!(
        gaps,
        [
            DelegateGap::Level { who: anne.clone(), folder: Calendar, asked: DelegateLevel::Editor, got: DelegateLevel::Author },
            DelegateGap::Copies { who: anne.clone(), asked: true },
            DelegateGap::Private { who: anne, asked: true },
            DelegateGap::Missing { who: asked.people[1].clone() },
            DelegateGap::Kept { who: before.people[0].clone() },
            DelegateGap::Extra { who: got.people[2].clone() },
            DelegateGap::Delivery { asked: DelegatesAndInform, got: None },
        ]
    );
    assert!(delegate_gaps(&asked, &before, &Delegates { people: asked.people.clone(), delivery: asked.delivery, ..Default::default() }).is_empty());
    // Where they go matters to nobody once nobody receives any.
    assert!(delegate_gaps(&list(vec![], Some(DelegatesOnly)), &before, &list(vec![], None)).is_empty());
}

#[test]
fn a_change_is_made_again_on_a_list_changed_meanwhile() {
    let old = list(vec![at(ANNE, DelegateLevel::Editor, true), at(BO, DelegateLevel::Reviewer, false)], Some(DelegatesOnly));
    // Here: Anne sees what's private, Bo is taken off, Cy is added, the requests go to me too.
    let mut wanted = list(vec![old.people[0].clone(), Delegate::new(CY)], Some(DelegatesAndMe));
    wanted.people[0].private = true;
    // There, meanwhile: Anne given the Inbox, Bo the calendar, Eve added.
    let mut now = old.clone();
    now.people[0].levels.inbox = DelegateLevel::Reviewer;
    now.people[1].levels.calendar = DelegateLevel::Editor;
    now.people.push(at("eve@contoso.example", DelegateLevel::Editor, false));
    let again = wanted.rebased(&old, &now);
    let anne = again.get(&old.people[0].key()).unwrap();
    assert!(anne.private && anne.levels.inbox == DelegateLevel::Reviewer, "both changes: {anne:?}");
    assert!(again.get(&old.people[1].key()).is_none(), "still taken off");
    assert_eq!(again.people.len(), 3, "{again:?}");
    assert!(again.people.iter().any(|d| d.address == "eve@contoso.example"), "someone added there isn't taken off unseen");
    assert_eq!(again.delivery, Some(DelegatesAndMe));
    // Taken off there: not put back by a change made here to them.
    let gone = list(vec![], Some(DelegatesOnly));
    assert!(!wanted.rebased(&old, &gone).people.iter().any(|d| d.address == ANNE));
    // Added there already: the server's, with what was asked here on top.
    let there = list(vec![at(CY, DelegateLevel::Reviewer, false)], None);
    let cy = wanted.rebased(&old, &there);
    assert_eq!(cy.people, [Delegate::new(CY)]);
    // No longer an editor there: the copies asked for here don't come back alone.
    let old = list(vec![at(ANNE, DelegateLevel::Editor, false)], None);
    let wanted = list(vec![at(ANNE, DelegateLevel::Editor, true)], None);
    let now = list(vec![at(ANNE, DelegateLevel::Reviewer, false)], None);
    assert!(!wanted.rebased(&old, &now).people[0].copies);
}

#[test]
fn a_refusal_that_came_to_what_was_asked_all_the_same_isnt_said() {
    let before = list(vec![at(BO, DelegateLevel::Reviewer, false)], None);
    let asked = list(vec![Delegate::new(ANNE)], None);
    let refusal = |who: &Delegate, doing| DelegateRefusal { who: Some(who.clone()), doing, why: "no".into() };
    let added = refusal(&asked.people[0], DelegateDoing::Add);
    let removed = refusal(&before.people[0], DelegateDoing::Remove);
    // Asked again on a connection cut before the answer: there already, as asked; gone already.
    assert!(!added.stands(&asked) && !removed.stands(&asked));
    // There with other rights, or still there: said.
    assert!(added.stands(&list(vec![at(ANNE, DelegateLevel::Reviewer, false)], None)));
    assert!(added.stands(&list(vec![], None)) && removed.stands(&before));
}
