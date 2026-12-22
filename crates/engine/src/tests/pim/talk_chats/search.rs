// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: searching the conversations on the server. Each running account is asked once
//! (a search typed while one is in flight waits for it and goes with the newest term), an answer to
//! an old search is dropped, a short or hostile term is refused, a page is cut and the paging stops
//! at a cursor that comes back, a result opens its conversation at its message, a room that is no
//! longer listed is refused, and junk params are refused before anything is asked.

use quatrelle_model::pim::talk::{HITS_KEPT, MAX_HITS, SEARCH_MAX, SEARCH_MISSING, SEARCH_NO_ANSWER, TalkHit};

use super::*;

/// A search job: (account, ask, term, here, cursor).
type Asked = (String, u64, String, Option<String>, Option<String>);

fn searches(jobs: Vec<talk::Job>) -> Vec<Asked> {
    jobs.into_iter()
        .filter_map(|j| match j {
            talk::Job::Search { account, ask, term, here, cursor } => Some((account, ask, term, here, cursor)),
            _ => None,
        })
        .collect()
}

fn hit(token: &str, id: i64, title: &str) -> TalkHit {
    TalkHit { token: token.into(), message: id, title: title.into(), line: "a line".into(), actor: Some(user("bob", "")), at: NOW, expires: None }
}

fn hits(token: &str, from: i64, n: i64) -> Vec<TalkHit> {
    (from..from + n).map(|i| hit(token, i, "Budget")).collect()
}

fn found(s: &mut Session, account: &str, ask: u64, hits: Vec<TalkHit>, cursor: Option<&str>, error: Option<&str>) {
    s.apply(event(talk::Event::Found { account: account.into(), ask, hits, cursor: cursor.map(str::to_string), error: error.map(str::to_string) }));
}

fn ask_of(s: &mut Session, query: &str) -> u64 {
    s.run("talk.search", &json!({"query": query})).unwrap()["ask"].as_u64().unwrap()
}

/// The started session, the status app not needed: one account.
fn one(name: &str) -> Session {
    let mut s = started(name);
    s.take_jobs();
    s
}

/// Two running accounts: `sample` and the other's id.
fn two(name: &str) -> (Session, String) {
    let mut s = started(name);
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &b, true);
    rooms(&mut s, &b, vec![room("b1", "Budget B", 150)]);
    s.take_jobs();
    (s, b)
}

fn kept(s: &Session, account: &str) -> Vec<(String, i64)> {
    let search = s.talk_chats.search.as_ref().expect("a search");
    let g = search.groups.iter().find(|g| g.account == account).expect("a group");
    g.hits.iter().map(|h| (h.token.clone(), h.message)).collect()
}

#[test]
fn a_search_asks_each_running_account_once() {
    let (mut s, b) = two("talk-search-1");
    let ask = ask_of(&mut s, "  lunch ");
    let mut asked = searches(talk_jobs(&mut s));
    asked.sort();
    let mut want = vec!["sample".to_string(), b.clone()];
    want.sort();
    assert_eq!(asked.iter().map(|a| a.0.clone()).collect::<Vec<_>>(), want);
    assert!(asked.iter().all(|a| a.1 == ask && a.2 == "lunch" && a.3.is_none() && a.4.is_none()), "{asked:?}");
    let search = s.talk_chats.search.as_ref().expect("a search");
    assert_eq!((search.ask, search.term.as_str(), search.here.is_none()), (ask, "lunch", true));
    assert!(search.groups.len() == 2 && search.groups.iter().all(|g| g.busy && g.hits.is_empty() && !g.more), "{:?}", search.groups.len());
    // Each answers: its group has its hits, not busy any more.
    found(&mut s, "sample", ask, hits("r1", 5, 2), None, None);
    found(&mut s, &b, ask, hits("b1", 9, 1), None, None);
    assert_eq!(kept(&s, "sample"), [("r1".to_string(), 5), ("r1".to_string(), 6)]);
    assert_eq!(kept(&s, &b), [("b1".to_string(), 9)]);
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| x.groups.iter().all(|g| !g.busy)));
    assert!(talk_jobs(&mut s).is_empty(), "nothing more asked");
    // The words close the search with an empty one.
    assert_eq!(ask_of(&mut s, ""), 0);
    assert!(s.talk_chats.search.is_none());
    done(s);
}

