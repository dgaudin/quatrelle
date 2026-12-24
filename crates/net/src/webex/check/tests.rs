// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the check, over the fake Webex: what it says, what it never says, and what it does of
//! answers that are wrong or mean harm. `trial` for what it writes.

use serde_json::json;

use super::*;
use crate::fake_webex::chat::{PHOTOS, Space, T0, id};
use crate::fake_webex::sample::{GUILD, TRIAL, account, private};
use crate::fake_webex::{self, Chat, Data, Server, TOKEN};
use crate::webex::CHAT_SCOPES;

mod trial;

/// A sign-in with the fake's token.
fn held(token: &str) -> Held {
    let answer = json!({"access_token": token, "expires_in": 1_209_600, "refresh_token": "r"});
    Held::new(crate::oauth::tokens_of_answer(200, answer.to_string().as_bytes(), "Webex").unwrap())
}

fn asked() -> ChatCheck {
    ChatCheck {
        grant: Grant {
            asked: CHAT_SCOPES.to_vec(),
            given: CHAT_SCOPES.join(" "),
            lasts: Lifetimes { access: Some(1_209_600), refresh: Some(7_775_999) },
        },
        space: None,
        write: false,
        sleep: |_| {},
        stop: Arc::new(AtomicBool::new(false)),
    }
}

/// The sample's account, changed by `rig`, on a server.
fn serving(rig: impl FnOnce(&mut Chat)) -> Server {
    let server = fake_webex::serve(Data::default());
    let mut chat = account(&server.base);
    rig(&mut chat);
    server.data.lock().unwrap().chat = Some(chat);
    server
}

fn run(server: &Server, asked: &ChatCheck) -> (Vec<String>, Checked) {
    let mut client = Client::new(&server.base, held(TOKEN)).at_most(REQUESTS - 1);
    let mut lines = Vec::new();
    let checked = run_chat_check(&mut client, asked, &mut |l| lines.push(l.to_string()));
    for l in &lines {
        assert!(l.is_ascii() && !l.contains('\n') && !l.bytes().any(|b| b.is_ascii_control()), "{l:?}");
        for p in private() {
            assert!(!l.contains(p), "{p:?} in {l:?}");
        }
    }
    (lines, checked)
}

fn calls(server: &Server) -> Vec<String> {
    server.data.lock().unwrap().calls.clone()
}

/// The line that begins so, its durations taken out.
fn line(lines: &[String], start: &str) -> String {
    let l = lines.iter().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("{start}: {lines:#?}"));
    let words: Vec<&str> = l.split(' ').collect();
    let timed = |i: usize| words.get(i + 1).is_some_and(|u| u.trim_end_matches([';', ',']) == "ms");
    words.iter().enumerate().map(|(i, w)| if timed(i) { "N" } else { w }).collect::<Vec<_>>().join(" ")
}

