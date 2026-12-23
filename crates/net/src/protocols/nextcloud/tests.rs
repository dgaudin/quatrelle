// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the Nextcloud client, over the fake server.

use quatrelle_model::{TalkFields, talk_link, valid_talk_token};
use std::sync::atomic::AtomicBool;

use serde_json::json;

use super::*;

mod offers;
#[cfg(target_os = "linux")]
mod secrets;
use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, Data, FLOW_TOKEN, LOGIN, LoginServer, PASSWORD, POLL_TOKEN, Room, Server};
use crate::imap::base64;

/// Talk's conversations, as the fake's log names them.
const ROOM: &str = "/ocs/v2.php/apps/spreed/api/v4/room";

/// A client of the fake, signed in with the app password.
fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

fn fields() -> TalkFields {
    TalkFields { title: "Budget".into(), start: 1_793_520_000, end: 1_793_523_600, series: false }
}

fn rooms(server: &Server) -> Vec<Room> {
    server.data.lock().unwrap().rooms.clone()
}

fn bodies(server: &Server) -> Vec<Value> {
    server.data.lock().unwrap().bodies.clone()
}

/// The fake's next answer, whatever is asked: this status and these bytes.
fn answer_next(server: &Server, status: u16, raw: impl Into<String>) {
    server.data.lock().unwrap().next.push_back((status, raw.into()));
}

fn forget_calls(server: &Server) {
    let mut data = server.data.lock().unwrap();
    data.calls.clear();
    data.bodies.clear();
}

#[test]
fn user_status_capability_is_read() {
    // The server has the app: the capability comes from `capabilities.user_status`, whatever Talk says.
    let server = fake_nextcloud::serve(Data::default());
    let caps = signed_in(&server).capabilities().unwrap();
    assert!(caps.user_status && caps.talk);
    // Without Talk, the app still counts.
    let server = fake_nextcloud::serve(Data { no_talk: true, ..Default::default() });
    let caps = signed_in(&server).capabilities().unwrap();
    assert!(caps.user_status && !caps.talk);
    // Nothing else is switched on by it: the whole of what the server offers, in one look.
    assert_eq!(caps, NextcloudCaps { user_status: true, links: caps.links.clone(), ..NextcloudCaps::default() });
    // The app is not there.
    let server = fake_nextcloud::serve(Data { statuses: fake_nextcloud::Statuses { app: false, ..Default::default() }, ..Default::default() });
    assert!(!signed_in(&server).capabilities().unwrap().user_status);
    // A server that says it, but not enabled, or in another shape, has it off.
    for raw in [
        r#"{"ocs":{"data":{"capabilities":{"user_status":{"enabled":false}}}}}"#,
        r#"{"ocs":{"data":{"capabilities":{"user_status":{"enabled":"yes"}}}}}"#,
        r#"{"ocs":{"data":{"capabilities":{"user_status":true}}}}"#,
        r#"{"ocs":{"data":{"capabilities":{}}}}"#,
    ] {
        let server = fake_nextcloud::serve(Data::default());
        answer_next(&server, 200, raw);
        assert!(!signed_in(&server).capabilities().unwrap().user_status, "{raw}");
    }
}

#[test]
fn only_an_https_address_makes_a_client() {
    assert!(Nextcloud::new("https://cloud.example.org/").is_some());
    for bad in ["http://cloud.example.org", "https://u:p@cloud.example.org", "cloud.example.org", ""] {
        assert!(Nextcloud::new(bad).is_none(), "{bad}");
    }
}

