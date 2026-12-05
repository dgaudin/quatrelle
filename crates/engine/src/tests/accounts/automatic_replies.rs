// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's automatic replies on its server (issue #330): what a save keeps of them.

use super::*;
use quatrelle_model::job::Vacation;

/// An account whose server has these replies, as read.
fn replying(name: &str, v: Vacation) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    // On Exchange (it keeps moments), in Paris (summer time from 2026-03-29 to 2026-10-25).
    s.accounts[0].config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    s.clock = quatrelle_model::dates::Clock::new(NOW, 7200).in_zone(quatrelle_model::zone::Zone::named("Europe/Paris"));
    s.apply(Event::Vacation { account: id.clone(), vacation: Some(v), error: None });
    (s, id)
}

/// The replies a save sends to the server.
fn sent(s: &mut Session) -> Vacation {
    match s.take_jobs().as_slice() {
        [Job::SetVacation { vacation, .. }] => vacation.clone(),
        other => panic!("{other:?}"),
    }
}

/// Outlook scheduled them from Friday 14:00 to Monday 08:30: saved with their days as they were,
/// they keep those times; they became all of Friday to the end of Monday. A day changed is a day.
#[test]
fn a_save_keeps_the_times_the_server_has_on_days_left_as_they_were() {
    let outlook = Vacation {
        enabled: true,
        text: "Away".into(),
        from: Some("2026-12-04".into()),
        until: Some("2026-12-07".into()),
        starts: Some("2026-12-04T14:00:00Z".into()),
        ends: Some("2026-12-07T08:30:00Z".into()),
        ..Default::default()
    };
    let (mut s, id) = replying("replies-times", outlook.clone());
    s.run("account.setVacation", &json!({"account": id, "enabled": false, "text": "Away", "from": "2026-12-04", "until": "2026-12-07"})).unwrap();
    let v = sent(&mut s);
    assert_eq!((v.starts.as_deref(), v.ends.as_deref()), (Some("2026-12-04T14:00:00Z"), Some("2026-12-07T08:30:00Z")));
    s.apply(Event::Vacation { account: id.clone(), vacation: Some(outlook), error: None });
    s.run("account.setVacation", &json!({"account": id, "text": "Away", "from": "2026-12-04", "until": "2026-12-08"})).unwrap();
    let v = sent(&mut s);
    // The new last day is a whole one, to its last second in Paris (winter: 22:59:59 UTC).
    assert_eq!(
        (v.starts.as_deref(), v.ends.as_deref(), v.until.as_deref()),
        (Some("2026-12-04T14:00:00Z"), Some("2026-12-08T22:59:59Z"), Some("2026-12-08"))
    );
}

/// What a save with these local days and times sends.
fn saved(s: &mut Session, id: &str, extra: serde_json::Value) -> Vacation {
    let mut p = json!({"account": id, "text": "Away"});
    for (k, v) in extra.as_object().into_iter().flatten() {
        p[k] = v.clone();
    }
    s.run("account.setVacation", &p).unwrap();
    sent(s)
}

/// Outlook shows 16:00 to 17:00 local: the moments are those in UTC, an hour (winter) or two
/// (summer) behind, as the zone had them on each day.
#[test]
fn local_days_and_times_become_utc_moments_across_summer_time() {
    let (mut s, id) = replying("replies-local", Default::default());
    let v = saved(&mut s, &id, json!({"from": "2026-12-05", "fromTime": "16:00", "until": "2026-12-06", "untilTime": "17:00"}));
    assert_eq!((v.starts.as_deref(), v.ends.as_deref()), (Some("2026-12-05T15:00:00Z"), Some("2026-12-06T16:00:00Z")));
    // Summer time begins on 2026-03-29 at 02:00: 12:00 that day is +2, the day before 12:00 is +1.
    let v = saved(&mut s, &id, json!({"from": "2026-03-28", "fromTime": "12:00", "until": "2026-03-29", "untilTime": "12:00"}));
    assert_eq!((v.starts.as_deref(), v.ends.as_deref()), (Some("2026-03-28T11:00:00Z"), Some("2026-03-29T10:00:00Z")));
    // And ends on 2026-10-25 at 03:00.
    let v = saved(&mut s, &id, json!({"from": "2026-10-24", "fromTime": "12:00", "until": "2026-10-25", "untilTime": "12:00"}));
    assert_eq!((v.starts.as_deref(), v.ends.as_deref()), (Some("2026-10-24T10:00:00Z"), Some("2026-10-25T11:00:00Z")));
    // A time that isn't on the half hour stays.
    let v = saved(&mut s, &id, json!({"from": "2026-12-05", "fromTime": "16:15", "until": "2026-12-06"}));
    assert_eq!(v.starts.as_deref(), Some("2026-12-05T15:15:00Z"));
}

/// A day without a time is all of it, in local time: from 00:00 to 23:59:59 (it was written in UTC,
/// 01:00 to 00:59 the next day in Paris).
#[test]
fn a_whole_day_is_local_midnight_to_the_last_second() {
    let (mut s, id) = replying("replies-whole", Default::default());
    let v = saved(&mut s, &id, json!({"from": "2026-12-05", "until": "2026-12-06"}));
    assert_eq!((v.starts.as_deref(), v.ends.as_deref()), (Some("2026-12-04T23:00:00Z"), Some("2026-12-06T22:59:59Z")));
    let v = saved(&mut s, &id, json!({"from": "2026-07-05", "until": "2026-07-06", "untilTime": "23:59"}));
    assert_eq!((v.starts.as_deref(), v.ends.as_deref()), (Some("2026-07-04T22:00:00Z"), Some("2026-07-06T21:59:59Z")));
    // No day, no moment.
    let v = saved(&mut s, &id, json!({}));
    assert_eq!((v.starts, v.ends), (None, None));
}

