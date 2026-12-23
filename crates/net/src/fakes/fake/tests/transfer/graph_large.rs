// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail larger than one request to Microsoft Graph takes (4 MB): its files put in one by one,
//! the large ones by an upload session, before the message goes to its folder. Whatever stops it,
//! the folder never has a message without all of its files, and nothing is left elsewhere.

use super::deposit::{Rig, kept};
use super::*;
use crate::fakes::fake_graph::{Post, Put};
use quatrelle_model::job::transfer::{
    Halt, TRANSFER_GRAPH_FILES, TRANSFER_GRAPH_SHARED, TRANSFER_GRAPH_STALLED, TRANSFER_GRAPH_TEXT, TRANSFER_GRAPH_TOO_BIG, TRANSFER_MAYBE_TWICE,
    TransferState,
};

mod pace;

/// `len` bytes no two stretches of which are alike.
pub(super) fn bytes(len: usize, seed: usize) -> Vec<u8> {
    (0..len).map(|i| (i.wrapping_mul(31).wrapping_add(i / 977).wrapping_add(seed) % 251) as u8).collect()
}

/// A message with these files.
pub(super) fn with_files(id: &str, files: &[Vec<u8>]) -> Vec<u8> {
    let mut raw = format!(
        "From: zoe@studio.example\r\nTo: me@studio.example\r\nMessage-ID: <{id}@studio.example>\r\nSubject: {id}\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee.\r\n"
    );
    for (i, f) in files.iter().enumerate() {
        raw.push_str(&format!(
            "--b\r\nContent-Type: application/pdf; name=\"{i}.pdf\"\r\nContent-Disposition: attachment; filename=\"{i}.pdf\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            crate::imap::base64(f)
        ));
    }
    raw.push_str("--b--\r\n");
    raw.into_bytes()
}

pub(super) fn files_of(raw: &[u8]) -> Vec<Vec<u8>> {
    let p = quatrelle_mime::parse(raw).unwrap();
    p.attachments.iter().map(|a| quatrelle_mime::attachment_data(raw, a.index).unwrap()).collect()
}

pub(super) fn server(p: &Peer) -> Arc<Mutex<fake_graph::Data>> {
    let Server::Graph(s) = &p.server else { panic!("Graph") };
    s.data.clone()
}

pub(super) fn rig(name: &str, raws: &[Vec<u8>]) -> (Rig, Arc<Mutex<fake_graph::Data>>) {
    let r = Rig::new(name, Peer::new(Kind::Graph, "a2"), raws);
    let data = server(&r.to);
    (r, data)
}

/// The one message sent is in Work, whole, as mail received; and nothing is left elsewhere.
pub(super) fn arrived(r: &Rig, name: &str, files: &[Vec<u8>]) {
    assert!(r.all_filed(), "{name}: {:?}", r.states());
    let there = r.there();
    assert_eq!(there.len(), 1, "{name}");
    assert!(files_of(&there[0].raw) == files, "{name}: not the files sent");
    assert!(server(&r.to).lock().unwrap().messages.iter().all(|m| !m.draft), "{name}: a draft");
    assert!(nothing_left(r), "{name}: left behind");
}

pub(super) fn nothing_left(r: &Rig) -> bool {
    r.to.held(&r.store, "Deleted Items").is_empty()
}

/// A file of 5 MB goes by an upload session, in ranges Graph takes, its address never given the
/// token; those under 3 MB beside it go one request each, in their order.
#[test]
fn a_large_message_goes_whole() {
    let files = [bytes(2_000_000, 1), bytes(5_000_000, 2), bytes(2_900_000, 3), bytes(10, 4)];
    let (mut r, data) = rig("large", &[with_files("large", &files), mail("one", "one")]);
    r.file_all();
    assert!(r.all_filed(), "{:?}", r.states());
    let there = r.there();
    assert_eq!(subjects(&there), ["large", "one"]);
    let large = there.iter().find(|h| h.raw.len() > 1_000_000).unwrap();
    assert!(files_of(&large.raw) == files, "not the files sent");
    assert_eq!((large.seen, large.received), (false, quatrelle_jmap::utc_date(CAME).unwrap()));
    assert!(nothing_left(&r));
    let d = data.lock().unwrap();
    assert!(!d.filing.told_a_token, "the upload's address was given the token");
    assert_eq!(d.filing.opened, 1, "one session, for the one large file");
    assert_eq!(d.filing.ranges.iter().map(|(_, n)| n).sum::<usize>(), 5_000_000);
    assert!(d.messages.iter().all(|m| !m.draft));
    drop(d);
    r.end();
}

