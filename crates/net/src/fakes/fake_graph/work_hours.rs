// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's work time: the mailbox's own `workingHours` (`mailboxSettings`), read
//! (`GET /me/mailboxSettings/workingHours`) and changed (`PATCH /me/mailboxSettings`) as Graph
//! does: what's given replaces what was, the rest kept; a time that isn't an `Edm.TimeOfDay`
//! (`24:00:00` isn't one) or an end before the start refused; days given back in lower case.

use quatrelle_model::pim::work_hours::clock_minute;

use super::*;

type Answer = (u16, Vec<u8>, &'static str);

fn refused(code: &str, message: &str) -> Answer {
    (400, json!({"error": {"code": code, "message": message}}).to_string().into_bytes(), "application/json")
}

impl Data {
    /// The mailbox's own `workingHours`: Graph's first ones (Monday to Friday, 08:00 to 17:00,
    /// UTC) while none was set.
    pub fn own_working_hours(&self) -> Value {
        if self.working_hours.is_null() {
            return json!({
                "daysOfWeek": ["monday", "tuesday", "wednesday", "thursday", "friday"],
                "startTime": "08:00:00.0000000",
                "endTime": "17:00:00.0000000",
                "timeZone": {"name": "UTC"}
            });
        }
        self.working_hours.clone()
    }

    /// `PATCH /me/mailboxSettings` with `workingHours`, as Graph takes it.
    pub(super) fn patch_working_hours(&mut self, input: &Value) -> Answer {
        let mut w = self.own_working_hours();
        let (Some(given), Some(kept)) = (input.get("workingHours").and_then(Value::as_object), w.as_object_mut()) else {
            return refused("ErrorInvalidRequest", "The request isn't valid.");
        };
        for (k, v) in given {
            kept.insert(k.clone(), v.clone());
        }
        // An `Edm.TimeOfDay` ends at 23:59:59.9999999: `24:00:00` isn't one.
        let time = |k: &str| kept.get(k).and_then(Value::as_str).and_then(|t| clock_minute(t, false).map(|m| (m, t.to_string())));
        let (Some(start), Some(end)) = (time("startTime"), time("endTime")) else {
            return refused("ErrorInvalidRequest", "Cannot convert the literal to the expected type 'Edm.TimeOfDay'.");
        };
        if start >= end {
            return refused("ErrorInvalidTimeSettings", "Start time should occur before end time.");
        }
        let days: Vec<Value> = kept
            .get("daysOfWeek")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|d| json!(d.to_ascii_lowercase()))
            .collect();
        kept.insert("daysOfWeek".into(), json!(days));
        self.working_hours = w;
        (200, json!({}).to_string().into_bytes(), "application/json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fake keeps the mailbox's work time as Graph does: its first ones till changed; what's
    /// given replaces what was; `24:00:00` and an end before the start refused.
    #[test]
    fn the_mailboxs_work_time_is_kept_as_graph_keeps_it() {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"));
        let server = serve(d);
        let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
        let first = c.get("/me/mailboxSettings/workingHours").unwrap();
        assert_eq!((first["startTime"].as_str(), first["timeZone"]["name"].as_str()), (Some("08:00:00.0000000"), Some("UTC")));
        let patch = |v: Value| c.send_raw("PATCH", "/me/mailboxSettings", "application/json", json!({ "workingHours": v }).to_string().into_bytes());
        assert!(patch(json!({"daysOfWeek": ["Monday", "SUNDAY"], "startTime": "07:00:00.0000000"})).is_ok());
        let now = c.get("/me/mailboxSettings/workingHours").unwrap();
        assert_eq!(now["daysOfWeek"], json!(["monday", "sunday"]));
        assert_eq!((now["startTime"].as_str(), now["endTime"].as_str()), (Some("07:00:00.0000000"), Some("17:00:00.0000000")), "the rest kept");
        assert_eq!(now["timeZone"], json!({"name": "UTC"}));
        for bad in [json!({"endTime": "24:00:00.0000000"}), json!({"endTime": "06:00:00"}), json!({"startTime": "x"})] {
            assert!(patch(bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(c.get("/me/mailboxSettings/workingHours").unwrap(), now, "left as it was");
        // The automatic replies are still theirs.
        assert!(c.get("/me/mailboxSettings/automaticRepliesSetting").is_ok());
    }
}
