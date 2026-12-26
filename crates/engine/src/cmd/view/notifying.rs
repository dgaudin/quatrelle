// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: File › Options › Notifications: what each source shows on the desktop, and Do not
//! disturb (a silence asked for, the quiet hours, what goes through them). The mail's and Teams'
//! older commands (`view.notifications`, `view.notifySound`, `teams.settings`) change the same
//! settings. And `mail.fromNotification`, a new mail notification's buttons.

use quatrelle_model::pim::teams::NotifyOf;

use super::*;
use crate::{ChatNotify, ChatService, MailButton, MailOf, SilenceFor, Told, parse_time_of_day, time_of_day_text};

const PAGE: &str = "File › Options › Notifications";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("notify.source", "Notifications", PAGE, source).params(
            r#"{"source": "mail"|"reminders"|"talk"|"teams"|"webex", "show"?: bool (a desktop notification), "of"?: "all"|"direct"|"none" (Talk, Teams and Webex: every message; conversations of two and mentions; none but in the conversations given a level of their own), "sound"?: bool, "text"?: bool (what was written or what it's about; false: only who, or that there is one), "ring"?: bool (Talk: calls ring with a sound)} → the source's settings"#,
        ),
        CommandSpec::new("notify.mail", "Which new mail is told", PAGE, mail).params(
            r#"{"of"?: "all"|"inbox" (what a rule files elsewhere isn't told)|"focused"|"people" (your contacts and favorites)|"none", "account"?: string (`of` is for that account alone; "default": as the others), "buttons"?: ["read"|"delete"|"flag"] (what its notification can be answered with)} → {"of", "accounts": {id: of}, "buttons"}"#,
        ),
        // What was pressed on a notification: that message, whatever the window shows since.
        CommandSpec::new("mail.fromNotification", "Act on the message of a notification", "A notification", from_notification)
            .params(r#"{"key": "account:validity:uid:folder", "messageId": string, "date": Unix seconds (which message it was: another under that key is left alone), "action": "read"|"delete" (to Deleted Items, never for good)|"flag" (set, not switched)} → {"changed": bool}. Nothing is done when the message isn't there any more"#)
            // The user's to press: never an agent's (`agents.rs`).
            .asks(),
        CommandSpec::new("notify.silence", "Silence everything", PAGE, silence).params(
            r#"{"for": "30m"|"1h"|"tomorrow" (8:00)|"untilEnded"|"end" (end the silence that holds, the quiet hours running with it)} → {"silent": bool, "until": Unix seconds | null (until ended)}"#,
        ),
        CommandSpec::new("notify.quietHours", "Quiet hours", PAGE, hours).params(
            r#"{"on"?: bool, "from"?: "HH:MM", "to"?: "HH:MM" (at or before `from`: the next day's), "days"?: [0..6] (the days they begin on, 0 Monday … 6 Sunday)} → the quiet hours"#,
        ),
        CommandSpec::new("notify.through", "Let through Do not disturb", PAGE, through)
            .params(r#"{"reminders"?: bool, "calls"?: bool} (told even while a silence holds) → {"reminders", "calls"}"#),
    ]
}

/// A param that is a bool when it's there: anything else is refused, not taken as absent.
fn switch(v: &Value, k: &str) -> Result<Option<bool>, CmdError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(CmdError::Params(format!("`{k}` is true or false"))),
    }
}

