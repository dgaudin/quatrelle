// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What goes well: switched on, read, announced, answered, files both ways; and what it costs Webex.

use super::*;

/// The first reading announces nothing; a message of Karim's is announced, once, and read once it is on
/// screen; an answer goes under it; the words come back as they were typed.
#[test]
fn a_message_is_announced_read_and_answered() {
    for follows in [true, false] {
        let mut w = Whole::begun(&format!("talk-{follows}"), follows);
        assert_eq!((w.s.webex_chats.rows.len(), w.s.webex_unavailable(), w.s.webex_unsent()), (3, None, 0));
        w.open("s0");
        w.karim_writes("s1", "roof", "Which slope?");
        w.during(if follows { 40 } else { 120 });
        let told: Vec<(&str, &str, bool)> = w.announced.iter().map(|a| (a.sender.as_str(), a.text.as_str(), a.external)).collect();
        assert_eq!(told, [("Karim Exemple", "Which slope?", true)], "{follows}");
        assert_eq!(w.s.webex_chats.row(&space_id("s1")).unwrap().unread, 1);
        w.open("s1");
        w.during(6);
        assert_eq!(w.s.webex_chats.row(&space_id("s1")).unwrap().unread, 0, "on screen, it is read");
        w.run("webex.send", json!({"chat": space_id("s1"), "text": "Thirty-five <@all> *percent*", "replyTo": message_id("roof")}));
        w.during(10);
        let sent = w.fake(|c| c.spaces[1].messages[0].clone());
        assert_eq!((&sent["parentId"], &sent["text"]), (&json!(message_id("roof")), &json!("Thirty-five <@all> *percent*")), "{sent}");
        let (words, going) = w.on_screen();
        assert_eq!((words.last().map(String::as_str), going), (Some("Thirty-five <@all> *percent*"), vec![]));
        w.during(900);
        assert_eq!((w.posts(), w.announced.len()), (1, 1), "{follows}: nothing twice");
    }
}

/// A message of one's own edited, then deleted: here and there.
#[test]
fn a_message_is_edited_and_deleted() {
    let mut w = Whole::begun("changed", true);
    w.open("s0");
    w.say("s0", "Tuesday");
    w.during(6);
    let id = w.s.webex_chats.window.back().unwrap().id.clone();
    w.run("webex.edit", json!({"chat": space_id("s0"), "message": id, "text": "Wednesday"}));
    w.during(6);
    assert_eq!((w.posted_by("ana"), w.on_screen().0.last().cloned()), (vec!["Wednesday".to_string()], Some("Wednesday".into())));
    w.run("webex.delete", json!({"chat": space_id("s0"), "message": id}));
    w.during(6);
    assert_eq!(w.posted_by("ana"), [""; 0]);
    assert!(w.s.webex_chats.message(&id).is_some_and(|m| m.deleted.is_some()));
}

/// Three files and a text are three messages, the text with the last; one that is shared is named, then
/// fetched on a click, for the user alone.
#[test]
fn files_go_and_come() {
    let mut w = Whole::begun("files", true);
    w.open("s0");
    let paths: Vec<String> = ["a.txt", "b.txt", "c.txt"]
        .map(|n| {
            let at = w.files.join(n);
            std::fs::write(&at, n).unwrap();
            at.to_str().unwrap().to_string()
        })
        .to_vec();
    w.run("webex.send", json!({"chat": space_id("s0"), "text": "The three", "files": paths}));
    w.files_go();
    let forms = w.fake(|c| c.forms.iter().map(|f| (f.bytes.clone(), f.get("text").map(str::to_string))).collect::<Vec<_>>());
    assert_eq!(forms, [(b"a.txt".to_vec(), None), (b"b.txt".to_vec(), None), (b"c.txt".to_vec(), Some("The three".into()))]);
    assert_eq!((w.s.webex_unsent(), w.on_screen().1), (0, vec![]));

    let named = vec![("Content-Disposition".to_string(), "attachment; filename=\"plan.pdf\"".to_string()), ("Content-Length".into(), "4".into())];
    let address = format!("{}/contents/{}", w.server.base, file_id("plan"));
    w.karim_writes("s0", "plan", "The plan");
    w.fake(|c| {
        c.file = (200, named);
        c.gets = vec![Got::new(200, &[("Content-Disposition", "attachment; filename=\"../../plan.pdf\"")], b"%PDF")];
        c.spaces[0].messages[0]["files"] = json!([address]);
    });
    w.during(20);
    let m = w.s.webex_chats.message(&message_id("plan")).unwrap().clone();
    assert!(format!("{:?}", m.attachments).contains("name: \"plan.pdf\""), "{:?}", m.attachments);
    w.run("webex.download", json!({"message": message_id("plan"), "attachment": file_id("plan")}));
    w.files_go();
    // The engine takes a file for opened only from the folder of files handed to other applications.
    let fetched = w.files.join("plan.pdf");
    assert_eq!(std::fs::read(&fetched).unwrap(), b"%PDF");
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&fetched).unwrap().permissions()) & 0o777, 0o600);
    let to = w.files.join("chosen.pdf").to_str().unwrap().to_string();
    w.run("webex.download", json!({"message": message_id("plan"), "attachment": file_id("plan"), "to": to}));
    w.files_go();
    assert_eq!(w.s.take_webex_saved().map(|f| f.path), Some(to));
}

/// The most requests in any minute, by the second each was made at.
fn busiest(times: &[u64]) -> usize {
    times.iter().map(|at| times.iter().filter(|t| **t >= *at && **t < *at + 60).count()).max().unwrap_or(0)
}

/// Ten minutes, a conversation on screen where people write, then in the background, whatever moves an
/// activity: what Webex is asked stays under what was said (the whole list, once in ten minutes, apart),
/// and everything is read.
#[test]
fn ten_minutes_ask_little() {
    for follows in [true, false] {
        // In the background, more once the list was caught missing a message: every space is read in turn.
        for (focused, most) in [(true, 21), (false, if follows { 9 } else { 16 })] {
            let mut w = Whole::begun(&format!("calm-{follows}-{focused}"), follows);
            w.open("s0");
            w.during(60);
            (w.focused, w.s.webex_chats.unread_kept) = (focused, None);
            w.during(60);
            let (mut times, mut whole, mut seen) = (Vec::new(), 0, w.calls().len());
            for second in 0..600u64 {
                if second % 60 == 5 {
                    let space = ["s0", "s1", "s2"][(second / 60 % 3) as usize];
                    w.karim_writes(space, &format!("m{second}"), "Still there?");
                }
                w.during(1);
                let calls = w.calls();
                for call in calls.iter().skip(seen).filter(|c| c.starts_with("GET") || c.starts_with("HEAD")) {
                    if call.contains("/rooms?") && call.contains("max=1000") { whole += 1 } else { times.push(second) }
                }
                seen = calls.len();
            }
            let busiest = busiest(&times);
            assert!(busiest <= most && whole <= 1, "{follows} {focused}: {busiest} in a minute, {} in ten; the whole list {whole}", times.len());
            println!("activity follows: {follows}, on screen: {focused}: {busiest} requests in the busiest minute, {} in ten", times.len() + whole);
            w.during(if follows { 60 } else { 300 });
            let last = |w: &Whole, space: &str| w.s.webex_chats.row(&space_id(space)).unwrap().last_line.clone();
            assert!(["s0", "s1", "s2"].iter().all(|x| last(&w, x) == "Karim: Still there?"), "{follows} {focused}");
        }
    }
}