#[test]
fn status_and_capabilities_turn_talk_on() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    n.status().unwrap();
    assert_eq!(
        n.capabilities().unwrap(),
        NextcloudCaps { talk: true, event_rooms: true, user_status: true, invite_groups: true, ..Default::default() }
    );
    let calls = server.calls();
    assert_eq!(server.routes(), ["GET /status.php", "GET /ocs/v2.php/cloud/capabilities"]);
    // The status is public: no credential goes with it.
    assert_eq!(calls[0].header("Authorization"), None);
    let caps = &calls[1];
    assert!(caps.target.ends_with("?format=json"), "{}", caps.target);
    assert_eq!(caps.header("OCS-APIRequest"), Some("true"));
    assert_eq!(caps.header("Authorization"), Some("Basic <redacted>"));

    // A Talk that can't unbind a conversation from its event makes ordinary ones only.
    let server = fake_nextcloud::serve(Data { no_unbind: true, ..Default::default() });
    assert_eq!(
        signed_in(&server).capabilities().unwrap(),
        NextcloudCaps { talk: true, event_rooms: false, user_status: true, invite_groups: true, ..Default::default() }
    );

    // A server in maintenance says so.
    let server = fake_nextcloud::serve(Data { maintenance: true, ..Default::default() });
    let e = signed_in(&server).status().unwrap_err();
    assert!(e.to_string().contains("maintenance"), "{e}");

    // Not installed, or not Nextcloud at all.
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    answer_next(&server, 200, r#"{"installed":false,"maintenance":false}"#);
    assert!(n.status().is_err());
    answer_next(&server, 200, "<html><body>It works!</body></html>");
    assert!(n.status().is_err());
    answer_next(&server, 503, "");
    assert!(matches!(n.status(), Err(NextcloudError::Refused { status: 503, .. })));
}

#[test]
fn no_spreed_means_no_talk() {
    let server = fake_nextcloud::serve(Data { no_talk: true, ..Default::default() });
    let n = signed_in(&server);
    // The user status app is its own: it says so with no Talk at all.
    assert_eq!(n.capabilities().unwrap(), NextcloudCaps { user_status: true, ..Default::default() });
    // Talk without the conversations of API v4, or with features that aren't a list of names.
    for spreed in [json!({"features": ["chat-v2", "unbind-conversation"]}), json!({"features": "conversation-v4"}), json!("conversation-v4")] {
        answer_next(&server, 200, json!({"ocs": {"meta": {}, "data": {"capabilities": {"spreed": spreed}}}}).to_string());
        assert_eq!(n.capabilities().unwrap(), NextcloudCaps::default(), "{spreed}");
    }
}

#[test]
fn login_flow_gives_an_app_password_after_polling() {
    let server = fake_nextcloud::serve(Data { pending_polls: 2, ..Default::default() });
    // Signed in or not, a sign-in starts with no credential.
    let n = signed_in(&server);
    let flow = n.login_flow_start().unwrap();
    assert_eq!(flow.login, format!("{}/login/v2/flow/{FLOW_TOKEN}", server.base));
    // What a log would show of it carries neither the page (it has a token) nor the poll token.
    let shown = format!("{flow:?}");
    assert!(!shown.contains(FLOW_TOKEN) && !shown.contains(POLL_TOKEN), "{shown}");
    assert_eq!(n.login_flow_poll(&flow).unwrap(), None);
    assert_eq!(n.login_flow_poll(&flow).unwrap(), None);
    let (login, password) = n.login_flow_poll(&flow).unwrap().unwrap();
    assert_eq!((login.as_str(), password.0.as_str()), (LOGIN, APP_PASSWORD));

    let calls = server.calls();
    assert_eq!(server.routes(), ["POST /index.php/login/v2", "POST /login/v2/poll", "POST /login/v2/poll", "POST /login/v2/poll"]);
    // Nextcloud names the app password after the client that asked.
    let agent = calls[0].header("User-Agent").unwrap_or_default();
    assert!(agent.starts_with("Quatrelle"), "{agent}");
    assert!(calls.iter().all(|c| c.header("Authorization").is_none()), "{calls:?}");
}

