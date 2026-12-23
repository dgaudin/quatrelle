// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake's threads as a client sees them: what each of its traps does.

use quatrelle_model::NextcloudError;
use quatrelle_model::job::Secret;

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Server};
use crate::protocols::nextcloud::{Nextcloud, ocs_data};

const CHAT: &str = "v1/chat/abc123";

/// A room of two messages, on a server set by `chat`.
fn serving(chat: Chat) -> Server {
    let messages = vec![Message::said(5, "bob", "Where is it?"), Message::said(6, LOGIN, "Here")];
    let room = ChatRoom { messages, ..ChatRoom::new("abc123", "Budget", 2) };
    fake_nextcloud::serve(Data { chat: Chat { caps: true, rooms: vec![room], ..chat }, ..Data::default() })
}

fn call(server: &Server, method: &str, path: &str, fields: &[(&str, &str)]) -> Result<Value, (u16, String)> {
    let n = Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD));
    match n.ocs(method, &format!("apps/spreed/api/{path}"), fields, std::time::Duration::from_secs(60)) {
        Ok(a) => Ok(ocs_data(&a.body).unwrap_or(Value::Null)),
        Err(NextcloudError::Refused { status, message }) => Err((status, message)),
        Err(e) => panic!("{method} {path}: {e:?}"),
    }
}

fn ids(v: &Value) -> Vec<i64> {
    v.as_array().into_iter().flatten().filter_map(|m| m["id"].as_i64()).collect()
}

fn status(r: Result<Value, (u16, String)>) -> u16 {
    r.map_or_else(|(status, _)| status, |_| 200)
}

fn history(server: &Server, fields: &[(&str, &str)]) -> Value {
    let all: Vec<(&str, &str)> = [("lookIntoFuture", "0")].into_iter().chain(fields.iter().copied()).collect();
    call(server, "GET", CHAT, &all).unwrap()
}

#[test]
fn a_thread_is_begun_by_a_title_and_answered_by_its_number_or_a_quote() {
    let server = serving(Chat::default());
    let head = call(&server, "POST", CHAT, &[("message", "Who comes?"), ("threadTitle", &format!(" Roof{} ", "e".repeat(300)))]).unwrap();
    let id = head["id"].as_i64().unwrap();
    assert_eq!((head["threadId"].as_i64(), head["isThread"].as_bool(), head["threadReplies"].as_u64()), (Some(id), Some(true), Some(0)));
    assert_eq!(head["threadTitle"].as_str().map(|t| t.chars().count()), Some(TITLE), "cut, without a word");
    assert_eq!(head["metaData"]["threadId"], head["threadId"]);
    let thread = id.to_string();
    let first = call(&server, "POST", CHAT, &[("message", "I do"), ("threadId", &thread)]).unwrap();
    // A reply says the thread it is in, and nothing else of it.
    assert_eq!((first["threadId"].as_i64(), first.get("isThread")), (Some(id), None));
    let quoting = first["id"].to_string();
    let second = call(&server, "POST", CHAT, &[("message", "Me too"), ("replyTo", &quoting), ("threadId", "5")]).unwrap();
    assert_eq!(second["threadId"].as_i64(), Some(id), "a quote goes where what it quotes is, whatever is named");
    // A quote in no thread names what it quotes all the same.
    let plain = call(&server, "POST", CHAT, &[("message", "Thanks"), ("replyTo", "5"), ("threadTitle", "Not one")]).unwrap();
    assert_eq!((plain["threadId"].as_i64(), plain.get("isThread")), (Some(5), None));
    // Its thread alone is read, its first message among it; the system message is not of it.
    let alone = history(&server, &[("threadId", &thread)]);
    assert_eq!(ids(&alone), [second["id"].as_i64().unwrap(), first["id"].as_i64().unwrap(), id]);
    let whole = history(&server, &[]);
    let begun = whole.as_array().unwrap().iter().find(|m| m["systemMessage"] == "thread_created").unwrap();
    assert!(begun.get("parent").is_none() && begun.get("threadId").is_none());
    let around = call(&server, "GET", &format!("{CHAT}/{quoting}/context"), &[("threadId", &thread), ("limit", "2")]).unwrap();
    assert_eq!(ids(&around), [id, first["id"].as_i64().unwrap()]);
    assert_eq!(status(call(&server, "GET", &format!("{CHAT}/5/context"), &[("threadId", &thread)])), 404, "a message of another place");
}

