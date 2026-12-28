// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the mailbox watch and the delegates the user makes here. Theirs aren't told as an
//! intruder's, and are in the journal; anyone else is told, as is the same one with more than was
//! given, or come back once taken off.

use quatrelle_model::job::{Delegate, DelegateLevel, Delegates};
use quatrelle_model::organize::rulewatch::signals::{Maybe, PermSignal, Signals};

use super::*;
use crate::tests::pim::calendar_sharing::delegates::{ANNE, BO, exchange, opened, saved};

const EVE: &str = "eve@outside.example";

/// The watch's read: these delegates, and these who read the Inbox at a level.
fn read(s: &mut Session, account: &str, delegates: &[&str], inbox: &[(&str, &str)]) {
    let signals = Signals {
        delegates: Maybe::ok(delegates.iter().map(|d| d.to_string()).collect()),
        permissions: Maybe::ok(
            inbox.iter().map(|(who, level)| PermSignal { folder: "Inbox".into(), user: who.to_string(), level: level.to_string() }).collect(),
        ),
        ..Default::default()
    };
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.into(), signals });
}

fn told(s: &Session) -> usize {
    s.notices.iter().filter(|n| n.template.to_lowercase().contains("this account")).count()
}

/// The people the watch's findings are about.
fn found(s: &Session, account: &str) -> String {
    s.watch_snapshot(account)["signalFindings"].to_string()
}

fn accepted(name: &str) -> (Session, String) {
    let (mut s, id) = exchange(name);
    read(&mut s, &id, &[BO], &[]);
    s.run("security.rules.accept", &json!({"account": id})).unwrap();
    s.take_jobs();
    (s, id)
}

fn bo() -> Delegate {
    Delegate { address: BO.into(), ..Default::default() }
}

fn has(people: Vec<Delegate>) -> Delegates {
    Delegates { people, ..Default::default() }
}

#[test]
fn a_delegate_made_here_isnt_an_intruder_and_is_in_the_journal() {
    let (mut s, id) = accepted("own-delegates");
    opened(&mut s, &id, has(vec![bo()]));
    // The server gives Anne's address its own case.
    saved(&mut s, &id, json!({"delegates": [{"address": BO}, {"address": ANNE, "inbox": "reviewer"}]}), |w| {
        let mut got = w.clone();
        got.people[1].address = "Anne@contoso.example".into();
        Some(got)
    });
    read(&mut s, &id, &[BO, "Anne@contoso.example"], &[("Anne@contoso.example", "Reviewer")]);
    assert_eq!((told(&s), found(&s, &id).as_str()), (0, "[]"));
    let journal = s.watch_journal_snapshot(&id).to_string();
    assert!(journal.contains("delegateMadeHere") && journal.contains("Anne@contoso.example"), "{journal}");
    // Another one, that nobody made here: told, whoever else was.
    read(&mut s, &id, &[BO, "Anne@contoso.example", EVE], &[("Anne@contoso.example", "Reviewer")]);
    assert!(told(&s) == 1 && found(&s, &id).contains(EVE), "{}", found(&s, &id));
    // Anne given more on the Inbox than was given here: told.
    read(&mut s, &id, &[BO, "Anne@contoso.example"], &[("Anne@contoso.example", "Editor")]);
    assert!(told(&s) == 2 && found(&s, &id).contains("Editor"), "{}", found(&s, &id));
    done(s);
}

#[test]
fn one_taken_off_here_that_comes_back_is_told() {
    let (mut s, id) = accepted("own-delegates-back");
    opened(&mut s, &id, has(vec![bo()]));
    // Bo was accepted long ago; taken off here, then put back by someone else.
    saved(&mut s, &id, json!({"delegates": []}), |w| Some(w.clone()));
    read(&mut s, &id, &[], &[]);
    assert_eq!(told(&s), 0);
    read(&mut s, &id, &[BO], &[]);
    assert!(told(&s) == 1 && found(&s, &id).contains(BO), "{}", found(&s, &id));
    // The same for one made here, taken off elsewhere, then back.
    opened(&mut s, &id, has(vec![]));
    saved(&mut s, &id, json!({"delegates": [{"address": ANNE}]}), |w| Some(w.clone()));
    read(&mut s, &id, &[ANNE], &[]);
    read(&mut s, &id, &[], &[]);
    assert_eq!(told(&s), 1);
    read(&mut s, &id, &[ANNE], &[]);
    assert!(told(&s) == 2, "nobody's any more once gone: {}", found(&s, &id));
    done(s);
}

