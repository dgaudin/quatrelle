// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings kept on this computer: the file's modes and name, a damaged or hostile one read
//! back, another identity's, the copy set aside or deleted, the bounds, the whole list, the
//! worker's job and what the log says.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use quatrelle_model::pim::teams::{CHAT_REMINDER_KEPT, Chat, ChatKind, Job, NotifyLevel, TEAMS_ACCOUNT};

use super::*;
use crate::oauth::Tokens;
use crate::teams::store::{ChatRecord, Copy, Opened};
use crate::teams::worker::{Authority, Emit};
use crate::worker::MemoryCredentials;
use crate::{NetError, Result as NetResult};

const NOW: i64 = 1_800_000_000;
const CHAT: &str = "19:a1b2@thread.v2";
const OTHER: &str = "19:c3d4@thread.v2";
const GONE_CHAT: &str = "19:e5f6@thread.v2";

fn me() -> Identity {
    Identity { tenant_id: "tenant-1".into(), object_id: "u-me".into() }
}

fn temp(name: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("quatrelle-teams-local-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    t
}

fn favourite(chat: &str) -> LocalChat {
    LocalChat { chat: chat.into(), favorite: true, ..LocalChat::default() }
}

fn record(c: &LocalChat) -> (String, Vec<u8>) {
    (format!("chats/{}.json", chat_hash(&c.chat)), serde_json::to_vec(c).unwrap())
}

fn identity_of(who: &Identity) -> (String, Vec<u8>) {
    (IDENTITY.to_string(), serde_json::to_vec(who).unwrap())
}

fn ids(local: &Local) -> Vec<String> {
    local.all().into_iter().map(|c| c.chat).collect()
}

/// The file of `who`'s settings, in the data files' folder, and the files beside it.
fn data_files(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
#[cfg(unix)]
fn the_local_file_is_0600_in_a_0700_folder() {
    use std::os::unix::fs::PermissionsExt;
    let t = temp("modes");
    let s = Store::open_packed(t.join("app"), t.join("files")).unwrap();
    let mut local = Local::open_at(&s, &me(), NOW).unwrap();
    assert_eq!(s.data_file(&local.account), None, "nothing set, no file");
    local.set(CHAT, &ChatSetting::Favorite(true)).unwrap();
    let file = s.data_file(&local.account).unwrap();
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let dir = file.parent().unwrap();
    assert_eq!(std::fs::metadata(dir).unwrap().permissions().mode() & 0o777, 0o700);
    // Named by a hash of the identity, never by it.
    let name = file.file_name().unwrap().to_str().unwrap().to_string();
    assert!(name.starts_with("TeamsLocal-") && name.len() == "TeamsLocal-12345678.quatrelle".len(), "{name}");
    assert!(!name.contains("tenant-1") && !name.contains("u-me"), "{name}");
    assert_eq!(account_of(&Identity { tenant_id: "TENANT-1".into(), object_id: "U-ME".into() }), local.account, "in any case");
    drop(local);
    assert_eq!(ids(&Local::open_at(&s, &me(), NOW).unwrap()), [CHAT]);
    drop(s);
    let _ = std::fs::remove_dir_all(t);
}

/// Probe (§ 12): a file that doesn't say it's this identity's (its `identity.json` damaged, past
/// its bound, or missing while records are there) is set aside, none of its records read, and a
/// new one begun: never fatal.
#[test]
fn a_damaged_file_is_set_aside() {
    let t = temp("damaged");
    let files = t.join("files");
    let s = Store::open_packed(t.join("app"), &files).unwrap();
    let account = account_of(&me());
    s.write_account_files(&account, &[(IDENTITY.into(), b"{\"tenant_id\": ".to_vec()), record(&favourite(CHAT))]).unwrap();
    let mut local = Local::open_at(&s, &me(), NOW).unwrap();
    assert!(local.all().is_empty(), "a damaged file's records aren't read");
    assert!(data_files(&files).contains(&format!("{account}.quatrelle.damaged")), "{:?}", data_files(&files));
    local.set(OTHER, &ChatSetting::Archived(true)).unwrap();
    assert_eq!(ids(&Local::open_at(&s, &me(), NOW).unwrap()), [OTHER], "a new file begun");
    drop((local, s));
    let _ = std::fs::remove_dir_all(t);
    // In memory (a cache that keeps no data files): deleted. Past its bound, or none while
    // records are there, the same.
    for kept in [None, Some(vec![b' '; MAX_IDENTITY + 1])] {
        let mut files = vec![record(&favourite(CHAT))];
        files.extend(kept.map(|b| (IDENTITY.to_string(), b)));
        let s = Store::memory_from(files.into_iter().map(|(k, v)| (format!("{account}/{k}"), v)).collect());
        assert!(Local::open_at(&s, &me(), NOW).unwrap().all().is_empty());
        assert!(s.account_files(&account, "chats").unwrap().is_empty(), "deleted");
    }
}

/// Probe (§ 12): every record carries the id it's for, and is held to its bounds: one under
/// another's key, of an id the copy wouldn't keep, or that doesn't read is passed over; a mute
/// over or too far is lifted; a reminder of another conversation, of no time, too far, or for a
/// message reminded of already, is passed over. A past one stays: it's due.
#[test]
fn a_record_under_another_key_is_passed_over() {
    let account = account_of(&me());
    let under_another = (format!("chats/{}.json", chat_hash(CHAT)), serde_json::to_vec(&favourite(OTHER)).unwrap());
    let bad_id = record(&favourite("19:bad\u{7}@thread.v2"));
    let unreadable = (format!("chats/{}.json", chat_hash(GONE_CHAT)), b"{\"chat\": 7".to_vec());
    let r = |message: &str, room: &str, at: i64| SetReminder { room: room.into(), message: message.into(), at };
    let held = LocalChat {
        chat: "19:held@thread.v2".into(),
        level: NotifyLevel::Mentions,
        muted_until: NOW - 1,
        reminders: vec![
            r("m-1", "19:held@thread.v2", NOW - 60),
            r("m-1", "19:held@thread.v2", NOW + 60),
            r("m-2", OTHER, NOW + 60),
            r("m-3", "19:held@thread.v2", 0),
            r("m-4", "19:held@thread.v2", NOW + MAX_AHEAD + 1),
            r("", "19:held@thread.v2", NOW + 60),
            r("m-5", "19:held@thread.v2", NOW + MAX_AHEAD),
        ],
        ..LocalChat::default()
    };
    let far = LocalChat { chat: "19:far@thread.v2".into(), favorite: true, muted_until: NOW + MAX_AHEAD + 1, ..LocalChat::default() };
    let files = vec![identity_of(&me()), under_another, bad_id, unreadable, record(&held), record(&far)];
    let s = Store::memory_from(files.into_iter().map(|(k, v)| (format!("{account}/{k}"), v)).collect());
    let local = Local::open_at(&s, &me(), NOW).unwrap();
    let expected_held = LocalChat {
        muted_until: 0,
        reminders: vec![r("m-1", "19:held@thread.v2", NOW - 60), r("m-5", "19:held@thread.v2", NOW + MAX_AHEAD)],
        ..held
    };
    let expected_far = LocalChat { muted_until: 0, ..far };
    assert_eq!(local.all(), [expected_far, expected_held]);
    assert!(within(&local.all(), NOW, "read back").is_ok());
}

/// Another identity's file is never read: each has its own, by the hash of who it is; one under
/// another's name that says it's someone else's is set aside.
#[test]
fn another_identity_s_file_is_not_read() {
    let s = Store::memory();
    let ana = Identity { tenant_id: "tenant-1".into(), object_id: "u-ana".into() };
    Local::open_at(&s, &me(), NOW).unwrap().set(CHAT, &ChatSetting::Favorite(true)).unwrap();
    let theirs = Local::open_at(&s, &ana, NOW).unwrap();
    assert_ne!(theirs.account, account_of(&me()));
    assert!(theirs.all().is_empty());
    assert_eq!(ids(&Local::open_at(&s, &me(), NOW).unwrap()), [CHAT], "mine kept");
    // Under ana's name, a file that says it's mine: not read.
    let forged = [identity_of(&me()), record(&favourite(OTHER))];
    s.write_account_files(&theirs.account, &forged).unwrap();
    assert!(Local::open_at(&s, &ana, NOW).unwrap().all().is_empty());
    assert!(s.account_files(&theirs.account, "chats").unwrap().is_empty());
}

/// The file is apart from the copy: a copy set aside (damaged, or another identity's) leaves the
/// settings as they are; a copy deleted at the sign-out takes its identity's settings with it,
/// and the copies of the file set aside as damaged.
#[test]
fn it_survives_a_copy_set_aside_and_goes_with_a_copy_deleted() {
    let t = temp("copy");
    let files = t.join("files");
    let s = Store::open_packed(t.join("app"), &files).unwrap();
    let (copy, _) = Copy::open(s.clone(), &me()).unwrap();
    copy.put_chat(&ChatRecord::new(chat(CHAT, false))).unwrap();
    drop(copy);
    Local::open_at(&s, &me(), NOW).unwrap().set(CHAT, &ChatSetting::Favorite(true)).unwrap();
    let account = account_of(&me());
    std::fs::write(files.join(format!("{account} (2).quatrelle.damaged")), b"an old damaged one").unwrap();
    // The copy damaged: set aside, a new one begun; the settings stay.
    s.write_account_files(TEAMS_ACCOUNT, &[("identity.json".into(), b"{".to_vec())]).unwrap();
    let (copy, opened) = Copy::open(s.clone(), &me()).unwrap();
    assert!(matches!(opened, Opened::SetAside(_)), "{opened:?}");
    drop(copy);
    assert_eq!(ids(&Local::open_at(&s, &me(), NOW).unwrap()), [CHAT], "kept with the copy set aside");
    // Deleted at the sign-out: the settings go too.
    Copy::delete_in(&s).unwrap();
    assert_eq!(s.data_file(&account), None);
    let left: Vec<String> = data_files(&files).into_iter().filter(|n| n.starts_with("TeamsLocal-")).collect();
    assert!(left.is_empty(), "{left:?}");
    assert!(Local::open_at(&s, &me(), NOW).unwrap().all().is_empty());
    drop(s);
    let _ = std::fs::remove_dir_all(t);
}

/// Probe: the copy's `identity.json` damaged, the sign-out can't tell whose settings were kept
/// here: every identity's go with the copy, so none outlives it, on disk or in memory.
#[test]
fn a_damaged_identity_takes_every_local_file_with_the_copy() {
    let other = Identity { tenant_id: "tenant-2".into(), object_id: "u-other".into() };
    let t = temp("damaged-identity");
    let files = t.join("files");
    let packed = Store::open_packed(t.join("app"), &files).unwrap();
    for s in [packed, Store::memory()] {
        let (copy, _) = Copy::open(s.clone(), &me()).unwrap();
        copy.put_chat(&ChatRecord::new(chat(CHAT, false))).unwrap();
        drop(copy);
        for who in [me(), other.clone()] {
            Local::open_at(&s, &who, NOW).unwrap().set(CHAT, &ChatSetting::Favorite(true)).unwrap();
        }
        s.write_account_files(TEAMS_ACCOUNT, &[("identity.json".into(), b"{".to_vec())]).unwrap();
        Copy::delete_in(&s).unwrap();
        for who in [me(), other.clone()] {
            assert!(Local::open_at(&s, &who, NOW).unwrap().all().is_empty(), "{who:?} kept");
        }
        if s.is_memory() {
            let left: Vec<String> = s.snapshot(|p| p.starts_with("TeamsLocal-")).into_iter().map(|(p, _)| p).collect();
            assert!(left.is_empty(), "{left:?}");
        } else {
            let left: Vec<String> = data_files(&files).into_iter().filter(|n| n.starts_with("TeamsLocal-")).collect();
            assert!(left.is_empty(), "{left:?}");
        }
    }
    let _ = std::fs::remove_dir_all(t);
}

/// Probe (§ 12): 5,000 conversations with settings and 500 reminders at most: one more of either
/// is refused (and said, by the worker); a change to one kept goes on. A file read back with more
/// is held to them.
#[test]
fn the_5001st_chat_and_the_501st_reminder_are_refused() {
    let s = Store::memory();
    let mut local = Local::open_at(&s, &me(), NOW).unwrap();
    let id = |i: usize| format!("19:c{i}@thread.v2");
    for i in 0..MAX_LOCAL_CHATS {
        local.set(&id(i), &ChatSetting::Favorite(true)).unwrap();
    }
    assert_eq!(local.set(&id(MAX_LOCAL_CHATS), &ChatSetting::Favorite(true)), Err(LocalLimit::TooManyChats));
    assert_eq!(local.set(&id(0), &ChatSetting::Archived(true)), Ok(()), "one kept still changes");
    assert_eq!(local.set(&id(1), &ChatSetting::Favorite(false)), Ok(()), "made plain: its room is free");
    assert_eq!(local.set(&id(MAX_LOCAL_CHATS), &ChatSetting::Favorite(true)), Ok(()));
    for i in 0..MAX_LOCAL_REMINDERS {
        local.set(&id(i % 7 + 2), &ChatSetting::Remind { message: format!("m-{i}"), at: NOW + 60 }).unwrap();
    }
    let one_more = ChatSetting::Remind { message: "m-more".into(), at: NOW + 60 };
    assert_eq!(local.set(&id(9), &one_more), Err(LocalLimit::TooManyReminders));
    assert_eq!(local.set(&id(2), &ChatSetting::Remind { message: "m-0".into(), at: NOW + 120 }), Ok(()), "one kept moved");
    assert_eq!(local.set(&id(2), &ChatSetting::Remind { message: "m-0".into(), at: 0 }), Ok(()), "one taken off");
    assert_eq!(local.set(&id(9), &one_more), Ok(()));
    assert_eq!(local.reminders(), MAX_LOCAL_REMINDERS);
    assert_eq!(LocalLimit::TooManyChats.why(), quatrelle_model::pim::teams::LOCAL_TOO_MANY_CHATS);
    // Read back from a file that holds more: held to the bounds.
    let account = account_of(&me());
    let mut files = vec![identity_of(&me())];
    files.extend((0..=MAX_LOCAL_CHATS).map(|i| record(&favourite(&id(i)))));
    let many = LocalChat {
        chat: id(3),
        reminders: (0..=MAX_LOCAL_REMINDERS).map(|i| SetReminder { room: id(3), message: format!("m-{i}"), at: NOW + 60 }).collect(),
        ..LocalChat::default()
    };
    files.push(record(&many));
    let s = Store::memory_from(files.into_iter().map(|(k, v)| (format!("{account}/{k}"), v)).collect());
    let read = Local::open_at(&s, &me(), NOW).unwrap();
    assert_eq!(read.all().len(), MAX_LOCAL_CHATS);
    assert_eq!(read.reminders(), MAX_LOCAL_REMINDERS);
    assert!(within(&read.all(), NOW, "read back").is_ok());
}

/// A chat for the copy, left or not.
fn chat(id: &str, left: bool) -> Chat {
    Chat {
        id: id.into(),
        kind: ChatKind::OneOnOne,
        topic: None,
        members: Vec::new(),
        last_read: None,
        hidden: false,
        left,
        unreadable: None,
        preview: None,
        last_activity: None,
        updated: None,
        web_url: None,
        tenant_id: None,
        join_url: None,
    }
}

/// No sign-in: the tests' workers ask nothing of anyone.
struct Nobody;

impl Authority for Nobody {
    fn authorize(
        &self,
        _client_id: &str,
        _tenant: &str,
        _meetings: bool,
        _leave: bool,
        _open: &mut dyn FnMut(&str) -> std::result::Result<(), String>,
    ) -> NetResult<Tokens> {
        Err(NetError::Protocol("no sign-in in these tests".into()))
    }

    fn refresh(&self, _client_id: &str, _tenant: &str, _meetings: bool, _leave: bool, _refresh: &str) -> NetResult<Tokens> {
        Err(NetError::Protocol("no sign-in in these tests".into()))
    }
}

type Said = Arc<Mutex<Vec<Event>>>;

/// A worker for `me()`, its copy open with CHAT, and OTHER left.
fn worker(store: &Store) -> (Worker, Said) {
    let said: Said = Arc::default();
    let into = said.clone();
    let emit: Emit = Arc::new(move |e| {
        if let quatrelle_model::Event::Teams { event } = e {
            into.lock().unwrap().push(event);
        }
    });
    let mut w = Worker::new(store.clone(), Arc::new(MemoryCredentials::default()), emit, "https://graph.invalid".into(), Box::new(Nobody)).unwrap();
    w.settings.tenant_id = me().tenant_id;
    w.settings.object_id = me().object_id;
    let (copy, _) = Copy::open(store.clone(), &me()).unwrap();
    copy.put_chats(&[ChatRecord::new(chat(CHAT, false)), ChatRecord::new(chat(OTHER, true))]).unwrap();
    w.copy = Some(copy);
    (w, said)
}

/// The settings the worker said last.
fn last_said(said: &Said) -> Option<Vec<LocalChat>> {
    said.lock().unwrap().iter().rev().find_map(|e| if let Event::LocalSettings { chats, .. } = e { Some(chats.clone()) } else { None })
}

fn refusals(said: &Said) -> Vec<(String, String)> {
    said.lock()
        .unwrap()
        .iter()
        .filter_map(|e| if let Event::LocalRefused { chat, why } = e { Some((chat.clone(), why.clone())) } else { None })
        .collect()
}

/// The whole list read to its end: a conversation in neither it nor the copy loses its settings
/// (its record too), and the rest are said.
#[test]
fn a_chat_gone_from_a_full_listing_loses_its_settings() {
    let s = Store::memory();
    let account = account_of(&me());
    s.write_account_files(&account, &[identity_of(&me()), record(&favourite(GONE_CHAT)), record(&favourite(CHAT))]).unwrap();
    let (mut w, said) = worker(&s);
    w.turn(std::time::Instant::now());
    assert_eq!(last_said(&said).unwrap().len(), 2, "said once the copy is open");
    let listed: HashSet<String> = [chat_hash(CHAT)].into_iter().collect();
    forget(&mut w, &listed);
    assert_eq!(last_said(&said).unwrap(), [favourite(CHAT)]);
    assert_eq!(s.account_files(&account, "chats").unwrap(), [format!("{}.json", chat_hash(CHAT))]);
    // Nothing more to forget: nothing said again.
    let before = said.lock().unwrap().len();
    forget(&mut w, &listed);
    assert_eq!(said.lock().unwrap().len(), before);
}

/// A chat the user left stays in the copy, read-only: its settings stay, reminders included,
/// whatever the whole list says.
#[test]
fn a_left_chat_keeps_its_settings() {
    let s = Store::memory();
    let (mut w, said) = worker(&s);
    let soon = crate::oauth::now_unix() + 3_600;
    w.job(Job::Local { chat: OTHER.into(), setting: ChatSetting::Favorite(true) });
    w.job(Job::Local { chat: OTHER.into(), setting: ChatSetting::Remind { message: "m-1".into(), at: soon } });
    forget(&mut w, &HashSet::new());
    let kept = Local::open(&s, &me()).unwrap().all();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].favorite && kept[0].reminders.len() == 1, "{kept:?}");
    assert_eq!(last_said(&said).unwrap(), kept);
    assert!(refusals(&said).is_empty());
}