#[test]
fn a_thread_that_isnt_there_is_a_404_that_says_so() {
    let server = serving(Chat::default());
    for (method, path, fields) in [
        ("GET", CHAT.to_string(), vec![("lookIntoFuture", "0"), ("threadId", "5")]),
        ("GET", format!("{CHAT}/5/context"), vec![("threadId", "5")]),
        ("POST", CHAT.to_string(), vec![("message", "Hello"), ("threadId", "5")]),
        ("GET", format!("{CHAT}/threads/5"), vec![]),
        ("PUT", format!("{CHAT}/threads/5"), vec![("threadTitle", "Roof")]),
    ] {
        let refused = call(&server, method, &path, &fields).unwrap_err();
        assert_eq!(refused.0, 404, "{method} {path}");
        assert!(refused.1.contains("thread"), "{method} {path}: {}", refused.1);
    }
    assert_eq!(server.data.lock().unwrap().chat.rooms[0].messages.len(), 2, "nothing was sent elsewhere");
}

#[test]
fn a_thread_can_be_made_after_its_message_came() {
    let server = serving(Chat { threads: ThreadBook { in_two_steps: true, ..ThreadBook::default() }, ..Chat::default() });
    let head = call(&server, "POST", CHAT, &[("message", "Who comes?"), ("threadTitle", "Roof")]).unwrap();
    assert!(head.get("threadId").is_none() && head.get("isThread").is_none(), "an ordinary message: {head}");
    assert_eq!(ids(&call(&server, "GET", &format!("{CHAT}/threads/recent"), &[]).unwrap()), Vec::<i64>::new());
    server.data.lock().unwrap().chat.make_waiting_threads();
    let said = call(&server, "GET", &format!("{CHAT}/threads/recent"), &[]).unwrap();
    assert_eq!((said[0]["thread"]["id"].as_i64(), said[0]["first"]["isThread"].as_bool()), (head["id"].as_i64(), Some(true)));
    assert_eq!(said[0]["last"], Value::Null, "no reply yet");
}

