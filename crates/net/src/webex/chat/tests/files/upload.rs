// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message sent with a file: what goes, once, and what is said when it doesn't.

use std::io::Write as _;

use quatrelle_model::pim::teams::{Block, ChatText, OutKind, OutState, Run};
use quatrelle_model::pim::webex::WEBEX_FILE_MAX;
use serde_json::Value;

use super::*;
use crate::webex::chat::files;
use crate::webex::chat::outbox::{OutFile, OutRecord};

fn plain(text: &str) -> ChatText {
    ChatText { blocks: vec![Block { runs: vec![Run { text: text.into(), ..Run::default() }], ..Block::default() }] }
}

/// The file at `path` as it is now, in a message that says `text`.
fn with_file(path: &Path, text: &str) -> OutRecord {
    let meta = std::fs::metadata(path).unwrap();
    let name = path.file_name().unwrap().to_str().unwrap().to_string();
    let file = OutFile { path: path.to_str().unwrap().into(), name, size: meta.len(), modified: crate::teams::files::modified_of(&meta) };
    OutRecord {
        seq: 7,
        chat: space_id("s0"),
        local: "webex-1".into(),
        text: NewText { body: plain(text), mentions: Vec::new() },
        reply_to: None,
        file: Some(file),
        what: OutKind::Send,
        made: 0,
        tries: 0,
        state: OutState::Waiting,
    }
}

/// A file of `len` zeros.
fn big(dir: &Path, len: u64) -> PathBuf {
    let path = dir.join("big.bin");
    std::fs::File::create(&path).unwrap().set_len(len).unwrap();
    path
}

impl Harness {
    /// What `out` came to; the outbox hears it too.
    fn sends(&mut self, out: &OutRecord) -> Result<Value, ApiError> {
        assert!(files::upload(&mut self.w, out));
        self.went()
    }

    fn went(&mut self) -> Result<Value, ApiError> {
        let Msg::File(news) = self.hears() else { panic!("not a file's news") };
        let (seq, result) = news.sent().unwrap();
        assert_eq!(seq, 7);
        self.w.hear(Msg::File(news));
        result
    }

    fn posts(&self) -> usize {
        self.calls().iter().filter(|c| c.starts_with("POST /v1/messages")).count()
    }
}

#[test]
fn a_message_goes_with_its_file() {
    let dir = folder("goes");
    let path = dir.join("plan.pdf");
    std::fs::write(&path, b"%PDF\r\n--quatrelle\r\n\x00\xff").unwrap();
    let mut h = sharing(&dir);
    let mut out = with_file(&path, "Voici le plan\n*tel quel*");
    out.reply_to = Some(message_id("roof"));
    let answer = h.sends(&out).unwrap();
    assert!(answer["files"][0].as_str().unwrap().contains("/v1/contents/"), "{answer}");
    let form = h.fake(|c| c.forms[0].clone());
    assert_eq!((form.get("roomId"), form.get("parentId")), (Some(space_id("s0").as_str()), Some(message_id("roof").as_str())));
    assert_eq!((form.get("text"), form.get("markdown"), form.fields.len()), (Some("Voici le plan\n*tel quel*"), None, 3));
    assert_eq!(form.head, "Content-Disposition: form-data; name=\"files\"; filename=\"plan.pdf\"\r\nContent-Type: application/pdf");
    assert_eq!(form.bytes, std::fs::read(&path).unwrap());
    // Looks go as Markdown, and a file alone says nothing.
    for b in &mut out.text.body.blocks {
        b.runs.iter_mut().for_each(|r| r.bold = true);
    }
    h.sends(&out).unwrap();
    assert!(h.fake(|c| c.forms[1].get("markdown").is_some_and(|t| t.contains("**")) && c.forms[1].get("text").is_none()));
    h.sends(&with_file(&path, "")).unwrap();
    assert_eq!(h.fake(|c| c.forms[2].fields.len()), 1);
}

/// Hostile, or just odd: a name with quotes and line ends is one value.
#[test]
fn an_odd_name_makes_no_header() {
    let dir = folder("odd");
    let path = dir.join("plan.pdf");
    std::fs::write(&path, b"x").unwrap();
    let mut h = sharing(&dir);
    let mut out = with_file(&path, "");
    out.file.as_mut().unwrap().name = "a\"; name=\"roomId\"\r\nX-Evil: 1\r\n\r\nb.txt".into();
    h.sends(&out).unwrap();
    let form = h.fake(|c| c.forms[0].clone());
    assert_eq!((form.head.split("\r\n").count(), form.fields.len(), form.bytes), (2, 1, b"x".to_vec()), "{}", form.head);
}