/// [`Job::Local`] at once, with no network: said after each change; refused, and said why, for a
/// setting not kept here, a conversation not in the copy, a time past or more than a year away,
/// and signed out (no copy).
#[test]
fn a_setting_kept_here_is_said_or_refused_with_why() {
    let s = Store::memory();
    let (mut w, said) = worker(&s);
    let now = crate::oauth::now_unix();
    w.job(Job::Local { chat: CHAT.into(), setting: ChatSetting::MuteUntil(now + 3_600) });
    assert_eq!(last_said(&said).unwrap()[0].muted_until, now + 3_600);
    w.job(Job::Local { chat: CHAT.into(), setting: ChatSetting::Name("A name".into()) });
    w.job(Job::Local { chat: GONE_CHAT.into(), setting: ChatSetting::Favorite(true) });
    w.job(Job::Local { chat: CHAT.into(), setting: ChatSetting::MuteUntil(now - 60) });
    w.job(Job::Local { chat: CHAT.into(), setting: ChatSetting::Remind { message: "m-1".into(), at: now + 2 * MAX_AHEAD } });
    w.copy = None;
    w.job(Job::Local { chat: CHAT.into(), setting: ChatSetting::Favorite(true) });
    let whys: Vec<String> = refusals(&said).into_iter().map(|(_, why)| why).collect();
    assert_eq!(whys, [LOCAL_NOT_KEPT, GONE, "That time has passed", "That time is more than a year away", LOCAL_NOT_OPEN].map(String::from));
    assert_eq!(Local::open(&s, &me()).unwrap().all()[0].muted_until, now + 3_600, "nothing refused changed it");
}