/// Files none of which is large, but together more than one request takes.
#[test]
fn small_files_together_too_many_for_one_request_go_one_by_one() {
    let files = [bytes(2_000_000, 1), bytes(2_000_000, 2), bytes(2_000_000, 3)];
    let (mut r, data) = rig("many", &[with_files("many", &files)]);
    r.file_all();
    arrived(&r, "many", &files);
    assert_eq!(data.lock().unwrap().filing.opened, 0);
    r.end();
}

/// Cut in the middle of a file: it goes on from where the server is, what it has not sent again.
#[test]
fn a_cut_upload_goes_on_where_the_server_is() {
    cut(&[
        ("kept", &[Put::Taken, Put::CutKept], false, 9_000_000, 1),
        ("lost", &[Put::Taken, Put::CutLost], false, 9_000_000 + 3_932_160, 1),
        ("busy", &[Put::Status(503), Put::Status(429)], false, 9_000_000 + 2 * 3_932_160, 1),
    ]);
}

/// The server doesn't say where it is, or forgot the session: the file goes from its start in a
/// new one, unless it is there already.
#[test]
fn a_forgotten_upload_starts_again() {
    cut(&[
        ("unsaid", &[Put::Taken, Put::CutLost], true, 9_000_000 + 2 * 3_932_160, 2),
        ("expired", &[Put::Taken, Put::Expired], false, 9_000_000 + 2 * 3_932_160, 2),
        // The last range's answer: the file is there already.
        ("last", &[Put::Taken, Put::Taken, Put::CutKept], false, 9_000_000, 1),
    ]);
}

/// A file of 9 MB, three ranges: what becomes of the first ones, whether the server says where
/// it is, and how many bytes and sessions the whole takes then.
fn cut(cases: &[(&str, &[Put], bool, usize, usize)]) {
    let files = [bytes(9_000_000, 5)];
    for &(name, puts, no_state, sent, sessions) in cases {
        let (mut r, data) = rig(name, &[with_files("cut", &files)]);
        {
            let mut d = data.lock().unwrap();
            d.filing.puts = puts.iter().copied().collect();
            d.filing.no_state = no_state;
        }
        r.file_all();
        arrived(&r, name, &files);
        let d = data.lock().unwrap();
        assert_eq!((d.filing.ranges.iter().map(|(_, n)| n).sum::<usize>(), d.filing.opened), (sent, sessions), "{name}: {:?}", d.filing.ranges);
        assert!(!d.filing.told_a_token, "{name}");
        drop(d);
        r.end();
    }
}

/// A file whose one request's answer is lost isn't there twice.
#[test]
fn a_small_file_whose_answer_is_lost_is_not_put_twice() {
    let files = [bytes(2_000_000, 1), bytes(2_000_000, 2), bytes(10, 3)];
    let (mut r, data) = rig("post-cut", &[with_files("post", &files)]);
    data.lock().unwrap().filing.posts_cut = 1;
    r.file_all();
    arrived(&r, "post-cut", &files);
    r.end();
}

/// A file whose answer is lost and that comes in late, once it was sent again: a message that may
/// have it twice isn't counted on, or the next file lost would pass for there. As big as the
/// others, it wouldn't show.
#[test]
fn a_file_that_comes_in_late_never_stands_for_another() {
    let files = [bytes(2_000_000, 1), bytes(2_000_000, 2), bytes(2_000_000, 3), bytes(2_000_000, 4)];
    for posts in [vec![Post::Late], vec![Post::Late, Post::Taken, Post::Lost], vec![Post::Taken, Post::Late, Post::Taken]] {
        let (mut r, data) = rig("late", &[with_files("late", &files)]);
        data.lock().unwrap().filing.posts = posts.iter().copied().collect();
        r.file_all();
        arrived(&r, &format!("{posts:?}"), &files);
        r.end();
    }
}

