// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the user's files and of a file shared in a conversation, over the fake server (and,
//! for a server that lies about sizes, a raw one that says what the test wants).

use std::io::{Read, Write};
use std::net::TcpListener;

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, Files, LOGIN, Server};

const TOKEN: &str = "abcd1234";

fn signed_in(base: &str) -> Nextcloud {
    Nextcloud::on(base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

/// A server with Talk's chat, a room `abcd1234` and the folder `/Talk`.
fn serving() -> Server {
    let mut files = Files::default();
    files.folders.insert("/Talk".into());
    let rooms = vec![ChatRoom::new(TOKEN, "Budget", 2)];
    fake_nextcloud::serve(Data { chat: Chat { caps: true, rooms, ..Chat::default() }, dav: files, ..Data::default() })
}

/// What the server says it offers, with its calls forgotten.
fn caps(server: &Server) -> quatrelle_model::NextcloudCaps {
    let caps = signed_in(&server.base).capabilities().unwrap();
    server.data.lock().unwrap().calls.clear();
    caps
}

/// A folder of this test's own in the temporary folder, empty.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-dav-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn written(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    path
}

/// A server that answers whatever is asked with these bytes, once.
fn raw(answer: Vec<u8>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => seen.extend_from_slice(&buf[..n]),
                }
            }
            let _ = s.write_all(&answer);
        }
    });
    base
}