#[test]
fn login_flow_on_another_origin_is_refused() {
    const ELSEWHERE: &str = "https://cloud.evil.example";
    for which in ["login", "poll", "server"] {
        let at = |part: &str| (part == which).then(|| format!("{ELSEWHERE}/login/v2/{part}"));
        let login_server = LoginServer { login: at("login"), poll: at("poll"), server: at("server") };
        let server = fake_nextcloud::serve(Data { login_server, ..Default::default() });
        let n = Nextcloud::on(&server.base);
        match n.login_flow_start() {
            // The page to open or where to poll is elsewhere: refused before anything is opened.
            Err(e) => {
                assert_ne!(which, "server", "{e}");
                assert!(e.to_string().contains("another server"), "{e}");
            }
            // The server signed in to is elsewhere: refused, nothing given.
            Ok(flow) => {
                assert_eq!(which, "server");
                let e = n.login_flow_poll(&flow).unwrap_err();
                assert!(e.to_string().contains("another server"), "{e}");
            }
        }
    }

    // The same, read from answers: another scheme, port or host, or credentials in the address.
    let base = "https://cloud.example.org";
    let flow = |login: &str, poll: &str| json!({"poll": {"token": "t0k3n", "endpoint": poll}, "login": login}).to_string();
    let (page, poll) = ("https://cloud.example.org/login/v2/flow/x", "https://cloud.example.org/login/v2/poll");
    assert!(login_flow_of(flow(page, poll).as_bytes(), base).is_ok());
    let answer = |server: &str| json!({"server": server, "loginName": "ana", "appPassword": "p4ss"}).to_string();
    assert_eq!(login_answer_of(answer("https://CLOUD.example.org:443").as_bytes(), base).unwrap().0, "ana");
    for other in [
        "http://cloud.example.org/x",
        "https://cloud.example.org:8443/x",
        "https://cloud.example.org.evil.test/x",
        "https://evil.test@cloud.example.org/x",
        "https://evil.test/https://cloud.example.org/x",
        "//cloud.example.org/x",
        "",
    ] {
        assert!(login_flow_of(flow(other, poll).as_bytes(), base).is_err(), "login {other}");
        assert!(login_flow_of(flow(page, other).as_bytes(), base).is_err(), "poll {other}");
        assert!(login_answer_of(answer(other).as_bytes(), base).is_err(), "server {other}");
    }

    // A flow read for one server is never polled on another.
    let server = fake_nextcloud::serve(Data::default());
    let elsewhere = login_flow_of(flow(page, poll).as_bytes(), base).unwrap();
    assert!(Nextcloud::on(&server.base).login_flow_poll(&elsewhere).is_err());
    assert!(server.calls().is_empty());
}

#[test]
fn a_typed_password_becomes_an_app_password() {
    let server = fake_nextcloud::serve(Data::default());
    let n = Nextcloud::on(&server.base);
    let got = n.app_password_from(LOGIN, &Secret::from(PASSWORD)).unwrap();
    assert_eq!(got.0.as_str(), APP_PASSWORD);
    let call = &server.calls()[0];
    assert_eq!(call.route(), "GET /ocs/v2.php/core/getapppassword");
    assert_eq!(call.header("OCS-APIRequest"), Some("true"));
    assert_eq!(call.header("Authorization"), Some("Basic <redacted>"));
    // The app password is what signs in from now on.
    assert!(n.with_app_password(LOGIN, got).talk_create(&fields(), true).is_ok());
}

#[test]
fn an_app_password_typed_is_kept_as_it_is() {
    let server = fake_nextcloud::serve(Data::default());
    let n = Nextcloud::on(&server.base);
    // Nextcloud answers 403: it is an app password already.
    assert_eq!(n.app_password_from(LOGIN, &Secret::from(APP_PASSWORD)).unwrap().0.as_str(), APP_PASSWORD);
    // Kept once it is seen to sign in.
    assert_eq!(server.routes(), ["GET /ocs/v2.php/core/getapppassword", "GET /ocs/v2.php/cloud/user"]);
    assert_eq!(server.calls()[1].header("OCS-APIRequest"), Some("true"));
}

/// A 403 that isn't Nextcloud's own "an app password already" keeps nothing typed: a proxy's or
/// a firewall's in front of `/ocs/`, or one the typed password doesn't sign in past.
#[test]
fn a_403_from_elsewhere_keeps_nothing_typed() {
    let server = fake_nextcloud::serve(Data::default());
    let n = Nextcloud::on(&server.base);
    answer_next(&server, 403, "<html><body>Forbidden</body></html>");
    let said = n.app_password_from(LOGIN, &Secret::from(PASSWORD)).unwrap_err();
    assert!(!said.to_string().contains(PASSWORD), "{said}");
    assert_eq!(server.routes(), ["GET /ocs/v2.php/core/getapppassword"], "nothing sent with it after a proxy's 403");
    // Nextcloud's own 403, but what was typed opens nothing: not an app password.
    answer_next(&server, 403, json!({"ocs": {"meta": {"statuscode": 403, "message": ""}, "data": []}}).to_string());
    assert!(n.app_password_from(LOGIN, &Secret::from(PASSWORD)).is_err());
}

