// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files shared together, on the fake server: each once, and their words with the last, whatever
//! the server answers. What several parcels do together is in `parcel_tests/turns.rs`.

use std::path::PathBuf;

use quatrelle_model::pim::talk::{
    Event, FILE_MAX_UPLOAD, FILES_FEDERATED, Job, NewParcel, PARCEL_BODY, PARCEL_MAYBE, PARCEL_NO_ROOM, PARCEL_NOT_SHARED, PARCEL_THERE,
    PARCEL_TWICE, PARCEL_UNREAD, Place, TALK_AWAY,
};

use super::super::worker_tests::{ACCOUNT, Harness, connecting, harness, room, serving};
use super::parcel::Opened;
use crate::fake_nextcloud::{ChatRoom, Data, Message};
use crate::protocols::nextcloud::webdav::ShareMeta;

mod threads;
mod turns;

/// Where the files of the room `abc123` are, and where they wait.
const OWN: &str = "/Talk/Budget-abc123";
const DRAFT: &str = "/Talk/Budget-abc123/Draft/";
const PUBLISH: &str = "POST /ocs/v2.php/apps/spreed/api/v1/chat/abc123/attachment";
const SHARES: &str = "POST /ocs/v2.php/apps/files_sharing/api/v1/shares";

/// Whatever is asked of files gets its answer: the window never waits for nothing.
#[test]
fn files_shared_are_always_answered() {
    let mut h = talking(room("abc123", 1..=3), |_| {});
    for (ask, room, files) in [(1, "abc123", ["/nowhere/a.pdf", "/nowhere/b.pdf"].as_slice()), (2, "nope1234", &["/nowhere/a.pdf"]), (3, "../x", &[])]
    {
        h.job(Job::Parcel { account: ACCOUNT.into(), room: room.into(), ask, parcel: parcel(files, "The plan") });
        let (left, words) = done(&mut h, ask);
        assert_eq!(left.iter().map(|l| l.0).collect::<Vec<_>>(), (0..files.len()).collect::<Vec<_>>());
        assert!(words && left.iter().all(|l| !l.1.is_empty()));
    }
    assert!(h.routes_matching("/shares").is_empty() && h.routes_matching("/attachment").is_empty() && puts(&h) == 0);
}

/// A worker of a server set by `set`, with the room `room`.
fn talking(room: ChatRoom, set: impl FnOnce(&mut Data)) -> Harness {
    let mut h = harness(vec![room]);
    with(&h, set);
    h.settle();
    h.take();
    with(&h, |d| (d.calls.clear(), d.bodies.clear()));
    h
}

fn budget(set: impl FnOnce(&mut Data)) -> Harness {
    talking(room("abc123", 1..=3), set)
}

fn with<T>(h: &Harness, f: impl FnOnce(&mut Data) -> T) -> T {
    f(&mut h.server().data.lock().unwrap())
}

/// A folder of a test's own with the files `names`, each holding its own name; removed with it.
struct Dir(PathBuf);

