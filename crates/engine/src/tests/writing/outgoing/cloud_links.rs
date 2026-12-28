// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: files of the user's own Nextcloud attached to the message being written, as a
//! public link or as a copy: the link asked then ready, links made together, copies within the
//! 25 MB, links taken off when the message goes (removed, discarded, closed unsaved, a window gone
//! before its link came), a message with a link never empty, Send waiting, an unshare that failed
//! kept and tried again, and what the server forbids; a link's rights and password changed and
//! checked against the server's rules, a link made a copy and back, a big file put up then
//! linked, and no password ever serialized.

use quatrelle_model::dates::{day_string, today};
use quatrelle_model::job::Secret;
use quatrelle_model::job::cloud::{self, CloudEntry, LINK_LOOSER, LinkId, LinkPolicy, LinkRights, Listing, MAX_LINKS, PasswordChange, SharedLink};
use quatrelle_model::{NextcloudCaps, NextcloudError};

use super::*;
use crate::{CLOUD_UNSHARES, LinkState, PasswordReminder};

mod finding;

pub(super) const SERVER: &str = "https://cloud.example.org";

pub(super) fn allowed() -> LinkPolicy {
    LinkPolicy { allowed: true, ..LinkPolicy::default() }
}

/// The sample account signed in to its Nextcloud, whose links follow `policy`.
pub(super) fn signed_in(s: &mut Session, policy: LinkPolicy) {
    s.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    let server = s.account("sample").unwrap().config.nextcloud.clone().unwrap();
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server, user: Some("ana".into()), error: None });
    s.apply(Event::NextcloudChecked {
        account: "sample".into(),
        caps: Some(NextcloudCaps { links: policy, ..NextcloudCaps::default() }),
        error: None,
        token_user: None,
    });
    s.take_jobs();
}

/// New mail, with the sample account's Nextcloud signed in.
pub(super) fn started(name: &str, policy: LinkPolicy) -> Session {
    let mut s = sample_session(name);
    signed_in(&mut s, policy);
    s.run("mail.new", &json!({})).unwrap();
    s.take_jobs();
    s
}

pub(super) fn cloud_jobs(s: &mut Session) -> Vec<cloud::Job> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Cloud { job } => Some(job),
            _ => None,
        })
        .collect()
}

pub(super) fn ev(e: cloud::Event) -> Event {
    Event::Cloud { event: e }
}

fn link_of(path: &str, id: u64) -> SharedLink {
    SharedLink { at: LinkId { id, token: format!("tok{id}"), path: path.into() }, rights: LinkRights::default(), protected: false }
}

/// Attach `paths` as links: the locals and the asks of their `Share` jobs.
pub(super) fn attach_links(s: &mut Session, paths: &[&str]) -> (Vec<u64>, Vec<u64>) {
    let r = s.run("compose.attachCloud", &json!({"account": "sample", "paths": paths, "as": "link"})).unwrap();
    let locals = r["links"].as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).collect();
    let asks = cloud_jobs(s)
        .into_iter()
        .filter_map(|j| match j {
            cloud::Job::Share { ask, .. } => Some(ask),
            _ => None,
        })
        .collect();
    (locals, asks)
}

/// The link `ask` made on the server, as `id`.
pub(super) fn made(s: &mut Session, ask: u64, path: &str, id: u64) {
    s.apply(ev(cloud::Event::Shared { ask, account: "sample".into(), result: Ok(link_of(path, id)) }));
}