#[test]
fn a_second_search_while_one_is_in_flight_waits_for_it() {
    let mut s = one("talk-search-2");
    let first = ask_of(&mut s, "lu");
    assert_eq!(searches(talk_jobs(&mut s)).len(), 1);
    let _second = ask_of(&mut s, "lunch");
    let third = ask_of(&mut s, "lunch at");
    assert!(talk_jobs(&mut s).is_empty(), "one in flight for the account: the others wait");
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| x.groups.iter().all(|g| g.busy && g.hits.is_empty())));
    // The old one answers: it is dropped and only the newest term goes.
    found(&mut s, "sample", first, hits("r1", 1, 3), None, None);
    let sent = searches(talk_jobs(&mut s));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!((sent[0].1, sent[0].2.as_str()), (third, "lunch at"));
    assert!(kept(&s, "sample").is_empty(), "what the old one found isn't shown for the new term");
    found(&mut s, "sample", third, hits("r2", 4, 1), None, None);
    assert_eq!(kept(&s, "sample"), [("r2".to_string(), 4)]);
    done(s);
}

#[test]
fn an_answer_to_an_old_search_is_dropped() {
    let mut s = one("talk-search-3");
    let first = ask_of(&mut s, "lunch");
    talk_jobs(&mut s);
    found(&mut s, "sample", first, hits("r1", 1, 1), None, None);
    let second = ask_of(&mut s, "dinner");
    assert_eq!(searches(talk_jobs(&mut s)).len(), 1);
    // The first answers again, late: nothing changes, nothing is asked.
    found(&mut s, "sample", first, hits("r1", 7, 4), Some("4"), None);
    assert!(kept(&s, "sample").is_empty());
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| x.groups.iter().all(|g| g.busy && !g.more)));
    // An ask nobody made, and an account that isn't running, change nothing either.
    found(&mut s, "sample", 987_654, hits("r1", 7, 4), None, None);
    found(&mut s, "ghost", second, hits("r1", 7, 4), None, None);
    assert!(kept(&s, "sample").is_empty());
    found(&mut s, "sample", second, hits("r2", 3, 1), None, None);
    assert_eq!(kept(&s, "sample"), [("r2".to_string(), 3)]);
    // A search closed: its answer finds nothing to fill, and the account is free again.
    let third = ask_of(&mut s, "supper");
    talk_jobs(&mut s);
    ask_of(&mut s, "");
    found(&mut s, "sample", third, hits("r1", 1, 1), None, None);
    assert!(s.talk_chats.search.is_none());
    let fourth = ask_of(&mut s, "again");
    assert_eq!(searches(talk_jobs(&mut s)).len(), 1);
    found(&mut s, "sample", fourth, vec![], None, None);
    done(s);
}

#[test]
fn a_short_or_hostile_query_is_refused() {
    let mut s = one("talk-search-4");
    let long = "é".repeat(SEARCH_MAX + 1);
    for q in ["a", " a ", "  ", "x\ny", "tab\there", "ab\u{7}", long.as_str()] {
        if q.trim().is_empty() {
            continue;
        }
        let r = s.run("talk.search", &json!({"query": q}));
        assert!(matches!(r, Err(CmdError::Params(_))), "{q:?}: {r:?}");
    }
    assert!(talk_jobs(&mut s).is_empty() && s.talk_chats.search.is_none(), "nothing was asked for a refused term");
    // The longest that fits goes.
    let ok = "é".repeat(SEARCH_MAX);
    s.run("talk.search", &json!({"query": ok})).unwrap();
    assert_eq!(searches(talk_jobs(&mut s)).len(), 1);
    // A refused term leaves the search that was there.
    assert!(s.run("talk.search", &json!({"query": "x"})).is_err());
    assert!(s.talk_chats.search.is_some());
    done(s);
}

