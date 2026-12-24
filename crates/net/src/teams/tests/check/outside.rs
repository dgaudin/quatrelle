// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The check of someone of another organisation against the fake Graph server: what each line
//! says, that nothing private is in any, that one conversation is made and the test file always
//! goes, and that reading only reads.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde_json::json;

use super::*;
use crate::fake_graph::outside::{AWAY, HOME, ME_ID, THEIR_FILE, THEIR_GROUP, VERA, VERA_ID, private, with_outsiders};
use crate::teams::graph::code_ok;
use crate::teams::{OutsideCheck, outside_address, outside_file, run_outside_check};

fn asked() -> OutsideCheck {
    OutsideCheck { tenant: Some(HOME.into()), address: None, message: None, file: None, chat: None, sleep: |_| {}, stop: Arc::default() }
}

fn vera() -> OutsideCheck {
    OutsideCheck { address: outside_address(VERA), ..asked() }
}

fn server(change: impl FnOnce(&mut FakeTeams)) -> Server {
    let mut t = with_outsiders();
    change(&mut t);
    serve_teams(t)
}

/// The check run, the user stopping it at the line that starts with `stop_at` (empty: never); no
/// line may carry anything of the fake's.
fn run_stopped(server: &Server, asked: &OutsideCheck, stop_at: &str) -> Vec<String> {
    let (c, me) = TeamsClient::connect(&server.base, TOKEN).unwrap();
    let mut lines = Vec::new();
    run_outside_check(&c, &me, asked, &mut |l| {
        if !stop_at.is_empty() && l.starts_with(stop_at) {
            asked.stop.store(true, Ordering::SeqCst);
        }
        lines.push(l.to_string());
    });
    for l in &lines {
        for p in private() {
            assert!(!l.contains(p), "{p:?} in {l:?}");
        }
    }
    lines
}

fn run(server: &Server, asked: &OutsideCheck) -> Vec<String> {
    run_stopped(server, asked, "")
}

#[test]
fn everything_allowed_is_said_line_by_line() {
    let server = server(|_| {});
    let lines = run(&server, &vera());
    assert_eq!(
        lines[..lines.len() - 1],
        [
            "directory, this address before: no",
            "conversation, by address and domain: yes",
            "conversation, already there before: no",
            "conversation, members read back: yes (2: with an id 2, an address 2, an organisation 2; of another organisation 1; you among them yes)",
            "conversation, their address is the one typed: yes",
            "conversation, they are of another organisation: yes",
            "conversation, by id and organisation: yes (the same one: yes)",
            "presence, theirs alone: yes (known: no)",
            "presence, with yours: yes (2 of 2)",
            "photo: no (HTTP 404 ImageNotFound)",
            "upload session: yes (host: …)",
            "upload: yes",
            "item: yes (attachment id: yes, on your OneDrive: yes)",
            "file, shared by /invite: yes",
            "file, a link for them by createLink: yes",
            "directory, this address after: yes (a guest)",
            "file, deleted: yes",
            "left behind, the conversation: yes",
            "left behind, a message: no",
            "left behind, the test file: no",
            "left behind, a guest account in your directory: yes",
        ],
        "{lines:#?}"
    );
    assert!(lines.last().unwrap().starts_with("in all: requests "));
    let t = teams_of(&server);
    // One conversation made; no message; the file gone.
    assert_eq!(t.chats.len(), 2);
    assert!(t.posts.is_empty() && t.drive_files.files.is_empty());
    // Bound with its apostrophe doubled, all of it encoded, then by the ids Graph gave.
    assert_eq!(t.outside.bound, ["vera.o%27%27neil%2Bwork%40fabrikam.example", VERA_ID]);
    assert_eq!((&t.creations[0]["members"][1]["tenantId"], &t.creations[1]["members"][1]["tenantId"]), (&json!("fabrikam.example"), &json!(AWAY)));
    // For them alone, signed in, to read, and no mail.
    let invite = &t.drive_files.invites[0].1;
    assert_eq!((&invite["recipients"], &invite["requireSignIn"]), (&json!([{"email": VERA}]), &json!(true)));
    assert_eq!((&invite["roles"], &invite["sendInvitation"]), (&json!(["read"]), &json!(false)));
    assert_eq!(t.outside.links, [json!({"type": "view", "scope": "users", "recipients": [{"email": VERA}]})]);
}