/// The ids of the `Unshare` jobs pushed.
fn unshared(jobs: &[cloud::Job]) -> Vec<u64> {
    let mut ids: Vec<u64> = jobs
        .iter()
        .filter_map(|j| match j {
            cloud::Job::Unshare { link, .. } => Some(link.id),
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn a_link_is_asked_then_ready() {
    let mut s = started("cloud-link-ready", allowed());
    s.run("compose.update", &json!({"subject": "Quote for the site"})).unwrap();
    // A listing says what the file is.
    let list = s.run("cloud.list", &json!({"account": "sample", "path": "/Plans"})).unwrap()["ask"].as_u64().unwrap();
    assert!(matches!(&cloud_jobs(&mut s)[..], [cloud::Job::List { ask, of: cloud::Place::Folder(path), .. }] if *ask == list && path == "/Plans"));
    let entry = CloudEntry {
        path: "/Plans/site.pdf".into(),
        name: "site.pdf".into(),
        size: Some(2048),
        writable: false,
        shareable: true,
        ..CloudEntry::default()
    };
    let listing = Listing { path: "/Plans".into(), entries: vec![entry], more: false };
    s.apply(ev(cloud::Event::Listed { ask: list, account: "sample".into(), result: Ok(listing.clone()) }));
    assert_eq!(s.cloud.listings.get(&list).and_then(|l| l.listing.clone()), Some(listing));

    let r = s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/Plans/site.pdf"], "as": "link"})).unwrap();
    let local = r["links"][0].as_u64().unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Share { ask, path, label, rights, password, .. }] = &jobs[..] else { panic!("one Share: {jobs:?}") };
    assert_eq!((path.as_str(), label.as_str(), rights, password), ("/Plans/site.pdf", "Quote for the site", &LinkRights::default(), &None));
    let l = s.compose.as_ref().unwrap().links[0].clone();
    assert_eq!(
        (l.local, l.name.as_str(), l.size, l.writable, &l.state, l.ask),
        (local, "site.pdf", Some(2048), false, &LinkState::Making, Some(*ask))
    );

    made(&mut s, *ask, "/Plans/site.pdf", 7);
    let l = &s.compose.as_ref().unwrap().links[0];
    assert_eq!((&l.state, l.shared.as_ref().map(|x| x.at.id), l.ask), (&LinkState::Ready, Some(7), None));
    // A second word on the same ask changes nothing.
    made(&mut s, *ask, "/Plans/site.pdf", 8);
    assert_eq!(s.compose.as_ref().unwrap().links[0].shared.as_ref().map(|x| x.at.id), Some(7));
    done(s);
}

#[test]
fn links_made_together_share_a_group_and_a_password() {
    let mut s = started("cloud-link-group", allowed());
    let r = s
        .run("compose.attachCloud", &json!({"account": "sample", "paths": ["/a.pdf", "/b.pdf"], "as": "link", "password": "Quiet-River-42"}))
        .unwrap();
    assert_eq!(r["links"].as_array().map(Vec::len), Some(2));
    let jobs = cloud_jobs(&mut s);
    assert_eq!(jobs.len(), 2);
    for j in &jobs {
        let cloud::Job::Share { password, label, .. } = j else { panic!("{j:?}") };
        assert_eq!(password, &Some(Secret::from("Quiet-River-42")));
        assert!(label == "a.pdf" || label == "b.pdf", "no subject: the file's name");
    }
    let links = &s.compose.as_ref().unwrap().links;
    assert_eq!(links[0].group, links[1].group);
    assert!(links.iter().all(|l| l.password == Some(Secret::from("Quiet-River-42"))));
    s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/c.pdf"], "as": "link"})).unwrap();
    let links = &s.compose.as_ref().unwrap().links;
    assert_ne!(links[2].group, links[0].group, "another call, another group");
    // Never serialized.
    let saved = serde_json::to_string(s.compose.as_ref().unwrap()).unwrap();
    assert!(!saved.contains("Quiet-River"), "the password stays in memory");
    done(s);
}

#[test]
fn a_copy_is_fetched_then_attached_within_the_limit() {
    let mut s = started("cloud-copy", allowed());
    let r = s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/Plans/site.pdf"], "as": "copy"})).unwrap();
    assert_eq!(r["copies"], 1);
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Fetch { ask, path, .. }] = &jobs[..] else { panic!("one Fetch: {jobs:?}") };
    assert_eq!(path, "/Plans/site.pdf");
    assert_eq!(
        s.registry().get("compose.send").and_then(|c| (c.enabled)(&s)),
        Some("files from Nextcloud are being attached"),
        "Send waits for the copy"
    );
    s.apply(ev(cloud::Event::Fetched { ask: *ask, account: "sample".into(), result: Ok(("../site.pdf".into(), b"%PDF-1.7".to_vec())) }));
    let c = s.compose.as_ref().unwrap();
    assert_eq!(c.attachments.len(), 1);
    assert_eq!((c.attachments[0].data.as_slice(), c.attachments[0].mime.as_str()), (b"%PDF-1.7".as_slice(), "application/pdf"));
    assert!(!c.attachments[0].name.contains('/'), "the name made safe: {}", c.attachments[0].name);
    assert_eq!(c.from_cloud, vec![(c.attachments[0].name.clone(), "sample".to_string(), "/Plans/site.pdf".to_string())]);
    assert!(c.links.is_empty());
    // The same answer again attaches nothing more.
    s.apply(ev(cloud::Event::Fetched { ask: *ask, account: "sample".into(), result: Ok(("site.pdf".into(), b"%PDF".to_vec())) }));
    assert_eq!(s.compose.as_ref().unwrap().attachments.len(), 1);
    done(s);
}

#[test]
fn a_copy_past_the_limit_is_said_not_attached() {
    let mut s = started("cloud-copy-big", allowed());
    s.run("compose.attach", &json!({"name": "big.bin", "data": vec![0u8; 1000]})).unwrap();
    s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/huge.bin"], "as": "copy"})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Fetch { ask, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    let data = vec![1u8; crate::ATTACH_MAX - 999];
    s.notices.clear();
    s.apply(ev(cloud::Event::Fetched { ask: *ask, account: "sample".into(), result: Ok(("huge.bin".into(), data)) }));
    assert_eq!(s.compose.as_ref().unwrap().attachments.len(), 1, "not attached");
    assert!(s.compose.as_ref().unwrap().from_cloud.is_empty());
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("huge.bin") && n.text.contains("25 MB")), "{:?}", s.notices);
    done(s);
}