fn source(s: &mut Session, v: &Value) -> CmdResult {
    // Everything read before anything changes: a refused one changes nothing.
    let (show, sound, text, ring) = (switch(v, "show")?, switch(v, "sound")?, switch(v, "text")?, switch(v, "ring")?);
    let of = match v.get("of") {
        None | Some(Value::Null) => None,
        Some(o) => Some(o.as_str().and_then(NotifyOf::from_code).ok_or_else(|| CmdError::Params("`of` is \"all\", \"direct\" or \"none\"".into()))?),
    };
    let name = p::req_str(v, "source")?;
    let service = match name {
        "talk" => Some(ChatService::Talk),
        "teams" => Some(ChatService::Teams),
        "webex" => Some(ChatService::Webex),
        "mail" | "reminders" => None,
        _ => return Err(CmdError::Params("`source` is \"mail\", \"reminders\", \"talk\", \"teams\" or \"webex\"".into())),
    };
    if of.is_some() && service.is_none() {
        return Err(CmdError::Params("`of` is for \"talk\", \"teams\" and \"webex\"".into()));
    }
    if ring.is_some() && service != Some(ChatService::Talk) {
        return Err(CmdError::Params("`ring` is for \"talk\"".into()));
    }
    if let Some(service) = service {
        let now = s.prefs.chat_notify(service);
        let new = ChatNotify {
            show: show.unwrap_or(now.show),
            of: of.unwrap_or(now.of),
            sound: sound.unwrap_or(now.sound),
            text: text.unwrap_or(now.text),
        };
        if new != now {
            s.prefs.set_chat_notify(service, new);
        }
        if let Some(on) = ring {
            s.prefs.set_talk_rings(on);
        }
        let mut said = json!({"source": name, "show": new.show, "of": new.of.code(), "sound": new.sound, "text": new.text});
        if service == ChatService::Talk {
            said["ring"] = json!(s.prefs.talk_rings());
        }
        return Ok(said);
    }
    let prefs = &mut s.prefs;
    // The calls' ring, decided by the mail's sound until it has its own, keeps what it had.
    if name == "mail" && sound.is_some_and(|x| x != prefs.notify_sound) {
        prefs.set_talk_rings(prefs.talk_rings());
    }
    let n = &mut prefs.notifying;
    let (a, b, c) = if name == "mail" {
        (&mut prefs.notify, &mut prefs.notify_sound, &mut n.mail_text)
    } else {
        (&mut n.reminders, &mut n.reminders_sound, &mut n.reminders_text)
    };
    (*a, *b, *c) = (show.unwrap_or(*a), sound.unwrap_or(*b), text.unwrap_or(*c));
    Ok(json!({"source": name, "show": *a, "sound": *b, "text": *c}))
}

fn mail(s: &mut Session, v: &Value) -> CmdResult {
    // Everything read before anything changes, as `source`.
    let account = match v.get("account") {
        None | Some(Value::Null) => None,
        Some(a) => Some(
            a.as_str()
                .filter(|a| s.account(a).is_some())
                .map(str::to_string)
                .ok_or_else(|| CmdError::Params("`account` is not an account here".into()))?,
        ),
    };
    let bad_of = || CmdError::Params("`of` is \"all\", \"inbox\", \"focused\", \"people\" or \"none\" (for an account, or \"default\")".into());
    let of = match v.get("of") {
        None | Some(Value::Null) => None,
        Some(o) => match o.as_str().ok_or_else(bad_of)? {
            "default" if account.is_some() => Some(None),
            code => Some(Some(MailOf::from_code(code).ok_or_else(bad_of)?)),
        },
    };
    if account.is_some() && of.is_none() {
        return Err(bad_of());
    }
    let buttons = match v.get("buttons") {
        None | Some(Value::Null) => None,
        Some(b) => {
            let bad = || CmdError::Params("`buttons` lists \"read\", \"delete\" and \"flag\"".into());
            let list = b.as_array().filter(|l| l.len() <= MailButton::ALL.len()).ok_or_else(bad)?;
            let known = list.iter().map(|x| x.as_str().and_then(MailButton::from_code).ok_or_else(bad));
            Some(known.collect::<Result<std::collections::BTreeSet<MailButton>, CmdError>>()?)
        }
    };
    let n = &mut s.prefs.notifying;
    match (account, of) {
        (Some(id), Some(of)) => {
            if !n.set_mail_of(&id, of) {
                return Err(CmdError::Failed("too many accounts have a choice of their own".into()));
            }
        }
        (None, Some(Some(of))) => n.mail_of = of,
        _ => {}
    }
    if let Some(buttons) = buttons {
        n.mail_buttons = buttons;
    }
    let accounts: serde_json::Map<String, Value> = n.mail_accounts.iter().map(|(id, of)| (id.clone(), json!(of.code()))).collect();
    let buttons: Vec<&str> = n.mail_buttons.iter().map(|b| b.code()).collect();
    Ok(json!({"of": n.mail_of.code(), "accounts": accounts, "buttons": buttons}))
}

