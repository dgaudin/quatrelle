// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's jobs that no worker will make (none started, or one ended on its own while its
//! account's rooms stay listed): each that waits for an answer gets one.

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
