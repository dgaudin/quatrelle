// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The spaces and messages of the copy: their places, their bounds, and a copy that means harm.

use quatrelle_model::pim::teams::{Attachment, Member, Quote};
use quatrelle_model::pim::webex::{self, MAX_KEPT};

use super::*;
use crate::webex::chat::store::hashed;
use crate::webex::chat::store::pages::key_of;
use crate::webex::chat::store::spaces::SpaceRecord;

fn space(name: &str) -> SpaceRecord {
    SpaceRecord::new(webex::Space { id: space_id(name), ..Default::default() }, 0)
}

fn kept(name: &str, n: i64) -> ChatMessage {
    ChatMessage { id: message_id(&format!("k{n}")), chat: space_id(name), created: n * 10, ..ChatMessage::default() }
}

fn open(store: &Store) -> Copy {
    Copy::open(store.clone(), &me()).unwrap().0
}

fn times(all: &[ChatMessage]) -> Vec<i64> {
    all.iter().map(|m| m.created / 10).collect()
}

/// In any order, messages end in theirs, once each, whatever pages they fall in.
#[test]
fn messages_put_in_any_order_are_in_theirs() {
    let copy = open(&Store::memory());
    let mut r = space("a");
    // 900 numbers in a scattered order, by lots of 7 to 60.
    let mut left: Vec<i64> = (0..900).map(|n| n * 7 % 900 + 1).collect();
    let mut lot = 7;
    while !left.is_empty() {
        let some = left.split_off(left.len().saturating_sub(lot));
        copy.upsert(&mut r, some.iter().chain(&some).map(|n| kept("a", *n)).collect(), 1).unwrap();
        lot = lot % 60 + 7;
    }
    assert_eq!(times(&copy.last_pages(&r, 5_000)), (1..=900).collect::<Vec<_>>());
    assert_eq!(times(&copy.before(&r, 500 * 10, 50)), (451..=500).collect::<Vec<_>>());
    assert_eq!(times(&copy.between(&r, &key_of(&kept("a", 98)), &key_of(&kept("a", 203)))), (99..203).collect::<Vec<_>>());
    copy.cut_before(&mut r, &key_of(&kept("a", 777))).unwrap();
    assert_eq!((times(&copy.last_pages(&r, 5_000)), r.more_before), ((777..=900).collect(), true));
    // Read back, it is the same.
    copy.put_space(&r).unwrap();
    assert_eq!(copy.spaces(), [r]);
}

/// Five thousand of a space, the oldest go first; and no page of them is left behind.
#[test]
fn a_space_keeps_five_thousand() {
    let store = Store::memory();
    let copy = open(&store);
    let mut r = space("a");
    for lot in (1..=5_600).collect::<Vec<i64>>().chunks(100) {
        copy.upsert(&mut r, lot.iter().map(|n| kept("a", *n)).collect(), 1).unwrap();
    }
    let all = times(&copy.last_pages(&r, 9_999));
    assert_eq!((all.len(), all.last(), r.more_before), (MAX_KEPT, Some(&5_600), true));
    assert_eq!(store.account_files(&account_name(&me()), &format!("messages/{}", hashed(&space_id("a")))).unwrap().len(), MAX_KEPT / 100);
    // Older ones than all it keeps aren't.
    copy.upsert(&mut r, vec![kept("a", 3)], 1).unwrap();
    assert_eq!(copy.last_pages(&r, 9_999).len(), MAX_KEPT);
    copy.remove_space(&space_id("a")).unwrap();
    assert!(copy.spaces().is_empty() && copy.names(&format!("messages/{}", hashed(&space_id("a")))).is_empty());
}

