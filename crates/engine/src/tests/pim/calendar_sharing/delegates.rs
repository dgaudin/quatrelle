// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an Exchange mailbox's delegates — read, changed only with `confirm` after the
//! summary, what goes being the list read with the user's changes alone; what the server refused,
//! didn't keep or left to someone taken off said; a list changed meanwhile never written over;
//! nothing of it an agent's.

use quatrelle_model::job::{
    DELEGATES_CHANGED, Delegate, DelegateChange, DelegateDoing, DelegateFolder, DelegateGap, DelegateLevel, DelegateRefusal, DelegateStill,
    Delegates, DelegatesAnswer, DelegatesWrite, Job, Level, MeetingDelivery,
};
use quatrelle_model::{Event, SyncStatus};

use super::*;

pub(in crate::tests) const ANNE: &str = "anne@contoso.example";
pub(in crate::tests) const BO: &str = "Bo@contoso.example";

/// An on-premises Exchange account, connected.
pub(in crate::tests) fn exchange(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.apply(Event::Status { account: id.clone(), status: SyncStatus::Online { at: 1 } });
    s.take_jobs();
    (s, id)
}

fn job(s: &mut Session) -> (u64, Option<DelegatesWrite>) {
    let jobs = s.take_jobs();
    match jobs.as_slice() {
        [Job::Delegates { ask, write, .. }] => (*ask, write.as_deref().cloned()),
        other => panic!("{other:?}"),
    }
}

fn answer(s: &mut Session, account: &str, ask: u64, answer: DelegatesAnswer) {
    s.apply(Event::Delegates { account: account.into(), ask, answer: Box::new(answer) });
}

/// The window opened and the server's list given to it.
pub(in crate::tests) fn opened(s: &mut Session, account: &str, list: Delegates) -> u64 {
    s.run("delegates.open", &json!({"account": account})).unwrap();
    let (ask, write) = job(s);
    assert!(write.is_none());
    answer(s, account, ask, DelegatesAnswer { read: Some(list), ..Default::default() });
    ask
}

/// Changes confirmed, and what the server lists after given back.
pub(in crate::tests) fn saved(s: &mut Session, account: &str, params: Value, got: impl FnOnce(&Delegates) -> Option<Delegates>) {
    let mut params = params;
    params["confirm"] = json!(true);
    s.run("delegates.save", &params).unwrap();
    let (ask, write) = job(s);
    let read = got(&write.unwrap().wanted);
    answer(s, account, ask, DelegatesAnswer { read, wrote: true, ..Default::default() });
}

fn bo() -> Delegate {
    let mut bo = Delegate { address: BO.into(), name: "Bo Lind".into(), ..Default::default() };
    bo.levels.calendar = DelegateLevel::Reviewer;
    bo.levels.notes = DelegateLevel::Custom;
    bo
}

fn list(people: Vec<Delegate>, delivery: Option<MeetingDelivery>) -> Delegates {
    Delegates { people, delivery, ..Default::default() }
}

#[test]
fn only_an_exchange_mailbox_connected_has_delegates_here() {
    let (mut s, id) = exchange("delegates-which");
    assert_eq!(s.delegates_refused(&id), None);
    assert!(s.delegates_refused("nobody").is_some());
    s.apply(Event::Status { account: id.clone(), status: SyncStatus::Offline });
    assert!(s.delegates_refused(&id).is_some_and(|w| w.starts_with("connect first")));
    assert!(matches!(s.run("delegates.open", &json!({"account": id})), Err(CmdError::Disabled(_))));
    assert!(s.take_jobs().is_empty() && s.delegates.is_none());
    // Microsoft 365 has no way to: said, with where they are in Outlook.
    s.accounts[0].config.graph = Some("https://graph.microsoft.com/v1.0".into());
    assert!(s.delegates_refused(&id).is_some_and(|w| w.contains("Delegate Access")));
    let sample = sample_session("delegates-sample");
    assert!(sample.delegates_refused("sample").is_some_and(|w| w.contains("Exchange")));
    done(sample);
    done(s);
}

