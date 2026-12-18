// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: File › Info › Nextcloud. The server's address saved (one that isn't a Nextcloud
//! server's over https kept out, and left in its box); then Sign in, Cancel while the browser is
//! waited for, the other way with a user name and a password (sent once, never kept), Sign out;
//! and what the server lacks, or what went wrong, said there.

use std::cell::RefCell;
use std::rc::Rc;

use quatrelle_engine::model::{Job, NextcloudCaps, NextcloudError};

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 900.0);
const SERVER: &str = "https://cloud.example.org";
const SAMPLE: &str = quatrelle_engine::sample::SAMPLE_ACCOUNT;
/// What the tests type as a password: no one's.
const TYPED: &str = "not-a-real-password";

type Jobs = Rc<RefCell<Vec<Job>>>;

/// A backend that keeps the jobs it is given.
struct Recorder(Jobs);

impl crate::Backend for Recorder {
    fn submit(&mut self, job: Job) {
        self.0.borrow_mut().push(job);
    }
    fn poll(&mut self) -> Vec<MailEvent> {
        Vec::new()
    }
}

/// The sample's File › Info at its Nextcloud section; the jobs kept.
fn info(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, Jobs) {
    let (mut a, dir) = app(name);
    let jobs: Jobs = Rc::new(RefCell::new(Vec::new()));
    a.backend = Box::new(Recorder(jobs.clone()));
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    super::super::tour::open_at(&mut a, crate::backstage::Page::Info, "nextcloud");
    frame_sized(&ctx, &mut a, vec![], SIZE);
    (a, dir, ctx, jobs)
}

fn click(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("{label} isn't drawn"));
    click_at(ctx, a, at, 1, SIZE);
}

fn drawn(ctx: &egui::Context, a: &mut MailApp, label: &str) -> bool {
    settled_text_at(ctx, a, label, SIZE).is_some()
}

/// The sample account's Nextcloud server, as kept.
fn server(a: &MailApp) -> Option<String> {
    a.session.account(SAMPLE).and_then(|x| x.config.nextcloud.clone())
}

/// What is typed in the address box.
fn type_address(ctx: &egui::Context, text: &str) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(("info-nextcloud", SAMPLE)), text.to_string()));
}

/// No server yet: its address to type, nothing to sign in to. An address that isn't a Nextcloud
/// server's over https is refused, and stays typed; one that is is kept, and the server asked
/// what it offers.
#[test]
fn the_server_is_saved_once_its_an_address_over_https() {
    let (mut a, dir, ctx, jobs) = info("nextcloud-address");
    assert!(drawn(&ctx, &mut a, "Nextcloud") && drawn(&ctx, &mut a, "Server address"));
    assert!(!drawn(&ctx, &mut a, "Sign in") && !drawn(&ctx, &mut a, "Not signed in"));
    type_address(&ctx, "http://cloud.example.org");
    click(&ctx, &mut a, "Save");
    assert_eq!(server(&a), None, "not over https");
    let typed: Option<String> = ctx.data(|d| d.get_temp(egui::Id::unique(("info-nextcloud", SAMPLE))));
    assert_eq!(typed.as_deref(), Some("http://cloud.example.org"), "left in its box");
    type_address(&ctx, SERVER);
    click(&ctx, &mut a, "Save");
    assert_eq!(server(&a).as_deref(), Some(SERVER));
    assert!(jobs.borrow().iter().any(|j| matches!(j, Job::NextcloudCheck { .. })), "asked what it offers");
    assert!(drawn(&ctx, &mut a, "Not signed in"));
    let _ = std::fs::remove_dir_all(dir);
}

/// With a server: Sign in opens the browser's sign-in, Cancel stops waiting for it; signed in,
/// who is said, and Sign out forgets it. What the server lacks, and what went wrong, are said.
#[test]
fn the_section_signs_in_and_out() {
    let (mut a, dir, ctx, jobs) = info("nextcloud-sign-in");
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == SAMPLE) {
        x.config.nextcloud = Some(SERVER.into());
    }
    assert!(drawn(&ctx, &mut a, "Not signed in") && drawn(&ctx, &mut a, "Another way: user name and password…"));
    click(&ctx, &mut a, "Sign in");
    assert!(jobs.borrow().iter().any(|j| matches!(j, Job::NextcloudSignIn { .. })));
    assert!(drawn(&ctx, &mut a, "Waiting for the browser…"));
    click(&ctx, &mut a, "Cancel");
    assert!(jobs.borrow().iter().any(|j| matches!(j, Job::NextcloudCancelSignIn { .. })));
    assert!(drawn(&ctx, &mut a, "Not signed in"));
    a.session.nextcloud.accounts.entry(SAMPLE.into()).or_default().caps =
        Some(NextcloudCaps { talk: false, event_rooms: false, ..Default::default() });
    assert!(drawn(&ctx, &mut a, "Talk isn't installed on this Nextcloud server"));
    a.session.nextcloud.accounts.entry(SAMPLE.into()).or_default().error = Some(NextcloudError::SignIn);
    assert!(drawn(&ctx, &mut a, "Sign in to Nextcloud again"));
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == SAMPLE) {
        x.config.nextcloud_user = Some("Ana Lima".into());
    }
    assert!(drawn(&ctx, &mut a, "Signed in as Ana Lima"));
    // Revoked at the server: signing in again is offered beside Sign out, and replaces it.
    let asked = |jobs: &Jobs| jobs.borrow().iter().filter(|j| matches!(j, Job::NextcloudSignIn { .. })).count();
    let before = asked(&jobs);
    click(&ctx, &mut a, "Sign in");
    assert_eq!(asked(&jobs), before + 1);
    assert!(drawn(&ctx, &mut a, "Cancel") && drawn(&ctx, &mut a, "Signed in as Ana Lima"));
    click(&ctx, &mut a, "Cancel");
    a.session.nextcloud.accounts.entry(SAMPLE.into()).or_default().error = None;
    assert!(!drawn(&ctx, &mut a, "Sign in"), "signed in, and the server takes it");
    click(&ctx, &mut a, "Sign out");
    assert!(jobs.borrow().iter().any(|j| matches!(j, Job::NextcloudSignOut { .. })));
    let _ = std::fs::remove_dir_all(dir);
}

