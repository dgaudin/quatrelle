// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: files shared together in the open conversation, with their words
//! (`talk.sendFiles`): what the command takes, and what it says while it isn't written.

use quatrelle_model::pim::talk::NOT_YET;

use super::*;
use crate::CmdError;

#[test]
fn the_files_the_words_and_where_they_go_are_checked_before_anything_is_asked() {
    let mut s = with_files("talk-parcel-params", vec![]);
    let chat = row_id("sample", "r2");
    let good = json!({"chat": chat, "paths": ["/home/ana/plan.pdf", "/home/ana/roof.jpg"], "text": "The plan"});
    let with = |k: &str, v: serde_json::Value| {
        let mut p = good.clone();
        p[k] = v;
        p
    };
    for (what, bad) in [
        ("no file", with("paths", json!([]))),
        ("eleven files", with("paths", (0..11).map(|n| format!("/home/ana/{n}")).collect())),
        ("a file twice", with("paths", json!(["/home/ana/a", "/home/ana/a"]))),
        ("something else than a path", with("paths", json!(["/home/ana/a", 7]))),
        ("a path on two lines", with("paths", json!(["/home/ana/a\nb"]))),
        ("a text that isn't one", with("text", json!(3))),
        ("an answer to a message that isn't there", with("replyTo", json!("99"))),
        ("`silent` that says nothing", with("silent", json!("yes"))),
        ("a mention outside the text", with("mentions", json!([[0, 900, "bob"]]))),
    ] {
        let said = s.run("talk.sendFiles", &bad);
        assert!(matches!(said, Err(CmdError::Params(_))), "{what}: {said:?}");
    }
    let elsewhere = with("chat", json!(row_id("sample", "r1")));
    assert!(matches!(s.run("talk.sendFiles", &elsewhere), Err(CmdError::Disabled(_))), "another conversation is open");
    // The server says nothing of `media-caption`: they would be notified all the same.
    assert!(matches!(s.run("talk.sendFiles", &with("silent", json!(true))), Err(CmdError::Disabled(_))));
    assert_eq!(s.run("talk.sendFiles", &good), Err(CmdError::Disabled(NOT_YET.into())));
    assert!(!s.talk_can_send_files(&chat) && s.talk_parcel(&chat).is_none() && s.take_talk_parcel_left().is_none());
    assert_eq!((s.talk_parcels_sending(), talk_jobs(&mut s)), (0, vec![]));
    done(s);
}