/// The log says counts and kinds: never a conversation, a message, or whose the file is.
#[test]
fn the_log_names_no_conversation_or_reminder() {
    const SECRET_CHAT: &str = "19:log-probe-7f3a@thread.v2";
    const SECRET_MESSAGE: &str = "m-log-probe-7f3a";
    let tap = crate::fakes::logs::tap(|l| l.contains("log-probe-7f3a") || l.contains("Teams local settings"));
    let s = Store::memory();
    let account = account_of(&me());
    let (mut w, _) = worker(&s);
    w.copy.as_ref().unwrap().put_chat(&ChatRecord::new(chat(SECRET_CHAT, false))).unwrap();
    let soon = crate::oauth::now_unix() + 60;
    w.job(Job::Local { chat: SECRET_CHAT.into(), setting: ChatSetting::Remind { message: SECRET_MESSAGE.into(), at: soon } });
    w.job(Job::Local { chat: SECRET_CHAT.into(), setting: ChatSetting::Name("x".into()) });
    w.job(Job::Local { chat: SECRET_CHAT.into(), setting: ChatSetting::MuteUntil(1) });
    forget(&mut w, &HashSet::new());
    s.write_account_files(&account, &[(IDENTITY.into(), b"{".to_vec())]).unwrap();
    Local::open(&s, &me()).unwrap();
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("refused")), "{lines:?}");
    for l in &lines {
        assert!(!l.contains("log-probe-7f3a") && !l.contains("u-me") && !l.contains(&account), "{l}");
    }
}