#[test]
fn threads_are_listed_the_last_active_first_and_followed_by_who_wrote_in_them() {
    let server = serving(Chat::default());
    let (one, two) = {
        let chat = &mut server.data.lock().unwrap().chat;
        let one = chat.thread_elsewhere("abc123", "bob", "Roof", "Where is it?");
        let two = chat.thread_elsewhere("abc123", "bob", "Walls", "And that?");
        chat.reply_elsewhere("abc123", one, "chloe", "Here");
        (one, two)
    };
    let recent = |limit: &str| {
        let said = call(&server, "GET", &format!("{CHAT}/threads/recent"), &[("limit", limit)]).unwrap();
        said.as_array().unwrap().iter().map(|t| t["thread"]["id"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!((recent("50"), recent("1")), (vec![one, two], vec![one]));
    let followed = |offset: &str| {
        let said = call(&server, "GET", "v1/chat/subscribed-threads", &[("limit", "1"), ("offset", offset)]).unwrap();
        said.as_array().unwrap().iter().map(|t| t["thread"]["id"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(followed("0"), Vec::<i64>::new(), "the user wrote in none");
    call(&server, "POST", CHAT, &[("message", "I see"), ("threadId", &two.to_string())]).unwrap();
    let level = |id: i64, level: &str| call(&server, "POST", &format!("{CHAT}/threads/{id}/notify"), &[("level", level)]);
    assert_eq!(level(one, "1").unwrap()["attendee"]["notificationLevel"], 1);
    assert_eq!((followed("0"), followed("1"), followed("2")), (vec![two], vec![one], vec![]));
    level(two, "3").unwrap();
    assert_eq!(followed("0"), [one], "one told never to tell isn't followed");
    server.data.lock().unwrap().chat.threads.stuck_pages = true;
    assert_eq!(followed("7"), [one]);
    // A message of no thread, one that isn't its thread's first, a level that isn't one.
    let words = |r: Result<Value, (u16, String)>| r.unwrap_err();
    assert_eq!((words(level(5, "1")).0, words(level(9_999, "1")).0, words(level(one, "4")).0), (404, 404, 400));
}

#[test]
fn a_thread_is_renamed_by_who_may() {
    let server = serving(Chat::default());
    let id = server.data.lock().unwrap().chat.thread_elsewhere("abc123", "bob", "Roof", "Where is it?");
    let rename = |title: &str| call(&server, "PUT", &format!("{CHAT}/threads/{id}"), &[("threadTitle", title)]);
    assert_eq!((status(rename("Tiles")), status(rename(" "))), (403, 400), "it is bob's");
    server.data.lock().unwrap().chat.rooms[0].participant_type = 2;
    assert_eq!(rename("Tiles").unwrap()["thread"]["title"], "Tiles");
    let last = &history(&server, &[("limit", "1")])[0];
    assert_eq!((last["systemMessage"].as_str(), last.get("parent")), (Some("thread_renamed"), None));
    server.data.lock().unwrap().chat.threads.bridged = true;
    assert_eq!(status(rename("Slates")), 406);
    server.data.lock().unwrap().chat.rooms[0].read_only = true;
    assert_eq!(status(rename("Slates")), 403);
}

#[test]
fn a_thread_outlives_its_first_message_and_not_the_history() {
    let server = serving(Chat::default());
    let id = {
        let chat = &mut server.data.lock().unwrap().chat;
        let id = chat.thread_elsewhere("abc123", "bob", "Roof", "Where is it?");
        chat.reply_elsewhere("abc123", id, "chloe", "Here");
        chat.rooms[0].messages.retain(|m| m.id != id);
        chat.rooms[0].participant_type = 2;
        id
    };
    let one = call(&server, "GET", &format!("{CHAT}/threads/{id}"), &[]).unwrap();
    assert_eq!((&one["first"], one["thread"]["numReplies"].as_i64(), one["last"]["message"].as_str()), (&Value::Null, Some(1), Some("Here")));
    call(&server, "DELETE", CHAT, &[]).unwrap();
    assert_eq!(call(&server, "GET", &format!("{CHAT}/threads/recent"), &[]).unwrap(), json!([]));
}

/// A server without threads takes a title and a thread's number for nothing, and writes nothing of
/// them.
#[test]
fn a_server_without_threads_knows_nothing_of_them() {
    let server = serving(Chat { features_off: vec!["threads"], ..Chat::default() });
    let head = call(&server, "POST", CHAT, &[("message", "Who comes?"), ("threadTitle", "Roof")]).unwrap();
    let id = head["id"].to_string();
    call(&server, "POST", CHAT, &[("message", "I do"), ("threadId", &id)]).unwrap();
    call(&server, "POST", CHAT, &[("message", "Me too"), ("replyTo", &id)]).unwrap();
    let all = history(&server, &[("threadId", &id)]);
    assert_eq!(all.as_array().unwrap().len(), 5);
    assert!(!all.to_string().contains("thread"), "{all}");
    for path in [format!("{CHAT}/threads/recent"), "v1/chat/subscribed-threads".into(), format!("{CHAT}/threads/{id}")] {
        assert_eq!(status(call(&server, "GET", &path, &[])), 404);
    }
}

#[test]
fn the_next_call_about_threads_is_refused_as_a_test_asks() {
    let server = serving(Chat::default());
    for (method, path) in [("GET", "threads/recent"), ("GET", "threads/5"), ("PUT", "threads/5"), ("POST", "threads/5/notify")] {
        server.data.lock().unwrap().chat.threads.refuse_next = Some((418, "level"));
        assert_eq!(call(&server, method, &format!("{CHAT}/{path}"), &[]).unwrap_err().0, 418, "{method} {path}");
    }
    server.data.lock().unwrap().chat.rooms[0].lobby = true;
    assert_eq!(status(call(&server, "GET", &format!("{CHAT}/threads/recent"), &[])), 200, "nothing to read in a waiting room");
}
