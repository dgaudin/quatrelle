// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the files on screen are called.

use super::*;
use crate::webex::chat::tests::reading::row;

fn says(name: &str) -> (u16, Vec<(String, String)>) {
    let h = |k: &str, v: &str| (k.to_string(), v.to_string());
    (
        200,
        vec![
            h("Content-Disposition", &format!("attachment; filename=\"{name}\"")),
            h("Content-Type", "application/pdf"),
            h("Content-Length", "2100"),
        ],
    )
}

/// Asked once its message is shown, once, and kept with it: the next start has it from the copy.
#[test]
fn a_name_is_asked_when_shown_and_kept() {
    let mut h = sharing(&folder("named"));
    h.fake(|c| c.file = says("plan.pdf"));
    h.during(60);
    assert_eq!(h.asked_of_files(), [""; 0], "nobody looks at it");
    h.open("s0", true);
    h.settle();
    let told = h.told();
    assert_eq!(told_files(&told, "roof"), [("plan.pdf".to_string(), Some(2_100), Some("application/pdf".to_string()))]);
    assert_eq!(h.asked_of_files(), [format!("HEAD /v1/contents/{}", file_id("plan"))]);
    h.during(120);
    let mut h = h.again();
    h.open("s0", true);
    h.during(120);
    assert_eq!(h.asked_of_files().len(), 1, "pages read since don't take it back");
    assert!(row(&h.told(), "s0").is_some());
}

/// Hostile: a name that is a path, or that hides what it is, is a plain one.
#[test]
fn a_hostile_name_is_shown_plain() {
    for (said, name) in [("../../x.desktop", "x.desktop"), ("plan\u{202e}fdp.exe", "planfdp.exe")] {
        let mut h = sharing(&folder("hostile"));
        h.fake(|c| c.file = says(said));
        h.open("s0", true);
        h.settle();
        assert_eq!(told_files(&h.told(), "roof").first().map(|f| f.0.clone()), Some(name.to_string()));
    }
}

/// Hostile: an address elsewhere, or of the API and not a file's, is never asked.
#[test]
fn an_address_that_isnt_a_files_is_never_asked() {
    let mut h = harness(account(1));
    let id = file_id("plan");
    let addresses = [
        format!("http://127.0.0.1:9/v1/contents/{id}"),
        "{api}/people/me".to_string(),
        "{api}/contents/../people/me".to_string(),
        "{api}/contents/%2e%2e/people".to_string(),
        format!("{{api}}/contents/{id}/more"),
        format!("{{api}}/contents/{id}?x=1"),
        "{api}/contents/".to_string(),
        format!("{{api}}@evil.example/v1/contents/{id}"),
    ];
    let all: Vec<&str> = addresses.iter().map(String::as_str).collect();
    h.shares("roof", &all);
    h.read_first();
    h.open("s0", true);
    h.during(60);
    assert_eq!(h.calls().iter().filter(|c| c.starts_with("HEAD")).count(), 0, "{:?}", h.calls());
    assert_eq!(h.calls().iter().filter(|c| *c == "GET /v1/people/me").count(), 1);
}

/// A space full of files: the newest forty, twenty a minute, and never more than the minute allows in all.
#[test]
fn a_space_full_of_files_is_asked_little_by_little() {
    let mut h = harness(account(1));
    for n in 0..10 {
        let all: Vec<String> = (0..6).map(|i| format!("{{api}}/contents/{}", file_id(&format!("f{n}-{i}")))).collect();
        h.shares(&format!("m{n}"), &all.iter().map(String::as_str).collect::<Vec<_>>());
    }
    h.fake(|c| c.file = says("plan.pdf"));
    h.read_first();
    let before = h.calls().len();
    h.open("s0", true);
    h.during(59);
    assert_eq!(h.asked_of_files().len(), 20);
    assert!(h.calls().len() - before <= 45, "{}", h.calls().len() - before);
    h.during(600);
    assert_eq!(h.asked_of_files().len(), 40);
}

/// The antivirus is at it: asked for again as Webex says, three times at most. A file that fails says
/// nothing of the connection, and isn't asked for without end.
#[test]
fn a_name_that_doesnt_come_is_asked_seldom() {
    let mut h = sharing(&folder("scanned"));
    h.fake(|c| c.file = (423, vec![("Retry-After".into(), "20".into())]));
    h.open("s0", true);
    h.during(19);
    assert_eq!(h.asked_of_files().len(), 1);
    h.during(2);
    assert_eq!(h.asked_of_files().len(), 2);
    h.fake(|c| c.file = says("plan.pdf"));
    h.during(20);
    assert_eq!(told_files(&h.told(), "roof").len(), 1);
    for (status, most) in [(423, 3), (503, 1), (403, 1), (302, 1)] {
        let mut h = sharing(&folder("scanned"));
        h.fake(|c| c.file = (status, Vec::new()));
        h.open("s0", true);
        h.during(600);
        assert_eq!((h.asked_of_files().len(), super::status(&h.told())), (most, vec![]), "{status}");
    }
}
