// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft Graph's answers read as hostile JSON: folder pages (ids, names, parents, counts), a
//! listing's `@odata.nextLink` (followed only on the same server), a message's headers and marks,
//! a calendar event with its recurrence (written back and read again), a contact, calendars and
//! `calendarGroups`, and MailTips. Every id, name, list and count stays within its cap; a
//! recurrence Graph can't say is `None`, never half an event; a To Do list and task, a moment in
//! its zone, a repeat rule kept by its converted form; a colleague's `workingHours` in a
//! `getSchedule` answer, a few sane periods in a zone known by its name.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::MessageKey;
use quatrelle_net::graph;
use quatrelle_net::graph_pim::{card_of, event_json, event_of, list_of_fuzz, mailtips::mail_tips_read, moment_fuzz, recurrence_keeps_fuzz, recurrence_of, rrule_of, task_of_fuzz};
use serde_json::{json, Value};

/// The Graph endpoint the answers are for.
const BASE: &str = "https://graph.microsoft.com/v1.0";

fn check_folders(v: &Value, limit: usize) {
    let folders = graph::mailboxes_listed(v, limit);
    assert!(folders.len() <= limit, "{} folders", folders.len());
    for f in &folders {
        assert!(!f.id.is_empty());
        assert!(f.name.chars().count() <= 255, "{:?}", f.name);
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(v) = serde_json::from_slice::<Value>(data) else { return };
    // A folder page, the value itself and its `value` list.
    check_folders(&v, 5000);
    for item in v.get("value").and_then(Value::as_array).into_iter().flatten().take(256) {
        check_folders(item, 5000);
    }
    // A next page is followed only on the same server; another site's is no link at all.
    if let Some(next) = graph::next_link(BASE, &v) {
        let there = quatrelle_net::http::Url::parse(&next).expect("a next page the reader took");
        let base = quatrelle_net::http::Url::parse(BASE).expect("the base address");
        assert_eq!(there.origin(), base.origin(), "{next}");
    }
    assert!(graph::next_link(BASE, &json!({"@odata.nextLink": "https://evil.example/v1.0/me/messages"})).is_none());
    assert!(graph::next_link("not a url", &v).is_none());

    // An upload session's address: Microsoft's, over https, whatever the answer says.
    if let Some(to) = graph::upload_address(BASE, &v) {
        assert!(to.https && to.port == 443 && to.host.contains(".o"), "{}", to.origin());
        assert!(!to.path.contains(|c: char| c.is_whitespace() || c.is_control()));
    }

    // A message's marks, its header block and its list entry.
    let flags = graph::flags_of(&v);
    let said = flags.server_categories.as_deref().unwrap_or_default();
    assert!(said.len() <= 50 && said.iter().all(|k| quatrelle_model::is_keyword(k) && flags.has(k)), "{said:?}");
    let headers = graph::header_block_of(&v);
    assert!(headers.len() <= 1 << 20, "{} bytes of headers", headers.len());
    if let Some(parsed) = quatrelle_mime::parse(&headers) {
        assert!(parsed.subject.chars().count() <= 64 * 1024);
    }
    // The files it lists, as a search by their names reads them: a line each, so many and so long.
    let files = graph::files_named(v.get("attachments").or(Some(&v)).and_then(Value::as_array).map_or(&[], Vec::as_slice));
    assert!(files.chars().count() <= 66 * 1024 && files.lines().count() <= 1_000);
    let _summary = graph::summary_of(&v, MessageKey::default());
    let _ = graph::mailboxes_listed(&v, 0);

    // An event, its recurrence as an RRULE and back, and the event written as Graph has it.
    if let Some(e) = event_of(&v) {
        assert!(!e.uid.is_empty(), "an event with no uid");
        assert!(e.attendees.len() <= 500, "{} guests", e.attendees.len());
        assert!(e.end >= e.start, "{e:?}");
        assert!(e.categories.len() <= 20, "{} categories", e.categories.len());
        if let Some(rule) = &e.rrule {
            let back = recurrence_of(rule, e.start);
            assert!(back.is_some(), "{rule}");
            if let Some(back) = back {
                assert!(rrule_of(&back).is_some(), "{back}");
            }
        }
        let written = event_json(&e);
        if let Some(again) = event_of(&written) {
            assert_eq!(again.uid, e.uid);
            assert_eq!(again.summary, e.summary);
        }
    }
    // A contact as a card.
    let _ = card_of(&v);
    // A Microsoft To Do list and task as Graph gives them, a moment in its zone, and a repeat
    // rule kept or not by its converted form.
    list_of_fuzz(data);
    task_of_fuzz(data);
    moment_fuzz(data);
    recurrence_keeps_fuzz(data);
    // MailTips, each for an address and within their texts.
    let tips = mail_tips_read(&v);
    assert!(tips.len() <= quatrelle_model::scheduling::MAX_MAIL_TIPS);
    for t in &tips {
        assert!(t.email.contains('@') && t.email.len() <= 320);
    }
    if let Some(list) = v.get("mailTips") {
        let tips = mail_tips_read(&json!({"value": list}));
        assert!(tips.len() <= quatrelle_model::scheduling::MAX_MAIL_TIPS);
    }
    // A colleague's working hours, in the answer or in each person's entry of it.
    for entry in std::iter::once(&v).chain(v.get("value").and_then(Value::as_array).into_iter().flatten().take(64)) {
        if let Some(w) = quatrelle_net::graph_pim::scheduling::work_in(entry) {
            use quatrelle_model::pim::work_hours::{PERIODS_MAX, ZONE_NAME_MAX};
            assert!(!w.periods.is_empty() && w.periods.len() <= PERIODS_MAX, "{w:?}");
            assert!(w.periods.iter().all(|p| p.days != 0 && p.start < p.end && p.end <= 1440), "{w:?}");
            assert!(w.zone.name.as_ref().is_some_and(|n| !n.is_empty() && n.chars().count() <= ZONE_NAME_MAX), "{w:?}");
            let (from, to) = (1_794_787_200, 1_794_787_200 + 14 * 86_400);
            let spans = w.spans(from, to);
            assert!(spans.iter().all(|(a, b)| from <= *a && a < b && *b <= to), "{spans:?}");
            assert!(spans.windows(2).all(|p| p[0].1 <= p[1].0), "{spans:?}");
        }
    }
});
