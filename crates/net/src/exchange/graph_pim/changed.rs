// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A change to an appointment on Exchange Online sends the fields changed here alone, as Outlook
//! does: how the server had it when it was changed here is kept with the change
//! ([`StoredEvent::was`]), and what was changed there meanwhile, and not here, stays. Every field
//! went, a guest added here putting back the place someone else had changed.

use super::*;

/// The times, sent together: never the start of one change with the end of another. A series
/// given another pattern has them too.
const TIMES: [&str; 3] = ["start", "end", "isAllDay"];
/// The reminder, sent together.
const REMINDER: [&str; 2] = ["isReminderOn", "reminderMinutesBeforeStart"];

/// Leave in `body`, a change to an appointment, the fields that differ from `was`, the same of
/// the appointment as the server had it.
pub(super) fn only(body: &mut Value, was: &Value) {
    let Some(fields) = body.as_object_mut() else { return };
    let mut same: Vec<String> = fields.iter().filter(|(k, v)| was.get(k.as_str()) == Some(*v)).map(|(k, _)| k.clone()).collect();
    let differs = |k: &str| fields.contains_key(k) && !same.iter().any(|x| x == k);
    let times = TIMES.iter().any(|k| differs(k)) || differs("recurrence");
    let reminder = REMINDER.iter().any(|k| differs(k));
    same.retain(|k| !(times && TIMES.contains(&k.as_str()) || reminder && REMINDER.contains(&k.as_str())));
    for k in &same {
        fields.remove(k);
    }
}

/// Send a change (`body`) to the event at `path`: the event as the server has it then. Nothing
/// left to change, it's only asked for: whether it's there, and its version.
pub(super) fn send(c: &Client, path: &str, body: &Value) -> Result<Value> {
    if body.as_object().is_some_and(|b| b.is_empty()) {
        return match c.get_item(&format!("{path}?$select=id,changeKey")) {
            Err(x) if crate::gone(&x) => Err(NetError::Gone(x.to_string())),
            r => r,
        };
    }
    let b = serde_json::to_vec(body).map_err(|x| NetError::Protocol(x.to_string()))?;
    c.patch_item(path, b)
}