/// The watch reads the list while the change is on its way, or its answer comes without a list:
/// nobody is told of the user's own delegate; one the server refused is nobody's.
#[test]
fn a_change_on_its_way_is_the_users_own_and_a_refused_one_isnt() {
    let (mut s, id) = accepted("own-delegates-race");
    opened(&mut s, &id, has(vec![bo()]));
    s.run("delegates.save", &json!({"delegates": [{"address": BO}, {"address": ANNE}], "confirm": true})).unwrap();
    s.run("delegates.close", &json!({})).unwrap();
    read(&mut s, &id, &[BO, ANNE], &[]);
    assert_eq!((told(&s), found(&s, &id).as_str()), (0, "[]"), "the write isn't answered yet");
    let ask = s.take_jobs().iter().find_map(|j| match j {
        quatrelle_model::Job::Delegates { ask, write: Some(_), .. } => Some(*ask),
        _ => None,
    });
    let lost = quatrelle_model::job::DelegatesAnswer { error: Some("network: gone".into()), ..Default::default() };
    s.apply(quatrelle_model::Event::Delegates { account: id.clone(), ask: ask.unwrap(), answer: Box::new(lost) });
    read(&mut s, &id, &[BO, ANNE], &[]);
    read(&mut s, &id, &[BO, ANNE], &[]);
    assert_eq!((told(&s), found(&s, &id).as_str()), (0, "[]"), "seen in the watch's own read, the window closed");
    let made = s.watch_journal_snapshot(&id).to_string().matches("delegateMadeHere").count();
    assert_eq!(made, 1, "said once in the journal");
    // Eve asked for here and refused; an intruder makes her one later.
    opened(&mut s, &id, has(vec![bo()]));
    saved(&mut s, &id, json!({"delegates": [{"address": BO}, {"address": EVE}]}), |_| Some(has(vec![bo()])));
    read(&mut s, &id, &[BO, EVE], &[]);
    assert!(told(&s) == 1 && found(&s, &id).contains(EVE), "{}", found(&s, &id));
    done(s);
}

/// Someone asked for here whom somebody else made a delegate first: the server refused it, or
/// nothing was written. What they were given isn't what the user gave.
#[test]
fn one_made_by_someone_else_meanwhile_is_told() {
    use quatrelle_model::job::{DELEGATES_CHANGED, DelegateDoing, DelegateRefusal, DelegatesAnswer};
    let (mut s, id) = accepted("own-delegates-first");
    let eve = Delegate::new(EVE);
    let refusal = DelegateRefusal { who: Some(eve.clone()), doing: DelegateDoing::Add, why: "already".into() };
    let mut more = eve.clone();
    more.levels.inbox = DelegateLevel::Editor;
    let there = Some(has(vec![bo(), more]));
    for (n, answer) in [
        DelegatesAnswer { read: there.clone(), error: Some(DELEGATES_CHANGED.into()), ..Default::default() },
        DelegatesAnswer { read: there, wrote: true, refused: vec![refusal], ..Default::default() },
    ]
    .into_iter()
    .enumerate()
    {
        let ask = opened(&mut s, &id, has(vec![bo()]));
        s.run("delegates.save", &json!({"delegates": [{"address": BO}, {"address": EVE}], "confirm": true})).unwrap();
        s.take_jobs();
        s.apply(quatrelle_model::Event::Delegates { account: id.clone(), ask, answer: Box::new(answer) });
        read(&mut s, &id, &[BO, EVE], &[]);
        assert!(told(&s) == 1 && found(&s, &id).contains(EVE), "{n}: {}", found(&s, &id));
        assert!(!s.watch_journal_snapshot(&id).to_string().contains("delegateMadeHere"), "{n}");
    }
    done(s);
}

/// Someone already a delegate given the Inbox here: that right is the user's, not the delegate.
#[test]
fn a_right_on_the_inbox_given_here_is_the_users_alone() {
    let (mut s, id) = accepted("own-delegates-inbox");
    read(&mut s, &id, &[BO, EVE], &[]);
    assert_eq!(told(&s), 1, "Eve, from elsewhere");
    let eve = Delegate { address: EVE.into(), ..Default::default() };
    opened(&mut s, &id, has(vec![bo(), eve]));
    saved(&mut s, &id, json!({"delegates": [{"address": BO, "inbox": "author"}, {"address": EVE, "private": true}]}), |w| Some(w.clone()));
    read(&mut s, &id, &[BO, EVE], &[(BO, DelegateLevel::Author.ews())]);
    let f = found(&s, &id);
    assert!(!f.contains(BO) && f.contains(EVE), "her private box ticked doesn't make her the user's: {f}");
    assert_eq!(told(&s), 1);
    done(s);
}

/// The connection lost as the Inbox was given here: what the server has of it is read in its
/// permissions, not supposed. Not there, the same right given later by someone else is told.
#[test]
fn a_right_that_never_reached_the_server_isnt_the_users() {
    for (there, told_later) in [(None, true), (Some(DelegateLevel::Reviewer), false)] {
        let (mut s, id) = accepted("own-delegates-lost");
        opened(&mut s, &id, has(vec![bo()]));
        saved(&mut s, &id, json!({"delegates": [{"address": BO, "inbox": "reviewer"}]}), |_| None);
        let level = there.map(|l| (BO, l.ews()));
        read(&mut s, &id, &[BO], level.as_slice());
        assert!(!found(&s, &id).contains(BO));
        read(&mut s, &id, &[BO], &[(BO, DelegateLevel::Reviewer.ews())]);
        assert_eq!(found(&s, &id).contains(BO), told_later, "{there:?}");
        done(s);
    }
}
