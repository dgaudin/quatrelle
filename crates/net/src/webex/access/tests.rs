// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the sign-in the meetings and the chat share, over the fake server.

use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};

use quatrelle_model::{AccountConfig, WebexFields};
use serde_json::json;

use super::*;
use crate::fake_webex::{self, Chat, Data, REVOKED, SECRET, Server};
use crate::webex::{CallError, Client, Webex};
use crate::worker::MemoryCredentials;

/// A sign-in at the fake, whose refresh token is `r1`.
fn signed_in(server: &Server) -> (SharedAccess, Arc<MemoryCredentials>) {
    let creds = Arc::new(MemoryCredentials::default());
    creds.set_secret(&keyring(), SECRET_KEY, SECRET).unwrap();
    creds.set_secret(&keyring(), REFRESH_KEY, "r1").unwrap();
    let access = Access::shared("C1", creds.clone());
    locked(&access).token_url = format!("{}/access_token", server.base);
    (access, creds)
}

/// A server whose every renewal gives a new refresh token, the one before no longer working.
fn rotating() -> Server {
    fake_webex::serve(Data { rotate: true, latest: Some("r1".into()), chat: Some(Chat::new(json!({"id": "me"}))), ..Data::default() })
}

fn refreshes(server: &Server) -> usize {
    server.data.lock().unwrap().refreshes
}

fn kept(creds: &MemoryCredentials) -> Option<String> {
    creds.get_secret(&keyring(), REFRESH_KEY).map(|r| r.to_string())
}

/// Two threads whose token Webex refuses at the same time: one renewal, whose token both take. With a
/// sign-in each, the second would ask with the refresh token the first replaced, and be signed out.
#[test]
fn two_threads_refused_together_renew_the_token_once() {
    let server = rotating();
    let (access, creds) = signed_in(&server);
    Shared::new(access.clone()).bearer().unwrap();
    assert_eq!(refreshes(&server), 1);
    let together = Barrier::new(2);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                let mut mine = Shared::new(access.clone());
                mine.bearer().unwrap();
                // Both hold the same token as it is refused.
                together.wait();
                mine.refused();
                mine.bearer().unwrap();
            });
        }
    });
    assert_eq!(refreshes(&server), 2, "one more, for the two");
    assert_eq!(kept(&creds).as_deref(), Some("rotated-2"));
}

/// A refusal that comes late, of a token another thread renewed since, costs nothing.
#[test]
fn a_late_refusal_leaves_the_newer_token() {
    let server = rotating();
    let (access, _) = signed_in(&server);
    let (mut meetings, mut chat) = (Shared::new(access.clone()), Shared::new(access));
    meetings.bearer().unwrap();
    chat.bearer().unwrap();
    meetings.refused();
    meetings.bearer().unwrap();
    chat.refused();
    chat.bearer().unwrap();
    assert_eq!(refreshes(&server), 2);
}

/// The meetings and the chat, each with its own client: a token refused to one is renewed for both.
#[test]
fn a_meeting_and_a_space_go_with_one_token() {
    let server = rotating();
    let (access, _) = signed_in(&server);
    let mut meetings = Webex::sharing(access.clone());
    meetings.api.clone_from(&server.base);
    let mut chat = Client::new(&server.base, Shared::new(access));
    assert!(chat.get("rooms?max=100").is_ok());
    let fields = WebexFields { title: "Budget".into(), start: 1_793_610_000, end: 1_793_613_600, timezone: "Europe/Paris".into(), recurrence: None };
    server.data.lock().unwrap().refuse.push_back((401, json!({"message": "x"})));
    assert!(meetings.create("acme.webex.com", &fields, true).is_ok());
    assert!(chat.get("rooms?max=100").is_ok());
    assert_eq!(refreshes(&server), 2);
}

/// The lock isn't held while a request waits: another thread takes the token meanwhile.
#[test]
fn a_request_under_way_keeps_no_one_waiting() {
    let server = rotating();
    let (access, _) = signed_in(&server);
    let mut chat = Shared::new(access.clone());
    let answered = crate::webex::signed::<WebexError>(&mut chat, |_| {
        assert!(access.try_lock().is_ok(), "free while the request is made");
        Ok(crate::http::Response { status: 200, headers: Vec::new(), body: Vec::new(), head_at: None, url: None })
    });
    assert!(answered.is_ok());
}

#[test]
fn signing_out_and_in_again_leave_nothing_of_the_one_before() {
    let server = rotating();
    let (access, creds) = signed_in(&server);
    let mut chat = Shared::new(access.clone());
    chat.bearer().unwrap();
    locked(&access).sign_out();
    assert_eq!((kept(&creds), chat.bearer()), (None, Err(WebexError::SignIn)));
    server.data.lock().unwrap().latest = Some("s1".into());
    locked(&access).signed_in("s1").unwrap();
    chat.bearer().unwrap();
    assert_eq!((refreshes(&server), kept(&creds).as_deref()), (2, Some("rotated-2")));
}

/// A keychain that counts how many times it is read.
#[derive(Default)]
struct Read(MemoryCredentials, AtomicUsize);