/// The `teams_local` fuzz target's checks hold on its seed and on a few hostile files.
#[test]
fn the_fuzz_target_holds_on_its_seed_and_hostile_files() {
    let seed = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/seeds/teams_local/one-chat")).unwrap();
    assert_eq!(fuzz_teams_local(&seed), Ok(()));
    let under_another = b"19:a1b2@thread.v2\0identity.json\0{\"tenant_id\":\"t-1\",\"object_id\":\"u-1\"}\0chats/=.json\0{\"chat\":\"19:zz@thread.v2\",\"favorite\":true}";
    let damaged = b"19:a1b2@thread.v2\0identity.json\0{\0chats/=.json\0{\"chat\":\"19:a1b2@thread.v2\",\"favorite\":true}";
    let far = b"19:a1b2@thread.v2\0identity.json\0{\"tenant_id\":\"T-1\",\"object_id\":\"U-1\"}\0chats/=.json\0{\"chat\":\"19:a1b2@thread.v2\",\"muted_until\":9223372036854775807,\"reminders\":[{\"room\":\"19:a1b2@thread.v2\",\"message\":\"m-1\",\"at\":-1}]}";
    for data in [&seed[..], under_another, damaged, far, b"", b"\0\0\0", b"\x07\0chats/=.json\0{}"] {
        assert_eq!(fuzz_teams_local(data), Ok(()), "{}", String::from_utf8_lossy(data));
    }
}