/// Said again, a message keeps what the copy knows better: what its files are called, what it quotes.
#[test]
fn a_message_said_again_keeps_what_is_known() {
    let copy = open(&Store::memory());
    let mut r = space("a");
    let file = |name: &str, size: Option<u64>| Attachment::Shared {
        id: "F".into(),
        name: name.into(),
        path: Some("https://webexapis.com/v1/contents/F".into()),
        link: None,
        size,
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    };
    let unknown = ChatMessage { attachments: vec![file("", None)], quoted: Some(Quote { id: "Q".into(), ..Quote::default() }), ..kept("a", 1) };
    copy.upsert(&mut r, vec![unknown.clone()], 1).unwrap();
    let known = ChatMessage { attachments: vec![file("plan.pdf", Some(9))], ..unknown.clone() };
    assert_eq!(copy.upsert(&mut r, vec![known.clone()], 1).unwrap().changed, std::slice::from_ref(&known));
    assert!(copy.upsert(&mut r, vec![unknown.clone()], 1).unwrap().changed.is_empty());
    // Webex can't open it now, and could.
    let sealed = ChatMessage { unshowable: true, attachments: vec![], ..unknown };
    assert!(copy.upsert(&mut r, vec![sealed], 1).unwrap().changed.is_empty());
    assert_eq!(copy.last_pages(&r, 9), [known]);
}

/// Hostile: a space under another's record, messages of another space, a page without end, a record that
/// isn't one: each is passed over, and the rest is read.
#[test]
fn a_copy_that_means_harm_is_read_within_bounds() {
    let store = Store::memory();
    let copy = open(&store);
    let mut good = space("good");
    copy.upsert(&mut good, vec![kept("good", 1), kept("good", 2)], 1).unwrap();
    let mut bad = space("bad");
    copy.upsert(&mut bad, vec![kept("bad", 1)], 1).unwrap();
    let account = account_name(&me());
    let put = |key: String, bytes: Vec<u8>| store.write_account_files(&account, &[(key, bytes)]).unwrap();
    let record = |r: &SpaceRecord| serde_json::to_vec(r).unwrap();
    // Another's record under its name, and its own page holding another's messages.
    put(format!("{SPACES}/{}.json", hashed("someone")), record(&good));
    put(format!("{SPACES}/{}.json", hashed("../x")), record(&SpaceRecord::new(webex::Space { id: "../x".into(), ..Default::default() }, 0)));
    put(format!("{SPACES}/junk.json"), b"{".to_vec());
    let page = format!("messages/{}/0.json", hashed(&space_id("bad")));
    put(page.clone(), serde_json::to_vec(&[kept("good", 1), ChatMessage { created: -5, ..kept("bad", 3) }, kept("bad", 4)]).unwrap());
    let all = copy.spaces();
    assert_eq!(all.len(), 2, "{all:?}");
    let of = |name: &str| all.iter().find(|r| r.space.id == space_id(name)).unwrap();
    assert_eq!((times(&copy.last_pages(of("good"), 99)), times(&copy.last_pages(of("bad"), 99))), (vec![1, 2], vec![4]));
    put(page, vec![b' '; (16 << 20) + 1]);
    assert!(copy.last_pages(of("bad"), 99).is_empty());
    // Members without end, and of another space.
    let member = |n: usize| Member { user_id: id("PEOPLE", &n.to_string()), name: "a\u{202E}\nb".into(), ..Member::default() };
    let members = |chat: &str| json!({"chat": space_id(chat), "members": (0..900).map(member).collect::<Vec<_>>()});
    let key = |chat: &str| format!("members/{}.json", hashed(&space_id(chat)));
    put(key("good"), members("good").to_string().into_bytes());
    put(key("bad"), members("good").to_string().into_bytes());
    let read = copy.members(&space_id("good"));
    assert_eq!((read.len(), read[0].name.as_str(), copy.members(&space_id("bad")).len()), (500, "a b", 0));
    crate::webex::fuzz_webex_copy(b"identity.json\0{\"id\":\"UEVPUExFL2FuYQ\"}\0spaces/x.json\0{}").unwrap();
}

/// Another person's messages and members never come back: signed out, nothing of them stays.
#[test]
fn nothing_of_the_messages_stays_once_forgotten() {
    let mut h = harness(account(3));
    h.read_first();
    let folders = ["", SPACES, "members", "messages"];
    let files = |h: &Harness| folders.iter().map(|f| h.store.account_files(&account_name(&me()), f).unwrap_or_default().len()).sum::<usize>();
    assert!(files(&h) >= 8);
    assert!(!h.w.hear(Msg::Job(Job::Stop { me: me(), forget: true })));
    assert_eq!(files(&h), 0);
}