/// A moment goes back to the local day and time it came from.
#[test]
fn moments_go_back_to_local_days_and_times() {
    let clock = quatrelle_model::dates::Clock::new(NOW, 7200).in_zone(quatrelle_model::zone::Zone::named("Europe/Paris"));
    for (day, minutes, end) in
        [("2026-12-05", 16 * 60, false), ("2026-03-29", 12 * 60, true), ("2026-10-25", 16 * 60 + 15, false), ("2026-07-01", 0, false)]
    {
        let t = quatrelle_model::job::local_moment(day, minutes, end, &clock).unwrap();
        assert_eq!(quatrelle_model::job::local_parts(t, &clock), (day.to_string(), minutes));
    }
}

/// A time that isn't one is refused; the moments aren't set by it either.
#[test]
fn junk_times_are_refused() {
    let (mut s, id) = replying("replies-junk", Default::default());
    for bad in ["25:00", "12:60", "1200", "noon", "12:3", "-1:00", "12:00:00", "\u{e9}9:00"] {
        for k in ["fromTime", "untilTime"] {
            let r = s.run("account.setVacation", &json!({"account": id, "text": "Away", "from": "2026-12-05", "until": "2026-12-06", k: bad}));
            assert!(matches!(r, Err(CmdError::Params(_))), "{k} {bad}");
        }
    }
    assert!(s.take_jobs().is_empty());
    // The end before the start is refused too.
    let r = s.run(
        "account.setVacation",
        &json!({"account": id, "text": "Away", "from": "2026-12-05", "fromTime": "18:00", "until": "2026-12-05", "untilTime": "17:00"}),
    );
    assert!(matches!(r, Err(CmdError::Params(_))));
    // The replies' HTML goes to the server as given, capped.
    let v = saved(&mut s, &id, json!({"html": "<b>Away</b>", "externalHtml": "<i>Out</i>", "external": "Out"}));
    assert_eq!((v.html.as_deref(), v.external_html.as_deref()), (Some("<b>Away</b>"), Some("<i>Out</i>")));
    let v = saved(&mut s, &id, json!({"html": "x".repeat(300_000)}));
    assert_eq!(v.html.map(|h| h.len()), Some(200_000));
}

/// On an IMAP server, Quatrelle's Sieve script tests the moments too (issue #330: it compared the
/// days on the server's own clock): the local days and times become UTC moments as for Exchange,
/// the moments themselves are taken as given, and junk ones, or an end before the start, refused.
#[test]
fn an_imap_servers_replies_get_moments_too() {
    let mut s = Session::open(Some(temp("replies-sieve")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    assert!(s.account(&id).is_some_and(|a| a.config.is_imap()));
    s.clock = quatrelle_model::dates::Clock::new(NOW, 3600).in_zone(quatrelle_model::zone::Zone::named("Europe/Paris"));
    let v = saved(&mut s, &id, json!({"from": "2026-12-05", "fromTime": "16:00", "until": "2026-12-06"}));
    assert_eq!((v.starts.as_deref(), v.ends.as_deref()), (Some("2026-12-05T15:00:00Z"), Some("2026-12-06T22:59:59Z")));
    let v = saved(&mut s, &id, json!({"starts": "2026-12-05T15:00:30Z", "ends": "2026-12-07T08:00:00Z"}));
    assert_eq!((v.starts.as_deref(), v.ends.as_deref(), v.from), (Some("2026-12-05T15:00:30Z"), Some("2026-12-07T08:00:00Z"), None));
    for bad in [
        json!({"starts": "tomorrow"}),
        json!({"ends": "2026-12-05T25:00:00Z"}),
        json!({"starts": "2026-12-05"}),
        json!({"starts": "2026-12-07T08:00:00Z", "ends": "2026-12-05T15:00:00Z"}),
    ] {
        let mut p = bad.clone();
        p["account"] = json!(id);
        p["text"] = json!("Away");
        assert!(matches!(s.run("account.setVacation", &p), Err(CmdError::Params(_))), "{bad}");
    }
    assert!(s.take_jobs().is_empty());
}

/// An Exchange account's replies are asked for once it's connected, once (issue #330: the window
/// says while they're on, as Outlook does); an IMAP account's ManageSieve isn't asked at every
/// start, nor the sample mailbox.
#[test]
fn the_replies_are_asked_for_once_an_account_is_connected() {
    let mut s = Session::open(Some(temp("replies-at-start")), quatrelle_model::dates::Clock::new(NOW, 0));
    let imap = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    s.take_jobs();
    let online = || quatrelle_model::SyncStatus::Online { at: NOW };
    s.apply(Event::Status { account: imap.clone(), status: online() });
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::GetVacation { .. })), "not IMAP's at start");
    let asked = |jobs: &[Job]| jobs.iter().filter(|j| matches!(j, Job::GetVacation { account } if *account == id)).count();
    s.apply(Event::Status { account: id.clone(), status: online() });
    assert_eq!(asked(&s.take_jobs()), 1);
    s.apply(Event::Status { account: id.clone(), status: online() });
    assert_eq!(asked(&s.take_jobs()), 0, "asked once");
    // Read, then the connection lost and back: not asked again (File › Info asks when opened).
    s.apply(Event::Vacation { account: id.clone(), vacation: Some(Vacation::default()), error: None });
    s.apply(Event::Status { account: id.clone(), status: quatrelle_model::SyncStatus::Offline });
    s.apply(Event::Status { account: id.clone(), status: online() });
    assert_eq!(asked(&s.take_jobs()), 0, "not at every connection");
}