#[test]
fn nothing_is_written_without_confirm_and_only_the_changes_go() {
    let (mut s, id) = exchange("delegates-write");
    assert!(matches!(s.run("delegates.save", &json!({"delegates": []})), Err(CmdError::Disabled(_))), "not open yet");
    let ask = opened(&mut s, &id, list(vec![bo()], None));
    // A late answer to another window is dropped.
    answer(&mut s, &id, ask + 50, DelegatesAnswer { read: Some(Delegates::default()), ..Default::default() });
    assert_eq!(s.delegates.as_ref().unwrap().read.as_ref().unwrap().people.len(), 1);
    // As they are: nothing changes, whatever the address's case, and the level of their own stays.
    let same = json!([{"address": "bo@contoso.example", "calendar": "reviewer", "notes": "custom", "copies": false}]);
    assert_eq!(s.run("delegates.save", &json!({"delegates": same, "confirm": true})).unwrap()["nothing"], true);
    assert!(s.take_jobs().is_empty());
    // Anne added with Outlook's rights, Bo seeing what's private: the summary, then the write.
    let params = json!({"delegates": [{"address": BO, "private": true}, {"address": " Anne@Contoso.example ", "name": "Anne\nLee"}]});
    let summary = s.run("delegates.save", &params).unwrap();
    assert!(s.take_jobs().is_empty() && !s.delegates.as_ref().unwrap().writing, "nothing written without confirm");
    let changes = summary["changes"].as_array().unwrap();
    let kinds: Vec<&str> = changes.iter().filter_map(|c| c["change"].as_str()).collect();
    assert_eq!(kinds, ["changed", "added", "delivery"], "{summary}");
    assert_eq!((changes[2]["to"].as_str(), changes[1]["who"]["address"].as_str()), (Some("delegatesAndInform"), Some(ANNE)));
    let mut confirmed = params.clone();
    confirmed["confirm"] = json!(true);
    s.run("delegates.save", &confirmed).unwrap();
    let (_, write) = job(&mut s);
    let write = write.unwrap();
    assert_eq!(write.seen, list(vec![bo()], None), "held to the list the summary was made on");
    let anne = Delegate { name: "Anne Lee".into(), ..Delegate::new(ANNE) };
    assert_eq!(write.wanted.people, [Delegate { private: true, ..bo() }, anne]);
    assert!(matches!(s.run("delegates.save", &confirmed), Err(CmdError::Disabled(_))), "one at a time");
    done(s);
}

#[test]
fn what_cant_be_given_is_refused_before_anything_goes() {
    let (mut s, id) = exchange("delegates-refused");
    let nameless = Delegate { name: "Gone".into(), ..Default::default() };
    opened(&mut s, &id, list(vec![bo(), nameless.clone()], None));
    let save = |s: &mut Session, d: Value| s.run("delegates.save", &json!({"delegates": d, "confirm": true}));
    for bad in [
        json!([{"address": "not an address"}]),
        json!([{"address": "Anne <anne@contoso.example>"}]),
        json!([{"address": "zoe@contoso.example"}]),
        json!([{"address": ANNE}, {"address": "ANNE@contoso.example"}]),
        json!([{"address": ANNE, "calendar": "owner"}]),
        json!([{"address": ANNE, "calendar": 3}]),
        json!([{"address": ANNE, "inbox": "custom"}]),
        json!([{"address": ANNE, "calendar": "author", "copies": true}]),
        json!([{"address": BO, "copies": true}]),
        json!([{"address": ANNE, "private": "yes"}]),
        json!([{}]),
        json!([{"sid": "S-1-5-99"}]),
        json!("everyone"),
        Value::Array((0..60).map(|i| json!({"address": format!("d{i}@contoso.example")})).collect()),
    ] {
        assert!(save(&mut s, bad.clone()).is_err(), "{bad}");
    }
    assert!(s.run("delegates.save", &json!({"delegates": [{"address": ANNE}], "delivery": "noForward", "confirm": true})).is_err());
    assert!(s.take_jobs().is_empty());
    // Someone nobody can name is neither changed nor taken off by being left out.
    save(&mut s, json!([])).unwrap();
    assert_eq!(job(&mut s).1.unwrap().wanted.people, [nameless]);
    // A list that isn't whole, or that has someone twice, isn't changed.
    for odd in [Delegates { cut: true, ..list(vec![bo()], None) }, list(vec![bo(), bo()], None)] {
        opened(&mut s, &id, odd);
        assert!(matches!(save(&mut s, json!([])), Err(CmdError::Disabled(_))));
    }
    // Copies a server gives with a level of their own stay, said again or not.
    let odd = Delegate { copies: true, ..bo() };
    opened(&mut s, &id, list(vec![odd.clone()], None));
    save(&mut s, json!([{"address": BO, "calendar": "reviewer", "copies": true, "private": true}])).unwrap();
    assert_eq!(job(&mut s).1.unwrap().wanted.people, [Delegate { private: true, ..odd }]);
    done(s);
}

