// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: links to the user's Nextcloud files kept with a draft and sent with the
//! message. A draft's copy keeps one header per link made (never its password); reopened, its
//! links are read again on their server (only one of the user's own), or stay unverified while
//! it can't be reached; sent, the message carries the block of links (before the signature and
//! the original) and none of the headers, in the Outbox and signed alike; a failed or unverified
//! link asks first, and the passwords of the links sent are left to remind, one per group.

use quatrelle_mime::{LINK_HEADER, LINKS_CLASS, LinkHeader, QUOTE_CLASS, SIGNATURE_CLASS, link_headers};
use quatrelle_model::NextcloudError;
use quatrelle_model::job::cloud::{self, LinkId, LinkRights, SharedLink};

use super::cloud_links::{SERVER, allowed, attach_links, cloud_jobs, ev, made, signed_in, started};
use super::*;
use crate::LinkState;

const PASSWORD: &str = "Quiet-River-42";

/// The source of the message with `subject` in the sample account's `folder`.
fn raw_in(s: &mut Session, folder: &str, subject: &str) -> (MessageKey, String) {
    s.run("folder.open", &json!({"account": "sample", "folder": folder})).unwrap();
    let key = s.list.iter().find(|m| m.subject == subject).map(|m| m.key.clone()).unwrap_or_else(|| panic!("{subject} in {folder}"));
    let raw = String::from_utf8_lossy(&s.store.as_ref().unwrap().read_body(&key).unwrap()).to_string();
    (key, raw)
}

/// New mail to someone, about `subject`, with one link made (`/Plans/site.pdf`, share 7), saved.
pub(super) fn saved_with_a_link(name: &str, subject: &str) -> Session {
    let mut s = started(name, allowed());
    s.run("compose.update", &json!({"to": "someone@example.org", "subject": subject, "body": "Here it is"})).unwrap();
    let (_, asks) = attach_links(&mut s, &["/Plans/site.pdf"]);
    made(&mut s, asks[0], "/Plans/site.pdf", 7);
    s.run("compose.saveDraft", &json!({})).unwrap();
    s
}

/// The draft `subject` closed, then opened again from Drafts.
pub(super) fn reopened(s: &mut Session, subject: &str) {
    s.compose = None;
    let (key, _) = raw_in(s, "Drafts", subject);
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
}

fn checks(jobs: &[cloud::Job]) -> Vec<(u64, LinkId)> {
    jobs.iter()
        .filter_map(|j| match j {
            cloud::Job::Check { ask, link, .. } => Some((*ask, link.clone())),
            _ => None,
        })
        .collect()
}

fn site() -> LinkId {
    LinkId { id: 7, token: "tok7".into(), path: "/Plans/site.pdf".into() }
}

#[test]
fn a_saved_draft_carries_its_links_and_no_password() {
    let mut s = started("cloud-draft-saved", allowed());
    s.run("compose.update", &json!({"to": "someone@example.org", "subject": "Plans", "body": "Here"})).unwrap();
    let r = s
        .run("compose.attachCloud", &json!({"account": "sample", "paths": ["/Plans/site.pdf", "/b.pdf"], "as": "link", "password": PASSWORD}))
        .unwrap();
    assert_eq!(r["links"].as_array().map(Vec::len), Some(2));
    let asks: Vec<u64> = cloud_jobs(&mut s)
        .into_iter()
        .filter_map(|j| match j {
            cloud::Job::Share { ask, .. } => Some(ask),
            _ => None,
        })
        .collect();
    // One made, the other still on its way.
    made(&mut s, asks[0], "/Plans/site.pdf", 7);
    s.run("compose.saveDraft", &json!({})).unwrap();
    let (_, raw) = raw_in(&mut s, "Drafts", "Plans");
    let (kept, refused) = link_headers(raw.as_bytes());
    let want = LinkHeader {
        account: "sample".into(),
        origin: SERVER.into(),
        id: 7,
        token: "tok7".into(),
        path: "/Plans/site.pdf".into(),
        name: "site.pdf".into(),
        size: None,
    };
    assert_eq!((kept, refused), (vec![want], 0));
    assert!(!raw.contains(PASSWORD), "never its password");
    let saved: Vec<bool> = s.compose.as_ref().unwrap().links.iter().map(|l| l.saved).collect();
    assert_eq!(saved, [true, false], "only the link the copy carries is saved");
    done(s);
}