#[test]
fn two_factor_refuses_the_typed_password() {
    let server = fake_nextcloud::serve(Data { two_factor: true, ..Default::default() });
    let n = Nextcloud::on(&server.base);
    // Said as the login or password refused, with the way through two-step verification.
    let refused = n.app_password_from(LOGIN, &Secret::from(PASSWORD));
    assert_eq!(refused, Err(NextcloudError::PasswordRefused));
    assert!(refused.unwrap_err().to_string().contains("two-step verification"));
    assert_eq!(n.app_password_from(LOGIN, &Secret::from("wrong")), Err(NextcloudError::PasswordRefused));
    // An app password the server doesn't take: sign in again.
    let wrong = Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from("wrong"));
    assert_eq!(wrong.talk_create(&fields(), true), Err(NextcloudError::SignIn));
    // Not signed in at all: nothing is asked.
    let calls = server.calls().len();
    assert_eq!(Nextcloud::on(&server.base).talk_create(&fields(), true), Err(NextcloudError::SignIn));
    assert_eq!(Nextcloud::on(&server.base).revoke(), Err(NextcloudError::SignIn));
    assert_eq!(server.calls().len(), calls);
}

#[test]
fn signing_out_revokes_the_app_password() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    n.revoke().unwrap();
    assert_eq!(server.routes(), ["DELETE /ocs/v2.php/core/apppassword"]);
    assert_eq!(server.calls()[0].header("OCS-APIRequest"), Some("true"));
    assert!(server.data.lock().unwrap().revoked);
    // Revoked, it signs in no more.
    assert_eq!(n.revoke(), Err(NextcloudError::SignIn));
}

#[test]
fn a_meeting_is_an_event_room_unless_a_series() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    let m = n.talk_create(&fields(), true).unwrap();
    assert!(valid_talk_token(&m.token), "{}", m.token);
    assert_eq!(m.link, talk_link(&server.base, &m.token));
    let call = &server.calls()[0];
    assert_eq!(call.route(), format!("POST {ROOM}"));
    assert!(call.target.ends_with("?format=json"), "{}", call.target);
    assert_eq!(call.header("OCS-APIRequest"), Some("true"));
    let event = Room {
        token: m.token.clone(),
        name: "Budget".into(),
        kind: 3,
        object_type: "event".into(),
        object_id: format!("{}#{}", fields().start, fields().end),
    };
    assert_eq!(rooms(&server), [event]);

    // A series, or a server whose Talk can't unbind: an ordinary conversation.
    n.talk_create(&TalkFields { series: true, ..fields() }, true).unwrap();
    n.talk_create(&fields(), false).unwrap();
    for (room, body) in rooms(&server).iter().zip(bodies(&server)).skip(1) {
        assert_eq!((room.kind, room.object_type.as_str(), room.object_id.as_str()), (3, "", ""));
        assert!(body.get("objectType").is_none() && body.get("objectId").is_none(), "{body}");
    }
}

#[test]
fn a_room_name_is_cut_at_255_characters() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    let title = "é".repeat(300);
    let m = n.talk_create(&TalkFields { title: title.clone(), ..fields() }, true).unwrap();
    assert_eq!(rooms(&server)[0].name, "é".repeat(255));
    // Renamed, likewise.
    n.talk_update(&m.token, &fields(), &TalkFields { title: format!("Q{title}"), ..fields() }).unwrap();
    assert_eq!(rooms(&server)[0].name, format!("Q{}", "é".repeat(254)));
}

#[test]
fn renaming_unbinds_first() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    let m = n.talk_create(&fields(), true).unwrap();
    forget_calls(&server);
    let renamed = TalkFields { title: "Budget 2027".into(), ..fields() };
    n.talk_update(&m.token, &fields(), &renamed).unwrap();
    // Talk doesn't rename a conversation that belongs to an event: it is unbound first.
    assert_eq!(server.routes(), [format!("DELETE {ROOM}/{}/object", m.token), format!("PUT {ROOM}/{}", m.token)]);
    assert_eq!(bodies(&server), [json!({"roomName": "Budget 2027"})]);
    let room = &rooms(&server)[0];
    assert_eq!((room.name.as_str(), room.object_type.as_str()), ("Budget 2027", ""));

    // An ordinary conversation already: Talk says so (`object-type`), and the renaming goes on.
    n.talk_update(&m.token, &renamed, &TalkFields { title: "Q3".into(), ..fields() }).unwrap();
    assert_eq!(rooms(&server)[0].name, "Q3");
    // Another refusal of the unbinding stops it.
    answer_next(&server, 403, json!({"ocs": {"meta": {"message": "Not a moderator"}, "data": []}}).to_string());
    let e = n.talk_update(&m.token, &fields(), &renamed).unwrap_err();
    assert_eq!(e, NextcloudError::Refused { status: 403, message: "Not a moderator".into() });
    assert_eq!(rooms(&server)[0].name, "Q3");

    // A Talk that can't unbind (no such request: 404) made an ordinary conversation: renamed.
    let server = fake_nextcloud::serve(Data { no_unbind: true, ..Default::default() });
    let n = signed_in(&server);
    let m = n.talk_create(&fields(), false).unwrap();
    n.talk_update(&m.token, &fields(), &renamed).unwrap();
    assert_eq!(rooms(&server)[0].name, "Budget 2027");
}