#[test]
fn what_came_of_it_is_said_once_each() {
    let (mut s, id) = exchange("delegates-gaps");
    opened(&mut s, &id, list(vec![bo()], None));
    let ghost = "ghost@nobody.example";
    s.run("delegates.save", &json!({"delegates": [{"address": ANNE}, {"address": ghost}], "confirm": true})).unwrap();
    let (ask, _) = job(&mut s);
    let anne = Delegate { copies: false, ..Delegate::new(ANNE) };
    let refusal = DelegateRefusal { who: Some(Delegate::new(ghost)), doing: DelegateDoing::Add, why: "the server knows nobody".into() };
    let still = DelegateStill { who: bo(), folder: DelegateFolder::Calendar, level: Level::Reviewer };
    let got = list(vec![anne.clone()], None);
    answer(
        &mut s,
        &id,
        ask,
        DelegatesAnswer { read: Some(got.clone()), wrote: true, refused: vec![refusal.clone()], still: vec![still], unchecked: true, error: None },
    );
    let v = s.delegates.as_ref().unwrap();
    assert!(!v.writing && v.read.as_ref() == Some(&got) && v.refused == [refusal]);
    let gaps = v.gaps.as_ref().unwrap();
    assert!(
        matches!(
            gaps.as_slice(),
            [
                DelegateGap::Copies { asked: true, .. },
                DelegateGap::Delivery { asked: MeetingDelivery::DelegatesAndInform, got: None },
                DelegateGap::Still { folder: DelegateFolder::Calendar, level: Level::Reviewer, .. },
                DelegateGap::Unchecked,
            ]
        ),
        "someone refused isn't missing too: {gaps:?}"
    );
    // Read again: what the write came to is no longer said.
    s.run("delegates.reread", &json!({})).unwrap();
    assert!(job(&mut s).1.is_none());
    answer(&mut s, &id, ask, DelegatesAnswer { read: Some(got), ..Default::default() });
    let v = s.delegates.as_ref().unwrap();
    assert!(v.gaps.is_none() && v.refused.is_empty() && v.asked.is_none());
    // The connection lost, what the server has isn't known: nothing goes on that.
    s.run("delegates.save", &json!({"delegates": [], "confirm": true})).unwrap();
    s.take_jobs();
    answer(&mut s, &id, ask, DelegatesAnswer { error: Some("network: gone".into()), ..Default::default() });
    assert!(s.delegates.as_ref().unwrap().read.is_none());
    assert!(matches!(s.run("delegates.save", &json!({"delegates": []})), Err(CmdError::Disabled(_))));
    s.run("delegates.close", &json!({})).unwrap();
    assert!(s.delegates.is_none());
    done(s);
}

/// The window closed while the server is written: what it didn't do is said all the same, what it
/// did isn't; opened again before the answer, it's that one.
#[test]
fn a_window_closed_while_its_written_still_says_what_wasnt_done() {
    let (mut s, id) = exchange("delegates-closed");
    let refused = vec![DelegateRefusal { who: Some(bo()), doing: DelegateDoing::Remove, why: "no".into() }];
    for (answered, said) in [
        (DelegatesAnswer { read: Some(list(vec![], None)), wrote: true, ..Default::default() }, 0),
        (DelegatesAnswer { read: Some(list(vec![bo()], None)), wrote: true, refused, ..Default::default() }, 1),
        (DelegatesAnswer { read: Some(list(vec![bo()], None)), wrote: true, ..Default::default() }, 1),
        (DelegatesAnswer { error: Some("network: gone".into()), ..Default::default() }, 1),
    ] {
        opened(&mut s, &id, list(vec![bo()], None));
        s.run("delegates.save", &json!({"delegates": [], "confirm": true})).unwrap();
        let (ask, _) = job(&mut s);
        s.run("delegates.close", &json!({})).unwrap();
        s.notices.clear();
        answer(&mut s, &id, ask, answered);
        assert!(s.delegates.is_none());
        let told: Vec<_> = s.notices.iter().map(|n| (n.error, n.text.contains("weren't changed as asked"))).collect();
        assert_eq!(told, vec![(true, true); said]);
    }
    // Opened again while it's written: what comes of it is in the window.
    opened(&mut s, &id, list(vec![bo()], None));
    s.run("delegates.save", &json!({"delegates": [], "confirm": true})).unwrap();
    let (ask, _) = job(&mut s);
    s.run("delegates.close", &json!({})).unwrap();
    s.run("delegates.open", &json!({"account": id})).unwrap();
    assert!(s.take_jobs().is_empty(), "nothing asked again");
    s.notices.clear();
    answer(&mut s, &id, ask, DelegatesAnswer { read: Some(list(vec![bo()], None)), wrote: true, ..Default::default() });
    assert!(s.notices.is_empty() && s.delegates.as_ref().is_some_and(|v| v.gaps.as_ref().is_some_and(|g| !g.is_empty())));
    done(s);
}