/// A file that isn't the one that was added isn't sent: changed, gone, a folder; before, or while it goes.
#[test]
fn a_file_changed_since_isnt_sent() {
    let dir = folder("changed");
    let mut h = sharing(&dir);
    let path = dir.join("plan.pdf");
    std::fs::write(&path, b"%PDF").unwrap();
    let out = with_file(&path, "Here");
    let older = OutRecord { file: out.file.clone().map(|f| OutFile { modified: f.modified - 1, ..f }), ..out.clone() };
    assert_eq!(h.sends(&older), Err(ApiError::FileGone));
    std::fs::write(&path, b"%PDF and more").unwrap();
    assert_eq!(h.sends(&out), Err(ApiError::FileGone));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(h.sends(&out), Err(ApiError::FileGone));
    std::fs::create_dir(&path).unwrap();
    assert_eq!(h.sends(&out), Err(ApiError::FileGone));
    // Longer than a connection holds: the rest of it waits to be read.
    let path = big(&dir, 64 << 20);
    let hold = h.server.data.lock().unwrap().hold.clone();
    let held = hold.lock().unwrap();
    assert!(files::upload(&mut h.w, &with_file(&path, "Here")));
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"more").unwrap();
    drop(held);
    assert_eq!(h.went(), Err(ApiError::FileGone));
    assert_eq!((h.posts(), h.w.blocked(), super::status(&h.told())), (0, None, vec![]), "Webex never had a whole message");
}

/// A hundred megabytes on their way: the list and the open space go on being read, and one goes at a time.
#[test]
fn reading_goes_on_while_a_big_file_goes() {
    let dir = folder("big");
    let mut h = sharing(&dir);
    h.open("s0", true);
    h.settle();
    let out = with_file(&big(&dir, WEBEX_FILE_MAX), "");
    let hold = h.server.data.lock().unwrap().hold.clone();
    let held = hold.lock().unwrap();
    assert!(files::upload(&mut h.w, &out));
    assert!(!files::upload(&mut h.w, &out), "one at a time");
    let before = h.asked().len();
    h.during(60);
    let asked = h.asked().split_off(before);
    let count = |start: &str| asked.iter().filter(|c| c.starts_with(start)).count();
    assert!(count("GET /v1/rooms?") >= 4 && count("GET /v1/messages?") >= 12, "{asked:?}");
    assert_eq!(h.posts(), 0);
    drop(held);
    h.went().unwrap();
    assert_eq!(h.fake(|c| c.forms[0].bytes.len() as u64), WEBEX_FILE_MAX);
    // One byte more isn't sent, nor a text too long.
    assert_eq!(h.sends(&with_file(&big(&dir, WEBEX_FILE_MAX + 1), "")), Err(ApiError::TooLong));
    let small = big(&dir, 3);
    assert_eq!(h.sends(&with_file(&small, &"x".repeat(7_440))), Err(ApiError::TooLong));
    h.sends(&with_file(&small, &"x".repeat(7_439))).unwrap();
    assert_eq!(h.posts(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The answer lost: it may be there, and it isn't sent again. Refused: it isn't.
#[test]
fn an_answer_lost_is_not_a_refusal() {
    let dir = folder("lost");
    let path = big(&dir, 3);
    let mut h = sharing(&dir);
    h.fake(|c| c.lost = Some("send"));
    assert_eq!(h.sends(&with_file(&path, "Here")), Err(ApiError::Unconfirmed));
    assert_eq!((h.posts(), h.fake(|c| c.posted)), (1, 1));
    for (status, e) in [(504, ApiError::Unconfirmed), (403, ApiError::Forbidden), (413, ApiError::TooLong), (400, ApiError::Refused(400))] {
        h.during(300);
        h.fake(|c| c.instead = vec![("POST /v1/messages", status, json!({}))]);
        assert_eq!(h.sends(&with_file(&path, "Here")), Err(e), "{status}");
    }
    h.during(300);
    h.fake(|c| (c.instead, c.limited, c.limited_times) = (Vec::new(), Some((0, Some("120".into()))), 1));
    assert_eq!(h.sends(&with_file(&path, "Here")), Err(ApiError::Busy { retry_after: Some(120) }));
    assert_eq!(h.w.blocked(), Some(Duration::from_secs(120)));
    assert!(!files::upload(&mut h.w, &with_file(&path, "Here")), "nothing goes before");
}

/// The worker ends, or someone else signs in, while a file goes: Webex has no message of it.
#[test]
fn a_file_under_way_ends_with_its_worker() {
    let dir = folder("ends");
    let path = big(&dir, 64 << 20);
    let mut h = sharing(&dir);
    let access = h.w.api.access.clone();
    let hold = h.server.data.lock().unwrap().hold.clone();
    let held = hold.lock().unwrap();
    assert!(files::upload(&mut h.w, &with_file(&path, "Here")));
    let Harness { w, rx, server, .. } = h;
    drop(w);
    let ended = rx.recv_timeout(Duration::from_secs(60));
    let result = if let Ok(Msg::File(news)) = ended { news.sent().unwrap().1 } else { panic!("the thread never ended") };
    assert_eq!(result, Err(ApiError::Network));
    drop(held);
    assert_eq!(server.data.lock().unwrap().chat.as_ref().unwrap().posted, 0);
    let mut h = sharing(&dir);
    locked(&h.w.api.access).signed_in("s1").unwrap();
    assert_eq!(h.sends(&with_file(&big(&dir, 3), "Here")), Err(ApiError::SignIn));
    assert_eq!(h.posts(), 0);
    drop(access);
}
