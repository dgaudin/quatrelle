// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: what is done unless it's said otherwise (File › Options): how messages are written and
//! answered, the reminders of new events, how Quatrelle opens and quits, a second time zone.

use super::*;
use crate::{Original, StartAt, View, WritingLook};
use quatrelle_mime::rich;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("options.writingLook", "Font for new messages", "File › Options › Mail", writing_look)
            .params(r##"{"for"?: "new" (new messages; default) | "reply" (replies and forwards), "size"?: number (points, as options.composeSize) | null, "font"?: string (a typeface's name) | null, "color"?: "#rrggbb" | null, "same"?: true (with "reply": as new messages again)} → {"new": {"size", "font", "color"}, "reply": the same, "same": bool} (what isn't named stays; null: Quatrelle's own; the signature and the original keep their look)"##),
        CommandSpec::new("options.original", "The original message in a reply", "File › Options › Mail", original).params(
            r#"{"reply"?: "include" | "indent" (further in) | "prefix" (a line down its side, or `sign` before each line in plain text) | "attach" (whole, as a file) | "leave" (left out), "forward"?: the same but "leave", "sign"?: string (1 to 8 characters, without spaces) | null (`>`)} → {"reply", "forward", "sign"} (what isn't named stays)"#,
        ),
        CommandSpec::new("calendar.defaultReminder", "Reminder for new appointments", "File › Options › Calendar", default_reminder).params(
            r#"{"minutes"?: number (before a new appointment starts, up to four weeks) | null (none), "allDay"?: the same for a new event that lasts all day} → {"minutes", "allDay"} (new events made in the window; event.create says its own)"#,
        ),
        CommandSpec::new("calendar.secondZone", "Show a second time zone", "File › Options › Calendar", second_zone).params(
            r#"{"on"?: bool, "zone"?: string (a zone of the IANA database, `Asia/Tokyo`; Windows' name for one; or an offset, `+0530`), "label"?: string (its name over the hours, 30 characters at most) | null (its place's)} → {"on", "zone", "label"} (its hours beside those here in the Day and Week views; what isn't named stays)"#,
        ),
        CommandSpec::new("options.startFolder", "Folder shown when Quatrelle opens", "File › Options › General", start_folder).params(
            r#"{"at": "inbox" (the first account's) | "last" (the folder last shown) | "folder", "account"?: string, "folder"?: string (with "folder": its account's id and path)} → as given (one gone by then: the Inbox)"#,
        ),
        // What it leads to deletes mail for good, though never without the user's yes: asked.
        CommandSpec::new("options.emptyDeletedOnQuit", "Empty Deleted Items when Quatrelle quits", "File › Options › General", |s, v| {
            s.prefs.defaults.empty_deleted = p::bool(v, "on").unwrap_or(!s.prefs.defaults.empty_deleted);
            Ok(json!({"on": s.prefs.defaults.empty_deleted}))
        })
        .params(r#"{"on"?: bool (as Quatrelle quits, it asks each time whether to delete for good what each account's Deleted Items holds; default: the other way; kept)}"#)
        .asks(),
    ]
}