/// A file that can't be opened (here, no identity to keep it for) is said empty, so that the
/// screen keeps no other identity's settings, and a change is refused, said why.
#[test]
fn a_file_that_cant_be_opened_is_said_empty() {
    let s = Store::memory();
    let (mut w, said) = worker(&s);
    w.settings.object_id = String::new();
    w.turn(std::time::Instant::now());
    assert_eq!(last_said(&said), Some(Vec::new()));
    w.job(Job::Local { chat: CHAT.into(), setting: ChatSetting::Favorite(true) });
    assert_eq!(refusals(&said), [(CHAT.to_string(), LOCAL_NOT_OPEN.to_string())]);
}

/// What the worker said of the settings, in turn: whether each answered a change.
fn answers(said: &Said) -> Vec<bool> {
    said.lock().unwrap().iter().filter_map(|e| if let Event::LocalSettings { answered, .. } = e { Some(*answered) } else { None }).collect()
}

/// Found in the final review (B1): the settings said unasked (the file opened, conversations
/// forgotten) are marked so, and each change has one answer, even one that opened the file
/// first: the engine takes a change off its wait only on its answer.
#[test]
fn only_a_change_s_answer_is_marked_answered() {
    let s = Store::memory();
    let account = account_of(&me());
    s.write_account_files(&account, &[identity_of(&me()), record(&favourite(GONE_CHAT))]).unwrap();
    let (mut w, said) = worker(&s);
    w.job(Job::Local { chat: CHAT.into(), setting: ChatSetting::Favorite(true) });
    w.job(Job::Local { chat: CHAT.into(), setting: ChatSetting::Name("x".into()) });
    forget(&mut w, &[chat_hash(CHAT)].into_iter().collect());
    assert_eq!(answers(&said), [false, true, false], "opened, the change's answer, a chat forgotten");
    assert_eq!(refusals(&said).len(), 1, "the refusal is the other change's answer");
}

