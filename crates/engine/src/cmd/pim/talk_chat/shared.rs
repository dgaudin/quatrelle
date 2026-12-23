// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Command: what was shared in the open conversation, by kind (`talk.shared`). It changes nothing,
//! and is shown in the window; the files are then opened and saved as those of a message shown
//! (`talk.download`).

use quatrelle_model::pim::talk::SharedKind;

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.shared", "Files and links", MODULE, shared)
            .params(r#"{"chat": string (the open conversation), "kind"?: "media" | "file" | "link" | "voice" | "audio" | "recording" | "location" | "deckcard" | "poll" | "other" (that kind alone; without it, the newest of each), "more"?: bool (with `kind`: those before what is there)} → {"asked": bool}; what was shared in it is shown in the window (no command gives it back), if the server has `rich-object-list-media`"#)
            .when(ready),
    ]
}

fn shared(s: &mut Session, v: &Value) -> CmdResult {
    let kind = match v.get("kind") {
        None | Some(Value::Null) => None,
        Some(k) => Some(k.as_str().and_then(SharedKind::of_code).ok_or_else(|| {
            let kinds: Vec<&str> = SharedKind::ALL.into_iter().map(SharedKind::code).collect();
            CmdError::Params(format!("`kind` is one of {}", kinds.join(", ")))
        })?),
    };
    let more = switch(v, "more")?;
    if more && kind.is_none() {
        return Err(CmdError::Params("`more` goes with a `kind`".into()));
    }
    Ok(json!({"asked": s.talk_ask_shared(id_param(v, "chat")?, kind, more)?}))
}