/// The address Graph gives of them isn't the one typed: said, and whether it is at least at its domain, never
/// which; a list of the user alone is told from one of everyone.
#[test]
fn an_address_that_isnt_the_one_typed_is_said_to_be_another() {
    for (shown, said) in
        [("vera.marzipan@fabrikam.example", "no (at the same domain: yes)"), ("vera@elsewhere.example", "no (at the same domain: no)")]
    {
        let server = server(|t| t.outside.people[0].user.mail = shown.into());
        let lines = run(&server, &vera());
        assert_eq!(line(&lines, "conversation, their address"), format!("conversation, their address is the one typed: {said}"));
    }
    let server = server(|t| t.outside.members_most = Some(1));
    let lines = run(&server, &OutsideCheck { chat: Some(THEIR_GROUP.into()), ..asked() });
    let alone = "yes (1: with an id 1, an address 1, an organisation 1; of another organisation 0; you among them yes)";
    assert_eq!(line(&lines, "outside chat, members by /members"), format!("outside chat, members by /members: {alone}"));
}

#[test]
fn one_message_goes_only_when_written() {
    let server = server(|_| {});
    let lines = run(&server, &OutsideCheck { message: Some("Marmalade & <b>".into()), ..vera() });
    assert_eq!(line(&lines, "message sent:"), "message sent: yes");
    assert_eq!(line(&lines, "left behind, a message:"), "left behind, a message: yes");
    let posts = teams_of(&server).posts;
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].1["body"], json!({"contentType": "text", "content": "Marmalade & <b>"}));
}

#[test]
fn refusals_are_said_by_status_and_code() {
    let server = server(|t| {
        t.outside.blocked = true;
        t.outside.no_new_guest = true;
        t.outside.no_links = true;
    });
    let lines = run(&server, &OutsideCheck { message: Some("Hello".into()), ..vera() });
    assert_eq!(line(&lines, "conversation, by address"), "conversation, by address and domain: no (HTTP 403 Forbidden)");
    assert_eq!(line(&lines, "file, shared"), "file, shared by /invite: no (HTTP 400 invalidRequest, sharingFailed)");
    assert_eq!(line(&lines, "file, a link"), "file, a link for them by createLink: no (HTTP 403 accessDenied)");
    for (what, stays) in [("the conversation", "no"), ("a message", "no"), ("the test file", "no"), ("a guest account in your directory", "no")] {
        assert_eq!(line(&lines, &format!("left behind, {what}:")), format!("left behind, {what}: {stays}"));
    }
    let t = teams_of(&server);
    // Refused once, asked once: a 403 isn't about how the address is written.
    assert_eq!((t.creations.len(), t.posts.len(), t.drive_files.files.len()), (1, 0, 0));
}

#[test]
fn a_400_is_tried_again_with_the_at_as_it_is() {
    let server = server(|t| t.outside.plain_at_only = true);
    let lines = run(&server, &vera());
    assert_eq!(line(&lines, "conversation, by address and domain:"), "conversation, by address and domain: no (HTTP 400 BadRequest)");
    assert_eq!(line(&lines, "conversation, by address with"), "conversation, by address with its at sign unencoded: yes");
    assert_eq!(teams_of(&server).outside.bound[1], "vera.o%27%27neil%2Bwork@fabrikam.example");
}

#[test]
fn a_code_that_could_name_someone_is_not_said() {
    for code in [VERA_ID, "vera.oneil", "vera@fabrikam.example", "a1b2c3d4e5f60718293a4b5c6d7e8f90", "x y"] {
        assert!(!code_ok(code), "{code}");
        let server = server(|t| {
            (t.outside.blocked, t.outside.no_new_guest, t.outside.no_links, t.outside.no_shares) = (true, true, true, true);
            t.outside.code = Some(code.into());
        });
        let lines = run(&server, &OutsideCheck { file: Some(THEIR_FILE.into()), ..vera() });
        assert_eq!(line(&lines, "conversation, by address"), "conversation, by address and domain: no (HTTP 403)");
        assert_eq!(line(&lines, "file, shared"), "file, shared by /invite: no (HTTP 400 invalidRequest)");
        assert_eq!(line(&lines, "outside file, its description"), "outside file, its description: no (HTTP 403)");
    }
    assert!(code_ok("Request_ResourceNotFound") && code_ok("itemNotFound"));
}