#[test]
fn it_says_what_the_account_allows() {
    let server = serving(|_| {});
    let (lines, checked) = run(&server, &asked());
    for said in [
        "sign-in: yes",
        "permissions granted: spark:rooms_read, spark:messages_read, spark:memberships_read, spark:people_read, spark:kms",
        "permissions not granted: none",
        "permissions granted besides those asked for: 0 (full access, spark:all: no)",
        "the token is announced for: 1209600 s (about 14 days); its renewal for: 7775999 s (about 90 days)",
        "the person signed in: yes, in N ms (organisation yes, photo yes, on photos.webexcontent.example)",
        "spaces, the 100 most recently active: 4 in N ms (more no), sorted by activity: yes",
        "spaces, all: 4 (one-to-one 1, group 3, other 0; in a team 1), pages 1 of 1000 asked (4 given), in N ms",
        "spaces damaged: with errors 1, with a title still encrypted 1, without an id fit for use 0, without lastActivity 0",
        "messages, spaces read: 1",
        "messages, 50 asked for: 50 given in N ms (more yes)",
        "messages, 100 asked for: 100 given in N ms (more yes)",
        "messages, 200 asked for: 130 given in N ms (more no)",
        "messages, 1000 asked for: 130 given in N ms (more no)",
        "messages, the newest first: yes (of the same moment 0, without a time 0)",
        "messages looked at: 130, with text 130, html 65, markdown 13, parentId 7, files 4, attachments 0, updated 1, mentionedPeople 13, mentionedGroups 0",
        "messages with text alone, neither html nor markdown: 65; damaged: 0",
        "tags of the html of those that mention someone: p 13, spark-mention[data-object-id data-object-type] 13",
        "replies: to 7 messages; a reply to a reply seen: no; answering a message not among those read: 0",
        "members: 3 given in N ms (more no), with a name 3, an address 3, an organisation 3; of another organisation 1",
        "files, the hosts of their addresses: a numbered address 4",
        "a file's head: HTTP 200 in N ms, headers: Content-Type, Content-Length",
        "photos: 3 people asked for, 3 given in N ms, with a photo 2; hosts, none asked: photos.webexcontent.example 2",
        "lastActivity, the space read: moved since it was read: no",
        "lastActivity, the 100 most recently active: moved since the check began 0, not among them then 0; listed again in N ms",
        "headers about a limit: none",
    ] {
        let start: String = said.split_inclusive([':', ',']).next().unwrap_or(said).to_string();
        let found = lines.iter().any(|l| l.starts_with(&start) && line(std::slice::from_ref(l), "") == said);
        assert!(found, "{said}\n{lines:#?}");
    }
    assert!(lines.last().unwrap().starts_with("in all: requests 13 of 60 at most (the sign-in's own included), HTTP 429 0, in "), "{lines:#?}");
    // The busiest of the groups, second by activity.
    assert_eq!(checked.read, [Some(2)]);
}

/// It reads, and only reads: nothing is asked with a method that changes, and no photo at all.
#[test]
fn it_only_reads() {
    let server = serving(|_| {});
    for space in [None, space_asked(TRIAL), space_asked(GUILD)] {
        run(&server, &ChatCheck { space, ..asked() });
    }
    let calls = calls(&server);
    assert!(calls.iter().all(|c| c.starts_with("GET /v1/") || c.starts_with("HEAD /v1/contents/")), "{calls:#?}");
    assert!(!calls.iter().any(|c| c.contains(PHOTOS)));
    assert!(server.data.lock().unwrap().chat.as_ref().unwrap().done.is_empty());
}

#[test]
fn the_space_given_is_the_one_read() {
    let server = serving(|_| {});
    for named in [format!("webexteams://im?space={GUILD}"), id("ROOM", GUILD)] {
        let (lines, checked) = run(&server, &ChatCheck { space: space_asked(&named), ..asked() });
        assert_eq!(line(&lines, "the space given: "), "the space given: yes (lastActivity yes)");
        assert_eq!(
            lines.iter().any(|l| l == "the space given, by its link: listed yes, under the id its link gives yes"),
            named.contains("://"),
            "{lines:#?}"
        );
        assert_eq!(checked.read, [Some(2)]);
    }
    let read = |server: &Server| calls(server).iter().filter(|c| c.starts_with("GET /v1/messages?")).cloned().collect::<Vec<_>>();
    assert!(read(&server).iter().all(|c| c.contains(&id("ROOM", GUILD))));
    // A small one: the larger pages would say nothing.
    let server = serving(|_| {});
    let (lines, _) = run(&server, &ChatCheck { space: space_asked(TRIAL), ..asked() });
    assert_eq!(line(&lines, "messages, 50 asked for"), "messages, 50 asked for: 0 given in N ms (more no)");
    assert!(lines.iter().any(|l| l.starts_with("messages, more asked for: not tried")), "{lines:#?}");
    assert!(lines.iter().any(|l| l.starts_with("a file's head: not asked")), "{lines:#?}");
    assert_eq!(read(&server).len(), 1);
    // One Webex doesn't know: nothing of another is read in its place.
    let server = serving(|_| {});
    let unknown = "00000000-93a1-11f0-a6d5-0123456789ab";
    let (lines, checked) = run(&server, &ChatCheck { space: space_asked(unknown), ..asked() });
    assert!(lines.iter().any(|l| l == "the space given, by its link: listed no"), "{lines:#?}");
    assert!(lines.iter().any(|l| l == "the space given: no (HTTP 404); no message read"), "{lines:#?}");
    assert_eq!((read(&server).len(), checked.read.len()), (0, 0));
}

