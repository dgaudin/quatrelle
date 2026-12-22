// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a new conversation in Talk: whom it is with, its name, its first message.

use quatrelle_engine::model::pim::talk::{TalkSource, pick_of};

use super::*;
use crate::Action;
use crate::conversations::people_row::Found;
use crate::conversations::{NEW, NEW_TALK, NewTalk};

/// An entry of the directory shows what it is before its name, and is known by its kind and its
/// id: a group named as a colleague is another.
#[test]
fn a_group_is_never_taken_for_a_person_of_its_name() {
    let of = |source| Found::from(&pick_of(source, "studio", "Studio", "12 people").unwrap());
    let (person, group) = (of(TalkSource::User), of(TalkSource::Group));
    assert_eq!((person.tag, group.tag), (None, Some("Group")));
    assert_ne!(person.key, group.key);
    let tags: Vec<_> = [TalkSource::Team, TalkSource::Email, TalkSource::Federated].map(|s| of(s).tag).into_iter().flatten().collect();
    assert_eq!(tags, ["Team", "E-mail", "Other server"]);
}

/// A conversation the engine refused is said in the box of Talk's pane, in the window's words; the
/// box of Teams' is left as it was.
#[test]
fn a_refused_conversation_is_said_in_talks_own_box() {
    let (mut a, dir, jobs) = talk_app("talk-new-refused");
    let mut pane = NewTalk::default();
    (pane.account, pane.name) = ("sample".into(), "Roof quote".into());
    a.ui.conversations.new_talk = Some(pane);
    jobs.borrow_mut().clear();
    let people = json!([{"source": "user", "id": "nobody-gave-them"}]);
    a.act(Action::Run("talk.startWith", json!({"account": "sample", "people": people, "text": "Hello"})));
    let said = |key: &str| a.ui.conversations.drafts.get(key).and_then(|d| d.said());
    assert_eq!((said(NEW_TALK), said(NEW)), (Some("Talk didn't create the conversation"), None));
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::StartRoom { .. } })), "nothing asked");
    assert_eq!(a.ui.conversations.new_talk.as_ref().map(|n| n.name.as_str()), Some("Roof quote"), "what was typed stays");
    let _ = std::fs::remove_dir_all(dir);
}