#[test]
fn the_file_goes_whatever_fails_and_when_the_user_stops() {
    // Stopped at each line said once the file is up: deleted all the same, nothing more shared.
    for at in ["upload:", "item:", "file, shared", "file, a link", "directory, this address after"] {
        let server = server(|_| {});
        let lines = run_stopped(&server, &vera(), at);
        assert_eq!(line(&lines, "left behind, the test file:"), "left behind, the test file: no", "{at}");
        assert!(lines.iter().any(|l| l.starts_with("stopped by you")), "{at}");
        let t = teams_of(&server);
        assert_eq!((t.drive_files.made, t.drive_files.files.len()), (1, 0), "{at}");
        assert_eq!(t.drive_files.invites.is_empty(), at == "upload:" || at == "item:", "{at}");
    }
    // Stopped before anything: nothing is made.
    let stopped = server(|_| {});
    let lines = run_stopped(&stopped, &vera(), "directory, this address before");
    let t = teams_of(&stopped);
    assert_eq!((t.creations.len(), t.drive_files.sessions.len()), (0, 0), "{lines:#?}");

    // The upload's answer lost: the file is found by its name, and deleted.
    let lost = server(|t| _ = t.answer_lost.insert("upload".into(), 1));
    let lines = run(&lost, &vera());
    assert_eq!(line(&lines, "file, deleted:"), "file, deleted: yes");
    assert!(teams_of(&lost).drive_files.files.is_empty());

    // The delete fails twice, then works; or its answer is lost, and it was done.
    let twice = server(|t| _ = t.fail_next.insert("deleteItem".into(), 2));
    assert_eq!(line(&run(&twice, &vera()), "file, deleted:"), "file, deleted: yes");
    assert!(teams_of(&twice).drive_files.files.is_empty());
    let cut = server(|t| _ = t.cut_after.insert("deleteItem".into(), 1));
    assert_eq!(line(&run(&cut, &vera()), "left behind, the test file:"), "left behind, the test file: no");

    // It can't be deleted: said, with its name to find it by.
    let stuck = server(|t| _ = t.fail_next.insert("deleteItem".into(), 100));
    let lines = run(&stuck, &vera());
    assert_eq!(line(&lines, "file, deleted:"), "file, deleted: no (HTTP 500 InternalServerError)");
    let name = teams_of(&stuck).drive_files.files[0].name.clone();
    assert!(line(&lines, "left behind, the test file: yes").contains(&format!("\"{name}\"")), "{lines:#?}");
}

#[test]
fn what_may_have_been_made_is_said() {
    let server = server(|t| _ = t.cut_after.insert("createChat".into(), 1));
    let lines = run(&server, &vera());
    assert!(line(&lines, "conversation, by address").contains(": no ("), "{lines:#?}");
    assert_eq!(line(&lines, "left behind, the conversation:"), "left behind, the conversation: perhaps");
    assert_eq!(hits(&server, "createChat"), 1, "never asked for again");
}

#[test]
fn a_conversation_already_there_is_told_from_a_new_one() {
    let server = server(|t| {
        let vera = t.outside.people[0].user.clone();
        let me = t.me.clone();
        t.chats.push(FakeChat::new("19:old@unq.gbl.spaces", "oneOnOne", None, vec![me, vera]));
    });
    let lines = run(&server, &vera());
    assert_eq!(line(&lines, "conversation, already there"), "conversation, already there before: yes");
    assert_eq!(line(&lines, "left behind, the conversation:"), "left behind, the conversation: it was there before");
}

#[test]
fn a_colleague_or_oneself_is_left_alone() {
    let colleague = server(|t| {
        let vera = t.outside.people[0].user.clone();
        t.directory.push(vera);
    });
    let lines = run(&colleague, &vera());
    assert_eq!(line(&lines, "stopped:"), "stopped: this address is of your own organisation; nothing was done");
    let me = server(|_| {});
    let own = outside_address("Quixote@contoso.example");
    assert!(own.is_some());
    let lines = run(&me, &OutsideCheck { address: own, ..asked() });
    assert_eq!(line(&lines, "stopped:"), "stopped: this address is your own; nothing was done");
    // One the directory doesn't find, but of the user's own domain.
    let lines = run(&me, &OutsideCheck { address: outside_address("nobody@CONTOSO.example"), ..asked() });
    assert_eq!(line(&lines, "stopped:"), "stopped: this address is of your own organisation; nothing was done");
    for s in [&colleague, &me] {
        assert_eq!(teams_of(s).methods.keys().collect::<Vec<_>>(), ["GET"]);
    }
}

