// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder named as it reads (`Réunions/Café`) is the folder kept as the server names it
//! (`R&AOk-unions/Caf&AOk-`, IMAP's modified UTF-7, which every account's paths are kept in): an
//! agent or a script reads names, not their encoding.

use super::*;

#[test]
fn a_folder_named_as_it_reads_is_found_by_commands_and_reads() {
    let mut s = sample_session("readable-names");
    let a = sample::SAMPLE_ACCOUNT;
    s.run("folder.create", &json!({"name": "Réunions"})).unwrap();
    s.run("folder.create", &json!({"name": "R&D"})).unwrap();
    s.run("folder.create", &json!({"name": "Café", "parent": "Réunions"})).unwrap();
    assert!(s.folder(a, "R&AOk-unions/Caf&AOk-").is_some(), "the parent named as it reads");

    // Moved, then opened, by the names as they read.
    s.run("folder.move", &json!({"folder": "Réunions/Café", "parent": "R&D"})).unwrap();
    assert!(s.folder(a, "R&-D/Caf&AOk-").is_some());
    s.run("folder.open", &json!({"account": a, "folder": "R&D/Café"})).unwrap();
    assert_eq!(s.view, View::Folder { account: a.into(), folder: "R&-D/Caf&AOk-".into() });

    // A name no folder has is still none.
    assert!(matches!(s.run("folder.move", &json!({"folder": "Réunions/Thé"})), Err(CmdError::Params(_))));

    // What agents read gives the name as it reads beside the path, and takes either.
    let accounts = s.agent_read("list_accounts", &json!({})).unwrap();
    let folders = accounts[0]["folders"].as_array().unwrap();
    let cafe = folders.iter().find(|f| f["path"] == "R&-D/Caf&AOk-").unwrap();
    assert_eq!(cafe["fullName"], "R&D/Café");
    s.agent_read("list_messages", &json!({"account": a, "folder": "R&D/Café"})).unwrap();
    // A rule written by an agent moves mail into a folder named as it reads.
    let rule =
        json!({"name": "Café", "conditions": [{"if": "subject", "value": "café"}], "actions": [{"do": "moveTo", "value": "R&D/Café"}], "account": a});
    s.run("rules.add", &json!({"rule": rule})).unwrap();
    let rules = s.run("rules.list", &json!({})).unwrap();
    let kept = rules.as_array().and_then(|r| r.iter().find(|r| r["name"] == "Café")).map(|r| r["actions"][0]["value"].clone());
    assert_eq!(kept, Some(json!("R&-D/Caf&AOk-")), "{rules}");
    done(s);
}