fn reminder(chat: &str, message: &str, at: i64) -> SetReminder {
    SetReminder { room: chat.into(), message: message.into(), at }
}

/// Found in the final review (B2): a reminder past the time the window lists it (30 days, its
/// answer a day longer) is kept nowhere: passed over as the file is read, and taking none of the
/// 500 places when a change is made, which drops those of its chat.
#[test]
fn a_reminder_past_its_time_in_the_window_is_dropped() {
    let s = Store::memory();
    let old = NOW - CHAT_REMINDER_KEPT - 2 * 86_400;
    let recent = NOW - CHAT_REMINDER_KEPT + 86_400;
    let c =
        LocalChat { chat: CHAT.into(), reminders: vec![reminder(CHAT, "m-old", old), reminder(CHAT, "m-recent", recent)], ..LocalChat::default() };
    s.write_account_files(&account_of(&me()), &[identity_of(&me()), record(&c)]).unwrap();
    let read = Local::open_at(&s, &me(), NOW).unwrap().all();
    assert_eq!(read[0].reminders, [reminder(CHAT, "m-recent", recent)], "the old one passed over");

    let mut local = Local::open_at(&Store::memory(), &me(), NOW).unwrap();
    for i in 0..MAX_LOCAL_REMINDERS {
        local.set_at(CHAT, &ChatSetting::Remind { message: format!("m-{i}"), at: NOW + 60 }, NOW).unwrap();
    }
    let one_more = |at: i64| ChatSetting::Remind { message: "m-more".into(), at };
    assert_eq!(local.set_at(OTHER, &one_more(NOW + 120), NOW), Err(LocalLimit::TooManyReminders));
    // All 500 past by then: they take no place, and go with their chat's next change.
    let later = NOW + 60 + CHAT_REMINDER_KEPT + 2 * 86_400;
    assert_eq!(local.set_at(OTHER, &one_more(later + 60), later), Ok(()));
    assert_eq!(local.set_at(CHAT, &ChatSetting::Favorite(true), later), Ok(()));
    let chat = local.all().into_iter().find(|c| c.chat == CHAT).unwrap();
    assert!(chat.favorite && chat.reminders.is_empty(), "{} reminders left", chat.reminders.len());
}

