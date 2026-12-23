// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Command: files shared together in the open conversation, with the words that go with them
//! (`talk.sendFiles`). The engine only asks and remembers (`files/parcel.rs`); an agent is asked
//! about first.

use quatrelle_model::pim::talk::{NewParcel, PARCEL_MAX};

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.sendFiles", "Share files", MODULE, send_files)
            .params(r#"{"chat": string (the open conversation, the one the files are for: refused when another is open), "paths": [string] (1 to 10 local files' full paths, each once, at most 100 MB each; put on the user's Nextcloud and shared in that conversation, one message each), "text"?: string (the words that go with the last of them), "mentions"?: [[from, to, id]] (as talk.send's), "replyTo"?: string (as talk.send's), "silent"?: bool (nobody is notified, if the server has `media-caption`), "thread"?: string (as talk.send's), "again"?: [string] (those of `paths` given back before as not known to have gone: one that is in the conversation isn't shared twice)} → {"ask": number} (online only, asked once; what wasn't shared is said in the window alone)"#)
            .when(ready)
            .asks(),
    ]
}

/// The `paths` param: 1 to [`PARCEL_MAX`] texts.
fn paths(v: &Value) -> Result<Vec<String>, CmdError> {
    let bad = || CmdError::Params(format!("`paths` is a list of 1 to {PARCEL_MAX} files' full paths"));
    let given = v.get("paths").and_then(Value::as_array).filter(|l| (1..=PARCEL_MAX).contains(&l.len())).ok_or_else(bad)?;
    given.iter().map(|p| p.as_str().map(str::to_string)).collect::<Option<Vec<_>>>().ok_or_else(bad)
}

/// The `again` param: some of the `paths`; without it, none.
fn again(v: &Value) -> Result<Vec<String>, CmdError> {
    let given = match v.get("again") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(given) => given.as_array().filter(|l| l.len() <= PARCEL_MAX),
    };
    let texts = given.and_then(|l| l.iter().map(|p| p.as_str().map(str::to_string)).collect::<Option<Vec<_>>>());
    texts.ok_or_else(|| CmdError::Params("`again` is a list of some of the `paths`".into()))
}

fn send_files(s: &mut Session, v: &Value) -> CmdResult {
    let chat = id_param(v, "chat")?;
    s.talk_still_open(chat)?;
    let text = match v.get("text") {
        None | Some(Value::Null) => "",
        Some(Value::String(t)) => t,
        Some(_) => return Err(CmdError::Params("`text` must be a string".into())),
    };
    let caption = s.talk_written(text, v.get("mentions"))?;
    let parcel = NewParcel { files: paths(v)?, caption, place: place(s, chat, v, true)?, again: again(v)? };
    parcel.check().map_err(|why| CmdError::Params(why.into()))?;
    Ok(json!({"ask": s.talk_send_parcel(chat, parcel, v)?}))
}