#[test]
fn a_reopened_draft_checks_its_links_and_shows_the_servers_rights() {
    let mut s = saved_with_a_link("cloud-draft-reopened", "Plans");
    s.take_jobs();
    reopened(&mut s, "Plans");
    let l = s.compose.as_ref().unwrap().links[0].clone();
    assert_eq!(
        (l.account.as_str(), l.path.as_str(), l.name.as_str(), &l.state, l.saved),
        ("sample", "/Plans/site.pdf", "site.pdf", &LinkState::Unverified, true)
    );
    assert_eq!(l.shared.as_ref().map(|x| &x.at), Some(&site()));
    assert_eq!(l.password, None);
    let jobs = cloud_jobs(&mut s);
    let [(ask, link)] = &checks(&jobs)[..] else { panic!("one Check: {jobs:?}") };
    assert_eq!((link, l.ask), (&site(), Some(*ask)));
    // The server's word: its rights now.
    let rights = LinkRights { edit: true, no_download: false, expires: Some("2031-01-31".into()), note: String::new() };
    let shared = SharedLink { at: site(), rights: rights.clone(), protected: true };
    s.apply(ev(cloud::Event::Checked { ask: *ask, account: "sample".into(), result: Ok(shared.clone()) }));
    let l = &s.compose.as_ref().unwrap().links[0];
    assert_eq!((&l.state, l.shared.as_ref(), l.ask), (&LinkState::Ready, Some(&shared), None));
    done(s);
}

#[test]
fn a_link_of_an_unknown_server_is_dropped_and_said() {
    let mut s = saved_with_a_link("cloud-draft-unknown", "Plans");
    // The account's Nextcloud is another server now: the draft's link isn't one of the user's.
    s.run("nextcloud.settings", &json!({"account": "sample", "server": "https://other.example.net"})).unwrap();
    s.take_jobs();
    reopened(&mut s, "Plans");
    assert!(s.compose.as_ref().unwrap().links.is_empty());
    assert!(checks(&cloud_jobs(&mut s)).is_empty(), "nothing asked of any server");
    assert!(s.notices.iter().any(|n| n.text == "A link of this draft couldn't be taken back"), "{:?}", s.notices);
    done(s);
}