#[test]
fn here_needs_an_open_conversation() {
    let (mut s, b) = two("talk-search-5");
    let r = s.run("talk.search", &json!({"query": "lunch", "here": true}));
    assert!(matches!(r, Err(CmdError::Disabled(_))), "{r:?}");
    assert!(talk_jobs(&mut s).is_empty());
    s.run("talk.open", &json!({"chat": row_id(&b, "b1")})).unwrap();
    talk_jobs(&mut s);
    let ask = ask_of_here(&mut s, "lunch");
    let asked = searches(talk_jobs(&mut s));
    assert_eq!(asked.len(), 1, "only the open room's account: {asked:?}");
    assert_eq!((asked[0].0.as_str(), asked[0].1, asked[0].3.as_deref()), (b.as_str(), ask, Some("b1")));
    let search = s.talk_chats.search.as_ref().expect("a search");
    assert_eq!(search.here.as_deref(), Some(row_id(&b, "b1").as_str()));
    assert_eq!(search.groups.len(), 1);
    // Leaving the room doesn't end the search.
    s.run("talk.open", &json!({"chat": null})).unwrap();
    assert!(s.talk_chats.search.is_some());
    done(s);
}

fn ask_of_here(s: &mut Session, query: &str) -> u64 {
    s.run("talk.search", &json!({"query": query, "here": true})).unwrap()["ask"].as_u64().unwrap()
}

#[test]
fn more_results_continue_from_the_cursor_and_stop_without_one() {
    let mut s = one("talk-search-6");
    let ask = ask_of(&mut s, "lunch");
    talk_jobs(&mut s);
    // Nothing to continue yet.
    assert_eq!(s.run("talk.searchMore", &json!({})).unwrap()["asked"], false);
    found(&mut s, "sample", ask, hits("r1", 1, 20), Some("20"), None);
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| x.groups[0].more));
    assert_eq!(s.run("talk.searchMore", &json!({})).unwrap()["asked"], true);
    let asked = searches(talk_jobs(&mut s));
    assert_eq!(asked.len(), 1);
    assert_eq!((asked[0].1, asked[0].2.as_str(), asked[0].4.as_deref()), (ask, "lunch", Some("20")));
    // While it is in flight, asking again asks nothing.
    assert_eq!(s.run("talk.searchMore", &json!({})).unwrap()["asked"], false);
    assert!(talk_jobs(&mut s).is_empty());
    found(&mut s, "sample", ask, hits("r1", 21, 5), None, None);
    assert_eq!(kept(&s, "sample").len(), 25);
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| !x.groups[0].more && !x.groups[0].busy));
    assert_eq!(s.run("talk.searchMore", &json!({})).unwrap()["asked"], false);
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn results_are_capped_and_a_repeated_cursor_stops_the_paging() {
    let mut s = one("talk-search-7");
    let ask = ask_of(&mut s, "lunch");
    talk_jobs(&mut s);
    // A page is cut to what a page may hold, whatever the worker said.
    found(&mut s, "sample", ask, hits("r1", 1, 80), Some("a"), None);
    assert_eq!(kept(&s, "sample").len(), MAX_HITS);
    // The same cursor again, with new results: it stops (the server loops).
    s.run("talk.searchMore", &json!({})).unwrap();
    talk_jobs(&mut s);
    found(&mut s, "sample", ask, hits("r1", 100, 10), Some("a"), None);
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| !x.groups[0].more), "a cursor that came back stops the paging");
    assert_eq!(kept(&s, "sample").len(), MAX_HITS + 10);

    // An empty page with a cursor stops it too.
    let ask = ask_of(&mut s, "dinner");
    talk_jobs(&mut s);
    found(&mut s, "sample", ask, hits("r1", 1, 3), Some("x"), None);
    s.run("talk.searchMore", &json!({})).unwrap();
    talk_jobs(&mut s);
    found(&mut s, "sample", ask, vec![], Some("y"), None);
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| !x.groups[0].more));

    // At most HITS_KEPT are kept, however many pages come.
    let ask = ask_of(&mut s, "supper");
    talk_jobs(&mut s);
    let mut cursor = 0;
    let mut next = 1;
    found(&mut s, "sample", ask, hits("r1", next, 50), Some("c0"), None);
    for _ in 0..8 {
        if !s.talk_chats.search.as_ref().is_some_and(|x| x.groups[0].more) {
            break;
        }
        s.run("talk.searchMore", &json!({})).unwrap();
        talk_jobs(&mut s);
        next += 50;
        cursor += 1;
        found(&mut s, "sample", ask, hits("r1", next, 50), Some(&format!("c{cursor}")), None);
    }
    assert_eq!(kept(&s, "sample").len(), HITS_KEPT);
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| !x.groups[0].more));
    // A page of the same results again gives nothing new: it stops.
    let ask = ask_of(&mut s, "again");
    talk_jobs(&mut s);
    found(&mut s, "sample", ask, hits("r1", 1, 5), Some("p"), None);
    s.run("talk.searchMore", &json!({})).unwrap();
    talk_jobs(&mut s);
    found(&mut s, "sample", ask, hits("r1", 1, 5), Some("q"), None);
    assert!(s.talk_chats.search.as_ref().is_some_and(|x| !x.groups[0].more));
    assert_eq!(kept(&s, "sample").len(), 5);
    done(s);
}

