// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The images of the files shared in a message, against the fake Graph: fetched once, small, without the
//! token, then answered from the copy; for the chat on screen, a message not deleted, an image by its name
//! and the organisation's own drives alone; hostile redirects, sizes and servers; what the network's
//! failures cost; a deletion or an edit met on the way; and what the log says.

use quatrelle_model::pim::teams::Attachment;

use super::*;
use crate::http::Url;
use crate::teams::files::{Missed, fetch_image};

const DRIVE: &str = "https://contoso-my.sharepoint.com/personal/me_contoso_example/Documents";
const ROOF: &str = "https://contoso-my.sharepoint.com/personal/ana_contoso_example/Documents/roof.png";
const SITE: &str = "https://contoso.sharepoint.com/sites/team/plan.JPG";
const FLOOR: (u64, Duration) = (16 << 10, Duration::from_secs(60));

/// What the fake makes of a file's bytes as its thumbnail.
fn small(bytes: &[u8]) -> Vec<u8> {
    [b"small: ", bytes].concat()
}

/// A chat of two messages, the first carrying these files (id, name, address, bytes), opened on the screen
/// of a user whose OneDrive is [`DRIVE`].
fn sharing(files: &[(&str, &str, &str, &[u8])]) -> Run {
    let mut c = chat(CHAT, T0, 2);
    let mut t = teams_with(Vec::new());
    t.drive = Some(DRIVE.into());
    for (id, name, url, bytes) in files {
        c.messages[0].files.push((id.to_string(), name.to_string(), url.to_string()));
        t.shares.insert(url.to_string(), bytes.to_vec());
    }
    t.chats.push(c);
    let mut r = run(t);
    r.w.job(Job::Open { chat: Some(CHAT.into()) });
    r
}

fn roof() -> Run {
    sharing(&[("f1", "roof.png", ROOF, b"PNG")])
}

fn image(r: &Run, id: &str) -> Picture {
    Picture::File { chat: CHAT.into(), message: first(r), attachment: id.into() }
}

