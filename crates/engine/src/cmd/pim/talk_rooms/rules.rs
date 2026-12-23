// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Command: a setting of a conversation its moderators change (`talk.configure`), one at a time, so
//! that what an agent's user is asked is one thing ([`rule_given`], which the question reads too).
//! What the conversation has and lets be changed is the engine's to say (`Session::talk_rules`).

use quatrelle_model::pim::talk::{EXPIRE_MAX, MentionAll, OpenTo, ROOM_PASSWORD, RoomRule};

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.configure", "Conversation settings", MODULE, configure)
            .params(r#"{"chat": string (a listed conversation the user moderates), "guests"?: bool (anyone with the link can join, with no account), "password"?: string | null (asked of who comes by the link; null: none; alone, or with `guests`), "readOnly"?: bool (nobody writes or calls), "lobby"?: bool (a waiting room: only moderators come in), "until"?: number (with `lobby`: when it ends, seconds since 1970), "expiration"?: number (seconds after which a message goes, at most a year; 0: never), "mentionAll"?: "all" | "moderators" (who writes @all), "openTo"?: "participants" | "users" | "everyone" (who finds and joins it: nobody else, the server's users, its guest accounts too)} → {"ask": number}; one setting at a time, asked now or never (refused offline, done once the server agrees); the name and the description are talk.rename's and talk.describe's"#)
            .when(ready)
            .asks(),
    ]
}

/// The settings, each by the param that says it; a password comes alone or with `guests`.
const SETTINGS: [&str; 6] = ["guests", "readOnly", "lobby", "expiration", "mentionAll", "openTo"];

/// The one setting the params change, and to what.
pub(crate) fn rule_given(v: &Value) -> Result<RoomRule, CmdError> {
    let given: Vec<&str> = SETTINGS.into_iter().filter(|k| v.get(k).is_some_and(|x| !x.is_null())).collect();
    let password = v.get("password");
    let secret = match password {
        None | Some(Value::Null) => None,
        Some(Value::String(t)) if (1..=ROOM_PASSWORD).contains(&t.chars().count()) => p::secret(v, "password"),
        Some(_) => return Err(CmdError::Params(format!("`password` is 1 to {ROOM_PASSWORD} characters, or null for none"))),
    };
    let one = match (given.as_slice(), password) {
        ([], Some(_)) => return Ok(RoomRule::Password(secret)),
        ([one], None) => *one,
        (["guests"], Some(_)) => "guests",
        _ => return Err(CmdError::Params("one setting at a time, and its value, is required".into())),
    };
    if v.get("until").is_some_and(|u| !u.is_null()) && one != "lobby" {
        return Err(CmdError::Params("`until` goes with `lobby`".into()));
    }
    let bad = |takes: &str| CmdError::Params(format!("`{one}` is {takes}"));
    Ok(match one {
        "guests" => match on(v, "guests")? {
            false if secret.is_some() => return Err(CmdError::Params("a password goes with `guests` true".into())),
            on => RoomRule::Guests { on, password: secret },
        },
        "readOnly" => RoomRule::ReadOnly(on(v, "readOnly")?),
        "lobby" => {
            let until = match v.get("until") {
                None | Some(Value::Null) => 0,
                Some(_) => p::i64(v, "until").filter(|at| *at >= 0).ok_or_else(|| CmdError::Params("`until` is seconds since 1970".into()))?,
            };
            match on(v, "lobby")? {
                false if until != 0 => return Err(CmdError::Params("`until` goes with `lobby` true".into())),
                on => RoomRule::Lobby { on, until },
            }
        }
        "expiration" => {
            let secs = p::u64(v, "expiration").and_then(|n| u32::try_from(n).ok()).filter(|n| *n <= EXPIRE_MAX);
            RoomRule::Expire(secs.ok_or_else(|| bad("seconds, at most a year, or 0"))?)
        }
        "mentionAll" => RoomRule::MentionAll(p::str(v, "mentionAll").and_then(MentionAll::of_code).ok_or_else(|| bad("all or moderators"))?),
        _ => RoomRule::OpenTo(p::str(v, "openTo").and_then(OpenTo::of_code).ok_or_else(|| bad("participants, users or everyone"))?),
    })
}

fn configure(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, rule) = (chat_of(v)?, rule_given(v)?);
    Ok(json!({"ask": s.talk_set_rule(chat, rule)?}))
}