/// Found in the final review (B3): the copy's chats that can't be listed (a passing read error)
/// aren't taken for none: the settings of a chat in the copy but no longer listed (one left)
/// stay, nothing forgotten.
#[test]
fn a_copy_that_cant_be_listed_forgets_nothing() {
    let s = Store::failing();
    let (mut w, said) = worker(&s);
    w.job(Job::Local { chat: OTHER.into(), setting: ChatSetting::Favorite(true) });
    let before = said.lock().unwrap().len();
    s.fail(Some("Teams/chats"), None);
    forget(&mut w, &HashSet::new());
    s.fail(None, None);
    assert_eq!(ids(&Local::open(&s, &me()).unwrap()), [OTHER], "kept");
    assert_eq!(said.lock().unwrap().len(), before, "nothing said: nothing forgotten");
}

/// Found in the final review (B4): a copy that can't be deleted (a file held) doesn't keep the
/// settings kept here from going with it, as the user asked: the rest is deleted, then the error
/// said.
#[test]
fn a_copy_that_cant_be_deleted_still_takes_the_settings_with_it() {
    let s = Store::failing();
    let (copy, _) = Copy::open(s.clone(), &me()).unwrap();
    copy.put_chat(&ChatRecord::new(chat(CHAT, false))).unwrap();
    drop(copy);
    Local::open_at(&s, &me(), NOW).unwrap().set(CHAT, &ChatSetting::Favorite(true)).unwrap();
    s.fail(None, Some("memory/Teams"));
    assert!(Copy::delete_in(&s).is_err(), "said");
    s.fail(None, None);
    assert!(Local::open_at(&s, &me(), NOW).unwrap().all().is_empty(), "the settings went all the same");
}