#[test]
fn a_file_and_a_chat_of_theirs_are_only_read() {
    let both = OutsideCheck { file: Some(THEIR_FILE.into()), chat: Some(THEIR_GROUP.into()), ..asked() };
    let open = server(|_| {});
    let lines = run(&open, &both);
    let members = "yes (2: with an id 2, an address 2, an organisation 2; of another organisation 1; you among them yes)";
    assert_eq!(
        lines[..lines.len() - 1],
        [
            "outside file, on your own OneDrive: no".to_string(),
            "outside file, its description: yes".into(),
            "outside file, its content: yes".into(),
            "outside chat: yes (kind meeting, made in another organisation yes, onlineMeetingInfo yes, its joinWebUrl yes)".into(),
            format!("outside chat, members by /members: {members}"),
            format!("outside chat, members by $expand: {members}"),
        ]
    );
    let shut = server(|t| {
        t.outside.no_shares = true;
        t.forbid_members.push(THEIR_GROUP.into());
    });
    let lines = run(&shut, &both);
    assert_eq!(line(&lines, "outside file, its description"), "outside file, its description: no (HTTP 403 accessDenied)");
    assert_eq!(line(&lines, "outside file, its content"), "outside file, its content: no (HTTP 403 accessDenied)");
    assert_eq!(line(&lines, "outside chat, members by /members"), "outside chat, members by /members: no (HTTP 403 Forbidden)");
    assert_eq!(line(&lines, "outside chat, members by $expand"), format!("outside chat, members by $expand: {members}"));
    for s in [&open, &shut] {
        let t = teams_of(s);
        assert_eq!(t.methods.keys().collect::<Vec<_>>(), ["GET"], "only reads");
        assert!(!headers(s, "sharedItem").iter().any(|(k, _)| k == "prefer"), "the share isn't taken up");
    }
}

#[test]
fn an_address_that_could_leave_its_quotes_is_refused() {
    for good in ["a@b.co", VERA, " vera@fabrikam.example ", "é@fabrikam.example", "vera@FABRIKAM.example"] {
        assert!(outside_address(good).is_some(), "{good}");
    }
    assert_eq!(outside_address("vera@FABRIKAM.example").unwrap().domain(), "fabrikam.example");
    let long = format!("{}@b.example", "a".repeat(245));
    assert_eq!(long.len(), 255);
    for bad in [
        "",
        "a@",
        "@b.example",
        "ab.example",
        "a@b@c.example",
        "a b@c.example",
        "a@c.example\nx",
        "a\u{202e}@c.example",
        "a\u{200b}@c.example",
        "a,b@c.example",
        "a:b@c.example",
        "a/b@c.example",
        "a\\b@c.example",
        "a?b@c.example",
        "a#b@c.example",
        "a&b@c.example",
        "a=b@c.example",
        "a%27@c.example",
        "\"a\"@c.example",
        "<a@c.example>",
        "a(b)@c.example",
        "a@localhost",
        "a@c..example",
        "a@.example",
        "a@c.example.",
        "a@-c.example",
        "a@c-.example",
        "a@127.0.0.1",
        "a@10.1",
        "a@[127.0.0.1]",
        "a@exämple.example",
        "a@c_d.example",
        "a@c.example')",
        long.as_str(),
    ] {
        assert!(outside_address(bad).is_none(), "{bad:?}");
    }
    assert!(outside_address(&long[1..]).is_some());
    assert_eq!(ME_ID.len(), 36);
}

#[test]
fn a_link_is_one_to_an_organisations_files() {
    assert!(outside_file(THEIR_FILE) && outside_file("https://FABRIKAM.sharepoint.com/x"));
    for bad in [
        "",
        "http://fabrikam.sharepoint.com/x",
        "https://sharepoint.com/x",
        "https://x.sharepoint.com.evil.example/x",
        "https://evilsharepoint.com/x",
        "https://x.sharepoint.com:8443/x",
        "https://a@evil.example/x.sharepoint.com",
        "https://x.sharepoint.com/a b",
        "x.sharepoint.com/x",
    ] {
        assert!(!outside_file(bad), "{bad}");
    }
}