impl Dir {
    fn new(test: &str, names: &[&str]) -> Dir {
        let dir = std::env::temp_dir().join(format!("quatrelle-talk-parcel-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        names.iter().for_each(|n| std::fs::write(dir.join(n), format!("in {n}")).unwrap());
        Dir(dir)
    }

    fn all(&self, names: &[&str]) -> Vec<String> {
        names.iter().map(|n| self.0.join(n).to_string_lossy().into_owned()).collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parcel(files: &[impl ToString], caption: &str) -> NewParcel {
    NewParcel { files: files.iter().map(ToString::to_string).collect(), caption: caption.into(), ..NewParcel::default() }
}

/// How the parcel `ask` went: the files left with why, and whether the words were.
fn done(h: &mut Harness, ask: u64) -> (Vec<(usize, String)>, bool) {
    let done = h.hear_until(|e| matches!(e, Event::ParcelDone { ask: a, .. } if *a == ask));
    let Event::ParcelDone { left, caption_left, .. } = done else { panic!("{done:?}") };
    (left.into_iter().map(|l| (usize::try_from(l.file).unwrap(), l.why)).collect(), caption_left)
}

fn shared(h: &mut Harness, ask: u64, parcel: NewParcel) -> (Vec<(usize, String)>, bool) {
    h.job(Job::Parcel { account: ACCOUNT.into(), room: "abc123".into(), ask, parcel });
    done(h, ask)
}

/// Everything went.
fn all_gone() -> (Vec<(usize, String)>, bool) {
    (Vec::new(), false)
}

/// What was said in the room since: the file's name (or none) and the words of each message.
fn said(h: &Harness) -> Vec<(String, String)> {
    with(h, |d| {
        let new = d.chat.rooms[0].messages.iter().filter(|m| m.id > 1_000);
        new.map(|m| (m.parameters["file"]["name"].as_str().unwrap_or_default().to_string(), m.text.replace("{file}", ""))).collect()
    })
}

fn pairs(said: &[(&str, &str)]) -> Vec<(String, String)> {
    said.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn references(h: &Harness) -> Vec<String> {
    with(h, |d| d.chat.rooms[0].messages.iter().filter(|m| m.id > 1_000).map(|m| m.reference.clone()).collect())
}

fn files(h: &Harness) -> Vec<String> {
    with(h, |d| d.dav.files.keys().cloned().collect())
}

/// The files put, and the times one was asked to be shared from where it waited.
fn puts(h: &Harness) -> usize {
    h.routes_matching("PUT /remote.php").len()
}

fn published(h: &Harness) -> usize {
    h.routes_matching(PUBLISH).iter().filter(|r| *r == PUBLISH).count()
}

/// The same sixty digits, then each one's number.
fn go_together(references: &[String]) -> bool {
    let group = &references[0][..60];
    let numbered = |(i, r): (usize, &String)| *r == format!("{group}-{:03}", i + 1);
    group.bytes().all(|b| b.is_ascii_hexdigit()) && references.iter().enumerate().all(numbered)
}

/// Kept apart or flat, all are put before the first is shared, in their order; the words and the
/// answer go with the last, each says it goes with the others and that no one is notified.
#[test]
fn files_go_in_order_their_words_with_the_last() {
    let dir = Dir::new("order", &["b.txt", "a.pdf", "c.png"]);
    for flat in [false, true] {
        let mut h = budget(|d| d.chat.no_subfolders = flat);
        with(&h, |d| d.dav.files.insert(format!("{OWN}/a.pdf"), "another".into()));
        let place = Place { silent: true, ..Place::answering(Some(2)) };
        let order = ["b.txt", "a.pdf", "c.png"];
        assert_eq!(shared(&mut h, 1, NewParcel { place, ..parcel(&dir.all(&order), " The plan ") }), all_gone());
        let second = if flat { "a.pdf" } else { "a (1).pdf" };
        assert_eq!(said(&h), pairs(&[("b.txt", ""), (second, ""), ("c.png", "The plan")]));
        assert!(go_together(&references(&h)), "{:?}", references(&h));
        with(&h, |d| {
            let new: Vec<_> = d.chat.rooms[0].messages.iter().filter(|m| m.id > 1_000).collect();
            assert!(new.iter().all(|m| m.silent && !m.voice), "{new:?}");
            assert_eq!(new.iter().map(|m| m.parent["id"].as_i64()).collect::<Vec<_>>(), [None, None, Some(2)]);
        });
        let routes = h.server().routes();
        let (last_put, first_share) =
            (routes.iter().rposition(|r| r.starts_with("PUT ")).unwrap(), routes.iter().position(|r| *r == PUBLISH || *r == SHARES).unwrap());
        assert!(last_put < first_share, "{routes:?}");
        assert_eq!((h.routes_matching("/shares").len(), h.routes_matching("/attachment").len()), if flat { (3, 0) } else { (0, 4) });
        let at = if flat { "/Talk" } else { OWN };
        with(&h, |d| assert_eq!(d.dav.files.get(&format!("{at}/{second}")).map(String::as_str), Some("in a.pdf")));
        assert!(!files(&h).iter().any(|f| f.starts_with(DRAFT)), "nothing waits any more");
        let steps: Vec<_> =
            h.take().into_iter().filter_map(|e| if let Event::ParcelStep { ask: 1, done, of, .. } = e { Some((done, of)) } else { None }).collect();
        assert_eq!(steps, [(1, 3), (2, 3), (3, 3)]);
    }
}

/// Where a file waits it has a name made at random, which says its kind and nothing else; a file
/// alone doesn't say it goes with others.
#[test]
fn a_file_waits_under_a_name_that_says_nothing() {
    let dir = Dir::new("random", &["plan.pdf"]);
    let mut h = budget(|_| {});
    assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["plan.pdf"]), "")), all_gone());
    let put = h.routes_matching("PUT ").remove(0);
    let name = put.rsplit('/').next().unwrap();
    assert!(name.len() == 36 && name.ends_with(".pdf") && name[..32].bytes().all(|b| b.is_ascii_hexdigit()), "{put}");
    let asked = with(&h, |d| d.bodies.clone());
    assert_eq!(asked[0], serde_json::json!({"fileNames": ["plan.pdf"], "allowUpdate": false}));
    assert_eq!(
        (asked[1]["filePath"].as_str(), asked[1]["fileName"].as_str()),
        (Some(format!("{DRAFT}{name}").trim_start_matches('/')), Some("plan.pdf"))
    );
    assert_eq!(asked[1]["referenceId"].as_str().map(str::len), Some(64));
    assert!(!go_together(&references(&h)) && asked[1].get("talkMetaData").is_none());
}

/// A server that says it keeps the files apart and then doesn't: they go flat, once each.
#[test]
fn a_server_that_keeps_nothing_apart_after_all_has_the_files_flat() {
    let dir = Dir::new("not-apart", &["a.txt", "b.txt"]);
    let both = || parcel(&dir.all(&["a.txt", "b.txt"]), "The plan");
    for status in [501, 404, 405] {
        let mut h = budget(|_| {});
        with(&h, |d| d.dav.attachments.refuse_next = Some(status));
        assert_eq!(shared(&mut h, 1, both()), all_gone());
        assert_eq!(said(&h), pairs(&[("a.txt", ""), ("b.txt", "The plan")]));
        assert_eq!((h.routes_matching("/attachment").len(), h.routes_matching("/shares").len()), (1, 2), "{status}: asked once");
    }
}

/// Said where to wait out of the user's files, or nowhere: that place is never used.
#[test]
fn a_folder_that_climbs_is_never_used() {
    let dir = Dir::new("climbs", &["a.txt"]);
    for bad in ["../../bob/files/Talk", "/Talk/../../bob", "Talk//Draft", "", "Talk\\Draft", &"x/".repeat(2_100), &"y".repeat(80 << 10)] {
        let mut h = budget(|d| d.dav.attachments.folder = Some(bad.into()));
        assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt"]), "")), all_gone());
        assert_eq!(files(&h), ["/Talk/a.txt"], "{bad:.40}");
        assert!(!h.server().calls().iter().any(|c| c.target.contains("..") || c.target.contains("bob")), "{bad:.40}");
    }
}

/// The answer that says where files wait is short, and what is taken away has a name made at random.
#[test]
fn a_long_answer_is_not_read_and_a_file_of_the_users_is_never_taken_away() {
    let server = serving(vec![room("abc123", 1..=3)]);
    let n = connecting(&server)().unwrap();
    let said = |pad: usize| serde_json::json!({"ocs": {"data": {"folder": "Talk/Budget/Draft/", "renames": "x".repeat(pad)}}}).to_string();
    server.data.lock().unwrap().next.extend([(200, said(10)), (200, said(PARCEL_BODY))]);
    assert_eq!(n.talk_draft("abc123", &[]), Ok("/Talk/Budget/Draft".into()));
    assert!(n.talk_draft("abc123", &[]).is_err());
    let calls = server.calls().len();
    for kept in ["/Documents/plan.pdf", "/Talk", "/Documents/0A0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a.pdf", "/0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a/plan.pdf"] {
        n.talk_draft_dropped(kept);
    }
    assert_eq!(server.calls().len(), calls);
}

/// The move refused as if nothing waited there: what waited is taken away, and nothing else, and
/// the file goes flat, with its words.
#[test]
fn a_move_refused_goes_flat_and_takes_only_its_own_file_away() {
    let dir = Dir::new("no-move", &["a.txt", "b.txt"]);
    for status in [404, 422, 501] {
        let mut h = budget(|_| {});
        let others = [format!("{DRAFT}b.txt"), format!("{DRAFT}{}.txt", "0a".repeat(16))];
        with(&h, |d| {
            others.iter().for_each(|f| drop(d.dav.files.insert(f.clone(), "another device's".into())));
            d.dav.attachments.refuse_publish = [200, status].into();
        });
        assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt", "b.txt"]), "The plan")), all_gone());
        assert_eq!(said(&h), pairs(&[("a.txt", ""), ("b.txt", "The plan")]), "{status}");
        assert!(go_together(&references(&h)));
        let mut expected = vec![format!("{OWN}/a.txt"), "/Talk/b.txt".into(), others[0].clone(), others[1].clone()];
        expected.sort();
        assert_eq!(files(&h), expected, "{status}");
        assert_eq!(h.routes_matching("DELETE ").len(), 1);
    }
    // Known from the first: the second isn't asked for in vain.
    let mut h = budget(|d| d.dav.attachments.refuse_publish = [501, 501].into());
    assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt", "b.txt"]), "")), all_gone());
    assert_eq!((published(&h), files(&h)), (1, vec!["/Talk/a.txt".to_string(), "/Talk/b.txt".into()]));
}

/// A file that can't be read, isn't one, is empty or too big is known before anything is seen:
/// the words go with the last of the others. With none, they come back.
#[test]
fn the_words_go_with_the_last_file_that_goes() {
    let dir = Dir::new("last", &["a.txt", "empty.txt", "huge.bin"]);
    std::fs::write(dir.0.join("empty.txt"), "").unwrap();
    std::fs::File::options().write(true).open(dir.0.join("huge.bin")).unwrap().set_len(FILE_MAX_UPLOAD + 1).unwrap();
    std::fs::create_dir(dir.0.join("folder")).unwrap();
    let mut h = budget(|_| {});
    let (left, words) = shared(&mut h, 1, parcel(&dir.all(&["none.txt", "a.txt", "empty.txt", "folder", "huge.bin"]), "The plan"));
    assert_eq!(left.iter().map(|l| l.0).collect::<Vec<_>>(), [0, 2, 3, 4]);
    assert!(left[..3].iter().all(|l| l.1 == PARCEL_UNREAD) && left[3].1.contains("bigger"), "{left:?}");
    assert_eq!((words, said(&h)), (false, pairs(&[("a.txt", "The plan")])));
    // The server refuses the last: the same.
    let mut h = budget(|d| d.dav.refuse_puts = [200, 403].into());
    let (left, words) = shared(&mut h, 2, parcel(&dir.all(&["a.txt", "huge.txt"]), "The plan"));
    assert_eq!((left.len(), words, said(&h)), (1, false, pairs(&[("a.txt", "The plan")])));
    std::fs::write(dir.0.join("b.txt"), "b").unwrap();
    let mut h = budget(|d| d.dav.refuse_puts = [200, 403].into());
    let (left, words) = shared(&mut h, 3, parcel(&dir.all(&["a.txt", "b.txt"]), "The plan"));
    assert!(left.len() == 1 && left[0].0 == 1 && left[0].1.contains("403"), "{left:?}");
    assert_eq!((words, said(&h)), (false, pairs(&[("a.txt", "The plan")])));
    // None goes: the words come back.
    let mut h = budget(|d| d.dav.refuse_puts = [403].into());
    assert!(shared(&mut h, 4, parcel(&dir.all(&["a.txt"]), "The plan")).1);
    assert!(said(&h).is_empty());
}

/// The last put and then refused, the others in the room already: the words come back with it.
#[test]
fn the_words_come_back_with_a_last_file_refused() {
    let dir = Dir::new("refused", &["a.txt", "b.txt"]);
    let mut h = budget(|d| d.dav.attachments.refuse_publish = [200, 403].into());
    let (left, words) = shared(&mut h, 1, parcel(&dir.all(&["a.txt", "b.txt"]), "The plan"));
    assert!(left.len() == 1 && left[0].0 == 1 && left[0].1.contains("403") && words, "{left:?}");
    assert_eq!((said(&h), files(&h)), (pairs(&[("a.txt", "")]), vec![format!("{OWN}/a.txt")]), "what was refused doesn't wait any more");
    assert!(h.routes_matching("GET ").iter().all(|r| !r.contains("/chat/")), "a refusal is an answer: nothing to look for");
}

/// The message was made and its answer never came: found, not made twice, whichever way it went.
#[test]
fn a_file_whose_answer_is_lost_is_found_not_shared_again() {
    let dir = Dir::new("lost", &["a.txt", "b.txt"]);
    for flat in [false, true] {
        let mut h = budget(|d| d.chat.no_subfolders = flat);
        with(&h, |d| if flat { d.dav.lose_next_share = true } else { d.dav.attachments.lose_next = true });
        assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt", "b.txt"]), "The plan")), all_gone());
        assert_eq!(said(&h), pairs(&[("a.txt", ""), ("b.txt", "The plan")]));
        assert_eq!(puts(&h), 2);
    }
}

/// No answer, or an error of the server's own, and the room doesn't have it: said not to have
/// gone, with its words, and nothing is tried again by itself. Sent again by the user, it goes
/// once, from what waited there, by the same reference.
#[test]
fn a_file_the_room_does_not_have_is_left_and_goes_once_when_sent_again() {
    let dir = Dir::new("not-there", &["a.txt", "b.txt"]);
    for (status, why) in [(0, PARCEL_NOT_SHARED), (500, PARCEL_NOT_SHARED), (507, PARCEL_NO_ROOM)] {
        let mut h = budget(|_| {});
        with(&h, |d| d.dav.attachments.refuse_publish = [200, status].into());
        assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt", "b.txt"]), "The plan")), (vec![(1, why.to_string())], true), "{status}");
        assert_eq!(said(&h), pairs(&[("a.txt", "")]));
        assert_eq!(published(&h), 2, "asked once for each");
        let asked = with(&h, |d| d.bodies.last().unwrap()["referenceId"].as_str().unwrap().to_string());
        assert_eq!(shared(&mut h, 2, parcel(&dir.all(&["b.txt"]), "The plan")), all_gone());
        assert_eq!(said(&h), pairs(&[("a.txt", ""), ("b.txt", "The plan")]));
        assert_eq!((references(&h)[1].clone(), puts(&h)), (asked, 2));
        assert!(go_together(&references(&h)), "it still says what it went with");
    }
}

/// Said not to have gone, and there later all the same (a slow server): sent again by the user, it
/// is found, with the words it carried; other words given since go as a message.
#[test]
fn a_file_that_came_late_is_found_when_sent_again() {
    let dir = Dir::new("late", &["a.txt"]);
    for (again, heard) in [("The plan", pairs(&[("a.txt", "The plan")])), ("The new plan", pairs(&[("a.txt", "The plan"), ("", "The new plan")]))] {
        let mut h = budget(|_| {});
        with(&h, |d| d.dav.attachments.refuse_publish = [0].into());
        let left = (vec![(0, PARCEL_NOT_SHARED.to_string())], true);
        assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt"]), "The plan")), left);
        // The server goes on with what it was asked, in its own time.
        let asked = with(&h, |d| d.bodies.last().unwrap().clone());
        let text = |name: &str| asked[name].as_str().unwrap().to_string();
        let n = connecting(h.server.as_ref().unwrap())().unwrap();
        let meta = ShareMeta { caption: Some("The plan".into()), ..ShareMeta::default() };
        n.talk_publish("abc123", &format!("/{}", text("filePath")), &text("fileName"), &text("referenceId"), &meta).unwrap();
        assert_eq!(shared(&mut h, 2, parcel(&dir.all(&["a.txt"]), again)), all_gone());
        h.settle();
        assert_eq!(said(&h), heard);
        assert_eq!(puts(&h), 1);
    }
}

/// The server took the file from where it waited, then neither answered nor wrote its message: it
/// may be at it still. Said so, and sent again, nothing is put or shared a second time; its message
/// there, it is found, words included. Minutes later without one, it goes again.
#[test]
fn a_file_the_server_took_is_not_shared_again_while_it_may_be_at_it() {
    let dir = Dir::new("stuck", &["a.txt"]);
    let one = || parcel(&dir.all(&["a.txt"]), "The plan");
    let maybe = (vec![(0, PARCEL_MAYBE.to_string())], true);
    let stuck = |ends: bool| {
        let mut h = budget(|d| d.dav.attachments.stuck_next = true);
        assert_eq!(shared(&mut h, 1, one()), maybe);
        assert_eq!(shared(&mut h, 2, one()), maybe);
        assert_eq!((puts(&h), published(&h)), (1, 1), "nothing is done twice");
        if ends {
            with(&h, |d| d.attachment_ends())
        } else {
            h.advance(3_600)
        }
        assert_eq!(shared(&mut h, 3, one()), all_gone());
        (said(&h), files(&h).len(), puts(&h))
    };
    assert_eq!(stuck(true), (pairs(&[("a.txt", "The plan")]), 1, 1));
    assert_eq!(stuck(false), (pairs(&[("a (1).txt", "The plan")]), 2, 2));
    // Taken as it is asked for again: the first call was slower than the user.
    let mut h = budget(|d| d.dav.attachments.refuse_publish = [0].into());
    assert_eq!(shared(&mut h, 1, one()).0, vec![(0, PARCEL_NOT_SHARED.to_string())]);
    with(&h, |d| d.dav.attachments.moved_next = true);
    assert_eq!(shared(&mut h, 2, one()), maybe);
    with(&h, |d| d.attachment_ends());
    assert_eq!(shared(&mut h, 3, one()), all_gone());
    assert_eq!((said(&h), files(&h).len(), puts(&h)), (pairs(&[("a.txt", "The plan")]), 1, 1));
}

/// Who saw the first file of a parcel come knows the references of the next: a message of theirs under
/// one isn't the file, nor its words.
#[test]
fn a_message_of_someone_else_is_never_taken_for_the_file() {
    let dir = Dir::new("guessed", &["a.txt", "b.txt"]);
    for (kind, who) in [("users", "bob"), ("guests", "ana"), ("federated_users", "ana@studio.example")] {
        let mut h = budget(|_| {});
        with(&h, |d| d.dav.attachments.refuse_publish = [200, 0].into());
        assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt", "b.txt"]), "The plan")), (vec![(1, PARCEL_NOT_SHARED.to_string())], true));
        let guessed = format!("{}-002", &references(&h)[0][..60]);
        let theirs = Message { reference: guessed, actor_type: kind.into(), ..Message::said(5_000, who, "Mine") };
        with(&h, |d| d.chat.rooms[0].messages.push(theirs));
        assert_eq!(shared(&mut h, 2, parcel(&dir.all(&["b.txt"]), "The plan")), all_gone());
        assert_eq!(said(&h), pairs(&[("a.txt", ""), ("", "Mine"), ("b.txt", "The plan")]), "{kind}");
    }
}

/// Who the user is on the server may not be the name they sign in with: what was shared is theirs all
/// the same, and nothing is shared again before that is known.
#[test]
fn a_share_is_found_whatever_the_user_signs_in_with() {
    let dir = Dir::new("other-id", &["a.txt"]);
    let mut h = budget(|d| d.user_id = Some("5f3a9c".into()));
    with(&h, |d| d.dav.attachments.lose_next = true);
    assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt"]), "The plan")), all_gone());
    assert_eq!(said(&h), pairs(&[("a.txt", "The plan")]));
}

/// The answer lost and the room out of reach: it isn't known, and it isn't shared again before it
/// is, the first time or the next.
#[test]
fn nothing_is_shared_again_before_the_room_was_looked_through() {
    let dir = Dir::new("unknown", &["a.txt"]);
    let mut h = budget(|_| {});
    let one = || parcel(&dir.all(&["a.txt"]), "The plan");
    with(&h, |d| d.dav.attachments.lose_next = true);
    let hidden = |h: &Harness, on: bool| with(h, |d| d.chat.rooms[0].lobby = on);
    hidden(&h, true);
    assert_eq!(shared(&mut h, 1, one()), (vec![(0, TALK_AWAY.to_string())], true));
    let (left, words) = shared(&mut h, 2, one());
    assert!(left.len() == 1 && words);
    assert_eq!(published(&h), 1);
    hidden(&h, false);
    assert_eq!(shared(&mut h, 3, one()), all_gone());
    assert_eq!(said(&h), pairs(&[("a.txt", "The plan")]));
}

/// A file shared alone (`talk.attach`) goes the same way: its answer lost, it is found; the room
/// without it, it is said not to have gone, and goes once when asked again, alone or with others.
#[test]
fn a_file_shared_alone_goes_once_too() {
    let dir = Dir::new("alone", &["a.txt"]);
    let path = dir.all(&["a.txt"]).remove(0);
    let attached = |h: &mut Harness, ask: u64| {
        h.job(Job::Attach { account: ACCOUNT.into(), room: "abc123".into(), ask, file: path.clone(), place: Place::answering(Some(2)) });
        let Event::Attached { error, .. } = h.hear_until(|e| matches!(e, Event::Attached { ask: a, .. } if *a == ask)) else { panic!("told") };
        error
    };
    let mut h = budget(|d| d.dav.attachments.lose_next = true);
    assert_eq!(attached(&mut h, 1), None);
    assert_eq!(said(&h), pairs(&[("a.txt", "")]));
    with(&h, |d| d.dav.attachments.refuse_publish = [0].into());
    assert_eq!(attached(&mut h, 2).as_deref(), Some(PARCEL_NOT_SHARED));
    assert_eq!(shared(&mut h, 3, parcel(&[&path], "The plan")), all_gone());
    assert_eq!(said(&h), pairs(&[("a.txt", ""), ("a (1).txt", "The plan")]));
    assert_eq!((puts(&h), published(&h)), (2, 3));
    assert!(!h.events.lock().unwrap().iter().any(|e| matches!(e, Event::ParcelStep { ask: 1 | 2, .. })), "it says only how it went");
}

/// A server with no room left takes no more: what it took is shared, the words with the last of
/// that. A network cut, a server that asks to wait or a sign-in lost shares nothing; sent again,
/// what was put isn't put twice.
#[test]
fn a_full_server_shares_what_it_took_and_one_out_of_reach_nothing() {
    let dir = Dir::new("full", &["a.txt", "b.txt", "c.txt"]);
    let all = || parcel(&dir.all(&["a.txt", "b.txt", "c.txt"]), "The plan");
    let mut h = budget(|d| d.dav.refuse_puts = [200, 507].into());
    assert_eq!(shared(&mut h, 1, all()), ([1, 2].map(|i| (i, PARCEL_NO_ROOM.to_string())).to_vec(), false));
    assert_eq!((said(&h), puts(&h)), (pairs(&[("a.txt", "The plan")]), 2));
    // Full from the first: said of each, without asking again for each.
    let mut h = budget(|_| {});
    with(&h, |d| d.dav.attachments.refuse_next = Some(507));
    assert_eq!(shared(&mut h, 1, all()), ([0, 1, 2].map(|i| (i, PARCEL_NO_ROOM.to_string())).to_vec(), true));
    assert_eq!((h.routes_matching("/attachment").len(), puts(&h)), (1, 0));
    for (status, why) in [(0, TALK_AWAY), (503, "The Nextcloud server is busy; try again in a moment"), (401, "Sign in to Nextcloud again")] {
        let mut h = budget(|d| d.dav.refuse_puts = [200, status].into());
        assert_eq!(shared(&mut h, 1, all()), ([0, 1, 2].map(|i| (i, why.to_string())).to_vec(), true));
        assert!(said(&h).is_empty() && h.routes_matching(PUBLISH).iter().all(|r| r.ends_with("/folder")));
        assert_eq!(shared(&mut h, 2, all()), all_gone());
        assert_eq!(said(&h), pairs(&[("a.txt", ""), ("b.txt", ""), ("c.txt", "The plan")]));
        assert_eq!(puts(&h), 4, "{status}");
    }
    // Out of reach while they are shared: what follows isn't asked for.
    let mut h = budget(|d| d.dav.attachments.refuse_publish = [429].into());
    let (left, words) = shared(&mut h, 1, all());
    assert!(left.len() == 3 && left.iter().all(|l| l.1.contains("busy")) && words, "{left:?}");
    assert_eq!(published(&h), 1);
}

/// A server that takes no words with a file has them as a message, once its files are there: the
/// answer they are, notifying no one. They wait for nothing when no file went.
#[test]
fn without_captions_the_words_follow_as_a_message() {
    let dir = Dir::new("no-caption", &["a.txt", "b.txt"]);
    let mut h = budget(|d| d.chat.features_off = vec!["media-caption"]);
    let both = || NewParcel { place: Place { silent: true, ..Place::answering(Some(2)) }, ..parcel(&dir.all(&["a.txt", "b.txt"]), "The plan") };
    assert_eq!(shared(&mut h, 1, both()), all_gone());
    h.settle();
    assert_eq!(said(&h), pairs(&[("a.txt", ""), ("b.txt", ""), ("", "The plan")]));
    let parents = with(&h, |d| {
        let new = d.chat.rooms[0].messages.iter().filter(|m| m.id > 1_000);
        new.map(|m| (m.parent["id"].as_i64(), m.silent)).collect::<Vec<_>>()
    });
    assert_eq!(parents, [(None, true), (None, true), (Some(2), true)]);
    // Without words the last file is the answer.
    assert_eq!(shared(&mut h, 2, NewParcel { caption: String::new(), ..both() }), all_gone());
    h.settle();
    assert_eq!(with(&h, |d| d.chat.rooms[0].messages.last().map(|m| (m.parent["id"].as_i64(), m.text.clone()))), Some((Some(2), "{file}".into())));
    // One of them left: the words went with the other.
    with(&h, |d| d.dav.attachments.refuse_publish = [200, 403].into());
    let (left, words) = shared(&mut h, 3, both());
    assert!(left.len() == 1 && !words);
    // None went: they come back.
    with(&h, |d| d.dav.refuse_puts = [403, 403].into());
    let before = said(&h).len();
    let (left, words) = shared(&mut h, 4, both());
    h.settle();
    assert_eq!((left.len(), words, said(&h).len()), (2, true, before + 1), "that of the third alone");
}

/// The outbox full, the words that were to be a message come back.
#[test]
fn words_the_outbox_can_not_take_come_back() {
    let dir = Dir::new("outbox", &["a.txt"]);
    let mut h = budget(|d| d.chat.features_off = vec!["media-caption"]);
    for i in 0..super::super::outbox::MAX_OUTBOX {
        h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: format!("l{i}"), text: "m".into(), place: Place::default() });
    }
    assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt"]), "The plan")), (Vec::new(), true));
}

