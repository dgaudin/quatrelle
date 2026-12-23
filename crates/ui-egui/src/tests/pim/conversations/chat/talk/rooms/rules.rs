// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the window of a conversation's settings.

use quatrelle_engine::model::pim::talk::{ENTER_SAID, LATER_SAID, PARCEL_SAID, RULE_PASSWORD_REFUSED, RULE_SAID, RuleError};

use super::*;
use crate::i18n::Lang;
use crate::panes::talk::{file_why_text, rule_text, rules, why_text};

#[test]
fn nothing_is_offered_before_it_can_be_changed() {
    let (mut a, dir, _) = capable("talk-rules-offered");
    assert!(!menu(&a).contains(&ChatActionId::Settings) && menu(&a).contains(&ChatActionId::Rename));
    assert!(rules::open(&a.session, &r1()).is_none());
    // A change refused is said in the window.
    a.ui.dialog = Some(Dialog::TalkRules(Box::new(rules::RulesForm { chat: r1(), name: "Agenda".into(), error: None })));
    a.act(Action::Run("talk.configure", json!({"chat": r1(), "readOnly": true})));
    let ctx = egui::Context::default();
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "Settings of “Agenda”").is_some() && rect_of(&seen, "Close").is_some(), "{seen:?}");
    assert!(matches!(&a.ui.dialog, Some(Dialog::TalkRules(f)) if f.error.is_some()));
    // Esc closes it.
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn how_long_messages_last_is_said_in_words() {
    for (secs, said) in [
        (0, "Never"),
        (3_600, "1 hour"),
        (28_800, "8 hours"),
        (86_400, "1 day"),
        (604_800, "1 week"),
        (2_419_200, "4 weeks"),
        (259_200, "3 days"),
        (7_200, "2 hours"),
        (90, "2 minutes"),
    ] {
        assert_eq!(rules::lasting(secs), said, "{secs}");
    }
}

/// Every sentence the model has for what Talk refuses is said as it is, in the language shown, and
/// the only words of a server's are those about a password, between quotes.
#[test]
fn every_refusal_is_said_in_the_language_shown() {
    let french = Lang::from_code("fr").unwrap();
    crate::i18n::set_current(french);
    for why in PARCEL_SAID.into_iter().chain(LATER_SAID).chain(RULE_SAID).chain(ENTER_SAID).filter(|w| *w != RULE_PASSWORD_REFUSED) {
        assert_ne!(why_text(why), why, "{why}");
        assert_ne!(why_text(why), why_text("anything else"), "{why}");
    }
    for why in PARCEL_SAID {
        assert_eq!(file_why_text(why), why_text(why), "{why}");
    }
    let refused = |words: &str| rule_text(&RuleError::PasswordRefused { words: words.into() });
    assert_eq!(refused("Trop court"), "Le serveur a refusé ce mot de passe\u{a0}: «\u{a0}Trop court\u{a0}»");
    assert_eq!(refused(""), rule_text(&RuleError::Refused { status: 400 }), "without a word of the server's");
    assert_ne!(why_text(RULE_PASSWORD_REFUSED), crate::i18n::t(RULE_PASSWORD_REFUSED), "never with its place left empty");
    crate::i18n::set_current(Lang::EN);
}