/// Found in the final review (B6): a reminder's key (`teams|<chat>|<message>|<time>`) is taken
/// apart at its `|` from the end: a message's id holding one is refused here, and passed over
/// when read back.
#[test]
fn a_reminder_on_a_message_id_with_a_bar_is_refused() {
    let s = Store::memory();
    let mut local = Local::open_at(&s, &me(), NOW).unwrap();
    let odd = ChatSetting::Remind { message: "a|b".into(), at: NOW + 60 };
    assert_eq!(local.set_at(CHAT, &odd, NOW), Err(LocalLimit::NotLocal));
    let c = LocalChat { reminders: vec![reminder(CHAT, "a|b", NOW + 60), reminder(CHAT, "m-1", NOW + 60)], ..favourite(CHAT) };
    s.write_account_files(&account_of(&me()), &[identity_of(&me()), record(&c)]).unwrap();
    let read = Local::open_at(&s, &me(), NOW).unwrap().all();
    assert_eq!(read[0].reminders, [reminder(CHAT, "m-1", NOW + 60)], "passed over");
}

/// Found in the final review (V3): the file's names are listed up to a bound, not every one
/// before it: in a hostile file with more names than [`MAX_DIR_ENTRIES`] sorting before the
/// records, the listing stops among them and no record is reached.
#[test]
fn the_names_are_listed_up_to_a_bound() {
    let account = account_of(&me());
    let mut files = vec![identity_of(&me())];
    files.extend((0..MAX_DIR_ENTRIES).map(|i| (format!("chats/0-{i:05}.txt"), Vec::new())));
    files.push(record(&favourite(CHAT)));
    let s = Store::memory_from(files.into_iter().map(|(k, v)| (format!("{account}/{k}"), v)).collect());
    assert!(Local::open_at(&s, &me(), NOW).unwrap().all().is_empty(), "listed no further than the bound");
}