#[test]
fn moving_unbinds_without_renaming() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    let m = n.talk_create(&fields(), true).unwrap();
    forget_calls(&server);
    let later = TalkFields { start: fields().start + 3600, end: fields().end + 3600, ..fields() };
    n.talk_update(&m.token, &fields(), &later).unwrap();
    assert_eq!(server.routes(), [format!("DELETE {ROOM}/{}/object", m.token)]);
    let room = &rooms(&server)[0];
    assert_eq!((room.name.as_str(), room.object_type.as_str()), ("Budget", ""));

    // Made a series, or ending later: unbound (already ordinary: fine).
    n.talk_update(&m.token, &later, &TalkFields { series: true, ..later.clone() }).unwrap();
    n.talk_update(&m.token, &later, &TalkFields { end: later.end + 60, ..later.clone() }).unwrap();
    assert_eq!(server.routes().len(), 3);
    // Nothing changed: nothing sent.
    n.talk_update(&m.token, &later, &later).unwrap();
    assert_eq!(server.routes().len(), 3);
}

#[test]
fn deleting_a_gone_room_is_fine() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    let m = n.talk_create(&fields(), true).unwrap();
    n.talk_delete(&m.token).unwrap();
    assert!(rooms(&server).is_empty());
    // Talk answers 404: it is gone already (deleted by hand, or by Talk itself).
    n.talk_delete(&m.token).unwrap();
    assert_eq!(server.routes()[1..], [format!("DELETE {ROOM}/{}", m.token), format!("DELETE {ROOM}/{}", m.token)]);
    // Another refusal is one.
    answer_next(&server, 403, json!({"ocs": {"meta": {"message": ""}, "data": {"error": "permissions"}}}).to_string());
    assert_eq!(n.talk_delete(&m.token), Err(NextcloudError::Refused { status: 403, message: "permissions".into() }));
}

#[test]
fn a_token_out_of_pattern_is_refused() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    let long = "a".repeat(31);
    for bad in [json!("ABCD"), json!("abc"), json!("ab/../cd"), json!(""), json!(long), json!(1234), json!(null)] {
        answer_next(&server, 201, json!({"ocs": {"meta": {"statuscode": 201}, "data": {"token": bad}}}).to_string());
        assert!(n.talk_create(&fields(), true).is_err(), "{bad}");
    }
    // A token out of pattern is never put in an address.
    let calls = server.calls().len();
    let renamed = TalkFields { title: "Other".into(), ..fields() };
    for bad in ["../../core/apppassword", "ABCD", "abc", "abcd?x=1", ""] {
        assert!(n.talk_update(bad, &fields(), &renamed).is_err(), "{bad}");
        assert!(n.talk_delete(bad).is_err(), "{bad}");
    }
    assert_eq!(server.calls().len(), calls);
}