/// Turns, and a few milliseconds of this computer's clock between them (the lane is a thread).
fn wait(r: &mut Run, what: &str, done: impl Fn(&Run) -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !done(r) {
        assert!(Instant::now() < until, "{what} never came: {:?}", r.events());
        r.turn();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `span` of the test's clock, the lane let run.
fn settle(r: &mut Run, span: Duration) {
    let end = r.at + span;
    while r.at < end {
        r.turn();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Everything asked of Graph, or of a file server, for a file.
fn asked(r: &Run) -> [u32; 4] {
    ["thumbnail", "small", "shares", "download"].map(|route| hits(&r.server, route))
}

/// The first message as the copy holds it.
fn kept_message(r: &Run) -> ChatMessage {
    r.copy().last_pages(CHAT, 1).into_iter().find(|m| m.id == first(r)).unwrap()
}

#[test]
fn a_files_image_is_fetched_once_small_and_without_the_token() {
    let mut r = roof();
    let p = image(&r, "f1");
    settle(&mut r, Duration::from_secs(3));
    assert_eq!(asked(&r), [0; 4], "nothing before it is asked for");
    r.ask(p.clone());
    r.ask(p.clone());
    r.until("the lane", Duration::from_secs(10), |r| r.w.transfers.showing());
    r.ask(p.clone());
    wait(&mut r, "the image", |r| !r.pictures().is_empty());
    settle(&mut r, Duration::from_secs(5));
    assert_eq!(r.pictures(), [(p.clone(), small(b"PNG"))]);
    assert_eq!(asked(&r), [1, 1, 0, 0], "its thumbnail alone, once");
    let token = |route: &str| headers(&r.server, route).iter().any(|(k, _)| k == "authorization");
    assert!(token("thumbnail") && !token("small"), "the token is Graph's alone");
    assert_eq!(r.kept("img"), [sha256(&small(b"PNG"))]);
    // Again: from the copy, at once.
    r.ask(p.clone());
    assert_eq!(r.pictures().len(), 2);
    settle(&mut r, Duration::from_secs(3));
    assert_eq!(asked(&r), [1, 1, 0, 0]);
}

/// Several, one after the other, from the user's OneDrive and the organisation's SharePoint.
#[test]
fn the_images_of_a_message_come_one_at_a_time() {
    let mut r = sharing(&[("f1", "roof.png", ROOF, b"1"), ("f2", "plan.JPG", SITE, b"2"), ("f3", "b.webp", &format!("{DRIVE}/b.webp"), b"3")]);
    for id in ["f1", "f2", "f3"] {
        let p = image(&r, id);
        r.ask(p);
    }
    wait(&mut r, "the three", |r| r.pictures().len() == 3);
    let came: Vec<Vec<u8>> = r.pictures().into_iter().map(|(_, b)| b).collect();
    assert_eq!(came, [small(b"1"), small(b"2"), small(b"3")]);
    assert_eq!(asked(&r), [3, 3, 0, 0]);
}

/// A sender writes the name and the address: nothing is asked for a file of another organisation or another
/// site, one that isn't an image, or a chat that isn't on screen; and it is said that there is none.
#[test]
fn nothing_is_asked_for_a_file_that_isnt_an_image_of_the_organisations() {
    let mut r = sharing(&[
        ("theirs", "roof.png", "https://fabrikam-my.sharepoint.com/personal/vera/roof.png", b"1"),
        ("site", "roof.png", "https://pictures.example/roof.png", b"2"),
        ("looks", "roof.png", "https://contoso-my.sharepoint.com@pictures.example/roof.png", b"3"),
        ("plain", "roof.png", "http://contoso-my.sharepoint.com/roof.png", b"4"),
        ("pdf", "plan.pdf", ROOF, b"5"),
        ("svg", "roof.svg", SITE, b"6"),
    ]);
    let ids = ["theirs", "site", "looks", "plain", "pdf", "svg", "nobody's"];
    let all: Vec<Picture> = ids.iter().map(|id| image(&r, id)).collect();
    all.iter().for_each(|p| r.ask(p.clone()));
    settle(&mut r, Duration::from_secs(10));
    assert_eq!((asked(&r), r.pictures()), ([0; 4], vec![]));
    assert_eq!(r.no_pictures(), all);
}

#[test]
fn nothing_is_asked_for_a_chat_that_isnt_on_screen() {
    let mut r = roof();
    let p = image(&r, "f1");
    r.w.job(Job::Open { chat: None });
    r.ask(p.clone());
    settle(&mut r, Duration::from_secs(3));
    assert_eq!((asked(&r), r.no_pictures()), ([0; 4], vec![p.clone()]));
    // Left while it waited: let go, and asked for again once it is back.
    r.w.job(Job::Open { chat: Some(CHAT.into()) });
    r.ask(p.clone());
    r.w.job(Job::Open { chat: None });
    settle(&mut r, Duration::from_secs(3));
    assert_eq!(asked(&r), [0; 4]);
    r.w.job(Job::Open { chat: Some(CHAT.into()) });
    r.ask(p);
    wait(&mut r, "the image", |r| !r.pictures().is_empty());
    assert_eq!(asked(&r), [1, 1, 0, 0]);
}

/// Without the user's own OneDrive known, nobody's is.
#[test]
fn nothing_is_asked_while_the_users_drive_isnt_known() {
    let mut r = roof();
    r.w.settings.drive_host = None;
    let p = image(&r, "f1");
    r.ask(p.clone());
    settle(&mut r, Duration::from_secs(3));
    assert_eq!((asked(&r), r.no_pictures()), ([0; 4], vec![p]));
}

#[test]
fn a_deleted_message_shows_no_files_image() {
    let mut r = roof();
    let p = image(&r, "f1");
    r.ask(p.clone());
    wait(&mut r, "the image", |r| !r.pictures().is_empty());
    let gone = ChatMessage { deleted: Some(NOW), modified: NOW, ..kept_message(&r) };
    r.copy().upsert(CHAT, &[gone]).unwrap();
    assert!(r.kept("img").is_empty() && r.kept("imgref").is_empty(), "gone from the copy with it");
    r.ask(p);
    settle(&mut r, Duration::from_secs(3));
    assert_eq!((asked(&r), r.pictures().len(), r.no_pictures().len()), ([1, 1, 0, 0], 1, 1));
}

/// The message deleted, or its file changed, while its image comes: the late answer is neither kept nor shown.
#[test]
fn an_image_that_comes_after_its_message_changed_is_let_go() {
    let elsewhere = |m: ChatMessage| {
        let file = Attachment::File { id: "f1".into(), name: "roof.png".into(), url: SITE.into(), size: None };
        ChatMessage { attachments: vec![file], edited: Some(NOW), modified: NOW, ..m }
    };
    let gone = |m: ChatMessage| ChatMessage { deleted: Some(NOW), modified: NOW, ..m };
    let changes: [&dyn Fn(ChatMessage) -> ChatMessage; 2] = [&gone, &elsewhere];
    for change in changes {
        let mut r = roof();
        let p = image(&r, "f1");
        r.ask(p.clone());
        r.until("the lane", Duration::from_secs(10), |r| r.w.transfers.showing());
        r.copy().upsert(CHAT, &[change(kept_message(&r))]).unwrap();
        wait(&mut r, "its end", |r| !r.w.transfers.showing());
        assert_eq!((r.pictures(), r.no_pictures()), (vec![], vec![p]));
        assert!(r.kept("img").is_empty() && r.kept("imgref").is_empty());
    }
}

/// An address that isn't on Microsoft's file hosts is never followed: a thumbnail's sends to the file itself,
/// by the same rule. (Followed, it would be asked for again: nobody answers there.)
#[test]
fn an_address_elsewhere_is_never_followed() {
    for to in ["https://pictures.example/x", "https://169.254.169.254/x", "https://evilsharepoint.com/x", "http://127.0.0.2:9/x"] {
        let mut r = sharing(&[("f1", "roof.png", ROOF, b"1"), ("f2", "plan.jpg", SITE, b"2")]);
        r.fake(|t| t.drive_files.thumbnail_location = Some(to.into()));
        let (one, two) = (image(&r, "f1"), image(&r, "f2"));
        r.ask(one.clone());
        wait(&mut r, "the file itself", |r| !r.pictures().is_empty());
        assert_eq!((r.pictures(), asked(&r)), (vec![(one, b"1".to_vec())], [1, 0, 1, 1]), "{to}");
        // The next is the file itself at once; elsewhere too, it is refused, once, and not asked again.
        r.fake(|t| t.drive_files.share_location = Some(to.into()));
        r.ask(two.clone());
        wait(&mut r, "the refusal", |r| !r.no_pictures().is_empty());
        r.ask(two.clone());
        settle(&mut r, Duration::from_secs(5));
        assert_eq!((r.no_pictures(), asked(&r)), (vec![two.clone(), two], [1, 0, 2, 1]), "{to}");
    }
}

#[test]
fn a_second_redirect_isnt_followed() {
    let mut r = roof();
    r.fake(|t| t.drive_files.download_redirect = true);
    let p = image(&r, "f1");
    r.ask(p.clone());
    wait(&mut r, "the refusal", |r| !r.no_pictures().is_empty());
    settle(&mut r, Duration::from_secs(5));
    assert_eq!((r.no_pictures(), asked(&r)), (vec![p], [1, 1, 0, 0]));
}

/// The lane goes to an address on the internet only, but for the tests' servers.
#[test]
fn an_image_never_comes_from_this_computer_for_microsofts_graph() {
    let (base, h) = crate::http::tests::serve(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()]);
    let from = Url::parse(&format!("{base}/small/x")).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    assert_eq!(fetch_image(&from, "https://graph.microsoft.com/v1.0", &cancel, FLOOR, 100), Err(Missed::No));
    // The server saw nothing; it is let go by a request of its own.
    assert_eq!(fetch_image(&from, &base, &cancel, FLOOR, 100), Ok(b"ok".to_vec()));
    assert_eq!(h.join().unwrap().len(), 1);
}

/// The bytes are counted, whatever the server says of them.
#[test]
fn an_image_past_the_cap_is_refused() {
    let head = |len: usize| format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\n\r\n").into_bytes();
    let unsaid = b"HTTP/1.0 200 OK\r\n\r\n".to_vec();
    let mut chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n65\r\n".to_vec();
    chunked.extend([7; 20]);
    let (base, h) = crate::http::tests::serve(vec![[unsaid.clone(), vec![7; 101]].concat(), [head(100), vec![7; 100]].concat(), head(101), chunked]);
    let from = Url::parse(&format!("{base}/small/x")).unwrap();
    let fetch = || fetch_image(&from, &base, &Arc::new(AtomicBool::new(false)), FLOOR, 100);
    assert_eq!(fetch(), Err(Missed::No), "no length, more than the cap");
    assert_eq!(fetch(), Ok(vec![7; 100]), "the cap itself is taken");
    assert_eq!(fetch(), Err(Missed::No), "a length past the cap");
    assert_eq!(fetch(), Err(Missed::No), "a chunk past the cap");
    let _ = h.join();
    // As the worker asks for one: ten megabytes.
    let mut r = sharing(&[("f1", "roof.png", ROOF, &vec![7; MAX_PICTURE])]);
    let p = image(&r, "f1");
    r.ask(p.clone());
    wait(&mut r, "the refusal", |r| !r.no_pictures().is_empty());
    assert_eq!((r.no_pictures(), r.pictures().len(), r.kept("img").len(), asked(&r)), (vec![p], 0, 0, [1, 1, 0, 0]));
}

/// Graph has no thumbnail of it, or doesn't give one so: the file itself is asked for, and the next file's
/// thumbnail first as ever.
#[test]
fn a_file_without_a_thumbnail_is_shown_by_itself() {
    let mut r = sharing(&[("f1", "roof.png", ROOF, b"1"), ("f2", "plan.jpg", SITE, b"2")]);
    r.fake(|t| t.not_found_next.insert("thumbnail".into(), 1));
    let (one, two) = (image(&r, "f1"), image(&r, "f2"));
    r.ask(one.clone());
    wait(&mut r, "the file itself", |r| !r.pictures().is_empty());
    assert_eq!((r.pictures(), asked(&r)), (vec![(one, b"1".to_vec())], [1, 0, 1, 1]));
    r.ask(two);
    wait(&mut r, "the next one's thumbnail", |r| r.pictures().len() == 2);
    assert_eq!(asked(&r), [2, 1, 1, 1]);
}

/// Neither is there: the card alone, and nothing asked again.
#[test]
fn a_file_that_isnt_there_is_asked_for_once() {
    let mut r = roof();
    r.fake(|t| t.not_found_next.extend([("thumbnail".to_string(), 9), ("shares".to_string(), 9)]));
    let p = image(&r, "f1");
    r.ask(p.clone());
    wait(&mut r, "the refusal", |r| !r.no_pictures().is_empty());
    r.ask(p.clone());
    settle(&mut r, Duration::from_secs(5));
    assert_eq!((r.no_pictures(), asked(&r)), (vec![p.clone(), p], [1, 0, 1, 0]));
}

/// The network's failures: three tries in all, then no more.
#[test]
fn a_server_out_of_reach_is_tried_three_times() {
    let mut r = roof();
    r.fake(|t| t.drive_files.thumbnail_location = Some("http://127.0.0.1:1/x".into()));
    let p = image(&r, "f1");
    r.ask(p.clone());
    wait(&mut r, "the refusal", |r| !r.no_pictures().is_empty());
    settle(&mut r, Duration::from_secs(10));
    assert_eq!((r.no_pictures(), asked(&r)), (vec![p], [3, 0, 0, 0]));
}

/// A server that stalls holds its lane alone: the open chat goes on being read; at the floor, it is given up.
#[test]
fn a_slow_server_holds_neither_the_messages_nor_the_next_image() {
    let mut r = sharing(&[("f1", "roof.png", ROOF, &[7; 5000]), ("f2", "plan.jpg", SITE, b"2")]);
    r.w.hooks.floor = Some((10_000, Duration::from_secs(3)));
    r.fake(|t| t.drive_files.stall_after = Some(1000));
    let (one, two) = (image(&r, "f1"), image(&r, "f2"));
    r.ask(one.clone());
    r.until("the lane", Duration::from_secs(10), |r| r.w.transfers.showing());
    eventually("the request", || hits(&r.server, "small") == 1);
    r.fake(|t| t.drive_files.stall_after = None);
    r.ask(two.clone());
    let read = hits(&r.server, "messages");
    r.until("two reads of the chat", Duration::from_secs(20), |r| hits(&r.server, "messages") >= read + 2);
    assert!(r.w.transfers.showing(), "read while the image is still on its way");
    assert_eq!(asked(&r), [1, 1, 0, 0], "the next one's address waits");
    wait(&mut r, "the next", |r| !r.pictures().is_empty());
    assert_eq!((r.no_pictures(), r.pictures()), (vec![one], vec![(two, small(b"2"))]));
    assert_eq!(asked(&r), [2, 2, 0, 0]);
}

/// Working offline lets the image under way go; it comes once online again. Switched off, nothing is left of it.
#[test]
fn working_offline_puts_the_image_under_way_back() {
    let mut r = roof();
    r.fake(|t| t.drive_files.stall_after = Some(3));
    let p = image(&r, "f1");
    r.ask(p.clone());
    r.until("the lane", Duration::from_secs(10), |r| r.w.transfers.showing());
    eventually("the request", || hits(&r.server, "small") == 1);
    r.w.work_offline(true);
    assert!(!r.w.transfers.busy());
    settle(&mut r, Duration::from_secs(3));
    assert_eq!((r.pictures(), r.no_pictures(), asked(&r)), (vec![], vec![], [1, 1, 0, 0]));
    r.fake(|t| t.drive_files.stall_after = None);
    r.w.work_offline(false);
    wait(&mut r, "the image", |r| !r.pictures().is_empty());
    assert_eq!((r.pictures(), asked(&r)), (vec![(p, small(b"PNG"))], [2, 2, 0, 0]));
    // Off mid-way.
    let mut r = roof();
    r.fake(|t| t.drive_files.stall_after = Some(3));
    let p = image(&r, "f1");
    r.ask(p);
    r.until("the lane", Duration::from_secs(10), |r| r.w.transfers.showing());
    r.w.job(Job::Stop);
    assert!(!r.w.transfers.busy());
    r.turns(Duration::from_secs(3));
    assert!(r.pictures().is_empty() && r.no_pictures().is_empty());
}

/// The log says a server's last two labels, sizes and statuses: never a name or an address.
#[test]
fn logs_carry_no_name_or_address_of_an_image() {
    let mut r = sharing(&[("f1", "wallaby.png", "https://contoso.sharepoint.com/sites/bilby/wallaby.png", b"1"), ("f2", "quokka.png", ROOF, b"2")]);
    let tap = crate::fakes::logs::tap(|l| l.starts_with("teams: "));
    let (one, two) = (image(&r, "f1"), image(&r, "f2"));
    r.ask(one);
    wait(&mut r, "the image", |r| !r.pictures().is_empty());
    r.fake(|t| t.drive_files.thumbnail_location = Some("https://wombat.example/x?key=numbat".into()));
    r.fake(|t| t.drive_files.share_location = Some("https://wombat.example/y".into()));
    r.ask(two);
    wait(&mut r, "the refusal", |r| !r.no_pictures().is_empty());
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("the image of a file") && l.contains("8 bytes")), "{lines:?}");
    let port = r.server.base.rsplit(':').next().unwrap().split('/').next().unwrap().to_string();
    for line in &lines {
        for private in ["wallaby", "bilby", "quokka", "roof", "wombat", "numbat", "u!", "/small/", "@thread.v2", port.as_str()] {
            assert!(!line.to_lowercase().contains(private), "{private:?} in the log: {line}");
        }
    }
}