#[test]
fn hostile_hits_are_bounded_and_a_missing_search_is_said() {
    let mut s = one("talk-search-8");
    let ask = ask_of(&mut s, "lunch");
    talk_jobs(&mut s);
    let mut bad = hits("r1", 1, 1);
    bad.push(TalkHit { token: "../x".into(), ..hit("r1", 2, "x") });
    bad.push(hit("r1", 0, "zero"));
    bad.push(TalkHit { title: format!("{}\u{202E}\nB", "t".repeat(9_000)), line: "l\u{202E}\n".repeat(3_000), ..hit("r2", 3, "") });
    found(&mut s, "sample", ask, bad, Some("not plain!"), None);
    let g = &s.talk_chats.search.as_ref().expect("a search").groups[0];
    assert_eq!(g.hits.len(), 2, "{:?}", g.hits.iter().map(|h| (&h.token, h.message)).collect::<Vec<_>>());
    assert!(g.hits.iter().all(|h| h.title.chars().count() <= 200 && h.line.chars().count() <= 200 && !h.title.contains(['\n', '\u{202E}'])));
    assert!(!g.more, "a cursor that isn't a plain word isn't followed");
    // The server has no such search: said as it is, once for the account.
    let ask = ask_of(&mut s, "dinner");
    talk_jobs(&mut s);
    found(&mut s, "sample", ask, vec![], None, Some(SEARCH_MISSING));
    let g = &s.talk_chats.search.as_ref().expect("a search").groups[0];
    assert_eq!((g.error.as_deref(), g.busy, g.more), (Some(SEARCH_MISSING), false, false));
    // Another refusal's words are kept bounded on one line.
    let ask = ask_of(&mut s, "supper");
    talk_jobs(&mut s);
    found(&mut s, "sample", ask, vec![], None, Some(&format!("{}\n\u{202E}", "w".repeat(5_000))));
    let why = s.talk_chats.search.as_ref().and_then(|x| x.groups[0].error.clone()).expect("an error");
    assert!(why.chars().count() <= talk::MAX_NAME && !why.contains(['\n', '\u{202E}']), "{why}");
    done(s);
}