impl Credentials for Read {
    fn get(&self, _: &AccountConfig) -> Option<Zeroizing<String>> {
        None
    }
    fn set(&self, _: &AccountConfig, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn delete(&self, _: &AccountConfig) {}
    fn get_smtp(&self, _: &AccountConfig) -> Option<Zeroizing<String>> {
        None
    }
    fn set_smtp(&self, _: &AccountConfig, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn delete_smtp(&self, _: &AccountConfig) {}
    fn get_secret(&self, account: &AccountConfig, what: &str) -> Option<Zeroizing<String>> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.get_secret(account, what)
    }
    fn set_secret(&self, account: &AccountConfig, what: &str, secret: &str) -> Result<(), String> {
        self.0.set_secret(account, what, secret)
    }
    fn delete_secret(&self, account: &AccountConfig, what: &str) {
        self.0.delete_secret(account, what);
    }
}

/// A keychain may be slow, or ask to be opened: the requests of the chat, one every few seconds, don't each
/// read it. A token refused has it read at once.
#[test]
fn the_keychain_isnt_read_at_each_request() {
    let server = fake_webex::serve(Data::default());
    let creds = Arc::new(Read::default());
    creds.set_secret(&keyring(), SECRET_KEY, SECRET).unwrap();
    creds.set_secret(&keyring(), REFRESH_KEY, "r1").unwrap();
    let access = Access::shared("C1", creds.clone());
    locked(&access).token_url = format!("{}/access_token", server.base);
    let mut chat = Shared::new(access);
    for _ in 0..20 {
        chat.bearer().unwrap();
    }
    let read = creds.1.load(Ordering::SeqCst);
    assert_eq!((read, refreshes(&server)), (2, 1), "the sign-in and the integration's secret, once each");
    chat.refused();
    chat.bearer().unwrap();
    assert_eq!((creds.1.load(Ordering::SeqCst), refreshes(&server)), (4, 2));
}

/// Webex's answer about whose the sign-in is counts for the one it was asked with alone: not once someone
/// signed in or out since, nor once the keychain has another.
#[test]
fn an_answer_says_nothing_of_a_later_sign_in() {
    let server = fake_webex::serve(Data::default());
    let changes: [fn(&mut Access); 3] = [
        |a| a.signed_in("s1").unwrap(),
        |a| a.sign_out(),
        |a| {
            a.creds.set_secret(&keyring(), REFRESH_KEY, "s1").unwrap();
            // The token of the one before ran out.
            a.held = None;
            assert!(a.bearer(None).is_ok() && a.replaced().is_some(), "whoever is signed in is served");
        },
    ];
    for change in changes {
        let (access, _) = signed_in(&server);
        let mut asked = Shared::new(access.clone());
        asked.bearer().unwrap();
        change(&mut locked(&access));
        assert!(!locked(&access).owned_by(asked.sign_in(), "ana"));
        assert_eq!(Shared::of("ana", access).bearer(), Err(WebexError::SignIn));
    }
    let (access, _) = signed_in(&server);
    let mut asked = Shared::new(access.clone());
    asked.bearer().unwrap();
    assert!(locked(&access).owned_by(asked.sign_in(), "ana"));
    assert!(Shared::of("ana", access.clone()).bearer().is_ok() && Shared::of("karim", access).bearer().is_err());
}

#[test]
fn a_token_is_an_integrations() {
    let server = fake_webex::serve(Data::default());
    let (access, _) = signed_in(&server);
    let mut chat = Shared::new(access.clone());
    for (client_id, renewed) in [("C1", 1), ("C1", 1), ("C2", 2), ("C2", 2), ("C1", 3)] {
        locked(&access).integration(client_id);
        chat.bearer().unwrap();
        assert_eq!(refreshes(&server), renewed, "{client_id}");
    }
}

/// A sign-in that is over is said, not asked again and again.
#[test]
fn a_sign_in_refused_is_said() {
    let server = fake_webex::serve(Data { chat: Some(Chat::new(json!({"id": "me"}))), ..Data::default() });
    let (access, creds) = signed_in(&server);
    creds.set_secret(&keyring(), REFRESH_KEY, REVOKED).unwrap();
    assert_eq!(Client::new(&server.base, Shared::new(access)).get("rooms").unwrap_err(), CallError::SignIn);
    assert_eq!(kept(&creds).as_deref(), Some(REVOKED), "left as it is: only the person signs out");
}

/// `Retry-After`: an hour at most, a longer wait never cut short, and a clock put back no reason to wait
/// longer.
#[test]
fn a_pause_is_believed_an_hour_at_most() {
    let now = 1_793_000_000;
    let access = Access::shared("C1", Arc::new(MemoryCredentials::default()));
    let mut a = locked(&access);
    assert_eq!(a.paused(now), None);
    a.pause(120, now);
    a.pause(10, now);
    assert_eq!((a.paused(now), a.paused(now + 119), a.paused(now + 120)), (Some(120), Some(1), None));
    a.pause(u64::MAX, now);
    assert_eq!((a.paused(now), a.paused(now - 86_400)), (Some(3_600), Some(3_600)));
}
