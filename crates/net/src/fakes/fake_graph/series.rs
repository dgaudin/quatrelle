// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's repeating events: a series' occurrences (its instances) in the window
//! asked for, one deleted from its series, and the occurrences a series has lost, named when its
//! master is asked for by its id; and a meeting answered or forwarded, the series' or one
//! occurrence's.

use super::*;

type Answer = (u16, Vec<u8>, &'static str);

impl Data {
    /// A series' request, if `method` and `parts` are one: its instances, an occurrence deleted,
    /// one changed on its own, or its master asked for by its id.
    pub(super) fn series_route(&mut self, method: &str, parts: &[&str], query: &str, body: &[u8]) -> Option<Answer> {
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
            // A series' occurrence changed on its own: it's one of the series' changed ones.
            ("PATCH", ["me", "events", id]) if self.instances.iter().any(|(_, l)| l.iter().any(|o| o["id"] == *id)) => {
                let input: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
                if input.get("recurrence").is_some() {
                    let e = json!({"error": {"code": "ErrorInvalidPropertyRequest", "message": "an occurrence has no recurrence of its own"}});
                    return Some((400, e.to_string().into_bytes(), "application/json"));
                }
                let o = self.instances.iter_mut().flat_map(|(_, l)| l.iter_mut()).find(|o| o["id"] == *id)?;
                for (k, v) in input.as_object().cloned().unwrap_or_default() {
                    o[k.as_str()] = v;
                }
                o["type"] = json!("exception");
                o["changeKey"] = json!("ck-occurrence");
                Some(ok(o.clone()))
            }
            // A series' occurrence: taken out of it, and named among those it has lost.
            ("DELETE", ["me", "events", id]) if self.delete_instance(id) => Some((204, Vec::new(), "text/plain")),
            // One event by its id: a series' master names the occurrences it has lost, and those
            // changed on their own, then alone.
            ("GET", ["me", "events", _]) if query.contains("exceptionOccurrences") && self.series_refused.is_some() => {
                let e = json!({"error": {"code": "ErrorInternalServerError", "message": "An internal server error occurred."}});
                Some((self.series_refused.unwrap_or(500), e.to_string().into_bytes(), "application/json"))
            }
            ("GET", ["me", "events", id]) => {
                let Some(mut e) = self.events.iter().find(|e| own(e, id)).cloned() else {
                    // One occurrence of a series, by its own id.
                    let one = self.instances.iter().flat_map(|(_, l)| l).find(|o| o["id"] == *id).cloned();
                    return Some(one.map_or_else(not_found, ok));
                };
                if e.get("recurrence").is_some_and(|r| !r.is_null()) {
                    let lost: Vec<&String> = self.cancelled.iter().filter(|(s, _)| s == id).map(|(_, o)| o).collect();
                    e["cancelledOccurrences"] = json!(lost);
                    let changed = self.instances.iter().filter(|(s, _)| s == id).flat_map(|(_, l)| l).filter(|o| o["type"] == "exception");
                    e["exceptionOccurrences"] = json!(changed.cloned().collect::<Vec<_>>());
                }
                Some(ok(e))
            }
            ("POST", ["me", "events", id, action @ ("accept" | "tentativelyAccept" | "decline")]) => {
                let input: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
                Some(self.answer_meeting(action, id, &input))
            }
            // Forwarded: kept, as the server takes it (no content); one it doesn't hold, refused.
            ("POST", ["me", "events", id, "forward"]) => {
                let held = self.events.iter().any(|e| own(e, id)) || self.instances.iter().any(|(_, l)| l.iter().any(|o| o["id"] == *id));
                if !held {
                    return Some(not_found());
                }
                let input: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
                self.forwards.push((id.to_string(), input));
                Some((202, Vec::new(), "text/plain"))
            }
            _ => None,
        }
    }

    /// The user's answer to the meeting `id` (a series, one event, or one occurrence), as Graph
    /// takes it: kept as its `responseStatus`, and one declined goes from the calendar. A meeting
    /// that's the user's own (organized by them) takes none: Graph refuses it.
    fn answer_meeting(&mut self, action: &str, id: &str, input: &Value) -> Answer {
        let response = match action {
            "accept" => "accepted",
            "tentativelyAccept" => "tentativelyAccepted",
            _ => "declined",
        };
        let not_found =
            || (404, json!({"error": {"code": "ErrorItemNotFound", "message": "Not found."}}).to_string().into_bytes(), "application/json");
        let own = |e: &Value| e["calendar"].as_str().is_none_or(|c| !c.starts_with("user:"));
        let events = self.events.iter_mut().filter(|e| own(e));
        let Some(e) = events.chain(self.instances.iter_mut().flat_map(|(_, l)| l.iter_mut())).find(|e| e["id"] == id) else {
            return not_found();
        };
        if e["isOrganizer"] == true || e["responseStatus"]["response"] == "organizer" {
            let e = json!({"error": {"code": "ErrorInvalidRequest", "message": format!("{action} of the user's own meeting {id}")}});
            return (400, e.to_string().into_bytes(), "application/json");
        }
        // A new time proposed: only with a tentative answer or a decline, sent, where the
        // organizer takes proposals (`refusesProposals`: refused though the copy doesn't say so).
        let refused = e["allowNewTimeProposals"] == false || e["refusesProposals"] == true;
        if input.get("proposedNewTime").is_some() && (refused || action == "accept" || input["sendResponse"] != true) {
            let e = json!({"error": {"code": "ErrorInvalidRequest", "message": "New times can't be proposed for this meeting."}});
            return (400, e.to_string().into_bytes(), "application/json");
        }
        e["responseStatus"] = json!({"response": response});
        self.answered.push((action.to_string(), id.to_string(), input.clone()));
        if action == "decline" && !self.delete_instance(id) {
            self.events.retain(|e| e["id"] != id);
        }
        (202, Vec::new(), "text/plain")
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