#[test]
fn answers_too_big_are_refused() {
    let server = fake_nextcloud::serve(Data::default());
    let n = signed_in(&server);
    let pad = |n: usize| "x".repeat(n);
    answer_next(&server, 200, format!(r#"{{"installed":true,"maintenance":false,"pad":"{}"}}"#, pad(17 << 10)));
    assert!(n.status().is_err());
    let caps = json!({"ocs": {"data": {"capabilities": {"spreed": {"features": ["conversation-v4"]}}, "pad": pad(2 << 20)}}});
    answer_next(&server, 200, caps.to_string());
    assert!(n.capabilities().is_err());
    answer_next(&server, 200, format!(r#"{{"poll":{{"token":"{}","endpoint":"x"}},"login":"x"}}"#, pad(2 << 20)));
    assert!(n.login_flow_start().is_err());
    // A server with many apps says much of what it offers, up to 256 KiB; any other OCS answer
    // is short: 64 KiB.
    let many = json!({"ocs": {"data": {"capabilities": {"spreed": {"features": ["conversation-v4"]}}, "pad": pad(200 << 10)}}});
    answer_next(&server, 200, many.to_string());
    assert!(n.capabilities().is_ok_and(|c| c.talk));
    let caps = json!({"ocs": {"data": {"capabilities": {"spreed": {"features": ["conversation-v4"]}}, "pad": pad(257 << 10)}}});
    answer_next(&server, 200, caps.to_string());
    assert!(n.capabilities().is_err());
    answer_next(&server, 201, json!({"ocs": {"meta": {}, "data": {"token": "abcd", "pad": pad(65 << 10)}}}).to_string());
    assert!(n.talk_create(&fields(), true).is_err());

    // Cut short, or not JSON: refused, never half read.
    answer_next(&server, 200, r#"{"ocs":{"data":{"capabilities":{"spreed":{"features":["conversation-v4""#);
    assert!(n.capabilities().is_err());
    answer_next(&server, 201, r#"{"ocs":{"data":{"token":"abcd"#);
    assert!(n.talk_create(&fields(), true).is_err());
    answer_next(&server, 200, r#"{"poll":{"token":"t","endpoint":"#);
    assert!(n.login_flow_start().is_err());
    // Within the cap, the server's words are cleaned and bounded.
    let said = format!("Bad\u{7}\nrequest {}", pad(1000));
    answer_next(&server, 400, json!({"ocs": {"meta": {"message": said}, "data": []}}).to_string());
    match n.talk_delete("abcd") {
        Err(NextcloudError::Refused { status: 400, message }) => {
            assert!(message.starts_with("Bad request x") && message.chars().count() == 300, "{message}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn authorization_never_shows_in_the_fakes_log() {
    let server = fake_nextcloud::serve(Data { pending_polls: 1, ..Default::default() });
    let n = Nextcloud::on(&server.base);
    let app = n.app_password_from(LOGIN, &Secret::from(PASSWORD)).unwrap();
    let n = n.with_app_password(LOGIN, app);
    n.capabilities().unwrap();
    let m = n.talk_create(&fields(), true).unwrap();
    n.talk_update(&m.token, &fields(), &TalkFields { title: "Other".into(), ..fields() }).unwrap();
    n.talk_delete(&m.token).unwrap();
    let flow = n.login_flow_start().unwrap();
    while n.login_flow_poll(&flow).unwrap().is_none() {}
    n.revoke().unwrap();

    let log = format!("{:?} {:?}", server.calls(), bodies(&server));
    assert!(log.contains("Basic <redacted>"), "{log}");
    let typed = base64(format!("{LOGIN}:{PASSWORD}").as_bytes());
    let kept = base64(format!("{LOGIN}:{APP_PASSWORD}").as_bytes());
    for secret in [PASSWORD, APP_PASSWORD, POLL_TOKEN, FLOW_TOKEN, &typed, &kept] {
        assert!(!log.contains(secret), "{secret} in {log}");
    }
}

/// A client of a fake that takes the bearer token `tok-1`, signed with it for `secs` from now.
fn token_client(server: &Server, secs: i64, flag: &Arc<AtomicBool>) -> Nextcloud {
    Nextcloud::on(&server.base).with_token(Secret::from("tok-1"), LOGIN, crate::oauth::now_unix() + secs, flag.clone())
}

fn bearer_server() -> Server {
    fake_nextcloud::serve(Data { bearer: Some("tok-1".into()), ..Default::default() })
}

#[test]
fn a_token_client_reads_who_it_is_and_lists_files() {
    let server = bearer_server();
    let flag = Arc::new(AtomicBool::new(false));
    let n = token_client(&server, 3600, &flag);
    assert_eq!(n.user_id().unwrap(), LOGIN);
    assert!(n.dav_exists("Talk").is_ok());
    n.capabilities().unwrap();
    let calls = server.calls();
    assert_eq!(calls.len(), 3);
    for c in &calls {
        assert!(c.shows_bearer("tok-1") && !c.shows(LOGIN, APP_PASSWORD), "{c:?}");
        assert_eq!(c.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("authorization")).count(), 1, "{c:?}");
    }
    assert!(!flag.load(Ordering::Relaxed));
}

#[test]
fn a_refused_token_raises_its_flag() {
    let server = fake_nextcloud::serve(Data::default());
    let flag = Arc::new(AtomicBool::new(false));
    assert!(matches!(token_client(&server, 3600, &flag).user_id(), Err(NextcloudError::SignIn)));
    assert!(flag.load(Ordering::Relaxed));
    // A token that had expired is no refusal: the next client takes a fresh one.
    let flag = Arc::new(AtomicBool::new(false));
    assert!(matches!(token_client(&server, -1, &flag).user_id(), Err(NextcloudError::SignIn)));
    assert!(!flag.load(Ordering::Relaxed));
}

#[test]
fn a_token_client_revokes_nothing() {
    let server = bearer_server();
    let flag = Arc::new(AtomicBool::new(false));
    assert!(token_client(&server, 3600, &flag).revoke().is_ok());
    assert!(server.calls().is_empty());
}

#[test]
fn the_log_never_shows_the_token() {
    let server = bearer_server();
    let flag = Arc::new(AtomicBool::new(false));
    let n = token_client(&server, 3600, &flag);
    n.user_id().unwrap();
    n.dav_exists("Talk").unwrap();
    n.capabilities().unwrap();
    let log = format!("{:?} {:?}", server.calls(), bodies(&server));
    assert!(log.contains("Bearer <redacted>"), "{log}");
    assert!(!log.contains("tok-1"), "{log}");
    // Nor do the errors it gets back when the token is turned down.
    server.data.lock().unwrap().bearer = None;
    let err = format!("{:?}", n.user_id().unwrap_err());
    assert!(!err.contains("tok-1"), "{err}");
    assert!(!format!("{:?}", Secret::from("tok-1")).contains("tok-1"));
}

#[test]
fn hostile_answers_are_read_without_panic() {
    let base = "https://cloud.example.org";
    let deep = b"[".repeat(10_000);
    for body in [&b""[..], b"null", b"[]", b"{\"ocs\":7}", b"{\"ocs\":{\"data\":null}}", &[0xff, 0xfe], &deep[..]] {
        let _ = ocs_data(body);
        assert!(login_flow_of(body, base).is_err());
        assert!(login_answer_of(body, base).is_err());
    }
    assert_eq!(ocs_data(br#"{"ocs":{"meta":{},"data":{"a":1}}}"#).unwrap(), json!({"a": 1}));
    assert!(ocs_data(br#"{"ocs":{"meta":{}}}"#).is_err());
    // A login name or app password that can't be one.
    let (long_login, long_password) = ("a".repeat(256), "p".repeat(1025));
    for (login, password) in
        [("", "p"), ("a:b", "p"), ("a\nb", "p"), (long_login.as_str(), "p"), ("ana", ""), ("ana", "p w"), ("ana", long_password.as_str())]
    {
        let body = json!({"server": base, "loginName": login, "appPassword": password}).to_string();
        assert!(login_answer_of(body.as_bytes(), base).is_err(), "{login:?} {password:?}");
    }
}

/// The headers of a request, read off `s` up to their blank line.
fn head_of(s: &mut std::net::TcpStream) -> String {
    use std::io::Read;
    let mut seen = Vec::new();
    let mut buf = [0u8; 4096];
    while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => seen.extend_from_slice(&buf[..n]),
        }
    }
    String::from_utf8_lossy(&seen).into_owned()
}

/// A signed request isn't followed where its answer sends it, not even to the same site: the
/// password typed and the app password stay with the server they were given to.
#[test]
fn a_signed_request_never_follows_a_redirect() {
    use std::io::Write;
    use std::net::TcpListener;
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = elsewhere.local_addr().unwrap().port();
    let heads = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = heads.clone();
    std::thread::spawn(move || {
        for s in elsewhere.incoming().flatten() {
            let mut s = s;
            seen.lock().unwrap().push(head_of(&mut s));
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    let first = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", first.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for s in first.incoming().flatten() {
            let mut s = s;
            let _ = head_of(&mut s);
            let moved =
                format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/ocs/v2.php/moved\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = s.write_all(moved.as_bytes());
        }
    });
    assert!(Nextcloud::on(&base).app_password_from(LOGIN, &Secret::from(PASSWORD)).is_err());
    let signed = Nextcloud::on(&base).with_app_password(LOGIN, Secret::from(APP_PASSWORD));
    assert!(signed.ocs("GET", "cloud/user", &[], Duration::from_secs(5)).is_err());
    let heads = heads.lock().unwrap();
    assert!(!heads.iter().any(|h| h.to_ascii_lowercase().contains("authorization:")), "{heads:?}");
}

#[test]
fn gesture_capabilities_are_read() {
    let server = fake_nextcloud::serve(Data { chat: Chat { caps: true, ..Chat::default() }, ..Data::default() });
    let caps = signed_in(&server).capabilities().unwrap();
    assert!(caps.reactions && caps.edit_messages && caps.delete_messages && caps.chat_context);
    let server = fake_nextcloud::serve(Data::default());
    let caps = signed_in(&server).capabilities().unwrap();
    assert!(!caps.reactions && !caps.edit_messages && !caps.delete_messages && !caps.chat_context);
}

#[test]
fn a_server_that_deletes_at_any_time_says_so_by_a_feature_of_its_own() {
    let unlimited = |chat: Chat| {
        let server = fake_nextcloud::serve(Data { chat, ..Data::default() });
        signed_in(&server).capabilities().unwrap().delete_messages_unlimited
    };
    assert!(!unlimited(Chat { caps: true, ..Chat::default() }), "an older server keeps its limit");
    assert!(unlimited(Chat { caps: true, delete_unlimited: true, ..Chat::default() }));
}

/// How far the others have read is `chat-read-status`'s to say; `chat-read-last`, of a later Talk,
/// is only marking a room read without naming a message.
#[test]
fn how_far_the_others_have_read_doesnt_wait_for_a_later_talk() {
    let read = |chat: Chat| {
        let caps = signed_in(&fake_nextcloud::serve(Data { chat, ..Data::default() })).capabilities().unwrap();
        (caps.chat_read_status, caps.chat_read_last)
    };
    assert_eq!(read(Chat { caps: true, no_read_last: true, ..Chat::default() }), (true, false));
    assert_eq!(read(Chat { caps: true, ..Chat::default() }), (true, true));
    assert_eq!(read(Chat::default()), (false, false));
}

/// Who keeps how far they have read to themselves isn't shown how far the others have, as in
/// Talk's own clients; a server that doesn't say of it is an older one, which shows it.
#[test]
fn how_far_the_others_have_read_is_for_who_shares_their_own() {
    let read = |read_privacy: Value| {
        let chat = Chat { caps: true, read_privacy, ..Chat::default() };
        signed_in(&fake_nextcloud::serve(Data { chat, ..Data::default() })).capabilities().unwrap().chat_read_status
    };
    assert!(read(json!(0)) && read(Value::Null));
    for kept in [json!(1), json!(2), json!("1"), json!(true)] {
        assert!(!read(kept.clone()), "{kept}");
    }
}

/// `conversation-subfolders` is a setting of the attachments (`config => attachments`), true or
/// false, not one of the features.
#[test]
fn a_folder_for_each_conversation_is_read_among_the_attachments_settings() {
    let subfolders = |no_subfolders: bool| {
        let server = fake_nextcloud::serve(Data { chat: Chat { caps: true, no_subfolders, ..Chat::default() }, ..Data::default() });
        signed_in(&server).capabilities().unwrap().subfolders
    };
    assert!(subfolders(false));
    assert!(!subfolders(true), "a server that says false");
}

#[test]
fn nextcloud_sign_is_sealed() {
    let app = Nextcloud::on("http://cloud.example.org").with_app_password("me", Secret::from("pw"));
    assert_eq!(app.authorization().as_deref().map(String::as_str), Some("Basic bWU6cHc="));
    let token = Nextcloud::on("http://cloud.example.org").with_token(Secret::from("tok-1"), "me", 0, Arc::default());
    assert_eq!(token.authorization().as_deref().map(String::as_str), Some("Bearer tok-1"));
    // What was sealed shows nowhere in a `Debug` of the sign-in or of a login flow.
    let (Some(Sign::App { password, .. }), Some(Sign::Token { token: sealed, .. })) = (app.auth.as_ref(), token.auth.as_ref()) else {
        panic!("the signs");
    };
    for shown in [format!("{password:?}"), format!("{sealed:?}")] {
        assert!(!shown.contains("pw\"") && !shown.contains("tok-1"), "{shown}");
    }
    let flow = login_flow_of(
        br#"{"login":"http://cloud.example.org/l","poll":{"endpoint":"http://cloud.example.org/p","token":"poll-secret-1"}}"#,
        "http://cloud.example.org",
    );
    let flow = flow.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(flow.poll_token.open_str(str::to_string).as_deref(), Some("poll-secret-1"));
    assert!(!format!("{flow:?}").contains("poll-secret-1"));
}
