// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's repeating events: a series' occurrences (its instances) in the window
//! asked for, one deleted from its series, and the occurrences a series has lost, named when its
//! master is asked for by its id.

use super::*;

type Answer = (u16, Vec<u8>, &'static str);

impl Data {
    /// A series' request, if `method` and `parts` are one: its instances, an occurrence deleted,
    /// or its master asked for by its id.
    pub(super) fn series_route(&mut self, method: &str, parts: &[&str], query: &str) -> Option<Answer> {
        let ok = |v: Value| (200, v.to_string().into_bytes(), "application/json");
        let not_found =
            || (404, json!({"error": {"code": "ErrorItemNotFound", "message": "Not found."}}).to_string().into_bytes(), "application/json");
        let own = |e: &Value, id: &str| e["id"] == id && !e["calendar"].as_str().unwrap_or("").starts_with("user:");
        match (method, parts) {
            // Those starting in the window asked for, as Graph lists them.
            ("GET", ["me", "events", id, "instances"]) if param(query, "startDateTime").is_some() && param(query, "endDateTime").is_some() => {
                let at = |k: &str| param(query, k).and_then(|v| quatrelle_jmap::utc_date(&crate::oauth::unpct(&v)));
                let (from, to) = (at("startDateTime"), at("endDateTime"));
                let start = |o: &Value| o["start"]["dateTime"].as_str().and_then(quatrelle_jmap::utc_date);
                let within = |o: &Value| from.is_none_or(|f| start(o) >= Some(f)) && to.is_none_or(|t| start(o) < Some(t));
                let list =
                    self.instances.iter().find(|(series, _)| series == id).map(|(_, l)| l.iter().filter(|o| within(o)).cloned().collect::<Vec<_>>());
                Some(list.map_or_else(not_found, |l| ok(json!({ "value": l }))))
            }
            // A series' occurrence: taken out of it, and named among those it has lost.
            ("DELETE", ["me", "events", id]) if self.delete_instance(id) => Some((204, Vec::new(), "text/plain")),
            // One event by its id: a series' master names the occurrences it has lost then alone.
            ("GET", ["me", "events", id]) => {
                let Some(mut e) = self.events.iter().find(|e| own(e, id)).cloned() else { return Some(not_found()) };
                if e.get("recurrence").is_some_and(|r| !r.is_null()) {
                    let lost: Vec<&String> = self.cancelled.iter().filter(|(s, _)| s == id).map(|(_, o)| o).collect();
                    e["cancelledOccurrences"] = json!(lost);
                }
                Some(ok(e))
            }
            _ => None,
        }
    }

    /// Delete the occurrence `id` from its series, if it's one: it's named among those the series
    /// has lost, by its day as the series started it.
    fn delete_instance(&mut self, id: &str) -> bool {
        for (series, list) in &mut self.instances {
            if let Some(n) = list.iter().position(|o| o["id"] == id) {
                let o = list.remove(n);
                let started = o["originalStart"].as_str().or_else(|| o["start"]["dateTime"].as_str()).unwrap_or_default();
                let lost = format!("OID.{series}.{}", started.get(..10).unwrap_or_default());
                self.cancelled.push((series.clone(), lost));
                return true;
            }
        }
        false
    }
}

/// A query's parameter, as it was sent (still percent-encoded).
fn param(query: &str, k: &str) -> Option<String> {
    query.split('&').find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string))
}
