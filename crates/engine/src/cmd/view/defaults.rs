// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: what is done unless it's said otherwise (File › Options): the look of what's written.

use super::*;
use crate::WritingLook;
use quatrelle_mime::rich;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("options.writingLook", "Font for what you write", "File › Options › Mail", writing_look)
            .params(r##"{"for"?: "new" (new messages; default) | "reply" (replies and forwards), "size"?: number (points, as options.composeSize) | null, "font"?: string (a typeface's name) | null, "color"?: "#rrggbb" | null, "same"?: true (with "reply": as new messages again)} → {"new": {"size", "font", "color"}, "reply": the same, "same": bool} (what isn't named stays; null: Quatrelle's own; the signature and the original keep their look)"##),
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