/// The other way: a window for a user name and a password, Sign in once both are typed. The
/// password goes once, as the command's param, and the window keeps nothing of it, nor says it.
#[test]
fn the_password_window_sends_once_and_keeps_nothing() {
    let (mut a, dir, ctx, jobs) = info("nextcloud-password");
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == SAMPLE) {
        x.config.nextcloud = Some(SERVER.into());
    }
    click(&ctx, &mut a, "Another way: user name and password…");
    let Some(Dialog::NextcloudPassword(f)) = a.ui.dialog.as_mut() else { panic!("the window opened") };
    f.login = "ana".into();
    f.password = quatrelle_engine::model::Secret::from(TYPED);
    let said = format!("{:?}", a.ui.dialog);
    assert!(!said.contains(TYPED), "never in its Debug: {said}");
    settled_text_at(&ctx, &mut a, "Sign in to Nextcloud", SIZE).expect("its title");
    // Its own Sign in, the dialog's (drawn over the section's).
    click(&ctx, &mut a, "Sign in");
    assert!(a.ui.dialog.is_none(), "closed");
    let sent: Vec<(String, String)> = jobs
        .borrow()
        .iter()
        .filter_map(|j| match j {
            Job::NextcloudSignInPassword { login, password, .. } => Some((login.clone(), password.0.to_string())),
            _ => None,
        })
        .collect();
    assert_eq!(sent, vec![("ana".to_string(), TYPED.to_string())], "once");
    let kept = ctx.data(|d| d.get_temp::<egui::text_edit::TextEditState>(egui::Id::unique("nextcloud-password")));
    assert!(kept.is_none(), "the box's state is gone");
    let _ = std::fs::remove_dir_all(dir);
}

/// The organization's sign-in accepted by the server: who it is said in File › Info, without a
/// button, and "Not signed in" isn't there while the token is taken.
#[test]
fn file_info_shows_the_organization_sign_in() {
    let (mut a, dir, ctx, _jobs) = info("nextcloud-org-sign-in");
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == SAMPLE) {
        x.config.nextcloud = Some(SERVER.into());
    }
    assert!(drawn(&ctx, &mut a, "Not signed in"));
    let caps = NextcloudCaps { talk: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: SAMPLE.into(), caps: Some(caps), error: None, token_user: Some("ana".into()) });
    assert!(drawn(&ctx, &mut a, "Signed in with your organization's sign-in as ana"));
    assert!(!drawn(&ctx, &mut a, "Not signed in"));
    assert!(!drawn(&ctx, &mut a, "Sign in") && !drawn(&ctx, &mut a, "Sign out"), "no button");
    let _ = std::fs::remove_dir_all(dir);
}

/// The question about the account's own Nextcloud server says it is Nextcloud, and what the
/// sign-in could reach there.
#[test]
fn the_trust_question_names_nextcloud() {
    let (mut a, dir) = app("nextcloud-trust-question");
    if let Some(x) = a.session.accounts.iter_mut().find(|x| x.config.id == SAMPLE) {
        x.config.nextcloud = Some(SERVER.into());
    }
    let ctx = egui::Context::default();
    a.ui.dialog = Some(Dialog::TrustDomain { account: SAMPLE.into(), site: "example.org".into() });
    let email = a.session.account(SAMPLE).map(|x| x.config.email.clone()).unwrap_or_default();
    let said = format!("Use the sign-in of {email} on the Nextcloud server example.org? That server could then reach your mail with it too.");
    assert!(settled_text_at(&ctx, &mut a, &said, SIZE).is_some(), "the question names the Nextcloud server");
    let _ = std::fs::remove_dir_all(dir);
}

/// The account's Nextcloud says where Client Push stands, once the Talk worker told: a line for
/// each state, none while nothing is known.
#[test]
fn nextcloud_card_says_the_instant_notifications_state() {
    use quatrelle_engine::model::pim::talk::{Event as TalkEvent, PushState};
    let (mut a, dir, ctx, _jobs) = info("nextcloud-push-state");
    a.session.run("nextcloud.settings", &json!({"account": SAMPLE, "server": SERVER})).unwrap();
    a.session.apply(MailEvent::NextcloudSignedIn { account: SAMPLE.into(), server: SERVER.into(), user: Some("ana".into()), error: None });
    let caps = NextcloudCaps { talk: true, chat: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: SAMPLE.into(), caps: Some(caps), error: None, token_user: None });
    assert!(!drawn(&ctx, &mut a, "Instant notifications: connected"), "nothing known yet");
    let cases = [
        (PushState::Connected, "Instant notifications: connected"),
        (PushState::NotOffered, "Instant notifications: not offered by the server"),
        (PushState::Reconnecting, "Instant notifications: reconnecting"),
        (PushState::Refused, "Instant notifications: refused by the server"),
    ];
    for (state, text) in cases {
        a.session.apply(MailEvent::Talk { event: TalkEvent::Push { account: SAMPLE.into(), state } });
        assert!(drawn(&ctx, &mut a, text), "{text}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