#[test]
fn a_stopped_account_leaves_the_search_and_a_lost_flight_is_forgotten() {
    let (mut s, b) = two("talk-search-9");
    let ask = ask_of(&mut s, "lunch");
    talk_jobs(&mut s);
    // The account's worker is stopped: its group goes, its flight with it.
    s.apply(Event::NextcloudSignedOut { account: b.clone(), error: None });
    s.take_jobs();
    let search = s.talk_chats.search.as_ref().expect("a search");
    assert!(search.groups.iter().all(|g| g.account != b), "its group is gone");
    found(&mut s, "sample", ask, hits("r1", 1, 1), None, None);
    assert_eq!(kept(&s, "sample").len(), 1);
    done(s);
}

#[test]
fn a_hit_opens_its_conversation_at_its_message() {
    let mut s = one("talk-search-10");
    s.run("talk.openHit", &json!({"chat": row_id("sample", "r2"), "message": "123"})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(
        matches!(&jobs[..], [
            talk::Job::Open { room: Some(open), .. },
            talk::Job::OpenAt { room, message: 123, .. },
        ] if open == "r2" && room == "r2"),
        "{jobs:?}"
    );
    assert_eq!(s.talk_chats.open.as_deref(), Some(row_id("sample", "r2").as_str()));
    // The answer is taken: the asked message was posed.
    let m = |id: i64| message("r2", id, user("bob", "Bob"));
    s.apply(event(talk::Event::Around {
        account: "sample".into(),
        room: "r2".into(),
        messages: vec![m(122), m(123), m(124)],
        at: "123".into(),
        found: true,
    }));
    assert_eq!(s.talk_chats.focus.as_deref(), Some("123"));
    // The open room again: no new Open, only the move.
    s.run("talk.openHit", &json!({"chat": row_id("sample", "r2"), "message": "100"})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(matches!(&jobs[..], [talk::Job::OpenAt { message: 100, .. }]), "{jobs:?}");
    // The search is still there when a result is opened.
    let ask = ask_of(&mut s, "lunch");
    talk_jobs(&mut s);
    found(&mut s, "sample", ask, hits("r1", 1, 1), None, None);
    s.run("talk.openHit", &json!({"chat": row_id("sample", "r1"), "message": "1"})).unwrap();
    assert!(s.talk_chats.search.is_some());
    done(s);
}

#[test]
fn a_hit_of_a_room_not_listed_is_refused() {
    let mut s = one("talk-search-11");
    open(&mut s, "r2");
    talk_jobs(&mut s);
    let before = s.talk_chats.open.clone();
    for (chat, message) in [(row_id("sample", "gone"), "5"), ("nope@sample".to_string(), "5"), (row_id("sample", "../x"), "5"), (String::new(), "5")]
    {
        let r = s.run("talk.openHit", &json!({"chat": chat, "message": message}));
        assert!(r.is_err(), "{chat}: {r:?}");
    }
    // A message that isn't an id of the server's is refused too, and the window stays as it was.
    for message in ["", "0", "-4", "12x", "007", "9999999999999999999999", " 5"] {
        let r = s.run("talk.openHit", &json!({"chat": row_id("sample", "r1"), "message": message}));
        assert!(r.is_err(), "{message:?}: {r:?}");
    }
    assert!(talk_jobs(&mut s).is_empty(), "nothing was asked");
    assert_eq!(s.talk_chats.open, before, "the window stays as it was");
    done(s);
}

#[test]
fn a_hit_of_another_account_builds_its_row_with_that_account() {
    let (mut s, b) = two("talk-search-12");
    let ask = ask_of(&mut s, "budget");
    talk_jobs(&mut s);
    found(&mut s, &b, ask, vec![hit("b1", 77, "Budget B")], None, None);
    let group = s.talk_chats.search.as_ref().and_then(|x| x.groups.iter().find(|g| g.account == b)).expect("a group");
    assert_eq!(group.hits[0].token, "b1");
    // The row id of the hit is made with the group's account, not the open room's.
    let row = row_id(&group.account, &group.hits[0].token);
    s.run("talk.openHit", &json!({"chat": row.clone(), "message": "77"})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(
        matches!(&jobs[..], [
            talk::Job::Open { account: a1, room: Some(r1), .. },
            talk::Job::OpenAt { account: a2, room: r2, message: 77 },
        ] if *a1 == b && *a2 == b && r1 == "b1" && r2 == "b1"),
        "{jobs:?}"
    );
    assert_eq!(s.talk_chats.open.as_deref(), Some(row.as_str()));
    // Another account's token under the first account's name isn't listed.
    assert!(s.run("talk.openHit", &json!({"chat": row_id("sample", "b1"), "message": "77"})).is_err());
    done(s);
}

#[test]
fn talk_search_commands_refuse_junk_params() {
    let mut s = one("talk-search-13");
    for (id, p) in [
        ("talk.search", json!({})),
        ("talk.search", json!({"query": 5})),
        ("talk.search", json!({"query": ["a"]})),
        ("talk.search", json!({"query": "lunch", "here": "yes"})),
        ("talk.search", json!({"query": "lunch", "here": 1})),
        ("talk.openHit", json!({})),
        ("talk.openHit", json!({"chat": row_id("sample", "r1")})),
        ("talk.openHit", json!({"message": "5"})),
        ("talk.openHit", json!({"chat": 5, "message": "5"})),
        ("talk.openHit", json!({"chat": row_id("sample", "r1"), "message": 5})),
    ] {
        assert!(s.run(id, &p).is_err(), "{id} {p}");
    }
    assert!(talk_jobs(&mut s).is_empty() && s.talk_chats.search.is_none());
    for p in [json!(null), json!([]), json!("x"), json!({"query": {}, "here": [], "chat": {}, "message": []})] {
        for id in ["talk.search", "talk.searchMore", "talk.openHit"] {
            let _ = s.run(id, &p);
        }
    }
    // Without any account running, the commands say why.
    let mut idle = sample_session("talk-search-14");
    for id in ["talk.search", "talk.searchMore", "talk.openHit"] {
        assert!(idle.run(id, &json!({"query": "lunch", "chat": "a@b", "message": "5"})).is_err(), "{id}");
    }
    done(s);
    done(idle);
}

#[test]
fn a_search_nobody_answers_ends_in_an_error_not_in_waiting() {
    let (mut s, b) = two("talk-search-15");
    let ask = ask_of(&mut s, "lunch");
    talk_jobs(&mut s);
    // One answers, the other's worker never does.
    found(&mut s, "sample", ask, hits("r1", 1, 2), Some("20"), None);
    s.set_clock(NOW + 119, 0);
    s.tick();
    let busy = |s: &Session, account: &str| s.talk_chats.search.as_ref().and_then(|x| x.groups.iter().find(|g| g.account == account)).map(|g| g.busy);
    assert_eq!(busy(&s, &b), Some(true), "still waited for before the time");
    s.set_clock(NOW + 120, 0);
    s.tick();
    let search = s.talk_chats.search.as_ref().expect("a search");
    let g = search.groups.iter().find(|g| g.account == b).expect("a group");
    assert_eq!((g.busy, g.error.as_deref()), (false, Some(SEARCH_NO_ANSWER)));
    // The one that answered keeps its hits and its next page.
    let a = search.groups.iter().find(|g| g.account == "sample").expect("a group");
    assert!(a.error.is_none() && a.more && a.hits.len() == 2);
    // An answer that comes too late is dropped.
    found(&mut s, &b, ask, hits("b1", 9, 1), None, None);
    assert!(kept(&s, &b).is_empty());
    // A page asked and never answered ends the same way.
    assert!(s.run("talk.searchMore", &json!({})).unwrap()["asked"].as_bool().unwrap());
    talk_jobs(&mut s);
    s.set_clock(NOW + 240, 0);
    s.tick();
    let g = s.talk_chats.search.as_ref().and_then(|x| x.groups.iter().find(|g| g.account == "sample")).expect("a group");
    assert_eq!((g.busy, g.more, g.error.as_deref()), (false, false, Some(SEARCH_NO_ANSWER)));
    assert_eq!(g.hits.len(), 2, "what was found stays");
    done(s);
}