/// A server that keeps each file twice: the copy isn't the message, and the original stays.
#[test]
fn a_copy_with_a_file_more_isnt_the_message() {
    let (mut r, data) = rig("twice", &[with_files("twice", &[bytes(10, 1), bytes(20, 2)])]);
    data.lock().unwrap().filing.twice = true;
    r.file_all();
    assert_eq!(r.states(), [kept(TRANSFER_MAYBE_TWICE)]);
    r.end();
}

/// The server takes no range, ever: the original stays, and the folder has nothing; nor has the
/// mailbox anywhere the message unfinished.
#[test]
fn an_upload_that_never_ends_leaves_nothing() {
    let (mut r, data) = rig("never", &[with_files("never", &[bytes(4_000_000, 1)])]);
    data.lock().unwrap().filing.then = Some(Put::CutLost);
    for _ in 0..6 {
        let transfer::Event::Filed { halt, more, .. } = r.file() else { panic!("filed") };
        assert!(r.there().is_empty(), "never in its folder without its file");
        if !more {
            break;
        }
        assert!(matches!(halt, Some(Halt::Wait { .. })), "{halt:?}");
        until(&r.pool, "online again", |e| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if account == "a2"));
    }
    assert_eq!(r.states(), [kept(TRANSFER_GRAPH_STALLED)]);
    assert!(data.lock().unwrap().messages.is_empty());
    r.end();
}

/// An address for the file that isn't https, or isn't Microsoft's: nothing is sent there.
#[test]
fn an_upload_elsewhere_is_refused() {
    let elsewhere = crate::http::tests::bind();
    let port = elsewhere.1.rsplit(':').next().unwrap().trim_end_matches('/').to_string();
    for url in [
        "http://outlook.office.com/api/gv1.0/upload?authtoken=zq7signed".to_string(),
        "https://outlook.office.com.example.org/upload?authtoken=zq7signed".into(),
        "https://zq7signed@outlook.office.com/upload".into(),
        "https://outlook.office.com:8443/upload".into(),
        format!("https://127.0.0.1:{port}/upload"),
        String::new(),
    ] {
        let (mut r, data) = rig("elsewhere", &[with_files("elsewhere", &[bytes(4_000_000, 1)]), mail("one", "one")]);
        data.lock().unwrap().filing.session_url = Some(url.clone());
        r.file_all();
        assert!(matches!(&r.states()[0], TransferState::Kept { why } if !why.contains("zq7signed")), "{url}: {:?}", r.states());
        assert_eq!(subjects(&r.there()), ["one"], "{url}: the next one goes");
        assert!(nothing_left(&r), "{url}");
        assert!(data.lock().unwrap().filing.ranges.is_empty(), "{url}");
        r.end();
    }
    elsewhere.0.set_nonblocking(true).unwrap();
    assert!(elsewhere.0.accept().is_err(), "it was reached");
}

/// The upload's address is a key: it is in no line of the log, even as the upload fails.
#[test]
fn the_log_never_has_an_uploads_address() {
    let tap = crate::fakes::logs::tap(|l| l.contains("zq7signed") || l.contains("upload-") || l.contains("transfer 1"));
    let (mut r, data) = rig("log", &[with_files("log", &[bytes(4_000_000, 1)])]);
    data.lock().unwrap().filing.puts = [Put::CutLost, Put::Status(500), Put::Expired, Put::Status(400)].into();
    r.file();
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("transfer 1")), "the log is heard");
    assert!(!lines.iter().any(|l| l.contains("zq7signed") || l.contains("upload-")), "{lines:?}");
    r.end();
}

/// The answer to the last step, the message going to its folder, is lost: it is there once.
#[test]
fn a_cut_move_is_filed_once() {
    let files = [bytes(4_000_000, 1)];
    let (mut r, data) = rig("move", &[with_files("move", &files)]);
    data.lock().unwrap().filing.moves_cut = 1;
    r.file_all();
    arrived(&r, "move", &files);
    r.end();
}

