// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Command: the picture of a conversation (`talk.avatar`), asked for the rows on screen as a shared
//! image's preview is (`talk.preview`): from the user's own server, without a click.

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.avatar", "Show a conversation's picture", MODULE, avatar)
            .params(r#"{"chat": string (a listed conversation that has a picture of its own)} → {"asked": bool}; the picture comes without a click, only from the user's own server, for the list to show, if the server has `avatar`"#)
            .when(ready),
    ]
}

fn avatar(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_ask_avatar(chat_of(v)?)?}))
}