/// A conversation of another server takes files flat, and only when Talk allows it.
#[test]
fn a_room_of_another_server_takes_files_flat() {
    let dir = Dir::new("elsewhere", &["a.txt"]);
    let elsewhere = || ChatRoom { remote: "https://talk.example".into(), ..room("abc123", 1..=3) };
    let mut h = talking(elsewhere(), |_| {});
    assert_eq!(shared(&mut h, 1, parcel(&dir.all(&["a.txt"]), "The plan")), all_gone());
    assert_eq!((files(&h), h.routes_matching("/attachment").len()), (vec!["/Talk/a.txt".to_string()], 0));
    // Its Talk doesn't: said, and nothing is put.
    let without = serde_json::json!({"ocs": {"data": {"capabilities": {"spreed": {"features": ["chat-v2", "media-caption"]}}}}});
    with(&h, |d| (d.calls.clear(), d.next.push_back((200, without.to_string()))));
    assert_eq!(shared(&mut h, 2, parcel(&dir.all(&["a.txt"]), "The plan")), (vec![(0, FILES_FEDERATED.to_string())], true));
    assert_eq!(h.calls(), 1);
}

/// What goes is what was read when the file was opened: one that changed meanwhile isn't it, and
/// what was put of it is taken away.
#[test]
fn a_file_that_changed_meanwhile_is_not_taken_for_it() {
    let dir = Dir::new("changed", &["a.txt"]);
    let server = serving(vec![room("abc123", 1..=3)]);
    let n = connecting(&server)().unwrap();
    let path = dir.all(&["a.txt"]).remove(0);
    let at = format!("/{}.txt", "0a".repeat(16));
    for now in ["in b.txt", "in a.txt, longer", "in", "in a.txt"] {
        std::fs::write(&path, "in a.txt").unwrap();
        let file = Opened::of(&path).unwrap();
        std::fs::write(&path, now).unwrap();
        let mut unread = false;
        let put = file.put(&n, &at, &mut unread);
        let same = now == "in a.txt";
        assert_eq!((put.is_ok(), unread), (same, !same), "{now}");
        assert_eq!(server.data.lock().unwrap().dav.files.contains_key(&at), same, "{now}");
    }
}

/// The same file twice, from two folders: one message, and the second is said to be on its way.
#[test]
fn the_same_file_from_two_folders_is_shared_once() {
    let dir = Dir::new("twice", &["a.txt"]);
    std::fs::create_dir(dir.0.join("copy")).unwrap();
    std::fs::copy(dir.0.join("a.txt"), dir.0.join("copy/a.txt")).unwrap();
    std::fs::copy(dir.0.join("a.txt"), dir.0.join("b.txt")).unwrap();
    let mut h = budget(|_| {});
    let three = parcel(&dir.all(&["a.txt", "copy/a.txt", "b.txt"]), "The plan");
    assert_eq!(shared(&mut h, 1, three), (vec![(1, PARCEL_TWICE.to_string())], false));
    assert_eq!(said(&h), pairs(&[("a.txt", ""), ("b.txt", "The plan")]), "the same content under another name is another file");
}