fn from_notification(s: &mut Session, v: &Value) -> CmdResult {
    let told = told(v)?.ok_or_else(|| CmdError::Params("`messageId` and `date` say which message it was".into()))?;
    let what = p::req_str(v, "action")?;
    let what = MailButton::from_code(what).ok_or_else(|| CmdError::Params("`action` is \"read\", \"delete\" or \"flag\"".into()))?;
    s.act_on_told(&told, what)
}

/// The message told of that `v` names (`key`), with which it was where both are said.
pub(in crate::cmd) fn told(v: &Value) -> Result<Option<Told>, CmdError> {
    let key = parse_key(v).ok_or_else(|| CmdError::Params("`key` is required (account:validity:uid:folder)".into()))?;
    let (id, date) = (v.get("messageId").and_then(Value::as_str), v.get("date").and_then(Value::as_i64));
    Ok(id.zip(date).map(|(id, date)| Told { key, message_id: id.to_string(), date }))
}

fn silence(s: &mut Session, v: &Value) -> CmdResult {
    let quiet = &mut s.prefs.notifying.quiet;
    match p::req_str(v, "for")? {
        "end" => quiet.end(&s.clock),
        x => {
            let how_long = SilenceFor::from_code(x)
                .ok_or_else(|| CmdError::Params("`for` is \"30m\", \"1h\", \"tomorrow\", \"untilEnded\" or \"end\"".into()))?;
            quiet.begin(how_long, &s.clock);
        }
    }
    let now = s.silence();
    Ok(json!({"silent": now.is_some(), "until": now.and_then(|n| n.until)}))
}

fn hours(s: &mut Session, v: &Value) -> CmdResult {
    let time = |k: &str| match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(t) => t.as_str().and_then(parse_time_of_day).map(Some).ok_or_else(|| CmdError::Params(format!("`{k}` is a time of day, \"HH:MM\""))),
    };
    let (on, from, to) = (switch(v, "on")?, time("from")?, time("to")?);
    let days = match v.get("days") {
        None | Some(Value::Null) => None,
        Some(d) => {
            let bad = || CmdError::Params("`days` lists weekdays, 0 (Monday) to 6 (Sunday)".into());
            let list = d.as_array().filter(|l| l.len() <= 7).ok_or_else(bad)?;
            let days = list.iter().map(|x| x.as_u64().and_then(|x| u32::try_from(x).ok()).filter(|x| *x < 7).ok_or_else(bad));
            Some(days.collect::<Result<std::collections::BTreeSet<u32>, CmdError>>()?)
        }
    };
    let q = &mut s.prefs.notifying.quiet;
    let was = q.times();
    q.set_times(from.unwrap_or(was.0), to.unwrap_or(was.1));
    q.hours = on.unwrap_or(q.hours);
    if let Some(days) = days {
        q.days = days;
    }
    q.hours_changed();
    let (from, to) = q.times();
    Ok(json!({"on": q.hours, "from": time_of_day_text(from), "to": time_of_day_text(to), "days": q.days}))
}

fn through(s: &mut Session, v: &Value) -> CmdResult {
    let (reminders, calls) = (switch(v, "reminders")?, switch(v, "calls")?);
    let q = &mut s.prefs.notifying.quiet;
    q.reminders = reminders.map_or(q.reminders, |on| !on);
    q.calls = calls.map_or(q.calls, |on| !on);
    Ok(json!({"reminders": !q.reminders, "calls": !q.calls}))
}