/// Without a busy group, up to three spaces are looked into, and the fullest is told.
#[test]
fn a_space_with_enough_in_it_is_looked_for() {
    let server = serving(|chat| {
        let mut guild = chat.spaces.remove(2);
        guild.at = T0;
        let quiet = (0..4).map(|n| {
            let mut s = Space::new(&format!("quiet-{n}"), "group", "Marmalade", T0 + 1000 + n);
            s.messages = (0..n).map(|m| json!({"id": id("MESSAGE", &format!("q{n}{m}")), "text": "Marmalade"})).collect();
            s
        });
        chat.spaces = quiet.chain([guild]).collect();
    });
    let (lines, checked) = run(&server, &asked());
    assert_eq!(checked.read, [Some(1), Some(2), Some(3)]);
    assert_eq!(line(&lines, "messages, spaces read"), "messages, spaces read: 3");
    assert_eq!(line(&lines, "messages, 50 asked for"), "messages, 50 asked for: 3 given in N ms (more no)");
}

#[test]
fn a_smaller_cap_and_a_wrong_order_show() {
    let server = serving(|chat| {
        chat.messages_cap = 100;
        chat.rooms_cap = 3;
        chat.unsorted = true;
        // An answer under what it answers, two of a moment, and one that says no time.
        let guild = &mut chat.spaces[2].messages;
        guild.swap(3, 60);
        guild[10]["created"] = guild[11]["created"].clone();
        guild[20]["created"] = json!("soon");
    });
    let (lines, _) = run(&server, &asked());
    assert_eq!(line(&lines, "messages, the newest"), "messages, the newest first: no (2 of 98 out of order; of the same moment 1, without a time 1)");
    assert_eq!(line(&lines, "messages, 1000 asked"), "messages, 1000 asked for: 100 given in N ms (more yes)");
    assert_eq!(
        line(&lines, "spaces, the 100"),
        "spaces, the 100 most recently active: 3 in N ms (more yes), sorted by activity: no (2 of 2 out of order)"
    );
    assert_eq!(
        line(&lines, "spaces, all"),
        "spaces, all: 4 (one-to-one 1, group 3, other 0; in a team 1), pages 2 of 1000 asked (3, 1 given), in N ms"
    );
}

#[test]
fn replies_to_replies_and_to_what_is_gone_are_told() {
    let server = serving(|chat| {
        let guild = &mut chat.spaces[2];
        guild.messages[0]["parentId"] = guild.messages[4]["id"].clone();
        guild.messages[4]["parentId"] = json!(id("MESSAGE", "deleted"));
        guild.messages[8]["parentId"] = json!("../people/me");
    });
    let (lines, _) = run(&server, &asked());
    let said = line(&lines, "replies: ");
    assert!(said.ends_with("a reply to a reply seen: yes; answering a message not among those read: 1 (asked for 1: HTTP 404 1)"), "{said}");
    assert!(!calls(&server).iter().any(|c| c.contains("..")));
}

