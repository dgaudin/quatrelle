// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph's people of other organisations, asked over plain HTTP: each thing it allows, and
//! each it can be told to refuse, so that what is tried against it is tried against what its module
//! says.

use super::super::super::outside::{
    AWAY, DESK, DESK_ID, FakeOutside, FakeOutsider, HOME, ME_ID, NINA, OTTO, OTTO_ID, QUILL, THEIR_FILE, THEIR_GROUP, VERA, VERA_ID, ZOE_ID,
    own_file, with_clients,
};
use super::*;

const AT: &str = "2026-12-20T09:00:00.000Z";

fn serve_outside(change: impl FnOnce(&mut FakeOutside)) -> Server {
    let mut t = with_clients();
    change(&mut t.outside);
    serve_teams(t)
}

/// What the test reads or changes of the fake.
fn fake<T>(server: &Server, f: impl FnOnce(&mut FakeTeams) -> T) -> T {
    f(server.data.lock().unwrap().teams.as_mut().unwrap())
}

/// A member as a request names them: `who` as it goes inside the quotes, `tenant` when they are outside.
fn member(server: &Server, who: &str, tenant: Option<&str>) -> Value {
    let mut m = json!({"@odata.type": "#microsoft.graph.aadUserConversationMember", "roles": ["owner"],
        "user@odata.bind": format!("{}/users('{who}')", server.base)});
    if let Some(t) = tenant {
        m["tenantId"] = json!(t);
    }
    m
}

/// A conversation asked for with these people and the user.
fn create(server: &Server, others: &[(&str, Option<&str>)]) -> Resp {
    let mut members = vec![member(server, ME_ID, None)];
    members.extend(others.iter().map(|(who, tenant)| member(server, who, *tenant)));
    let kind = if others.len() == 1 { "oneOnOne" } else { "group" };
    post(server, "/chats", &json!({"chatType": kind, "members": members}).to_string())
}

fn code(r: &Resp) -> (u16, String) {
    (r.status, r.json()["error"]["code"].as_str().unwrap_or_default().to_string())
}

fn id_of(r: &Resp) -> String {
    r.json()["id"].as_str().unwrap().to_string()
}

#[test]
fn an_address_and_its_domain_begin_a_conversation_and_ids_find_it_again() {
    let server = serve_outside(|_| {});
    let made = create(&server, &[("otto%40quillworks.example", Some("quillworks.example"))]);
    assert_eq!(made.status, 201);
    let chat = id_of(&made);
    // The same one, by any name of his.
    for (who, tenant) in [(OTTO_ID, QUILL), ("otto%40quillworks.example", QUILL), ("OTTO@quillworks.example", "quillworks.example")] {
        let again = create(&server, &[(who, Some(tenant))]);
        assert_eq!((again.status, id_of(&again)), (201, chat.clone()), "{who}");
    }
    assert_eq!(fake(&server, |t| t.chats.iter().filter(|c| c.members.iter().any(|m| m.id == OTTO_ID)).count()), 1);
    // Its members say who he is.
    let members = get(&server, &format!("/chats/{}/members", enc(&chat))).json();
    let otto = members["value"].as_array().unwrap().iter().find(|m| m["userId"] == OTTO_ID).unwrap().clone();
    assert_eq!((&otto["email"], &otto["tenantId"], &otto["roles"]), (&json!(OTTO), &json!(QUILL), &json!(["owner"])));
}

#[test]
fn without_its_domain_an_address_is_nobody() {
    let server = serve_outside(|_| {});
    assert_eq!(create(&server, &[("otto%40quillworks.example", None)]).status, 404);
    for tenant in ["", "fabrikam.example", AWAY, HOME] {
        assert_eq!(code(&create(&server, &[("otto%40quillworks.example", Some(tenant))])), (403, "Forbidden".into()), "{tenant:?}");
    }
    assert_eq!(create(&server, &[(OTTO_ID, Some(AWAY))]).status, 403, "another organisation's");
}