/// The answer to the first step is lost, or the server goes in the middle: the message begun is
/// taken away before another is, and one the user deleted, though it's the same, isn't touched.
#[test]
fn a_message_begun_and_lost_is_taken_away() {
    for gone in [false, true] {
        let files = [bytes(4_000_000, 1)];
        let raw = with_files("begun", &files);
        let to = Peer::new(Kind::Graph, "a2");
        to.deliver(&Store::memory(), "Deleted Items", &raw, true);
        let mut r = Rig::new("begun", to, &[raw]);
        let data = server(&r.to);
        if gone {
            data.lock().unwrap().filing.then = Some(Put::CutLost);
            let (d, stop) = (data.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
            let stopped = stop.clone();
            // The server goes at the first range.
            let watch = std::thread::spawn(move || {
                while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
                    let mut d = d.lock().unwrap();
                    if !d.filing.ranges.is_empty() {
                        d.down = true;
                        return;
                    }
                    drop(d);
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            let transfer::Event::Filed { halt, .. } = r.file() else { panic!("filed") };
            assert!(matches!(halt, Some(Halt::Wait { .. })), "{halt:?}");
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            watch.join().unwrap();
            let mut d = data.lock().unwrap();
            assert_eq!(d.messages.len(), 2, "the unfinished one is there");
            (d.down, d.filing.then) = (false, None);
            drop(d);
            until(&r.pool, "online again", |e| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if account == "a2"));
        } else {
            data.lock().unwrap().files_cut = 1;
        }
        r.file_all();
        assert!(r.all_filed(), "{:?}", r.states());
        assert!(files_of(&r.there()[0].raw) == files);
        assert_eq!((r.there().len(), r.to.held(&r.store, "Deleted Items").len()), (1, 1), "the user's own is still there");
        r.end();
    }
}

/// What Microsoft 365 can't take stays, said as it is, and the rest goes on.
#[test]
fn what_microsoft_365_cant_take_stays() {
    let text = [mail("text", "text"), "Hello again.\r\n".repeat(340_000).into_bytes()].concat();
    let many = with_files("files", &vec![b"x".to_vec(); 251]);
    let (mut r, data) = rig("cant", &[with_files("big", &[bytes(6_000_000, 1)]), text, many, mail("one", "one")]);
    data.lock().unwrap().filing.mailbox_max = Some(5_000_000);
    r.file_all();
    assert_eq!(r.states()[..3], [kept(TRANSFER_GRAPH_TOO_BIG), kept(TRANSFER_GRAPH_TEXT), kept(TRANSFER_GRAPH_FILES)]);
    assert_eq!(subjects(&r.there()), ["one"]);
    assert!(nothing_left(&r));
    r.end();
}

/// A file between what Graph calls 3 MB and what we do: refused a session, it goes in one request.
#[test]
fn a_file_too_small_for_a_session_goes_in_one_request() {
    let files = [bytes(3_050_000, 1)];
    let (mut r, data) = rig("between", &[with_files("between", &files)]);
    data.lock().unwrap().filing.session_min = Some(3 << 20);
    r.file_all();
    arrived(&r, "between", &files);
    assert_eq!(data.lock().unwrap().filing.opened, 0);
    r.end();
}

/// Another mailbox opened in the account: Graph makes no upload session there, which is said
/// before anything is made; a message of small files goes.
#[test]
fn another_mailbox_takes_no_large_file() {
    let mut d = fake_graph::Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.shared.push("team@contoso.example".into());
    let work = d.shared_folder("team@contoso.example", "Work", None, None);
    d.shared_folder("team@contoso.example", "Deleted Items", None, Some("deleteditems"));
    let s = fake_graph::serve(d);
    let c = crate::graph::Client::connect(&s.base, fake_graph::TOKEN).unwrap();
    let file = |raw: &[u8]| -> crate::Result<()> {
        let mut going = crate::graph::Going::default();
        going.begin(Duration::from_secs(60), Arc::default());
        match c.import_transfer(raw, &work, Some("team@contoso.example"), &transfer::TransferMarks::default(), &mut going)? {
            crate::graph::Filing::Made(_) => Ok(()),
            _ => panic!("not in one step"),
        }
    };
    let e = file(&with_files("large", &[bytes(4_000_000, 1)])).unwrap_err();
    assert_eq!(e.to_string(), TRANSFER_GRAPH_SHARED);
    assert!(s.data.lock().unwrap().messages.is_empty());
    file(&with_files("small", &[bytes(2_000_000, 1), bytes(2_000_000, 2)])).unwrap();
    let d = s.data.lock().unwrap();
    assert_eq!(d.messages.iter().map(|m| m.folder.clone()).collect::<Vec<_>>(), [work]);
}