#[test]
fn permissions_refused_or_not_said_are_told() {
    let server = serving(|_| {});
    let grant = |given: &str| ChatCheck { grant: Grant { given: given.into(), ..asked().grant }, ..asked() };
    let (lines, _) = run(&server, &grant("spark:rooms_read spark:all quixote:secret"));
    assert_eq!(line(&lines, "permissions granted: "), "permissions granted: spark:rooms_read");
    assert_eq!(
        line(&lines, "permissions not granted"),
        "permissions not granted: spark:messages_read, spark:memberships_read, spark:people_read, spark:kms"
    );
    assert_eq!(line(&lines, "permissions granted besides"), "permissions granted besides those asked for: 2 (full access, spark:all: yes)");
    let (lines, _) = run(&server, &grant(""));
    assert!(line(&lines, "permissions granted: ").starts_with("permissions granted: not said by Webex"));
    // One that doesn't work is said by its status, and the rest goes on.
    let server = serving(|chat| {
        chat.instead = vec![("GET /v1/memberships", 403, json!({"message": "Zoe can't"})), ("GET /v1/people", 403, json!({}))];
    });
    let (lines, _) = run(&server, &asked());
    assert_eq!(line(&lines, "members: "), "members: no (HTTP 403)");
    assert_eq!(line(&lines, "the person signed in"), "the person signed in: no (HTTP 403)");
    assert!(lines.iter().any(|l| l.starts_with("a file's head: HTTP 200")), "{lines:#?}");
}

/// Wherever a 429 falls, it ends the check, and is said.
#[test]
fn too_many_requests_ends_it_wherever_it_falls() {
    for after in 0..12 {
        for (wait, said) in [
            (Some("30"), "stopped: Webex asks to wait 30 s (HTTP 429, Retry-After)"),
            (None, "stopped: Webex asks to wait (HTTP 429, no Retry-After)"),
        ] {
            let server = serving(|chat| chat.limited = Some((after, wait.map(str::to_string))));
            let (lines, _) = run(&server, &asked());
            assert!(lines.iter().any(|l| l.starts_with(said)), "{after}: {lines:#?}");
            assert_eq!(calls(&server).len(), after + 1, "nothing after it: {lines:#?}");
        }
    }
}

#[test]
fn a_refused_token_ends_it() {
    let server = serving(|_| {});
    let mut client = Client::new(&server.base, held("another")).at_most(REQUESTS - 1);
    let mut lines = Vec::new();
    run_chat_check(&mut client, &asked(), &mut |l| lines.push(l.to_string()));
    assert!(lines.iter().any(|l| l.starts_with("stopped: Webex refused the token (HTTP 401)")), "{lines:#?}");
    assert_eq!(calls(&server).len(), 1);
}

/// Hostile: a listing without end, of whatever, is read for a few pages.
#[test]
fn an_endless_account_costs_no_more_than_the_limit() {
    let server = serving(|chat| {
        chat.rooms_cap = 1;
        chat.messages_cap = 1;
        chat.spaces = (0..200).map(|n| Space::new(&format!("s{n}"), "group", "x", T0 + n)).collect();
        for s in &mut chat.spaces {
            s.messages =
                (0..200).map(|n| json!({"id": id("MESSAGE", &format!("{}{n}", s.id)), "parentId": id("MESSAGE", &format!("p{n}"))})).collect();
        }
    });
    let (lines, _) = run(&server, &asked());
    assert!(line(&lines, "spaces, all").starts_with("spaces, all: at least 5 "), "{lines:#?}");
    assert!(calls(&server).len() <= 25, "{}", calls(&server).len());
}

/// Hostile: answers of any other shape, everywhere: nothing of them is said, nothing panics.
#[test]
fn junk_everywhere_is_survived() {
    let junk = [
        Value::Null,
        json!("<html>Quixote</html>"),
        json!({"items": null}),
        json!({"items": [null, 1, "Quixote", [], {}]}),
        json!({"items": [{"id": "../people/me", "type": 3, "title": ["Quixote"], "lastActivity": "9999-99-99T99:99:99Z", "errors": 1}]}),
        json!({"items": [{"id": id("ROOM", GUILD), "type": "group", "lastActivity": -1, "personOrgId": 4, "files": "x", "mentionedPeople": {"a": 1}, "html": 5, "parentId": {}}]}),
        json!({"id": "Quixote Morgan\r\nX: y", "orgId": {"a": 1}, "avatar": "javascript:quixote"}),
        json!([[[[]]]]),
    ];
    for answer in &junk {
        for start in
            ["GET /v1/people/me", "GET /v1/rooms?", "GET /v1/rooms/", "GET /v1/messages", "GET /v1/memberships", "GET /v1/people?", "GET /v1/"]
        {
            for status in [200, 500] {
                for space in [None, space_asked(GUILD)] {
                    let server = serving(|chat| chat.instead = vec![(start, status, answer.clone())]);
                    let (lines, _) = run(&server, &ChatCheck { space, ..asked() });
                    assert!(lines.last().is_some_and(|l| l.starts_with("in all: ")), "{start}: {lines:#?}");
                    assert!(!calls(&server).iter().any(|c| c.contains("..") || c.contains('\r')));
                }
            }
        }
    }
}