/// A colour as `#rrggbb`.
fn color_text(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// `#rrggbb` read.
fn color_of(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = n.to_be_bytes();
    Some([r, g, b])
}

/// The look `v` asks for, from `now`: what it names changes, the rest stays.
fn asked_look(now: WritingLook, v: &Value) -> Result<WritingLook, CmdError> {
    let mut look = now;
    if let Some(z) = v.get("size") {
        look.size = match z {
            Value::Null => None,
            z => {
                let z = rich::font_size(z.as_u64().and_then(|z| u8::try_from(z).ok()));
                let z = z.ok_or_else(|| CmdError::Params(format!("`size` is one of {:?} or null", rich::SIZES)))?;
                (z != rich::DEFAULT_SIZE).then_some(z)
            }
        };
    }
    if let Some(f) = v.get("font") {
        look.font = match f {
            Value::Null => None,
            f => Some(
                f.as_str()
                    .and_then(crate::font_name)
                    .ok_or_else(|| CmdError::Params(format!("`font` is a typeface's name ({} characters at most) or null", crate::FONT_NAME_MAX)))?,
            ),
        };
    }
    if let Some(c) = v.get("color") {
        look.color = match c {
            Value::Null => None,
            c => Some(c.as_str().and_then(color_of).ok_or_else(|| CmdError::Params("`color` is `#rrggbb` or null".into()))?),
        };
    }
    Ok(look)
}

fn writing_look(s: &mut Session, v: &Value) -> CmdResult {
    let reply = match p::str(v, "for") {
        None | Some("new") => false,
        Some("reply") => true,
        Some(_) => return Err(CmdError::Params("`for` is \"new\" or \"reply\"".into())),
    };
    let look = asked_look(s.prefs.writing_look(reply), v)?;
    let named = ["size", "font", "color"].iter().any(|k| v.get(*k).is_some());
    if reply && p::bool(v, "same").unwrap_or(false) {
        s.prefs.defaults.reply = None;
    } else if reply && (named || v.get("same").is_some()) {
        s.prefs.defaults.reply = Some(look);
    } else if named {
        s.prefs.compose_size = look.size;
        s.prefs.defaults.font = look.font;
        s.prefs.defaults.color = look.color;
    }
    let shown = |l: WritingLook| json!({"size": l.size, "font": l.font, "color": l.color.map(color_text)});
    Ok(json!({
        "new": shown(s.prefs.writing_look(false)),
        "reply": shown(s.prefs.writing_look(true)),
        "same": s.prefs.defaults.reply.is_none(),
    }))
}

fn original(s: &mut Session, v: &Value) -> CmdResult {
    let asked = |name: &str, forward: bool| -> Result<Option<Original>, CmdError> {
        let Some(code) = v.get(name) else { return Ok(None) };
        let offered = if forward { &Original::FORWARDED[..] } else { &Original::ALL[..] };
        let known = code.as_str().and_then(|c| Original::from_code(c, forward));
        let codes = || offered.iter().map(|o| o.code()).collect::<Vec<_>>().join(", ");
        known.map(Some).ok_or_else(|| CmdError::Params(format!("`{name}` is one of {}", codes())))
    };
    let (reply, forward) = (asked("reply", false)?, asked("forward", true)?);
    let sign = match v.get("sign") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(x) => {
            let sign = x.as_str().and_then(quatrelle_mime::quote_sign);
            let sign = sign.ok_or_else(|| CmdError::Params("`sign` is 1 to 8 characters without spaces, or null".into()))?;
            Some((sign != quatrelle_mime::QUOTE_SIGN).then(|| sign.to_string()))
        }
    };
    let d = &mut s.prefs.defaults;
    d.reply_original = reply.unwrap_or(d.reply_original);
    d.forward_original = forward.unwrap_or(d.forward_original);
    if let Some(sign) = sign {
        d.quote_sign = sign;
    }
    Ok(json!({"reply": d.reply_original.code(), "forward": d.forward_original.code(), "sign": d.sign()}))
}

fn default_reminder(s: &mut Session, v: &Value) -> CmdResult {
    let asked = |name: &str, now: Option<i64>| match v.get(name) {
        None => Ok(now),
        Some(Value::Null) => Ok(None),
        Some(m) => match m.as_i64().filter(|m| (0..=quatrelle_model::ical::REMINDER_MAX_MINUTES).contains(m)) {
            Some(m) => Ok(Some(m)),
            None => Err(CmdError::Params(format!("`{name}` is minutes before the start (0 to four weeks) or null"))),
        },
    };
    let d = &s.prefs.defaults;
    let (minutes, all_day) = (asked("minutes", d.reminder)?, asked("allDay", d.all_day_reminder)?);
    s.prefs.defaults.reminder = minutes;
    s.prefs.defaults.all_day_reminder = all_day;
    Ok(json!({"minutes": minutes, "allDay": all_day}))
}

fn start_folder(s: &mut Session, v: &Value) -> CmdResult {
    let start = match p::req_str(v, "at")? {
        "inbox" => StartAt::Inbox,
        "last" => StartAt::Last,
        "folder" => {
            let (account, folder) = (p::req_str(v, "account")?.to_string(), p::req_str(v, "folder")?.to_string());
            if s.folder(&account, &folder).is_none_or(|f| !f.selectable) {
                return Err(CmdError::Params(format!("no folder `{folder}` in account `{account}`")));
            }
            StartAt::Folder { account, folder }
        }
        _ => return Err(CmdError::Params("`at` is \"inbox\", \"last\" or \"folder\"".into())),
    };
    let d = &mut s.prefs.defaults;
    d.last_view = (start == StartAt::Last && s.view != View::Empty).then(|| s.view.clone());
    d.start = start;
    Ok(json!(d.start))
}

fn second_zone(s: &mut Session, v: &Value) -> CmdResult {
    let mut z = s.prefs.defaults.second_zone.clone();
    if let Some(id) = v.get("zone") {
        let zone = id.as_str().and_then(quatrelle_model::zone::Zone::named);
        z.zone = zone.ok_or_else(|| CmdError::Params("`zone` is a time zone, as `Asia/Tokyo`".into()))?.id();
        // Naming one shows it, unless said otherwise.
        z.on = true;
    }
    match v.get("label") {
        None => {}
        Some(Value::Null) => z.label.clear(),
        Some(l) => z.label = crate::zone_label(l.as_str().ok_or_else(|| CmdError::Params("`label` is a name, or null".into()))?),
    }
    z.on = p::bool(v, "on").unwrap_or(z.on);
    if z.on && z.zone.is_empty() {
        return Err(CmdError::Params("`zone` is required: none was chosen yet".into()));
    }
    s.prefs.defaults.second_zone = z.clone();
    Ok(json!({"on": z.on, "zone": z.zone, "label": z.name()}))
}