/// Graph doesn't say why: an organisation that is closed, someone nobody knows, and all of them refused
/// are one answer, word for word.
#[test]
fn every_refusal_about_a_person_is_the_same_answer() {
    let server = serve_outside(|_| {});
    let closed = create(&server, &[("nina%40closed.example", Some("closed.example"))]);
    let nobody = create(&server, &[("no%40one.example", Some("one.example"))]);
    fake(&server, |t| t.outside.blocked = true);
    let blocked = create(&server, &[("otto%40quillworks.example", Some("quillworks.example"))]);
    assert_eq!(code(&closed), (403, "Forbidden".into()));
    assert_eq!((closed.status, &closed.body), (nobody.status, &nobody.body));
    assert_eq!((closed.status, &closed.body), (blocked.status, &blocked.body));
    // Nobody is invited, nor is any chat made.
    assert_eq!(fake(&server, |t| t.chats.len()), 2);
    assert!(NINA.contains("closed.example"));
}

/// How the address is written, and by what its organisation is told, can each be the other way round.
#[test]
fn an_address_can_be_wanted_another_way() {
    let server = serve_outside(|o| o.plain_at_only = true);
    assert_eq!(code(&create(&server, &[("otto%40quillworks.example", Some("quillworks.example"))])), (400, "BadRequest".into()));
    assert_eq!(create(&server, &[("otto@quillworks.example", Some("quillworks.example"))]).status, 201);
    let server = serve_outside(|o| o.by_id_only = true);
    assert_eq!(code(&create(&server, &[("otto%40quillworks.example", Some("quillworks.example"))])), (400, "BadRequest".into()));
    assert_eq!(create(&server, &[("otto%40quillworks.example", Some(QUILL))]).status, 201);
}

/// A name that leaves its quotes is no name; its apostrophes doubled, it is one.
#[test]
fn a_quote_alone_ends_the_name() {
    let server = serve_outside(|_| {});
    let vera = |who: &str| create(&server, &[(who, Some("fabrikam.example"))]).status;
    assert_eq!(vera("vera.o%27neil%2Bwork%40fabrikam.example"), 400);
    assert_eq!(vera("vera.o%27%27neil%2Bwork%40fabrikam.example"), 201);
    assert_eq!(fake(&server, |t| t.outside.bound.len()), 2, "each name is kept as it came");
}

#[test]
fn a_group_has_people_outside_among_the_others() {
    let server = serve_outside(|_| {});
    let made = create(&server, &[(ZOE_ID, None), ("otto%40quillworks.example", Some("quillworks.example")), (VERA_ID, Some(AWAY))]);
    assert_eq!((made.status, made.json()["chatType"].clone()), (201, json!("group")));
    let members = get(&server, &format!("/chats/{}/members", enc(&id_of(&made)))).json();
    let tenants: Vec<&str> = members["value"].as_array().unwrap().iter().map(|m| m["tenantId"].as_str().unwrap()).collect();
    assert_eq!(tenants, [HOME, HOME, QUILL, AWAY]);
    // One refused, and there is no group.
    let one_closed = create(&server, &[(ZOE_ID, None), ("nina%40closed.example", Some("closed.example"))]);
    assert_eq!(one_closed.status, 403);
    assert_eq!(create(&server, &[(OTTO_ID, Some(QUILL)), ("otto%40quillworks.example", Some(QUILL))]).status, 400, "twice");
    fake(&server, |t| t.outside.no_groups = true);
    assert_eq!(create(&server, &[(ZOE_ID, None), (OTTO_ID, Some(QUILL))]).status, 400);
    assert_eq!(create(&server, &[(OTTO_ID, Some(QUILL))]).status, 201, "one alone");
}

/// Members another organisation keeps to itself: at `/members`, with the chat, or not at all; the user's
/// own chats aren't concerned.
#[test]
fn a_foreign_chats_members_can_be_kept_back() {
    let theirs = format!("/chats/{}", enc(THEIR_GROUP));
    let zoe = format!("/chats/{}", enc("19:zoe-and-me@unq.gbl.spaces"));
    let by = |server: &Server, chat: &str| {
        let expanded = get(server, &format!("{chat}?$expand=members"));
        let n = expanded.json()["members"].as_array().map_or(0, Vec::len);
        (get(server, &format!("{chat}/members")).status, expanded.status, n)
    };
    let server = serve_outside(|_| {});
    assert_eq!((by(&server, &theirs), by(&server, &zoe)), ((200, 200, 2), (200, 200, 2)));
    fake(&server, |t| t.outside.no_members = true);
    assert_eq!((by(&server, &theirs), by(&server, &zoe)), ((403, 200, 2), (200, 200, 2)));
    fake(&server, |t| t.outside.no_expand = true);
    assert_eq!((by(&server, &theirs), by(&server, &zoe)), ((403, 403, 0), (200, 200, 2)));
    // The chat itself is still read.
    assert_eq!(get(&server, &theirs).status, 200);
}