/// Someone changed them meanwhile: nothing was written, and the same change is to be confirmed on
/// what's there now — someone added there since isn't taken off unseen.
#[test]
fn a_list_changed_meanwhile_is_shown_again_with_the_same_change() {
    let (mut s, id) = exchange("delegates-meanwhile");
    opened(&mut s, &id, list(vec![bo()], None));
    s.run("delegates.save", &json!({"delegates": [{"address": BO, "inbox": "reviewer"}], "confirm": true})).unwrap();
    let (ask, _) = job(&mut s);
    let mut eve = Delegate { address: "eve@contoso.example".into(), ..Default::default() };
    eve.levels.inbox = DelegateLevel::Editor;
    let now = list(vec![bo(), eve.clone()], None);
    answer(&mut s, &id, ask, DelegatesAnswer { read: Some(now.clone()), error: Some(DELEGATES_CHANGED.into()), ..Default::default() });
    let v = s.delegates.as_ref().unwrap();
    assert!(!v.writing && v.gaps.is_none() && v.read.as_ref() == Some(&now));
    let again = v.again.clone().unwrap();
    assert_eq!((again.people.len(), again.people[0].levels.inbox, again.people[1].clone()), (2, DelegateLevel::Reviewer, eve.clone()));
    // What changed there is given beside it: someone else made Eve one.
    assert_eq!(v.meanwhile, [DelegateChange::Added { who: eve }]);
    // Confirmed again, it's no longer news.
    s.run("delegates.save", &json!({"delegates": [{"address": BO, "inbox": "reviewer"}, {"address": "eve@contoso.example"}], "confirm": true}))
        .unwrap();
    assert!(s.delegates.as_ref().unwrap().meanwhile.is_empty());
    done(s);
}

/// The connection lost as it was written: read again, what of it isn't done is said, as it would
/// have been; and once only.
#[test]
fn a_list_read_again_after_a_lost_answer_says_what_wasnt_done() {
    let (mut s, id) = exchange("delegates-lost");
    let lost = DelegatesAnswer { error: Some("network: gone".into()), ..Default::default() };
    let anne = Delegate { copies: false, ..Delegate::new(ANNE) };
    let done_there = list(vec![Delegate::new(ANNE)], Some(MeetingDelivery::DelegatesAndInform));
    for (got, said) in [(list(vec![bo()], None), 4), (list(vec![anne], None), 3), (done_there, 1)] {
        let ask = opened(&mut s, &id, list(vec![bo()], None));
        // Anne in Bo's place.
        s.run("delegates.save", &json!({"delegates": [{"address": ANNE}], "confirm": true})).unwrap();
        s.take_jobs();
        answer(&mut s, &id, ask, lost.clone());
        // Failed again: still to be told.
        for a in [lost.clone(), DelegatesAnswer { read: Some(got.clone()), ..Default::default() }] {
            assert!(s.delegates.as_ref().unwrap().gaps.is_none());
            s.run("delegates.reread", &json!({})).unwrap();
            assert!(job(&mut s).1.is_none());
            answer(&mut s, &id, ask, a);
        }
        let gaps = s.delegates.as_ref().unwrap().gaps.clone().unwrap();
        assert_eq!((gaps.len(), gaps.last()), (said, Some(&DelegateGap::Unchecked)), "{gaps:?}");
        s.run("delegates.reread", &json!({})).unwrap();
        s.take_jobs();
        answer(&mut s, &id, ask, DelegatesAnswer { read: Some(got), ..Default::default() });
        assert!(s.delegates.as_ref().unwrap().gaps.is_none(), "said once");
    }
    done(s);
}

#[test]
fn no_agent_has_the_delegates() {
    let (mut s, _) = exchange("delegates-agents");
    s.prefs.agents_run = true;
    s.prefs.agents_always_all = true;
    for id in ["delegates.open", "delegates.save", "delegates.reread", "delegates.close"] {
        assert!(s.agent_command(id).is_err() && s.agent_may_run(id, &json!({})).is_err(), "{id}");
    }
    done(s);
}