#[test]
fn a_file_is_downloaded_with_a_safe_name_and_private_rights() {
    let server = serving();
    server.data.lock().unwrap().dav.files.insert("/Talk/plan.txt".into(), "the plan".into());
    let dir = scratch("safe-name");
    let n = signed_in(&server.base);
    let at = n.dav_get_in("/Talk/plan.txt", &dir, "../../etc/passwd", MAX_DOWNLOAD).unwrap();
    assert_eq!(at.parent(), Some(dir.as_path()), "{at:?}");
    assert_eq!(at.file_name().unwrap(), "passwd");
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "the plan");
    // The same name again: a number, nothing written over.
    let again = n.dav_get_in("Talk/plan.txt", &dir, "../../etc/passwd", MAX_DOWNLOAD).unwrap();
    assert_eq!(again.file_name().unwrap(), "passwd (2)");
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "the plan");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o600);
        let to = dir.join("chosen.txt");
        n.dav_get("/Talk/plan.txt", &to, MAX_DOWNLOAD).unwrap();
        assert_eq!(std::fs::metadata(&to).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // The server saw the app password and the path, each segment encoded.
    let call = server.calls().into_iter().find(|c| c.method == "GET").unwrap();
    assert_eq!(call.target, "/remote.php/dav/files/ana/Talk/plan.txt");
    assert!(call.shows(LOGIN, APP_PASSWORD));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_name_that_is_taken_everywhere_is_refused_without_writing_over() {
    let server = serving();
    server.data.lock().unwrap().dav.files.insert("/Talk/a.txt".into(), "x".into());
    let dir = scratch("all-taken");
    written(&dir, "a.txt", "mine");
    for n in 2..=NUMBERED_MAX {
        written(&dir, &format!("a ({n}).txt"), "mine");
    }
    let e = signed_in(&server.base).dav_get_in("/Talk/a.txt", &dir, "a.txt", MAX_DOWNLOAD).unwrap_err();
    assert!(matches!(e, NextcloudError::Failed(_)), "{e:?}");
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "mine");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_too_big_is_refused_before_reading() {
    // 600 MiB announced, nothing sent: refused on the head, nothing left behind.
    let base = raw(b"HTTP/1.1 200 OK\r\nContent-Length: 629145600\r\nConnection: close\r\n\r\n".to_vec());
    let dir = scratch("too-big");
    let e = signed_in(&base).dav_get_in("/Talk/huge.bin", &dir, "huge.bin", MAX_DOWNLOAD).unwrap_err();
    assert_eq!(e, NextcloudError::TooBig);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "no file is left");
    // A caller's cap is kept too.
    let server = serving();
    server.data.lock().unwrap().dav.files.insert("/Talk/ten.txt".into(), "0123456789".into());
    let to = dir.join("ten.txt");
    assert_eq!(signed_in(&server.base).dav_get("/Talk/ten.txt", &to, 5).unwrap_err(), NextcloudError::TooBig);
    assert!(!to.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_server_that_lies_about_the_size_is_cut() {
    let dir = scratch("lies");
    let two_mib = vec![b'x'; 2 << 20];
    // No length at all: the body runs to the end of the connection, and is cut at the cap.
    let mut open_ended = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
    open_ended.extend_from_slice(&two_mib);
    let to = dir.join("open-ended.bin");
    assert_eq!(signed_in(&raw(open_ended)).dav_get("/Talk/f", &to, 1 << 20).unwrap_err(), NextcloudError::TooBig);
    assert!(!to.exists(), "a file cut is removed");
    // Chunks that add up to more than the cap, whatever the first said.
    let mut chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
    for _ in 0..2 {
        chunked.extend_from_slice(format!("{:x}\r\n", 1 << 20).as_bytes());
        chunked.extend_from_slice(&vec![b'y'; 1 << 20]);
        chunked.extend_from_slice(b"\r\n");
    }
    chunked.extend_from_slice(b"0\r\n\r\n");
    let to = dir.join("chunked.bin");
    assert_eq!(signed_in(&raw(chunked)).dav_get("/Talk/f", &to, (1 << 20) + 5).unwrap_err(), NextcloudError::TooBig);
    assert!(!to.exists());
    // A length of 10 KiB with 2 MiB behind it: no more than the 10 KiB is taken.
    let mut short = b"HTTP/1.1 200 OK\r\nContent-Length: 10240\r\nConnection: close\r\n\r\n".to_vec();
    short.extend_from_slice(&two_mib);
    let to = dir.join("short.bin");
    assert_eq!(signed_in(&raw(short)).dav_get("/Talk/f", &to, 1 << 20).unwrap(), 10_240);
    assert_eq!(std::fs::metadata(&to).unwrap().len(), 10_240);
    // A body that ends before its length: an error, and nothing left.
    let cut = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nshort".to_vec();
    let to = dir.join("cut.bin");
    assert!(signed_in(&raw(cut)).dav_get("/Talk/f", &to, 1 << 20).is_err());
    assert!(!to.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_redirect_is_not_followed_with_the_password() {
    let base = raw(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/elsewhere\r\nContent-Length: 0\r\n\r\n".to_vec());
    let dir = scratch("redirect");
    let to = dir.join("r.bin");
    let e = signed_in(&base).dav_get("/Talk/f", &to, 1 << 20).unwrap_err();
    assert!(matches!(e, NextcloudError::Failed(_)), "{e:?}");
    assert!(!to.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_download_that_is_refused_says_why_and_leaves_nothing() {
    let server = serving();
    let dir = scratch("refused");
    let to = dir.join("gone.txt");
    let e = signed_in(&server.base).dav_get("/Talk/missing.txt", &to, 1 << 20).unwrap_err();
    assert!(matches!(e, NextcloudError::Refused { status: 404, .. }), "{e:?}");
    assert!(!to.exists());
    let signed_out = Nextcloud::on(&server.base);
    assert_eq!(signed_out.dav_get("/Talk/a", &to, 1).unwrap_err(), NextcloudError::SignIn);
    let _ = std::fs::remove_dir_all(&dir);
}

/// "Save as" over a file the user has: a download that fails (the file gone from the server,
/// past its cap, cut on the way) leaves that file as it was, and nothing beside it; one that
/// comes whole replaces it.
#[test]
fn a_download_that_fails_keeps_the_file_it_would_have_replaced() {
    let server = serving();
    server.data.lock().unwrap().dav.files.insert("/Talk/ten.txt".into(), "0123456789".into());
    let dir = scratch("kept");
    let to = written(&dir, "mine.txt", "my own notes");
    let n = signed_in(&server.base);
    let e = n.dav_get("/Talk/missing.txt", &to, 1 << 20).unwrap_err();
    assert!(matches!(e, NextcloudError::Refused { status: 404, .. }), "{e:?}");
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "my own notes", "the 404 lost it");
    assert_eq!(n.dav_get("/Talk/ten.txt", &to, 5).unwrap_err(), NextcloudError::TooBig);
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "my own notes", "the cap lost it");
    let cut = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nshort".to_vec();
    assert!(signed_in(&raw(cut)).dav_get("/Talk/f", &to, 1 << 20).is_err());
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "my own notes", "the cut lost it");
    let names = || std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>();
    assert_eq!(names(), ["mine.txt"], "something was left beside it");
    assert_eq!(n.dav_get("/Talk/ten.txt", &to, 1 << 20).unwrap(), 10);
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "0123456789");
    assert_eq!(names(), ["mine.txt"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_path_that_could_leave_the_files_is_refused_before_anything_is_sent() {
    let server = serving();
    let n = signed_in(&server.base);
    let dir = scratch("paths");
    for bad in ["", "/", "../etc/passwd", "/Talk/../../x", "/Talk//x", "/Talk/./x", "Talk/x/", "/Talk/a\nb", "/Talk/a\\b", &"a".repeat(300)] {
        assert!(n.dav_exists(bad).is_err(), "{bad:?}");
        assert!(n.dav_mkcol(bad).is_err(), "{bad:?}");
        assert!(n.dav_get(bad, &dir.join("x"), 10).is_err(), "{bad:?}");
        assert!(n.talk_share(TOKEN, bad, "r", &ShareMeta::default()).is_err(), "{bad:?}");
    }
    assert!(server.calls().is_empty(), "{:?}", server.routes());
    assert!(!dir.join("x").exists());
    // Each segment of a good one is encoded.
    assert_eq!(n.dav_url("/Talk/My plan #1?.txt").unwrap(), format!("{}/remote.php/dav/files/ana/Talk/My%20plan%20%231%3F.txt", server.base));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn attach_puts_then_shares_in_the_room() {
    let server = serving();
    let dir = scratch("attach");
    let file = written(&dir, "budget.txt", "the numbers");
    let caps = caps(&server);
    signed_in(&server.base).talk_attach(&caps, TOKEN, false, &file, Place::default()).unwrap();
    let routes = server.routes();
    let put = routes.iter().position(|r| r == "PUT /remote.php/dav/files/ana/Talk/budget.txt").expect("a PUT");
    let share = routes.iter().position(|r| r == "POST /ocs/v2.php/apps/files_sharing/api/v1/shares").expect("a share");
    assert!(put < share, "{routes:?}");
    let call = server.calls().into_iter().find(|c| c.method == "PUT").unwrap();
    assert_eq!(call.header("If-None-Match"), Some("*"));
    let call = server.calls().into_iter().find(|c| c.target.contains("/shares")).unwrap();
    let field = |k: &str| call.form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    assert_eq!((field("shareType").as_str(), field("shareWith").as_str(), field("path").as_str()), ("10", TOKEN, "/Talk/budget.txt"));
    assert!(!call.form.iter().any(|(k, _)| k == "talkMetaData"), "nothing to say of a file: {call:?}");
    assert!(field("referenceId").starts_with("quatrelle") || field("referenceId").len() >= 16, "{call:?}");
    let data = server.data.lock().unwrap();
    assert_eq!(data.dav.files.get("/Talk/budget.txt").map(String::as_str), Some("the numbers"));
    assert_eq!(data.dav.shares.len(), 1);
    drop(data);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The file went up and the server's answer never came: it is looked for, and shared, not put a
/// second time under another name.
#[test]
fn a_file_put_whose_answer_is_lost_is_found_and_serves() {
    let server = serving();
    let dir = scratch("lost-put");
    let file = dir.join("sound.wav");
    std::fs::write(&file, b"RIFF\xFF\xFE\0\0WAVE").unwrap();
    let caps = caps(&server);
    server.data.lock().unwrap().dav.lose_next_put = true;
    signed_in(&server.base).talk_attach(&caps, TOKEN, false, &file, Place::default()).unwrap();
    let data = server.data.lock().unwrap();
    assert_eq!(data.dav.files.keys().collect::<Vec<_>>(), ["/Talk/sound.wav"]);
    assert_eq!(data.dav.shares.iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["/Talk/sound.wav"]);
    assert_eq!(data.calls.iter().filter(|c| c.method == "PUT").count(), 1);
    drop(data);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Only what was sent is taken for it: nothing there, or a file of another size, is a failure.
#[test]
fn a_file_that_isnt_the_one_sent_is_not_taken_for_it() {
    let server = serving();
    let n = signed_in(&server.base);
    server.data.lock().unwrap().dav.files.insert("/Talk/a.txt".into(), "four".into());
    assert!(n.dav_holds("/Talk/a.txt", 4));
    assert!(!n.dav_holds("/Talk/a.txt", 5) && !n.dav_holds("/Talk/b.txt", 4) && !n.dav_holds("/Talk", 0));
    server.data.lock().unwrap().next.push_back((0, String::new()));
    let lost = n.dav_put_from("/Talk/b.txt", b"four".as_slice(), 4, MAX_UPLOAD);
    assert!(matches!(lost, Err(NextcloudError::Network(_))), "{lost:?}");
}

/// Nothing is shared where nothing can be written, nor from a waiting room.
#[test]
fn a_room_that_takes_no_message_takes_no_file() {
    for (read_only, lobby, status) in [(true, false, 403), (false, true, 412)] {
        let server = serving();
        {
            let mut data = server.data.lock().unwrap();
            data.dav.files.insert("/Talk/a.wav".into(), "x".into());
            let room = &mut data.chat.rooms[0];
            (room.read_only, room.lobby) = (read_only, lobby);
        }
        let voice = ShareMeta { voice: true, ..ShareMeta::default() };
        let refused = signed_in(&server.base).talk_share(TOKEN, "/Talk/a.wav", "ref", &voice);
        assert!(matches!(refused, Err(NextcloudError::Refused { status: s, .. }) if s == status), "{refused:?}");
        assert!(server.data.lock().unwrap().chat.rooms[0].messages.is_empty());
    }
}

/// What a share says of its message, as Talk reads it; and the fake keeps a voice message one only
/// under a name Talk keeps, as Talk does.
#[test]
fn a_share_says_what_its_message_is() {
    let server = serving();
    let n = signed_in(&server.base);
    let all = ShareMeta { voice: true, caption: Some("the \"plan\"".into()), place: Place { silent: true, ..Place::answering(Some(7)) } };
    let empty = ShareMeta { voice: false, caption: Some(" ".into()), place: Place::answering(Some(-1)) };
    for (name, meta) in [("a.wav", &all), ("a.m4a", &all), ("b.txt", &empty)] {
        server.data.lock().unwrap().dav.files.insert(format!("/Talk/{name}"), "x".into());
        n.talk_share(TOKEN, &format!("/Talk/{name}"), name, meta).unwrap();
    }
    let said: Vec<Option<serde_json::Value>> =
        server.calls().iter().map(|c| c.form.iter().find(|(k, _)| k == "talkMetaData").map(|(_, v)| serde_json::from_str(v).unwrap())).collect();
    let whole = serde_json::json!({"messageType": "voice-message", "replyTo": 7, "caption": "the \"plan\"", "silent": true});
    assert_eq!(said, [Some(whole.clone()), Some(whole), None]);
    let kept: Vec<bool> = server.data.lock().unwrap().chat.rooms[0].messages.iter().map(|m| m.voice).collect();
    assert_eq!(kept, [true, false, false]);
}

#[test]
fn attach_uses_a_free_name() {
    let server = serving();
    {
        let mut data = server.data.lock().unwrap();
        data.dav.files.insert("/Talk/budget.txt".into(), "old".into());
        data.dav.files.insert("/Talk/budget (2).txt".into(), "old".into());
    }
    let dir = scratch("free-name");
    let file = written(&dir, "budget.txt", "new");
    signed_in(&server.base).talk_attach(&caps(&server), TOKEN, false, &file, Place::default()).unwrap();
    let data = server.data.lock().unwrap();
    assert_eq!(data.dav.files.get("/Talk/budget (3).txt").map(String::as_str), Some("new"));
    assert_eq!(data.dav.files.get("/Talk/budget.txt").map(String::as_str), Some("old"), "nothing was written over");
    assert_eq!(data.dav.shares[0].1, "/Talk/budget (3).txt");
    drop(data);
    // Every number taken: said, nothing put.
    let server = serving();
    {
        let mut data = server.data.lock().unwrap();
        data.dav.files.insert("/Talk/budget.txt".into(), "old".into());
        for n in 2..=NUMBERED_MAX {
            data.dav.files.insert(format!("/Talk/budget ({n}).txt"), "old".into());
        }
    }
    let e = signed_in(&server.base).talk_attach(&caps(&server), TOKEN, false, &file, Place::default()).unwrap_err();
    assert!(matches!(e, NextcloudError::Failed(_)), "{e:?}");
    assert!(!server.routes().iter().any(|r| r.starts_with("PUT ")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server that keeps the conversations' files apart: the file still goes straight into the
/// attachments folder and is shared from there. Theirs isn't a folder made from here.
#[test]
fn a_file_goes_in_the_attachments_folder_even_where_talk_keeps_the_conversations_apart() {
    let server = serving();
    let dir = scratch("subfolder");
    let file = written(&dir, "a.txt", "a");
    let caps = caps(&server);
    assert!(caps.subfolders, "the fake says Talk keeps conversations apart");
    signed_in(&server.base).talk_attach(&caps, TOKEN, false, &file, Place::default()).unwrap();
    assert!(!server.routes().iter().any(|r| r.starts_with("MKCOL")), "no folder made: {:?}", server.routes());
    let data = server.data.lock().unwrap();
    assert_eq!(data.dav.files.keys().collect::<Vec<_>>(), ["/Talk/a.txt"]);
    drop(data);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_file_in_a_federated_room_without_the_capability() {
    let server = serving();
    let dir = scratch("federated");
    let file = written(&dir, "a.txt", "a");
    let mut caps = caps(&server);
    caps.federated_files = false;
    let e = signed_in(&server.base).talk_attach(&caps, TOKEN, true, &file, Place::default()).unwrap_err();
    assert!(matches!(&e, NextcloudError::Failed(m) if m == FEDERATED_FILES), "{e:?}");
    assert!(server.calls().is_empty(), "nothing was asked of the server: {:?}", server.routes());
    // With it, it goes through.
    caps.federated_files = true;
    signed_in(&server.base).talk_attach(&caps, TOKEN, true, &file, Place::default()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_upload_past_the_cap_or_not_a_file_is_refused_before_it_is_sent() {
    let server = serving();
    let dir = scratch("upload-cap");
    let file = written(&dir, "ten.txt", "0123456789");
    let n = signed_in(&server.base);
    assert_eq!(n.dav_put("/Talk/ten.txt", &file, 5).unwrap_err(), NextcloudError::TooBig);
    assert!(n.dav_put("/Talk/dir", &dir, 100).is_err(), "a folder isn't a file");
    assert!(n.dav_put("/Talk/none.txt", &dir.join("none"), 100).is_err());
    // The server's own 413 and a refused name are said.
    server.data.lock().unwrap().dav.refuse_put = Some(413);
    assert_eq!(n.dav_put("/Talk/ten.txt", &file, 100).unwrap_err(), NextcloudError::TooBig);
    n.dav_put("/Talk/ten.txt", &file, 100).unwrap();
    assert!(matches!(n.dav_put("/Talk/ten.txt", &file, 100), Err(NextcloudError::Failed(_))), "never over a file");
    let empty = written(&dir, "empty.txt", "");
    n.dav_put("/Talk/empty.txt", &empty, 100).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file put up is read a piece at a time as it is sent, never held whole: four transfers of a
/// 100 MB file at once would hold 400 MB otherwise.
#[test]
fn an_upload_is_read_as_it_is_sent() {
    use std::cell::Cell;
    use std::rc::Rc;
    struct Noted<R> {
        inner: R,
        largest: Rc<Cell<usize>>,
    }
    impl<R: Read> Read for Noted<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.largest.set(self.largest.get().max(buf.len()));
            self.inner.read(buf)
        }
    }
    let server = serving();
    let body = "0123456789abcdef".repeat(256 * 1024);
    let largest = Rc::new(Cell::new(0));
    let from = Noted { inner: io::Cursor::new(body.clone().into_bytes()), largest: largest.clone() };
    signed_in(&server.base).dav_put_from("/Talk/big.txt", from, body.len() as u64, MAX_UPLOAD).unwrap();
    assert!(largest.get() <= 64 * 1024, "{} bytes asked at once", largest.get());
    assert_eq!(server.data.lock().unwrap().dav.files.get("/Talk/big.txt").map(|f| f.len()), Some(body.len()));
    // A file shorter than said (cut while it was read) is never sent as if whole.
    let short = Noted { inner: io::Cursor::new(b"0123".to_vec()), largest: largest.clone() };
    assert!(signed_in(&server.base).dav_put_from("/Talk/short.txt", short, 10, MAX_UPLOAD).is_err());
    assert!(!server.data.lock().unwrap().dav.files.contains_key("/Talk/short.txt"));
}

#[test]
fn a_shared_file_without_path_only_links() {
    use quatrelle_model::pim::teams::Attachment;
    // The attachment as the message gives it: no path, so there is nothing of the user's to fetch.
    let a = Attachment::Shared {
        id: "9".into(),
        name: "plan.pdf".into(),
        path: None,
        link: Some("https://cloud.example/f/9".into()),
        size: Some(10),
        mime: None,
        preview: None,
        audio: false,
        voice: false,
    };
    let Attachment::Shared { path, link, .. } = &a else { panic!("shared") };
    assert!(path.is_none() && link.is_some());
    // And a path the user has no right to leave the files with is never turned into a request.
    let server = serving();
    assert!(signed_in(&server.base).dav_exists("").is_err());
    assert!(server.calls().is_empty());
}

#[test]
fn the_users_own_id_comes_from_the_server() {
    let mut files = Files::default();
    files.folders.insert("/Talk".into());
    let server = fake_nextcloud::serve(Data { dav: files, user_id: Some("5f3a9c".into()), ..Data::default() });
    let n = signed_in(&server.base);
    let id = n.user_id().unwrap();
    assert_eq!(id, "5f3a9c");
    let call = server.calls().into_iter().find(|c| c.target.contains("cloud/user")).unwrap();
    assert!(call.target.contains("format=json") && call.header("OCS-APIRequest") == Some("true"), "{call:?}");
    // Under the login the files aren't found; under the id they are.
    assert!(!n.dav_exists("/Talk").unwrap());
    assert!(n.with_user_id(&id).dav_exists("/Talk").unwrap());
    assert!(server.calls().iter().any(|c| c.target.starts_with("/remote.php/dav/files/5f3a9c/Talk")));
}

#[test]
fn an_unusable_user_id_falls_back_to_the_login() {
    for bad in ["", "../x", "a/b", "tab\there", &"x".repeat(300)] {
        let server = fake_nextcloud::serve(Data::default());
        let body = serde_json::json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": {"id": bad}}});
        server.data.lock().unwrap().next.push_back((200, body.to_string()));
        let n = signed_in(&server.base);
        assert!(n.user_id().is_err(), "{bad:?}");
        // No id known: the files are asked for under the login.
        let _ = n.dav_exists("/Talk");
        assert!(server.calls().last().is_some_and(|c| c.target.starts_with("/remote.php/dav/files/ana/")));
    }
}

#[test]
fn a_dot_user_id_is_refused() {
    for bad in [".", ".."] {
        let server = fake_nextcloud::serve(Data::default());
        let body = serde_json::json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": {"id": bad}}});
        server.data.lock().unwrap().next.push_back((200, body.to_string()));
        let n = signed_in(&server.base);
        assert!(n.user_id().is_err(), "{bad:?}");
        // No id known: nothing climbs the path, the files are asked for under the login.
        let _ = n.dav_exists("/Talk");
        let calls = server.calls();
        assert!(calls.iter().all(|c| !c.target.contains("/files/..") && !c.target.contains("/files/./")), "{calls:?}");
        assert!(calls.last().is_some_and(|c| c.target.starts_with("/remote.php/dav/files/ana/")));
    }
}