#[test]
fn removing_a_link_unshares_it() {
    let mut s = started("cloud-remove", allowed());
    let (locals, asks) = attach_links(&mut s, &["/a.pdf", "/b.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 1);
    s.run("compose.removeLink", &json!({"link": locals[0]})).unwrap();
    assert_eq!(unshared(&cloud_jobs(&mut s)), vec![1]);
    assert_eq!(s.compose.as_ref().unwrap().links.len(), 1);
    // One still being made goes at once, and its link is taken off when it comes.
    s.run("compose.removeLink", &json!({"link": locals[1]})).unwrap();
    assert!(cloud_jobs(&mut s).is_empty());
    assert!(s.compose.as_ref().unwrap().links.is_empty());
    made(&mut s, asks[1], "/b.pdf", 2);
    assert_eq!(unshared(&cloud_jobs(&mut s)), vec![2]);
    assert!(s.run("compose.removeLink", &json!({"link": 999_999})).is_err());
    done(s);
}

#[test]
fn discarding_unshares_every_link() {
    let mut s = started("cloud-discard", allowed());
    let (_, asks) = attach_links(&mut s, &["/a.pdf", "/b.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 1);
    made(&mut s, asks[1], "/b.pdf", 2);
    s.compose.as_mut().unwrap().links[0].saved = true;
    s.run("compose.discard", &json!({})).unwrap();
    assert_eq!(unshared(&cloud_jobs(&mut s)), vec![1, 2], "saved copies go too");
    done(s);
}

#[test]
fn closing_without_saving_keeps_the_links_of_a_kept_copy() {
    let mut s = started("cloud-close", allowed());
    let (_, asks) = attach_links(&mut s, &["/a.pdf", "/b.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 1);
    made(&mut s, asks[1], "/b.pdf", 2);
    // Saving sets it (task 8 tests that): here, by hand.
    s.compose.as_mut().unwrap().links[0].saved = true;
    s.run("compose.close", &json!({"save": false})).unwrap();
    assert_eq!(unshared(&cloud_jobs(&mut s)), vec![2], "the saved one stays");
    done(s);
}

#[test]
fn a_link_arriving_for_a_closed_window_is_unshared() {
    let mut s = started("cloud-late", allowed());
    let (_, asks) = attach_links(&mut s, &["/a.pdf"]);
    s.run("compose.discard", &json!({})).unwrap();
    assert!(cloud_jobs(&mut s).is_empty(), "nothing to take off yet");
    made(&mut s, asks[0], "/a.pdf", 5);
    assert_eq!(unshared(&cloud_jobs(&mut s)), vec![5]);
    // An answer from another account's server to that ask is taken for nothing.
    let (_, asks) = {
        s.run("mail.new", &json!({})).unwrap();
        attach_links(&mut s, &["/b.pdf"])
    };
    s.apply(ev(cloud::Event::Shared { ask: asks[0], account: "other".into(), result: Ok(link_of("/b.pdf", 6)) }));
    assert!(cloud_jobs(&mut s).is_empty());
    assert_eq!(s.compose.as_ref().unwrap().links[0].state, LinkState::Making);
    done(s);
}

#[test]
fn a_message_with_a_link_is_never_empty() {
    let mut s = started("cloud-written", allowed());
    assert!(!s.compose_written());
    attach_links(&mut s, &["/a.pdf"]);
    assert!(s.compose_written());
    done(s);
}

#[test]
fn send_waits_while_a_link_is_made() {
    let mut s = started("cloud-send-waits", allowed());
    s.run("compose.update", &json!({"to": "someone@example.org", "subject": "Plans"})).unwrap();
    let send = |s: &Session| s.registry().get("compose.send").and_then(|c| (c.enabled)(s));
    let before = send(&s);
    let (_, asks) = attach_links(&mut s, &["/a.pdf"]);
    assert_eq!(send(&s), Some("links are being made"));
    s.apply(ev(cloud::Event::Shared {
        ask: asks[0],
        account: "sample".into(),
        result: Err(NextcloudError::Refused { status: 404, message: "gone".into() }),
    }));
    assert!(matches!(&s.compose.as_ref().unwrap().links[0].state, LinkState::Failed(t) if t.contains("404")));
    assert_eq!(send(&s), before, "a failed link holds nothing here (sending asks: task 8)");
    done(s);
}

#[test]
fn a_failed_unshare_is_kept_and_tried_again() {
    let mut s = started("cloud-unshare-later", allowed());
    let (_, asks) = attach_links(&mut s, &["/a.pdf", "/b.pdf", "/c.pdf"]);
    for (i, ask) in asks.iter().enumerate() {
        made(&mut s, *ask, &format!("/{}.pdf", ["a", "b", "c"][i]), i as u64 + 1);
    }
    s.run("compose.discard", &json!({})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let links: Vec<LinkId> = jobs
        .iter()
        .filter_map(|j| match j {
            cloud::Job::Unshare { link, .. } => Some(link.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 3);
    let answer = |s: &mut Session, link: &LinkId, result: Result<(), NextcloudError>| {
        s.apply(ev(cloud::Event::Unshared { account: "sample".into(), link: link.clone(), result }));
    };
    answer(&mut s, &links[0], Err(NextcloudError::Network("cut".into())));
    answer(&mut s, &links[1], Err(NextcloudError::Busy { retry_after: None }));
    answer(&mut s, &links[2], Err(NextcloudError::Refused { status: 403, message: "no".into() }));
    assert_eq!(s.cloud.unshares.len(), 2, "network and busy are kept, a refusal isn't");
    // The same failure again isn't kept twice.
    answer(&mut s, &links[0], Err(NextcloudError::Refused { status: 503, message: "later".into() }));
    assert_eq!(s.cloud.unshares.len(), 2);
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    let kept = std::fs::read_to_string(root.join(CLOUD_UNSHARES)).unwrap();
    assert!(kept.contains("tok1") && kept.contains("tok2") && !kept.contains("tok3"), "{kept}");

    // Read again by a new session; tried when the server's capabilities come.
    let store = Store::open(root.clone()).unwrap();
    let mut s2 = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    assert_eq!(s2.cloud.unshares.len(), 2);
    s2.take_jobs();
    signed_in(&mut s2, allowed());
    // signed_in took the jobs: check again.
    let caps = Some(NextcloudCaps { links: allowed(), ..NextcloudCaps::default() });
    s2.apply(Event::NextcloudChecked { account: "sample".into(), caps: caps.clone(), error: None, token_user: None });
    assert_eq!(unshared(&cloud_jobs(&mut s2)), vec![1, 2]);
    answer(&mut s2, &links[0], Ok(()));
    assert_eq!(s2.cloud.unshares.len(), 1, "done, it goes");
    // Thirty days on, the rest is given up.
    s2.set_clock(NOW + 31 * 86_400, 0);
    s2.apply(Event::NextcloudChecked { account: "sample".into(), caps, error: None, token_user: None });
    assert!(cloud_jobs(&mut s2).is_empty());
    assert!(s2.cloud.unshares.is_empty());
    let kept = std::fs::read_to_string(root.join(CLOUD_UNSHARES)).unwrap();
    assert!(!kept.contains("tok"), "{kept}");
    done(s2);
    done(s);
}

#[test]
fn links_are_refused_when_the_server_forbids_them() {
    let mut s = started("cloud-forbidden", LinkPolicy::default());
    let r = s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/a.pdf"], "as": "link"}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m.contains("link")), "{r:?}");
    assert!(cloud_jobs(&mut s).is_empty());
    // A copy still goes.
    s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/a.pdf"], "as": "copy"})).unwrap();
    assert_eq!(cloud_jobs(&mut s).len(), 1);
    // A server that requires a password gets one.
    let mut s2 = started("cloud-password", LinkPolicy { allowed: true, password_enforced: true, ..LinkPolicy::default() });
    let r = s2.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/a.pdf"], "as": "link"}));
    assert!(matches!(&r, Err(CmdError::Params(m)) if m.contains("password")), "{r:?}");
    s2.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/a.pdf"], "as": "link", "password": "Quiet-River-42"})).unwrap();
    // An account without a Nextcloud signed in has none.
    let r = s2.run("compose.attachCloud", &json!({"account": "nobody", "paths": ["/a.pdf"], "as": "copy"}));
    assert!(r.is_err(), "{r:?}");
    done(s);
    done(s2);
}

#[test]
fn the_twenty_first_link_is_refused() {
    let mut s = started("cloud-twenty", allowed());
    let paths: Vec<String> = (0..MAX_LINKS).map(|i| format!("/f{i}.pdf")).collect();
    s.run("compose.attachCloud", &json!({"account": "sample", "paths": paths, "as": "link"})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().links.len(), MAX_LINKS);
    s.take_jobs();
    let r = s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/one-more.pdf"], "as": "link"}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m.contains("20")), "{r:?}");
    assert!(cloud_jobs(&mut s).is_empty());
    let r = s.run("compose.attachCloud", &json!({"account": "sample", "paths": (0..51).map(|i| format!("/g{i}")).collect::<Vec<_>>(), "as": "copy"}));
    assert!(matches!(&r, Err(CmdError::Params(_))), "at most 50 paths a call: {r:?}");
    done(s);
}

/// Links last at most 30 days on this server.
fn thirty_days() -> LinkPolicy {
    LinkPolicy { allowed: true, expire_days: Some(30), expire_enforced: true, ..LinkPolicy::default() }
}

/// The day `days` from the session's today.
fn day_in(s: &Session, days: i64) -> String {
    day_string(today(&s.clock) + days)
}

/// The `Set` jobs pushed: their asks, rights and password changes.
fn sets(jobs: &[cloud::Job]) -> Vec<(u64, LinkRights, PasswordChange)> {
    jobs.iter()
        .filter_map(|j| match j {
            cloud::Job::Set { ask, rights, password, .. } => Some((*ask, rights.clone(), password.clone())),
            _ => None,
        })
        .collect()
}

/// One link to `/a.pdf` attached and made, as `id`: its local number.
fn one_ready(s: &mut Session, extra: Value, id: u64) -> u64 {
    let mut params = json!({"account": "sample", "paths": ["/a.pdf"], "as": "link"});
    if let (Some(p), Some(e)) = (params.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    let local = s.run("compose.attachCloud", &params).unwrap()["links"][0].as_u64().unwrap();
    let jobs = cloud_jobs(s);
    let [cloud::Job::Share { ask, .. }] = &jobs[..] else { panic!("one Share: {jobs:?}") };
    let mut link = link_of("/a.pdf", id);
    link.protected = extra.get("password").is_some();
    s.apply(ev(cloud::Event::Shared { ask: *ask, account: "sample".into(), result: Ok(link) }));
    local
}

#[test]
fn a_new_password_has_every_kind_of_character() {
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..1000 {
        let pw = crate::new_link_password().expect("the system has randomness");
        assert_eq!(pw.chars().count(), 20, "{pw:?}");
        assert!(pw.chars().any(|c| c.is_ascii_uppercase()), "{pw:?}");
        assert!(pw.chars().any(|c| c.is_ascii_lowercase()), "{pw:?}");
        assert!(pw.chars().any(|c| c.is_ascii_digit()), "{pw:?}");
        assert!(pw.chars().any(|c| c.is_ascii_punctuation()), "{pw:?}");
        assert!(pw.chars().all(|c| c.is_ascii_graphic() && !"0Oo1lI|".contains(c)), "{pw:?}");
        seen.insert(pw);
    }
    assert_eq!(seen.len(), 1000, "never the same twice");
}

#[test]
fn default_rights_follow_the_server() {
    let mut s = started("cloud-rights-default", thirty_days());
    let rights = s.cloud_default_rights("sample");
    // A day short of the server's days, which it counts from its own today (it may be behind).
    assert_eq!(rights, LinkRights { edit: false, no_download: false, expires: Some(day_in(&s, 29)), note: String::new() });
    s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/a.pdf"], "as": "link"})).unwrap();
    let jobs = cloud_jobs(&mut s);
    assert!(matches!(&jobs[..], [cloud::Job::Share { rights: r, .. }] if *r == rights), "{jobs:?}");
    // A server without days: no end.
    let plain = started("cloud-rights-default-none", allowed());
    assert_eq!(plain.cloud_default_rights("sample").expires, None);
    done(s);
    done(plain);
}

#[test]
fn rights_past_the_servers_limit_are_refused() {
    let mut s = started("cloud-rights-limit", thirty_days());
    let attach = |s: &mut Session, expires: Value, note: &str| {
        let rights = json!({"edit": false, "download": true, "expires": expires, "note": note});
        s.run("compose.attachCloud", &json!({"account": "sample", "paths": ["/a.pdf"], "as": "link", "rights": rights}))
    };
    let (later, past, last) = (day_in(&s, 31), day_in(&s, -1), day_in(&s, 30));
    for (expires, note) in [(json!(later), ""), (json!(past), ""), (Value::Null, ""), (json!("2027-02-30"), ""), (json!(last), &*"x".repeat(1001))] {
        let r = attach(&mut s, expires.clone(), note);
        assert!(matches!(&r, Err(CmdError::Params(_))), "{expires} / {} characters: {r:?}", note.len());
    }
    assert!(cloud_jobs(&mut s).is_empty());
    assert!(s.compose.as_ref().unwrap().links.is_empty());
    // The last day allowed, and a note of 1 000, go.
    let local = attach(&mut s, json!(last), &"x".repeat(1000)).unwrap()["links"][0].as_u64().unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Share { ask, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    made(&mut s, *ask, "/a.pdf", 4);
    // Changed later, the same rules.
    let r = s.run("compose.linkRights", &json!({"link": local, "edit": false, "download": true, "expires": day_in(&s, 31), "note": ""}));
    assert!(matches!(&r, Err(CmdError::Params(_))), "{r:?}");
    let r = s.run("compose.linkRights", &json!({"link": local, "edit": false, "download": true, "expires": null, "note": ""}));
    assert!(matches!(&r, Err(CmdError::Params(_))), "an end is required: {r:?}");
    assert!(cloud_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn an_enforced_password_cant_be_removed() {
    let mut s = started("cloud-password-kept", LinkPolicy { allowed: true, password_enforced: true, ..LinkPolicy::default() });
    let local = one_ready(&mut s, json!({"password": "Quiet-River-42"}), 9);
    let rights = |pw: Option<Value>| {
        let mut v = json!({"link": local, "edit": false, "download": true, "expires": null, "note": ""});
        if let Some(pw) = pw {
            v["password"] = pw;
        }
        v
    };
    let r = s.run("compose.linkRights", &rights(Some(Value::Null)));
    assert!(matches!(&r, Err(CmdError::Params(m)) if m.contains("password")), "{r:?}");
    let r = s.run("compose.linkRights", &rights(Some(json!(""))));
    assert!(r.is_err(), "an empty password is none: {r:?}");
    assert!(cloud_jobs(&mut s).is_empty());
    // Kept, or a new one: both go.
    s.run("compose.linkRights", &rights(None)).unwrap();
    assert!(matches!(&sets(&cloud_jobs(&mut s))[..], [(_, _, PasswordChange::Keep)]));
    done(s);
    // A server that doesn't require one lets it go.
    let mut s = started("cloud-password-gone", allowed());
    let local = one_ready(&mut s, json!({"password": "Quiet-River-42"}), 9);
    s.run("compose.linkRights", &json!({"link": local, "edit": false, "download": true, "expires": null, "note": "", "password": null})).unwrap();
    assert!(matches!(&sets(&cloud_jobs(&mut s))[..], [(_, _, PasswordChange::Remove)]));
    done(s);
}

#[test]
fn changing_rights_sends_one_set() {
    let mut s = started("cloud-rights-set", allowed());
    let local = one_ready(&mut s, json!({}), 7);
    let group = s.compose.as_ref().unwrap().links[0].group;
    let asked = json!({"link": local, "edit": false, "download": false, "expires": null, "note": "Read before Friday"});
    s.run("compose.linkRights", &asked).unwrap();
    let jobs = sets(&cloud_jobs(&mut s));
    let [(ask, rights, PasswordChange::Keep)] = &jobs[..] else { panic!("one Set: {jobs:?}") };
    let want = LinkRights { edit: false, no_download: true, expires: None, note: "Read before Friday".into() };
    assert_eq!(rights, &want);
    // Ready with its rights of before until the server answers; one change at a time.
    let l = s.compose.as_ref().unwrap().links[0].clone();
    assert_eq!((&l.state, l.shared.as_ref().map(|x| x.rights.clone())), (&LinkState::Ready, Some(LinkRights::default())));
    assert!(s.run("compose.linkRights", &asked).is_err());
    let mut changed = link_of("/a.pdf", 7);
    changed.rights = want.clone();
    s.apply(ev(cloud::Event::Set { ask: *ask, account: "sample".into(), result: Ok(changed) }));
    let l = s.compose.as_ref().unwrap().links[0].clone();
    assert_eq!((&l.state, l.shared.map(|x| x.rights), l.ask, l.group), (&LinkState::Ready, Some(want.clone()), None, group));
    assert_eq!(l.asked, Some(want.clone()), "asked again when tried again");

    // A new password: kept in memory with the piece, which leaves its group.
    s.run(
        "compose.linkRights",
        &json!({"link": local, "edit": false, "download": false, "expires": null, "note": "", "password": "Bright-Stone-77"}),
    )
    .unwrap();
    let jobs = sets(&cloud_jobs(&mut s));
    let [(ask, _, PasswordChange::Set(pw))] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!(pw.0.as_str(), "Bright-Stone-77");
    assert_eq!(s.compose.as_ref().unwrap().links[0].password, None, "not before the server took it");
    let mut protected = link_of("/a.pdf", 7);
    protected.protected = true;
    s.apply(ev(cloud::Event::Set { ask: *ask, account: "sample".into(), result: Ok(protected) }));
    let l = s.compose.as_ref().unwrap().links[0].clone();
    assert_eq!(l.password, Some(Secret::from("Bright-Stone-77")));
    assert_ne!(l.group, group);

    // Refused: the link keeps its rights, and the user is told.
    s.run("compose.linkRights", &json!({"link": local, "edit": false, "download": true, "expires": null, "note": ""})).unwrap();
    let ask = sets(&cloud_jobs(&mut s))[0].0;
    s.notices.clear();
    let refused = NextcloudError::Refused { status: 400, message: "password rule".into() };
    s.apply(ev(cloud::Event::Set { ask, account: "sample".into(), result: Err(refused) }));
    let l = s.compose.as_ref().unwrap().links[0].clone();
    assert_eq!((&l.state, l.shared.as_ref().map(|x| x.protected), l.ask), (&LinkState::Ready, Some(true), None));
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("a.pdf")), "{:?}", s.notices);

    // Made more open than asked, then taken off by the server's client: failed.
    s.run("compose.linkRights", &json!({"link": local, "edit": false, "download": false, "expires": null, "note": ""})).unwrap();
    let ask = sets(&cloud_jobs(&mut s))[0].0;
    s.apply(ev(cloud::Event::Set { ask, account: "sample".into(), result: Err(NextcloudError::Failed(LINK_LOOSER.into())) }));
    assert_eq!(s.compose.as_ref().unwrap().links[0].state, LinkState::Failed(LINK_LOOSER.into()));
    assert!(s.run("compose.linkRights", &asked).is_err(), "a failed link is tried again, not changed");
    done(s);

    // Editing is offered only for a file the user may change.
    let mut s = started("cloud-rights-edit", allowed());
    let local = one_ready(&mut s, json!({}), 8);
    s.compose.as_mut().unwrap().links[0].writable = false;
    let r = s.run("compose.linkRights", &json!({"link": local, "edit": true, "download": true, "expires": null, "note": ""}));
    assert!(matches!(&r, Err(CmdError::Params(_))), "{r:?}");
    assert!(cloud_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn a_failed_link_is_tried_again() {
    let mut s = started("cloud-retry", allowed());
    let (locals, asks) = attach_links(&mut s, &["/a.pdf"]);
    s.apply(ev(cloud::Event::Shared { ask: asks[0], account: "sample".into(), result: Err(NextcloudError::Network("cut".into())) }));
    assert!(matches!(s.compose.as_ref().unwrap().links[0].state, LinkState::Failed(_)));
    s.run("compose.retryLink", &json!({"link": locals[0]})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Share { ask, path, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!(path, "/a.pdf");
    assert_eq!(s.compose.as_ref().unwrap().links[0].state, LinkState::Making);
    made(&mut s, *ask, "/a.pdf", 2);
    assert_eq!(s.compose.as_ref().unwrap().links[0].state, LinkState::Ready);
    assert!(s.run("compose.retryLink", &json!({"link": locals[0]})).is_err(), "nothing to try again");
    done(s);
}

#[test]
fn a_link_becomes_a_copy_and_back() {
    let mut s = started("cloud-link-copy", allowed());
    let local = one_ready(&mut s, json!({}), 3);
    s.run("compose.linkToCopy", &json!({"link": local})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Fetch { ask, path, .. }] = &jobs[..] else { panic!("Fetch first: {jobs:?}") };
    assert_eq!(path.as_str(), "/a.pdf");
    s.apply(ev(cloud::Event::Fetched { ask: *ask, account: "sample".into(), result: Ok(("a.pdf".into(), b"%PDF".to_vec())) }));
    assert_eq!(s.compose.as_ref().unwrap().attachments.len(), 1);
    // The copy there, the link goes.
    let jobs = cloud_jobs(&mut s);
    assert!(matches!(&jobs[..], [cloud::Job::Unshare { link, .. }] if link.id == 3), "{jobs:?}");
    assert!(s.compose.as_ref().unwrap().links.is_empty());

    // A file of the computer has no link to become.
    s.run("compose.attach", &json!({"name": "mine.txt", "data": [104, 105]})).unwrap();
    let r = s.run("compose.copyToLink", &json!({"index": 1}));
    assert!(matches!(&r, Err(CmdError::Params(_))), "{r:?}");
    assert!(s.run("compose.copyToLink", &json!({"index": 7})).is_err());
    // The copy goes, a link comes.
    s.run("compose.copyToLink", &json!({"index": 0})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Share { path, rights, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((path.as_str(), rights), ("/a.pdf", &s.cloud_default_rights("sample")));
    let c = s.compose.as_ref().unwrap();
    assert_eq!(c.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["mine.txt"]);
    assert!(c.from_cloud.is_empty());
    assert_eq!((c.links.len(), &c.links[0].state), (1, &LinkState::Making));
    done(s);
}

#[test]
fn a_big_file_goes_up_then_is_linked_and_its_folder_kept() {
    let mut s = started("cloud-big", allowed());
    let file = s.store.as_ref().unwrap().root().join("site plans.bin");
    std::fs::write(&file, b"big").unwrap();
    let file = file.to_string_lossy().into_owned();
    let local = s.run("compose.uploadAndLink", &json!({"path": file})).unwrap()["link"].as_u64().unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Upload { ask, file: up, folder, .. }] = &jobs[..] else { panic!("one Upload: {jobs:?}") };
    assert_eq!((up.as_str(), folder.as_str()), (file.as_str(), "/Sent attachments"));
    let l = s.compose.as_ref().unwrap().links[0].clone();
    assert_eq!((l.local, l.name.as_str(), l.size, &l.state), (local, "site plans.bin", Some(3), &LinkState::Making));
    assert_eq!(s.registry().get("compose.send").and_then(|c| (c.enabled)(&s)), Some("links are being made"));

    // Put up under a numbered name: the folder is kept, and the link asked.
    let there = "/Sent attachments/site plans (2).bin";
    s.apply(ev(cloud::Event::Uploaded { ask: *ask, account: "sample".into(), result: Ok(there.into()) }));
    assert_eq!(s.prefs.cloud_upload_folders.get("sample").map(String::as_str), Some("/Sent attachments"));
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Share { ask, path, .. }] = &jobs[..] else { panic!("one Share: {jobs:?}") };
    assert_eq!(path, there);
    let l = s.compose.as_ref().unwrap().links[0].clone();
    assert_eq!((l.path.as_str(), l.name.as_str(), &l.state), (there, "site plans (2).bin", &LinkState::Making));
    made(&mut s, *ask, there, 11);
    assert_eq!(s.compose.as_ref().unwrap().links[0].state, LinkState::Ready);

    // The interface's language changed: the folder kept stays.
    s.cloud.words.folder = "Pièces jointes envoyées".into();
    s.run("compose.uploadAndLink", &json!({"path": file})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Upload { ask, folder, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!(folder, "/Sent attachments");
    s.apply(ev(cloud::Event::Uploaded { ask: *ask, account: "sample".into(), result: Err(NextcloudError::TooBig) }));
    assert!(matches!(s.compose.as_ref().unwrap().links[1].state, LinkState::Failed(_)));
    assert!(cloud_jobs(&mut s).is_empty());

    // Not a file, or a server without links: refused.
    let dir = s.store.as_ref().unwrap().root().to_string_lossy().into_owned();
    assert!(s.run("compose.uploadAndLink", &json!({"path": dir})).is_err());
    let mut forbidden = started("cloud-big-forbidden", LinkPolicy::default());
    let r = forbidden.run("compose.uploadAndLink", &json!({"path": file}));
    assert!(matches!(&r, Err(CmdError::Disabled(_))), "{r:?}");
    assert!(cloud_jobs(&mut forbidden).is_empty());

    // The folder last browsed is kept too.
    s.run("cloud.folder", &json!({"account": "sample", "path": "/Plans"})).unwrap();
    assert_eq!(s.prefs.cloud_folders.get("sample").map(String::as_str), Some("/Plans"));
    assert_eq!(s.cloud_folder("sample"), "/Plans");
    s.prefs.cloud_folders.insert("sample".into(), "/../etc".into());
    assert_eq!(s.cloud_folder("sample"), "/", "a folder kept that isn't one is the root");
    assert!(s.run("cloud.folder", &json!({"account": "sample", "path": "../etc"})).is_err());
    assert!(s.run("cloud.folder", &json!({"account": "nobody", "path": "/"})).is_err());
    done(forbidden);
    done(s);
}

#[test]
fn no_password_is_in_the_saved_session_or_prefs() {
    let mut s = started("cloud-no-password", allowed());
    let local = one_ready(&mut s, json!({"password": "Quiet-River-42"}), 5);
    s.run("compose.linkRights", &json!({"link": local, "edit": false, "download": true, "expires": null, "note": "", "password": "Bright-Stone-77"}))
        .unwrap();
    let jobs = cloud_jobs(&mut s);
    let job = serde_json::to_string(&jobs).unwrap();
    assert!(!job.contains("Bright-Stone"), "a job serializes it redacted");
    let ask = sets(&jobs)[0].0;
    let mut protected = link_of("/a.pdf", 5);
    protected.protected = true;
    s.apply(ev(cloud::Event::Set { ask, account: "sample".into(), result: Ok(protected) }));
    s.run("cloud.folder", &json!({"account": "sample", "path": "/Plans"})).unwrap();
    s.prefs.cloud_upload_folders.insert("sample".into(), "/Sent attachments".into());
    s.cloud.reminders.push(PasswordReminder { names: vec!["a.pdf".into()], password: Secret::from("Bright-Stone-77") });
    let saved = [serde_json::to_string(s.compose.as_ref().unwrap()).unwrap(), serde_json::to_string(&s.prefs).unwrap()];
    for text in &saved {
        assert!(!text.contains("Quiet-River") && !text.contains("Bright-Stone"), "never serialized");
    }
    assert!(saved[1].contains("cloudFolders") && saved[1].contains("cloudUploadFolders"));
    // A reminder is in memory only, until it's dismissed.
    assert!(s.run("cloud.dismissReminder", &json!({"index": 3})).is_err());
    s.run("cloud.dismissReminder", &json!({"index": 0})).unwrap();
    assert!(s.cloud.reminders.is_empty());
    done(s);
}
