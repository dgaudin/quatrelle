// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: files of the user's own Nextcloud attached to the message being written, as a
//! public link or as a copy: the link asked then ready, links made together, copies within the
//! 25 MB, links taken off when the message goes (removed, discarded, closed unsaved, a window gone
//! before its link came), a message with a link never empty, Send waiting, an unshare that failed
//! kept and tried again, and what the server forbids.

use quatrelle_model::job::Secret;
use quatrelle_model::job::cloud::{self, CloudEntry, LinkId, LinkPolicy, LinkRights, Listing, MAX_LINKS, SharedLink};
use quatrelle_model::{NextcloudCaps, NextcloudError};

use super::*;
use crate::{CLOUD_UNSHARES, LinkState};

const SERVER: &str = "https://cloud.example.org";

fn allowed() -> LinkPolicy {
    LinkPolicy { allowed: true, ..LinkPolicy::default() }
}

/// The sample account signed in to its Nextcloud, whose links follow `policy`.
fn signed_in(s: &mut Session, policy: LinkPolicy) {
    s.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    let server = s.account("sample").unwrap().config.nextcloud.clone().unwrap();
    s.apply(Event::NextcloudSignedIn { account: "sample".into(), server, user: Some("ana".into()), error: None });
    s.apply(Event::NextcloudChecked {
        account: "sample".into(),
        caps: Some(NextcloudCaps { links: policy, ..NextcloudCaps::default() }),
        error: None,
    });
    s.take_jobs();
}

/// New mail, with the sample account's Nextcloud signed in.
fn started(name: &str, policy: LinkPolicy) -> Session {
    let mut s = sample_session(name);
    signed_in(&mut s, policy);
    s.run("mail.new", &json!({})).unwrap();
    s.take_jobs();
    s
}

fn cloud_jobs(s: &mut Session) -> Vec<cloud::Job> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Cloud { job } => Some(job),
            _ => None,
        })
        .collect()
}

fn ev(e: cloud::Event) -> Event {
    Event::Cloud { event: e }
}

fn link_of(path: &str, id: u64) -> SharedLink {
    SharedLink { at: LinkId { id, token: format!("tok{id}"), path: path.into() }, rights: LinkRights::default(), protected: false }
}

/// Attach `paths` as links: the locals and the asks of their `Share` jobs.
fn attach_links(s: &mut Session, paths: &[&str]) -> (Vec<u64>, Vec<u64>) {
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
fn made(s: &mut Session, ask: u64, path: &str, id: u64) {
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
    assert!(matches!(&cloud_jobs(&mut s)[..], [cloud::Job::List { ask, path, .. }] if *ask == list && path == "/Plans"));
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
        assert_eq!(password, &Some(Secret("Quiet-River-42".into())));
        assert!(label == "a.pdf" || label == "b.pdf", "no subject: the file's name");
    }
    let links = &s.compose.as_ref().unwrap().links;
    assert_eq!(links[0].group, links[1].group);
    assert!(links.iter().all(|l| l.password == Some(Secret("Quiet-River-42".into()))));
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
    s2.apply(Event::NextcloudChecked { account: "sample".into(), caps: caps.clone(), error: None });
    assert_eq!(unshared(&cloud_jobs(&mut s2)), vec![1, 2]);
    answer(&mut s2, &links[0], Ok(()));
    assert_eq!(s2.cloud.unshares.len(), 1, "done, it goes");
    // Thirty days on, the rest is given up.
    s2.set_clock(NOW + 31 * 86_400, 0);
    s2.apply(Event::NextcloudChecked { account: "sample".into(), caps, error: None });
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
    let r = s.run("compose.attachCloud", &json!({"account": "sample", "paths": (0..21).map(|i| format!("/g{i}")).collect::<Vec<_>>(), "as": "copy"}));
    assert!(matches!(&r, Err(CmdError::Params(_))), "at most 20 paths a call: {r:?}");
    done(s);
}
