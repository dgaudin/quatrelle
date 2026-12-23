// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's jobs that no worker will make (none started, or one ended on its own while its
//! account's rooms stay listed): each that waits for an answer gets one. And what a worker leaves to
//! the one started after it.

use quatrelle_model::pim::talk;
use quatrelle_model::pim::teams::{ChatSetting, Outcome, Removal};

use super::*;

/// The Talk events the pool says within a second.
fn talk_said(p: &mut Pool) -> Vec<talk::Event> {
    let end = Instant::now() + Duration::from_secs(1);
    let mut seen = Vec::new();
    while Instant::now() < end {
        if let Some(Event::Talk { event }) = p.wait(Duration::from_millis(50)) {
            seen.push(event);
        }
    }
    seen
}

/// Found in the final review (V2): a setting or a removal for an account with no worker waits
/// for its answer, the room shown changed meanwhile: it is refused at once, so the room is put
/// back and the conversation can be changed again.
#[test]
fn a_setting_or_a_removal_with_no_worker_is_refused() {
    let mut p = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    let setting = ChatSetting::Favorite(true);
    p.submit(Job::Talk { job: talk::Job::Setting { account: "n1".into(), room: "abc".into(), setting: setting.clone() } });
    p.submit(Job::Talk { job: talk::Job::Remove { account: "n1".into(), room: "abc".into(), what: Removal::Leave } });
    let refused = Outcome::Refused { code: 0 };
    assert_eq!(
        talk_said(&mut p),
        [
            talk::Event::SettingDone { account: "n1".into(), room: "abc".into(), setting, outcome: refused },
            talk::Event::RemovalDone { account: "n1".into(), room: "abc".into(), what: Removal::Leave, outcome: refused },
        ]
    );
}

/// The same of files, messages sent later, what is shared, a room's settings, open rooms and avatars:
/// each is told at once that nothing was asked, and its password goes no further.
#[test]
fn what_is_asked_of_no_worker_is_told_nothing_was_done() {
    use talk::{Event as E, Job as J, LaterError, NewLater, NewParcel, NotEntered, ParcelLeft, RoomRule, RuleError};
    let mut p = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    let (account, room) = ("n1".to_string(), "abc".to_string());
    let parcel = NewParcel { files: vec!["/a".into(), "/b".into()], caption: "The plan".into(), ..NewParcel::default() };
    for job in [
        J::Parcel { account: account.clone(), room: room.clone(), ask: 1, parcel },
        J::Laters { account: account.clone(), room: room.clone(), ask: 2 },
        J::MakeLater { account: account.clone(), room: room.clone(), ask: 3, later: NewLater::default() },
        J::ChangeLater { account: account.clone(), room: room.clone(), ask: 4, id: "7".into(), later: NewLater::default() },
        J::DropLater { account: account.clone(), room: room.clone(), ask: 5, id: "7".into() },
        J::Shared { account: account.clone(), room: room.clone(), ask: 6, kind: None, before: None },
        J::Rule { account: account.clone(), room: room.clone(), ask: 7, rule: RoomRule::Password(Some("s3same!".into())) },
        J::Listed { account: account.clone(), ask: 8, term: String::new() },
        J::Enter { account: account.clone(), ask: 9, token: "lunch123".into(), password: Some("s3same!".into()) },
        J::Note { account: account.clone(), ask: 10 },
        J::Avatar { account: account.clone(), room: room.clone(), version: "v1".into() },
    ] {
        p.submit(Job::Talk { job });
    }
    let said = talk_said(&mut p);
    let why = || "Conversations aren't running for this account".to_string();
    let left = |file| ParcelLeft { file, why: why() };
    let late = |ask| E::LaterDone { account: account.clone(), room: room.clone(), ask, error: Some(LaterError::Offline) };
    assert_eq!(
        said,
        [
            E::ParcelDone { account: account.clone(), ask: 1, left: vec![left(0), left(1)], caption_left: true },
            E::LatersRead { account: account.clone(), room: room.clone(), ask: 2, result: Err(LaterError::Offline) },
            late(3),
            late(4),
            late(5),
            E::SharedCame { account: account.clone(), room: room.clone(), ask: 6, kind: None, result: Err(why()) },
            E::RuleDone { account: account.clone(), room: room.clone(), ask: 7, result: Err(RuleError::Offline) },
            E::ListedFound { account: account.clone(), ask: 8, result: Err(why()) },
            E::Entered { account: account.clone(), ask: 9, result: Err(NotEntered::Offline) },
            E::Entered { account: account.clone(), ask: 10, result: Err(NotEntered::Offline) },
            E::Avatar { account: account.clone(), room: room.clone(), version: "v1".into(), look: None, bytes: vec![] },
        ]
    );
}

/// A voice message not known to have gone is remembered by the pool, not by the account's worker:
/// sent again once that one stopped and another started, what is on the server already serves,
/// rather than being put, or said, a second time.
#[test]
fn a_voice_message_is_remembered_by_the_next_worker() {
    use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, LOGIN, Message};
    use crate::nextcloud::Nextcloud;
    use quatrelle_model::pim::teams::Status;
    let dir = std::env::temp_dir().join(format!("quatrelle-pool-voice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("recording.wav");
    std::fs::write(&file, b"RIFF\x04\x00\x00\x00WAVE").unwrap();
    let room = ChatRoom { messages: vec![Message::said(1, "bob", "Hello")], ..ChatRoom::new("abc123", "Budget", 2) };
    let server =
        fake_nextcloud::serve(Data { chat: Chat { caps: true, no_subfolders: true, rooms: vec![room], ..Chat::default() }, ..Data::default() });
    {
        let mut d = server.data.lock().unwrap();
        d.dav.folders.insert("/Talk".into());
        d.dav.refuse_share = Some(403);
    }
    let mut p = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    let base = server.base.clone();
    p.nextcloud_jobs.client = Arc::new(move |_, _| Some(Nextcloud::on(&base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))));
    let wait_for = |p: &Pool, done: &dyn Fn(&talk::Event) -> bool| {
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            if let Some(Event::Talk { event }) = p.wait(Duration::from_millis(50))
                && done(&event)
            {
                return event;
            }
        }
        panic!("the event never came");
    };
    let mut said = Vec::new();
    for ask in 1..=2 {
        p.submit(Job::Talk {
            job: talk::Job::Start { account: "a1".into(), base: "https://cloud.example".into(), user: "ana".into(), threads: false },
        });
        wait_for(&p, &|e| matches!(e, talk::Event::Status { status: Status::UpToDate, .. }));
        let file = file.to_string_lossy().into_owned();
        p.submit(Job::Talk { job: talk::Job::Voice { account: "a1".into(), room: "abc123".into(), ask, file, place: talk::Place::default() } });
        let sent = wait_for(&p, &|e| matches!(e, talk::Event::VoiceSent { ask: a, .. } if *a == ask));
        let talk::Event::VoiceSent { error, .. } = sent else { panic!("{sent:?}") };
        said.push(error.is_none());
        p.submit(Job::Talk { job: talk::Job::Stop { account: "a1".into(), forget: false } });
    }
    assert_eq!(said, [false, true]);
    let of = |what: &str| server.routes().iter().filter(|r| r.contains(what)).count();
    assert_eq!((of("PUT /remote.php"), of("/shares")), (1, 2), "put once");
    let _ = std::fs::remove_dir_all(&dir);
}
