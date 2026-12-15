// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests from the final review of the Nextcloud files: copies past four at a time wait
//! their turn, a link that may still be open is kept to be taken off, a reopened draft's links
//! don't hold Send, a link becomes a copy only when the copy is there, a link to take off is
//! written before it is asked, and the default end keeps within the server's days.

use quatrelle_model::NextcloudError;
use quatrelle_model::job::cloud::{self, LinkId, LinkPolicy, MAX_TRANSFERS};

use super::cloud_drafts::{reopened, saved_with_a_link};
use super::cloud_links::{allowed, attach_links, cloud_jobs, ev, made, started};
use super::*;
use crate::{CLOUD_UNSHARES, LinkState};

fn fetch_asks(jobs: &[cloud::Job]) -> Vec<(u64, String)> {
    jobs.iter()
        .filter_map(|j| match j {
            cloud::Job::Fetch { ask, path, .. } => Some((*ask, path.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn twelve_copies_all_arrive_four_at_a_time() {
    let mut s = started("cloud-copies-queue", allowed());
    let paths: Vec<String> = (0..12).map(|i| format!("/Plans/f{i}.pdf")).collect();
    let r = s.run("compose.attachCloud", &json!({"account": "sample", "paths": paths, "as": "copy"})).unwrap();
    assert_eq!(r["copies"], 12);
    let mut running = fetch_asks(&cloud_jobs(&mut s));
    assert_eq!(running.len(), MAX_TRANSFERS, "only four go at once");
    let mut answered = 0;
    while let Some((ask, path)) = running.pop() {
        let name = path.rsplit('/').next().unwrap_or_default().to_string();
        s.apply(ev(cloud::Event::Fetched { ask, account: "sample".into(), result: Ok((name, b"%PDF".to_vec())) }));
        answered += 1;
        running.extend(fetch_asks(&cloud_jobs(&mut s)));
        assert!(running.len() <= MAX_TRANSFERS, "{} at once", running.len());
    }
    assert_eq!(answered, 12);
    assert_eq!(s.compose.as_ref().unwrap().attachments.len(), 12, "every copy arrived");
    assert_ne!(s.registry().get("compose.send").and_then(|c| (c.enabled)(&s)), Some("files from Nextcloud are being attached"));
    done(s);
}

#[test]
fn a_link_left_open_is_kept_to_be_taken_off_not_said_gone() {
    let mut s = started("cloud-left-open", allowed());
    let (locals, asks) = attach_links(&mut s, &["/a.pdf"]);
    let open = LinkId { id: 9, token: "tok9".into(), path: "/a.pdf".into() };
    let why = "couldn't be taken off: remove it in Nextcloud";
    let result = Err(NextcloudError::LinkLeftOpen { link: open.clone(), message: why.into() });
    s.apply(ev(cloud::Event::Shared { ask: asks[0], account: "sample".into(), result }));
    assert_eq!(s.cloud.unshares.iter().map(|u| &u.link).collect::<Vec<_>>(), vec![&open]);
    let kept = std::fs::read_to_string(s.store.as_ref().unwrap().root().join(CLOUD_UNSHARES)).unwrap();
    assert!(kept.contains("tok9"), "{kept}");
    assert!(matches!(&s.compose.as_ref().unwrap().links[0].state, LinkState::Failed(t) if t.contains("remove it in Nextcloud")));
    assert_eq!(locals.len(), 1);
    // The window gone before the answer: kept all the same.
    let (_, asks) = attach_links(&mut s, &["/b.pdf"]);
    s.run("compose.discard", &json!({})).unwrap();
    let other = LinkId { id: 10, token: "tok10".into(), path: "/b.pdf".into() };
    let result = Err(NextcloudError::LinkLeftOpen { link: other.clone(), message: why.into() });
    s.apply(ev(cloud::Event::Shared { ask: asks[0], account: "sample".into(), result }));
    assert!(s.cloud.unshares.iter().any(|u| u.link == other));
    done(s);
}

#[test]
fn a_change_that_left_a_link_open_keeps_it_to_be_taken_off() {
    let mut s = started("cloud-left-open-set", allowed());
    let (locals, asks) = attach_links(&mut s, &["/a.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 3);
    let at = s.compose.as_ref().unwrap().links[0].shared.clone().unwrap().at;
    let asked = json!({"link": locals[0], "edit": false, "download": false, "expires": null, "note": "Read before Friday"});
    s.run("compose.linkRights", &asked).unwrap();
    let jobs = cloud_jobs(&mut s);
    let ask = jobs.iter().find_map(|j| if let cloud::Job::Set { ask, .. } = j { Some(*ask) } else { None }).unwrap();
    let result = Err(NextcloudError::LinkLeftOpen { link: at.clone(), message: "couldn't be taken off: remove it in Nextcloud".into() });
    s.apply(ev(cloud::Event::Set { ask, account: "sample".into(), result }));
    assert!(s.cloud.unshares.iter().any(|u| u.link == at), "{:?}", s.cloud.unshares);
    let l = &s.compose.as_ref().unwrap().links[0];
    assert!(l.shared.is_none() && matches!(l.state, LinkState::Failed(_)), "{l:?}");
    done(s);
}

#[test]
fn a_reopened_drafts_links_being_checked_dont_hold_send() {
    let mut s = saved_with_a_link("cloud-send-reopened", "Plans");
    s.take_jobs();
    reopened(&mut s, "Plans");
    let l = &s.compose.as_ref().unwrap().links[0];
    assert!(l.ask.is_some() && l.state == LinkState::Unverified, "{l:?}");
    let busy = s.registry().get("compose.send").and_then(|c| (c.enabled)(&s));
    assert_ne!(busy, Some("links are being made"), "the server may not answer for a while");
    // The send asks about the link not checked.
    let r = s.run("compose.send", &json!({})).unwrap();
    assert_eq!(r["check"], json!([{"kind": "linksUnverified", "count": 1}]));
    done(s);
}

#[test]
fn a_link_becomes_a_copy_only_when_the_copy_is_there() {
    let mut s = started("cloud-link-copy-late", allowed());
    let (locals, asks) = attach_links(&mut s, &["/a.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 3);
    s.run("compose.linkToCopy", &json!({"link": locals[0]})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Fetch { ask, .. }] = &jobs[..] else { panic!("only a Fetch, no Unshare yet: {jobs:?}") };
    assert_eq!(s.compose.as_ref().unwrap().links.len(), 1, "still a link while the copy comes");
    assert!(s.run("compose.linkToCopy", &json!({"link": locals[0]})).is_err(), "not asked twice");
    // The copy fails: still a link, said, and the link not taken off.
    s.notices.clear();
    s.apply(ev(cloud::Event::Fetched { ask: *ask, account: "sample".into(), result: Err(NextcloudError::Network("cut".into())) }));
    assert_eq!(s.compose.as_ref().unwrap().links.len(), 1);
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("couldn't be copied")), "{:?}", s.notices);
    assert!(cloud_jobs(&mut s).is_empty());
    // Again, and the copy comes: the link goes.
    s.run("compose.linkToCopy", &json!({"link": locals[0]})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Fetch { ask, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    s.apply(ev(cloud::Event::Fetched { ask: *ask, account: "sample".into(), result: Ok(("a.pdf".into(), b"%PDF".to_vec())) }));
    let c = s.compose.as_ref().unwrap();
    assert_eq!((c.links.len(), c.attachments.len()), (0, 1));
    let jobs = cloud_jobs(&mut s);
    assert!(matches!(&jobs[..], [cloud::Job::Unshare { link, .. }] if link.id == 3), "{jobs:?}");
    done(s);
}

#[test]
fn a_link_to_take_off_is_written_before_it_is_asked() {
    let mut s = started("cloud-unshare-first", allowed());
    let (locals, asks) = attach_links(&mut s, &["/a.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 3);
    s.run("compose.removeLink", &json!({"link": locals[0]})).unwrap();
    // Quatrelle closing here, before any answer, leaves it in the file.
    let file = s.store.as_ref().unwrap().root().join(CLOUD_UNSHARES);
    let kept = std::fs::read_to_string(&file).unwrap();
    assert!(kept.contains("tok3"), "{kept}");
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Unshare { link, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    s.apply(ev(cloud::Event::Unshared { account: "sample".into(), link: link.clone(), result: Ok(()) }));
    assert!(s.cloud.unshares.is_empty());
    assert!(!std::fs::read_to_string(&file).unwrap().contains("tok3"));
    done(s);
}

#[test]
fn the_default_end_keeps_a_day_within_a_server_that_requires_one() {
    let policy = LinkPolicy { allowed: true, expire_days: Some(30), expire_enforced: true, ..LinkPolicy::default() };
    let s = started("cloud-default-end", policy);
    let today = quatrelle_model::dates::today(&s.clock);
    assert_eq!(s.cloud_default_rights("sample").expires, Some(quatrelle_model::dates::day_string(today + 29)));
    // A server that only suggests days is followed to the letter.
    let policy = LinkPolicy { allowed: true, expire_days: Some(30), ..LinkPolicy::default() };
    let s2 = started("cloud-default-end-soft", policy);
    assert_eq!(s2.cloud_default_rights("sample").expires, Some(quatrelle_model::dates::day_string(today + 30)));
    done(s);
    done(s2);
}

/// A server that proposes a password for every new link (without requiring one): a link made
/// without the rights window (a big file put up, a copy made a link) gets one drawn, as the
/// window would have proposed.
#[test]
fn a_password_the_server_proposes_is_drawn_for_a_link_made_without_the_window() {
    let policy = LinkPolicy { allowed: true, password_asked: true, ..LinkPolicy::default() };
    let mut s = started("cloud-password-proposed", policy);
    let file = s.store.as_ref().unwrap().root().join("plans.bin");
    std::fs::write(&file, b"big").unwrap();
    s.run("compose.uploadAndLink", &json!({"path": file.to_string_lossy()})).unwrap();
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Upload { ask, .. }] = &jobs[..] else { panic!("one Upload: {jobs:?}") };
    s.apply(ev(cloud::Event::Uploaded { ask: *ask, account: "sample".into(), result: Ok("/Sent attachments/plans.bin".into()) }));
    let jobs = cloud_jobs(&mut s);
    let [cloud::Job::Share { password, .. }] = &jobs[..] else { panic!("one Share: {jobs:?}") };
    assert!(password.is_some(), "the link is made with a password");
    done(s);
}

/// A link that went with a message stays on the server, whatever a copy of its draft left
/// behind (on another computer, or a copy not removed) does: reopened and discarded, or its link
/// removed, it takes nothing off. The recipients have the link.
#[test]
fn a_link_sent_is_never_taken_off_by_a_copy_left_behind() {
    let mut s = saved_with_a_link("cloud-sent-stale", "Plans");
    let left = s.compose.clone().unwrap();
    assert!(left.links[0].saved);
    s.run("compose.send", &json!({"checked": true})).unwrap();
    s.take_jobs();
    let unshares = |s: &mut Session| cloud_jobs(s).into_iter().filter(|j| matches!(j, cloud::Job::Unshare { .. })).count();
    s.compose = Some(left.clone());
    s.run("compose.discard", &json!({})).unwrap();
    assert_eq!(unshares(&mut s), 0, "discarded");
    s.compose = Some(left.clone());
    s.run("compose.removeLink", &json!({"link": left.links[0].local})).unwrap();
    assert_eq!(unshares(&mut s), 0, "its link removed");
    assert!(s.cloud.unshares.is_empty(), "nor kept to take off later");
    done(s);
}