/// Hostile: a file's or a photo's address is anyone's: the token goes to none but Webex's, and what
/// isn't a host's name isn't said.
#[test]
fn a_file_elsewhere_is_named_and_not_asked() {
    let trap = fake_webex::serve(Data::default());
    let elsewhere = format!("{}/contents/x", trap.base);
    // Webex's own, but no file.
    let server = serving(|_| {});
    let people = format!("{}/people/me", server.base);
    server.data.lock().unwrap().chat.as_mut().unwrap().spaces[2].messages[0]["files"] = json!([people]);
    let (lines, _) = run(&server, &asked());
    assert!(line(&lines, "a file's head").starts_with("a file's head: HTTP 200"), "the next one is asked");
    let server = serving(|chat| {
        for (n, m) in chat.spaces[2].messages.iter_mut().enumerate() {
            let file = ["https://files.elsewhere.example/v1/contents/x", elsewhere.as_str(), "https://quixote@evil.example/x", "Quixote"][n % 4];
            m["files"] = json!([file]);
        }
        chat.people[0]["avatar"] = json!("https://\u{202e}quixote.example/x");
    });
    let (lines, _) = run(&server, &asked());
    let hosts = line(&lines, "files, the hosts");
    assert_eq!(hosts, "files, the hosts of their addresses: an address that can't be read 64, a numbered address 33, files.elsewhere.example 33");
    assert!(line(&lines, "a file's head").starts_with("a file's head: not asked"));
    assert!(line(&lines, "photos").contains("an address that can't be read 1"));
    assert!(calls(&trap).is_empty() && !calls(&server).iter().any(|c| c.starts_with("HEAD")));
}

#[test]
fn a_files_head_tells_a_scan_and_where_it_sends() {
    for (status, headers, said) in [
        (423, vec![("Retry-After", "5")], "a file's head: HTTP 423 in N ms, headers: Retry-After"),
        (410, vec![], "a file's head: HTTP 410 in N ms, headers: none of those looked for"),
        (
            302,
            vec![("Location", "https://files.webexcontent.example/quixote?token=x")],
            "a file's head: HTTP 302 in N ms, headers: Location; sent on to files.webexcontent.example, not followed",
        ),
        (
            302,
            vec![("Location", "/quixote")],
            "a file's head: HTTP 302 in N ms, headers: Location; sent on to an address that can't be read, not followed",
        ),
    ] {
        let headers = headers.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let server = serving(|chat| chat.file = (status, headers));
        let (lines, _) = run(&server, &asked());
        assert_eq!(line(&lines, "a file's head"), said);
    }
}

#[test]
fn the_limits_seen_are_said_as_numbers() {
    let server = serving(|chat| chat.headers = vec![("X-RateLimit-Remaining".into(), "299".into()), ("RateLimit-Policy".into(), "quixote".into())]);
    let (lines, _) = run(&server, &asked());
    assert_eq!(line(&lines, "headers about a limit"), "headers about a limit: RateLimit-Policy (not a number), X-RateLimit-Remaining 299");
}

#[test]
fn a_space_that_moves_meanwhile_is_told() {
    let server = serving(|chat| chat.instead = vec![("GET /v1/rooms/", 200, json!({"lastActivity": "2027-01-01T00:00:00Z"}))]);
    let (lines, _) = run(&server, &asked());
    assert_eq!(line(&lines, "lastActivity, the space read"), "lastActivity, the space read: moved since it was read: yes");
}