#[test]
fn a_personal_account_is_read_without_an_address_nor_an_organisation() {
    let server = serve_outside(|o| {
        let user = FakeUser { id: "0003bffd-0000-0000-0000-0000000000f5".into(), display_name: "Pia Exemple".into(), ..FakeUser::default() };
        o.people.push(FakeOutsider { user, personal: true, ..FakeOutsider::default() });
    });
    fake(&server, |t| {
        let pia = t.outside.people.last().unwrap().user.clone();
        t.chat_mut(THEIR_GROUP).unwrap().members.push(pia);
    });
    let members = get(&server, &format!("/chats/{}/members", enc(THEIR_GROUP))).json();
    let pia = members["value"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(pia["@odata.type"], "#microsoft.graph.microsoftAccountUserConversationMember");
    assert!(pia.get("email").is_none() && pia.get("tenantId").is_none() && pia["displayName"] == "Pia Exemple");
    assert_eq!(create(&server, &[("0003bffd-0000-0000-0000-0000000000f5", Some(""))]).status, 403);
}

/// One person outside fails everyone's presence, or none does.
#[test]
fn presence_fails_with_someone_outside_when_told_to() {
    let server = serve_outside(|_| {});
    fake(&server, |t| t.presences.insert(ZOE_ID.into(), "Busy".into()));
    let ask = |ids: &[&str]| post(&server, "/communications/getPresencesByUserId", &json!({ "ids": ids }).to_string());
    let both = ask(&[ZOE_ID, VERA_ID]);
    assert_eq!((both.status, &both.json()["value"][0]["availability"]), (200, &json!("Busy")));
    assert_eq!(both.json()["value"][1]["availability"], "PresenceUnknown");
    fake(&server, |t| t.outside.no_presence = true);
    assert_eq!(ask(&[ZOE_ID, VERA_ID]).status, 400);
    assert_eq!(ask(&[ZOE_ID]).status, 200, "colleagues alone");
}

/// A file on the user's drive, for the shares.
fn with_file(server: &Server) {
    fake(server, |t| {
        let item = own_file("offer.pdf");
        t.drive_files.files.push(item);
    });
}

fn invite(server: &Server, recipients: Value) -> Resp {
    let body = json!({"recipients": recipients, "roles": ["read"], "requireSignIn": true, "sendInvitation": false});
    post(server, "/me/drive/items/01OFFER/invite", &body.to_string())
}

/// Who isn't in the directory yet can't be given a file, nor can anyone the same request names; once
/// something was shared with them on OneDrive's own page, they can.
#[test]
fn a_file_is_refused_to_someone_new_until_they_are_a_guest() {
    let server = serve_outside(|o| o.no_new_guest = true);
    with_file(&server);
    let refused = invite(&server, json!([{"email": OTTO}]));
    assert_eq!(code(&refused), (400, "invalidRequest".into()));
    assert_eq!(refused.json()["error"]["innerError"]["code"], "sharingFailed");
    assert_eq!(invite(&server, json!([{"objectId": ZOE_ID}, {"email": OTTO}])).status, 400, "everyone is refused with him");
    assert_eq!(invite(&server, json!([{"objectId": ZOE_ID}])).status, 200);
    fake(&server, |t| t.invite_elsewhere(OTTO));
    fake(&server, |t| t.invite_elsewhere(OTTO));
    assert_eq!(invite(&server, json!([{"email": OTTO}])).status, 200);
    // One guest, under an id of its own: a second identity of his.
    let found =
        fake(&server, |t| t.directory.iter().filter(|u| u.mail == OTTO).map(|u| (u.id.clone(), t.guests.contains(&u.id))).collect::<Vec<_>>());
    assert_eq!(found, [(OTTO_ID.replacen("00000000", "0000000a", 1), true)]);
}

/// Kinder, Graph makes them a guest itself; an id of another organisation's is never known.
#[test]
fn a_file_goes_to_an_address_never_to_a_foreign_id() {
    let server = serve_outside(|_| {});
    with_file(&server);
    assert_eq!(code(&invite(&server, json!([{"objectId": VERA_ID}]))), (400, "invalidRequest".into()));
    assert_eq!(fake(&server, |t| t.guests.len()), 0);
    assert_eq!(invite(&server, json!([{"email": VERA}])).status, 200);
    assert_eq!(fake(&server, |t| t.guests.len()), 1);
    assert_eq!(fake(&server, |t| t.drive_files.invites.len()), 2, "every share is kept, refused or not");
}

/// A file of another organisation's: described and downloaded, or neither; the user's own is theirs still.
#[test]
fn a_foreign_file_is_refused_when_told_to() {
    let id = |url: &str| format!("u!{}", crate::imap::base64(url.as_bytes()).trim_end_matches('=').replace('/', "_").replace('+', "-"));
    let server = serve_outside(|_| {});
    with_file(&server);
    let own = fake(&server, |t| t.web_dav_url(&t.drive_files.files[0]));
    let read = |url: &str| {
        let path = format!("/shares/{}/driveItem", id(url));
        (get(&server, &path).status, get(&server, &format!("{path}/content")).status)
    };
    assert_eq!((read(THEIR_FILE), read(&own)), ((200, 302), (200, 302)));
    fake(&server, |t| t.outside.no_shares = true);
    assert_eq!((read(THEIR_FILE), read(&own)), ((403, 403), (200, 302)));
}

/// Graph as people say it is, all at once.
#[test]
fn the_least_kind_graph_is_what_people_say_of_it() {
    let o = FakeOutside::default().least_kind();
    assert!(o.no_new_guest && o.no_shares && o.no_members && o.no_presence);
    assert!(!o.blocked && !o.no_expand && !o.plain_at_only && !o.by_id_only && !o.no_groups && !o.no_access);
}

/// Someone nobody asked for writes: a chat their organisation made, listed with what they said, by who
/// they are; they write again in the same one.
#[test]
fn a_stranger_writes_in_a_chat_of_their_own() {
    let server = serve_outside(|_| {});
    let chat = fake(&server, |t| t.writes_from_outside(DESK, "<p>Your password expires</p>", AT));
    assert_eq!(fake(&server, |t| t.writes_from_outside(DESK, "<p>Hello?</p>", "2026-12-20T09:05:00.000Z")), chat);
    assert_eq!(fake(&server, |t| t.writes_from_outside("nobody@one.example", "x", AT)), "");
    let list = get(&server, "/me/chats?$top=50&$expand=lastMessagePreview").json();
    let row = list["value"].as_array().unwrap().iter().find(|c| c["id"] == chat.as_str()).unwrap().clone();
    assert_eq!((&row["chatType"], &row["createdDateTime"]), (&json!("oneOnOne"), &json!(AT)));
    assert_ne!(row["tenantId"], HOME, "another organisation made it");
    let from = &row["lastMessagePreview"]["from"]["user"];
    assert_eq!((&from["id"], &from["tenantId"]), (&json!(DESK_ID), &row["tenantId"]));
    let messages = get(&server, &format!("/chats/{}/messages?$filter=lastModifiedDateTime%20gt%202026-01-01T00:00:00Z", enc(&chat))).json();
    assert_eq!(messages["value"].as_array().unwrap().len(), 2);
}

/// A chat says the link its meeting is joined by, in the list as by itself.
#[test]
fn a_meetings_chat_says_its_join_link() {
    let server = serve_outside(|_| {});
    let list = get(&server, "/me/chats?$top=50").json();
    let row = list["value"].as_array().unwrap().iter().find(|c| c["id"] == THEIR_GROUP).unwrap().clone();
    let alone = get(&server, &format!("/chats/{}", enc(THEIR_GROUP))).json();
    for v in [&row, &alone] {
        assert_eq!(v["onlineMeetingInfo"]["joinWebUrl"], "https://teams.microsoft.com/l/meetup-join/marzipan");
    }
    let zoe = get(&server, &format!("/chats/{}", enc("19:zoe-and-me@unq.gbl.spaces"))).json();
    assert!(zoe["onlineMeetingInfo"].is_null());
}

const MEETINGS: &str = "/me/onlineMeetings";

fn meeting(access: Value) -> String {
    let mut m = json!({"subject": "Offer", "startDateTime": "2026-12-28T09:00:00Z", "endDateTime": "2026-12-28T10:00:00Z"});
    for (k, v) in access.as_object().into_iter().flatten() {
        m[k] = v.clone();
    }
    m.to_string()
}

fn access(v: &Value) -> (&str, &str) {
    (v["lobbyBypassSettings"]["scope"].as_str().unwrap(), v["allowedPresenters"].as_str().unwrap())
}

#[test]
fn a_meeting_says_who_comes_in_and_who_presents() {
    let server = serve_outside(|o| o.lobby = Some("invited".into()));
    // Nothing asked: the organisation's policy.
    let made = post(&server, MEETINGS, &meeting(json!({}))).json();
    assert_eq!(access(&made), ("invited", "everyone"));
    let path = format!("{MEETINGS}/{}", made["id"].as_str().unwrap().replace('/', "%2F").replace('+', "%2B").replace('=', "%3D"));
    let set = |body: Value| send_meeting(&server, "PATCH", &path, &body.to_string());
    let changed = set(json!({"lobbyBypassSettings": {"scope": "organizationAndFederated"}}));
    assert_eq!((changed.status, access(&changed.json())), (200, ("organizationAndFederated", "everyone")));
    let changed = set(json!({"allowedPresenters": "organizer", "subject": "Offer 2"}));
    assert_eq!(access(&changed.json()), ("organizationAndFederated", "organizer"), "what isn't said stays");
    let read = get(&server, &path);
    assert_eq!((read.status, access(&read.json())), (200, ("organizationAndFederated", "organizer")));
    // Graph's own words only.
    for bad in [json!({"lobbyBypassSettings": {"scope": "Everyone"}}), json!({"allowedPresenters": "onlyMe"}), json!({"allowedPresenters": 3})] {
        assert_eq!(set(bad.clone()).status, 400, "{bad}");
    }
    let made = post(&server, MEETINGS, &meeting(json!({"lobbyBypassSettings": {"scope": "everyone"}}))).json();
    assert_eq!(access(&made), ("everyone", "everyone"));
    // Refused by the organisation: the meeting's title still changes.
    fake(&server, |t| t.outside.no_access = true);
    assert_eq!(set(json!({"lobbyBypassSettings": {"scope": "everyone"}})).status, 403);
    assert_eq!(set(json!({"subject": "Offer 3"})).status, 200);
    assert_eq!(get(&server, &format!("{MEETINGS}/unknown")).status, 404);
}

#[test]
fn a_meeting_is_found_by_the_link_that_joins_it() {
    let server = serve_outside(|_| {});
    let made = post(&server, MEETINGS, &meeting(json!({}))).json();
    let link = made["joinWebUrl"].as_str().unwrap();
    let find = |filter: &str| get(&server, &format!("{MEETINGS}?$filter={}", crate::http::pct(filter)));
    let found = find(&format!("JoinWebUrl eq '{link}'")).json();
    assert_eq!((found["value"].as_array().unwrap().len(), &found["value"][0]["id"]), (1, &made["id"]));
    assert_eq!(find("JoinWebUrl eq 'https://teams.microsoft.com/l/meetup-join/other'").json()["value"], json!([]));
    assert_eq!(find("JoinWebUrl eq 'it''s'").status, 200, "a quote doubled is one of the link's");
    for bad in ["JoinWebUrl eq 'x' or subject eq 'y'", "JoinWebUrl eq 'it's'", "subject eq 'Offer'", ""] {
        assert_eq!(find(bad).status, 400, "{bad:?}");
    }
    assert_eq!(get(&server, MEETINGS).status, 400);
    assert_eq!(fake(&server, |t| t.outside.looked_for.clone())[0], link);
    fake(&server, |t| t.meeting_refusal = Some((403, "Forbidden")));
    assert_eq!(find(&format!("JoinWebUrl eq '{link}'")).status, 403, "refused as every request about a meeting");
}
