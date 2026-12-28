// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a signed or encrypted message kept back for its Send to be undone. What would
//! stop it is said as it's sent, its key is asked for only as it goes, its protection comes back as chosen.

use super::*;

#[test]
fn the_key_is_asked_for_only_as_it_goes() {
    let mut s = with_certificate("smime-held");
    s.set_trust_roots(vec![ca()]);
    s.interactive = true;
    s.run("options.undoSend", &json!({"seconds": 5})).unwrap();
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "ana@posteo.example", "subject": "Plan"})).unwrap();
    s.run("compose.security", &json!({"encrypt": true})).unwrap();
    // Nobody's certificate yet: refused at once, not in five seconds.
    let err = s.run("compose.send", &json!({"undoable": true})).unwrap_err().to_string();
    assert!(err.contains("ana@posteo.example") && s.held_sends().is_empty(), "{err}");
    open_raw(&mut s, 9331, &testdata("signed-clear.eml"));
    s.activate_compose(s.composes.first().map(|c| c.id).unwrap_or_default());
    let protect = |s: &mut Session| s.take_jobs().iter().filter(|j| matches!(j, Job::Protect { .. })).count();
    let before = s.compose.clone().map(|c| (c.sign, c.encrypt, c.encrypt_auto)).unwrap();
    s.run("compose.send", &json!({"undoable": true})).unwrap();
    assert_eq!(protect(&mut s), 0);
    s.run("compose.undoSend", &json!({})).unwrap();
    let back = s.compose.clone().unwrap();
    assert_eq!((back.sign, back.encrypt, back.encrypt_auto), before);
    s.run("compose.send", &json!({"undoable": true})).unwrap();
    s.set_clock(s.clock.now + 5, 0);
    s.tick();
    assert_eq!(protect(&mut s), 1);
    // The key refused: it opens again with why.
    s.apply(Event::Protected { account: "sample".into(), id: back.id, raw: None, error: Some("the key is gone".into()) });
    let c = s.all_composes().find(|c| c.id == back.id).unwrap();
    assert!(!c.sending && c.encrypt && c.error.as_deref().is_some_and(|e| e.contains("the key is gone")));
    done(s);
}