#[test]
fn offline_a_reopened_link_stays_unverified_and_is_saved_again_as_is() {
    let mut s = saved_with_a_link("cloud-draft-offline", "Plans");
    let (_, first) = raw_in(&mut s, "Drafts", "Plans");
    s.compose = None;
    // Quatrelle opened again, its Nextcloud not reached (nothing said what it offers).
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    let mut s2 = Session::open(Some(Store::open(root).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    s2.take_jobs();
    reopened(&mut s2, "Plans");
    let l = s2.compose.as_ref().unwrap().links[0].clone();
    assert_eq!((&l.state, l.ask, l.shared.as_ref().map(|x| &x.at)), (&LinkState::Unverified, None, Some(&site())));
    assert!(checks(&cloud_jobs(&mut s2)).is_empty(), "not signed in: nothing asked");
    // Saved again as it is.
    s2.run("compose.update", &json!({"body": "Here it is, again"})).unwrap();
    s2.run("compose.saveDraft", &json!({})).unwrap();
    let (_, again) = raw_in(&mut s2, "Drafts", "Plans");
    assert_eq!(link_headers(again.as_bytes()), link_headers(first.as_bytes()), "its header written again as it was");
    let r = s2.run("compose.send", &json!({})).unwrap();
    assert_eq!(r["check"], json!([{"kind": "linksUnverified", "count": 1}]));
    done(s2);
}

#[test]
fn a_checked_link_that_is_gone_fails() {
    let mut s = saved_with_a_link("cloud-draft-gone", "Plans");
    s.take_jobs();
    reopened(&mut s, "Plans");
    let [(ask, _)] = checks(&cloud_jobs(&mut s))[..] else { panic!("one Check") };
    s.apply(ev(cloud::Event::Checked {
        ask,
        account: "sample".into(),
        result: Err(NextcloudError::Refused { status: 404, message: "Not found".into() }),
    }));
    assert_eq!(s.compose.as_ref().unwrap().links[0].state, LinkState::Failed("This link is gone".into()));
    // Tried again and away: unverified again, not failed.
    let local = s.compose.as_ref().unwrap().links[0].local;
    s.compose.as_mut().unwrap().links[0].state = LinkState::Unverified;
    s.run("compose.retryLink", &json!({"link": local})).unwrap();
    let [(ask, _)] = checks(&cloud_jobs(&mut s))[..] else { panic!("one Check") };
    s.apply(ev(cloud::Event::Checked { ask, account: "sample".into(), result: Err(NextcloudError::Network("cut".into())) }));
    let l = &s.compose.as_ref().unwrap().links[0];
    assert_eq!((&l.state, l.ask), (&LinkState::Unverified, None));
    s.run("compose.retryLink", &json!({"link": local})).unwrap();
    let [(ask, _)] = checks(&cloud_jobs(&mut s))[..] else { panic!("one Check") };
    s.apply(ev(cloud::Event::Checked { ask, account: "sample".into(), result: Err(NextcloudError::Gone) }));
    assert_eq!(s.compose.as_ref().unwrap().links[0].state, LinkState::Failed("This link is gone".into()));
    done(s);
}

#[test]
fn the_sent_message_has_the_block_and_no_link_header() {
    // Text: the block after what was written, before the signature's `-- `.
    let mut s = saved_with_a_link("cloud-sent-block", "Plans");
    s.run("compose.update", &json!({"body": "Here it is\n\n-- \nAna"})).unwrap();
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let (_, raw) = raw_in(&mut s, "Sent", "Plans");
    assert!(!raw.contains(LINK_HEADER), "{raw}");
    let text = quatrelle_mime::parse(raw.as_bytes()).unwrap().text;
    let (block, sig) = (text.find("Files shared as links:").expect("the block"), text.find("\nAna").expect("the signature"));
    assert!(text.find("Here it is").unwrap() < block && block < sig, "{text}");
    assert!(text.contains(&format!("site.pdf: {SERVER}/s/tok7")), "{text}");

    // HTML: before the signature and the original of a reply.
    signed_in(&mut s, allowed());
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let call = key_of(&s, "Open call: winter group show");
    s.run("list.open", &call).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    s.take_jobs();
    let c = s.compose.as_mut().unwrap();
    c.set_text(format!("Thanks\n\n{}", quatrelle_mime::rich::SIGNATURE));
    c.signature_html = "<p>Ana Example</p>".into();
    let (_, asks) = attach_links(&mut s, &["/Plans/site.pdf"]);
    made(&mut s, asks[0], "/Plans/site.pdf", 8);
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let (_, raw) = raw_in(&mut s, "Sent", "Re: Open call: winter group show");
    assert!(!raw.contains(LINK_HEADER));
    let html = quatrelle_mime::html_body(raw.as_bytes()).expect("HTML");
    let at = |what: &str| html.find(what).unwrap_or_else(|| panic!("{what} in {html}"));
    let block = at(&format!("class=\"{LINKS_CLASS}\""));
    assert!(at("Thanks") < block && block < at(&format!("class=\"{SIGNATURE_CLASS}\"")) && block < at(&format!("class=\"{QUOTE_CLASS}\"")), "{html}");
    assert!(html.contains(&format!("<a href=\"{SERVER}/s/tok8\">site.pdf</a>")), "{html}");
    let text = quatrelle_mime::parse(raw.as_bytes()).unwrap().text;
    assert!(text.find("Files shared as links:").unwrap() < text.find("winter group show").unwrap(), "before the original: {text}");
    done(s);
}

#[test]
fn the_outbox_keeps_the_block_and_no_header() {
    let mut s = Session::open(Some(temp("cloud-outbox")), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap();
    s.take_jobs();
    let account = s.accounts[0].config.id.clone();
    s.run("nextcloud.settings", &json!({"account": account, "server": SERVER})).unwrap();
    let server = s.account(&account).unwrap().config.nextcloud.clone().unwrap();
    s.apply(Event::NextcloudSignedIn { account: account.clone(), server, user: Some("zoe".into()), error: None });
    let caps = quatrelle_model::NextcloudCaps { links: allowed(), ..quatrelle_model::NextcloudCaps::default() };
    s.apply(Event::NextcloudChecked { account: account.clone(), caps: Some(caps), error: None, token_user: None });
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ann@example.org", "subject": "Later", "body": "Hi", "sendAfter": NOW + 3600})).unwrap();
    s.take_jobs();
    s.run("compose.attachCloud", &json!({"account": account, "paths": ["/a.pdf"], "as": "link"})).unwrap();
    let ask = cloud_jobs(&mut s)
        .into_iter()
        .find_map(|j| match j {
            cloud::Job::Share { ask, .. } => Some(ask),
            _ => None,
        })
        .unwrap();
    let shared = SharedLink { at: LinkId { id: 3, token: "tok3".into(), path: "/a.pdf".into() }, ..SharedLink::default() };
    s.apply(ev(cloud::Event::Shared { ask, account: account.clone(), result: Ok(shared) }));
    assert_eq!(s.run("compose.send", &json!({})).unwrap()["sendAfter"], NOW + 3600);
    let (owner, item) = s.outbox.first().cloned().unwrap();
    let raw = String::from_utf8_lossy(&s.store.as_ref().unwrap().outbox_raw(&owner, item.id).unwrap()).to_string();
    assert!(!raw.contains(LINK_HEADER), "{raw}");
    assert!(quatrelle_mime::parse(raw.as_bytes()).unwrap().text.contains(&format!("a.pdf: {SERVER}/s/tok3")), "{raw}");
    let _ = std::fs::remove_dir_all(s.store.as_ref().unwrap().root());
}

#[test]
fn a_failed_link_asks_before_sending_and_is_left_out() {
    let mut s = started("cloud-send-failed", allowed());
    s.run("compose.update", &json!({"to": "someone@example.org", "subject": "Plans", "body": "Here"})).unwrap();
    let (_, asks) = attach_links(&mut s, &["/a.pdf", "/b.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 1);
    s.apply(ev(cloud::Event::Shared {
        ask: asks[1],
        account: "sample".into(),
        result: Err(NextcloudError::Refused { status: 403, message: "no".into() }),
    }));
    let r = s.run("compose.send", &json!({})).unwrap();
    assert_eq!(r["check"], json!([{"kind": "linksFailed", "names": ["b.pdf"]}]));
    assert!(s.compose.is_some(), "held");
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let (_, raw) = raw_in(&mut s, "Sent", "Plans");
    let text = quatrelle_mime::parse(raw.as_bytes()).unwrap().text;
    assert!(text.contains("a.pdf: ") && !text.contains("b.pdf"), "{text}");
    done(s);
}

#[test]
fn an_unverified_link_asks_before_sending() {
    let mut s = started("cloud-send-unverified", allowed());
    s.run("compose.update", &json!({"to": "someone@example.org", "subject": "Plans", "body": "Here"})).unwrap();
    let (_, asks) = attach_links(&mut s, &["/a.pdf", "/b.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 1);
    made(&mut s, asks[1], "/b.pdf", 2);
    for l in &mut s.compose.as_mut().unwrap().links {
        l.state = LinkState::Unverified;
    }
    let r = s.run("compose.send", &json!({})).unwrap();
    assert_eq!(r["check"], json!([{"kind": "linksUnverified", "count": 2}]));
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let (_, raw) = raw_in(&mut s, "Sent", "Plans");
    let text = quatrelle_mime::parse(raw.as_bytes()).unwrap().text;
    assert!(text.contains(&format!("a.pdf: {SERVER}/s/tok1")) && text.contains(&format!("b.pdf: {SERVER}/s/tok2")), "{text}");
    done(s);
}

#[test]
fn links_sent_with_a_password_leave_one_reminder_per_group() {
    let mut s = started("cloud-send-reminders", allowed());
    s.run("compose.update", &json!({"to": "someone@example.org", "subject": "Plans", "body": "Here"})).unwrap();
    let mut asks = Vec::new();
    for (paths, password) in
        [(json!(["/a.pdf", "/b.pdf"]), json!(PASSWORD)), (json!(["/c.pdf"]), json!("Bright-Stone-77")), (json!(["/d.pdf"]), json!(null))]
    {
        s.run("compose.attachCloud", &json!({"account": "sample", "paths": paths, "as": "link", "password": password})).unwrap();
        asks.extend(cloud_jobs(&mut s).into_iter().filter_map(|j| match j {
            cloud::Job::Share { ask, path, .. } => Some((ask, path)),
            _ => None,
        }));
    }
    for (n, (ask, path)) in asks.iter().enumerate() {
        made(&mut s, *ask, path, n as u64 + 1);
    }
    assert!(s.cloud.reminders.is_empty(), "not before it goes");
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let got: Vec<(Vec<String>, String)> = s.cloud.reminders.iter().map(|r| (r.names.clone(), r.password.0.to_string())).collect();
    assert_eq!(
        got,
        [(vec!["a.pdf".to_string(), "b.pdf".to_string()], PASSWORD.to_string()), (vec!["c.pdf".to_string()], "Bright-Stone-77".to_string())]
    );
    let (_, raw) = raw_in(&mut s, "Sent", "Plans");
    assert!(!raw.contains(PASSWORD) && !raw.contains("Bright-Stone-77"), "{raw}");
    done(s);
}

#[test]
fn a_signed_message_carries_the_block_inside() {
    let mut s = sample_session("cloud-signed");
    // Riley's certificate (the sample account's address), as the S/MIME tests import it.
    s.clock.now = 1_792_900_000;
    let testdata = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../smime/testdata");
    let p12 = testdata.join("riley-aes.p12");
    s.run("security.import", &json!({"path": p12.display().to_string(), "password": "secret"})).unwrap();
    s.take_jobs();
    let riley = quatrelle_smime::read_p12(&std::fs::read(&p12).unwrap(), "secret").unwrap();
    s.apply(Event::Identity { account: "sample".into(), chain: riley.chain, older: Vec::new(), for_reading: false, error: None });
    signed_in(&mut s, allowed());
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@posteo.example", "subject": "Plans", "body": "Here"})).unwrap();
    s.take_jobs();
    let (_, asks) = attach_links(&mut s, &["/a.pdf"]);
    made(&mut s, asks[0], "/a.pdf", 1);
    let sent = s.run("compose.send", &json!({"checked": true})).unwrap();
    assert!(sent.get("protecting").is_some(), "{sent}");
    let Some(Job::Protect { raw, sign, .. }) = s.take_jobs().into_iter().find(|j| matches!(j, Job::Protect { .. })) else { panic!("signed") };
    assert!(sign);
    let raw = String::from_utf8_lossy(&raw.0).to_string();
    assert!(!raw.contains(LINK_HEADER), "{raw}");
    assert!(quatrelle_mime::parse(raw.as_bytes()).unwrap().text.contains(&format!("a.pdf: {SERVER}/s/tok1")), "what is signed has the block: {raw}");
    done(s);
}
