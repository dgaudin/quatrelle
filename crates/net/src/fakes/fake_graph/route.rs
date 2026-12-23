// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's requests: each path and method answered from the data, as Graph would.

use super::*;

impl Data {
    /// One request: (status, body, content type).
    pub(super) fn route(&mut self, method: &str, target: &str, body: &[u8], base: &str) -> (u16, Vec<u8>, &'static str) {
        self.calls.push(format!("{method} {target}"));
        let now = std::time::Instant::now();
        for (_, raw) in self.late.extract_if(.., |(at, _)| *at <= now).collect::<Vec<_>>() {
            let sent = self.resolve("sentitems").unwrap_or_default();
            self.deliver(&sent, &raw, true, "2030-01-01T00:00:00Z");
        }
        // Messages sent for later whose time has come go now (Delay Delivery).
        self.release_due();
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        self.deferred.asked = query.contains("0x3FEF") || query.contains("0x3fef");
        self.asked_verbs = query.contains("$expand=singleValueExtendedProperties") && query.contains("0x1081");
        self.asked_kinds = query.contains("$expand=singleValueExtendedProperties") && query.contains("0x001A");
        if self.refuse_kinds && self.asked_kinds {
            let e = json!({"error": {"code": "BadRequest", "message": "The filter is too long."}});
            return (400, e.to_string().into_bytes(), "application/json");
        }
        let q = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string));
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let ok = |v: Value| (200, v.to_string().into_bytes(), "application/json");
        let not_found =
            || (404, json!({"error": {"code": "ErrorItemNotFound", "message": "Not found."}}).to_string().into_bytes(), "application/json");
        let input: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        if self.forbid.iter().any(|f| format!("{method} {path}").contains(f.as_str())) {
            let e = json!({"error": {"code": "ErrorAccessDenied", "message": "Access is denied."}});
            return (403, e.to_string().into_bytes(), "application/json");
        }
        // Microsoft To Do's endpoints: refused when the token lacks `Tasks.ReadWrite`; and they
        // reject the mail preferences (`Prefer`) and `$select`, which mail calls take.
        if self.tasks_forbidden && matches!(parts.as_slice(), ["me", "todo", ..]) {
            let e = json!({"error": {"code": "ErrorAccessDenied", "message": "Access is denied."}});
            return (403, e.to_string().into_bytes(), "application/json");
        }
        if matches!(parts.as_slice(), ["me", "todo", ..]) && (!self.cur_prefer.is_empty() || query.contains("$select=")) {
            let e = json!({"error": {"code": "InvalidRequest", "message": "To Do requests don't take Outlook mail preferences or this select"}});
            return (400, e.to_string().into_bytes(), "application/json");
        }
        // As Graph answers a Microsoft account with no mailbox (one made with a Gmail address).
        if self.no_mailbox && matches!(parts.as_slice(), ["me", "mailFolders" | "messages" | "sendMail" | "mailboxSettings", ..]) {
            let e = json!({"error": {"code": "MailboxNotEnabledForRESTAPI", "message": "The mailbox is either inactive, soft-deleted, or is hosted on-premise."}});
            return (404, e.to_string().into_bytes(), "application/json");
        }
        // Another mailbox's mail, as `/me`'s but for that mailbox; one not shared with this
        // account is refused.
        let mut parts = parts;
        self.ctx = None;
        if let ["users", who, "mailFolders" | "messages", ..] = parts.as_slice() {
            let who = who.replace("%40", "@").to_ascii_lowercase();
            if let Some(refused) = self.refused_user(&who) {
                return refused;
            }
            self.ctx = Some(who);
            parts = std::iter::once("me").chain(parts.iter().skip(2).copied()).collect();
        }
        // A message or folder asked for through another mailbox than its own isn't found there.
        if let ["me", "messages", id, ..] = parts.as_slice()
            && let Some(m) = self.message(id)
            && self.owner_of(&m.folder) != self.ctx
        {
            return not_found();
        }
        if let Some(answer) = self.series_route(method, parts.as_slice(), query, body) {
            return answer;
        }
        if let Some(answer) = self.rules_route(method, parts.as_slice(), &input) {
            return answer;
        }
        self.deferred_patch(method, parts.as_slice(), &input);
        match (method, parts.as_slice()) {
            ("POST", ["$batch"]) => {
                let mut out = Vec::new();
                for (i, r) in input["requests"].as_array().cloned().unwrap_or_default().into_iter().enumerate() {
                    if self.at_once.is_some_and(|n| i >= n) {
                        let mut refused = serde_json::Map::new();
                        refused.insert("id".into(), r["id"].clone());
                        refused.insert("status".into(), json!(429));
                        refused.insert("headers".into(), json!({ "retry-after": 1 }));
                        refused.insert("body".into(), json!({"error": {"code": "TooManyRequests"}}));
                        out.push(Value::Object(refused));
                        continue;
                    }
                    // Graph reads Prefer from each batch entry's own headers.
                    let prefer = r.pointer("/headers/Prefer").and_then(Value::as_str).unwrap_or_default();
                    self.asked_immutable = prefer.split(',').any(|part| part.trim() == "IdType=\"ImmutableId\"");
                    let b = serde_json::to_vec(&r["body"]).unwrap_or_default();
                    let (status, rb, _) = self.route(r["method"].as_str().unwrap_or("GET"), r["url"].as_str().unwrap_or("/"), &b, base);
                    self.asked_immutable = true;
                    let rbody: Value = serde_json::from_slice(&rb).unwrap_or(Value::Null);
                    if status != 0 {
                        out.push(json!({"id": r["id"], "status": status, "body": rbody}));
                    }
                }
                ok(json!({ "responses": out }))
            }
            ("GET", ["me", "mailFolders"]) => {
                let top = self.top();
                self.page(self.folders.iter().filter(|f| f.parent == top).map(|f| self.folder_json(f)).collect(), path, query, base)
            }
            ("POST", ["me", "mailFolders"]) => {
                let id = self.folder(input["displayName"].as_str().unwrap_or("?"), None, None);
                ok(json!({ "id": id }))
            }
            ("GET", ["me", "mailFolders", id]) => match self.resolve(id) {
                Some(id) => {
                    let f = self.folders.iter().find(|f| f.id == id).cloned();
                    f.map_or_else(not_found, |f| ok(self.folder_json(&f)))
                }
                None => not_found(),
            },
            ("PATCH", ["me", "mailFolders", id]) => match self.folders.iter_mut().find(|f| f.id == *id) {
                Some(f) => {
                    f.name = input["displayName"].as_str().unwrap_or(&f.name).to_string();
                    ok(json!({ "id": id }))
                }
                None => not_found(),
            },
            ("DELETE", ["me", "mailFolders", id]) => {
                let id = id.to_string();
                self.folders.retain(|f| f.id != id);
                self.messages.retain(|m| m.folder != id);
                (204, Vec::new(), "text/plain")
            }
            ("GET", ["me", "mailFolders", id, "childFolders"]) => {
                let list = self.folders.iter().filter(|f| f.parent == *id).map(|f| self.folder_json(f)).collect();
                self.page(list, path, query, base)
            }
            ("POST", ["me", "mailFolders", id, "childFolders"]) => {
                let id = self.folder(input["displayName"].as_str().unwrap_or("?"), Some(id), None);
                ok(json!({ "id": id }))
            }
            ("POST", ["me", "mailFolders", id, "move"]) => {
                let dest = input["destinationId"].as_str().unwrap_or_default().to_string();
                let dest = if dest == "msgfolderroot" { ROOT.to_string() } else { dest };
                match self.folders.iter_mut().find(|f| f.id == *id) {
                    Some(f) => {
                        f.parent = dest;
                        ok(json!({ "id": id }))
                    }
                    None => not_found(),
                }
            }
            ("GET", ["me", "mailFolders", "recoverableitemsdeletions", "messages"]) => {
                let mut list: Vec<&Msg> = self.recoverable.iter().collect();
                list.sort_by(|a, b| b.received.cmp(&a.received));
                let top: usize = q("$top").and_then(|t| t.parse().ok()).unwrap_or(10);
                let skip: usize = q("$skip").and_then(|s| s.parse().ok()).unwrap_or(0);
                let page: Vec<Value> = list.iter().skip(skip).take(top).map(|m| self.message_json(m)).collect();
                let mut v = json!({ "value": page });
                if skip + top < list.len() {
                    v["@odata.nextLink"] = json!(format!("{base}{path}?$skip={}", skip + top));
                }
                ok(v)
            }
            ("POST", ["me", "messages", id, "permanentDelete"]) => {
                let id = plain_id(id).to_string();
                let before = self.recoverable.len() + self.messages.len();
                self.recoverable.retain(|m| m.id != id);
                self.messages.retain(|m| m.id != id);
                if before == self.recoverable.len() + self.messages.len() { not_found() } else { (204, Vec::new(), "text/plain") }
            }
            ("POST", ["me", "messages", id, "move"]) if self.recoverable.iter().any(|m| m.id == plain_id(id)) => {
                let dest = input["destinationId"].as_str().and_then(|d| self.resolve(d));
                let at = self.recoverable.iter().position(|m| m.id == plain_id(id));
                match (dest, at) {
                    (Some(d), Some(at)) => {
                        let mut m = self.recoverable.remove(at);
                        m.folder = d;
                        self.messages.push(m);
                        ok(json!({ "id": id }))
                    }
                    _ => not_found(),
                }
            }
            ("GET", ["me", "mailFolders", id, "messages", "delta"]) => self.delta(id, path, query, base),
            ("GET", ["me", "mailFolders", id, "messages"]) => {
                let Some(id) = self.resolve(id) else { return not_found() };
                let mut list: Vec<&Msg> = self.messages.iter().filter(|m| m.folder == id).collect();
                if let Some(o) = q("$orderby") {
                    assert_eq!(o, "receivedDateTime%20desc");
                }
                // A search: its words (KQL, the whole in quotes), or read and flag conditions.
                if let Some(s) = q("$search") {
                    let s = crate::oauth::unpct(&s);
                    let inner = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(&s).replace("\\\"", "\"");
                    list.retain(|m| words_match(&inner, &m.raw));
                }
                let bad = |code: &str, message: &str| {
                    (400, json!({"error": {"code": code, "message": message}}).to_string().into_bytes(), "application/json")
                };
                let files = query.contains("$expand=attachments");
                if files && q("$search").is_some() && self.no_files_with_a_search {
                    // (Graph quotes the search in a refusal.)
                    let said = crate::oauth::unpct(&q("$search").unwrap_or_default());
                    return bad("ErrorInvalidUrlQuery", &format!("The query parameters can't be combined with {said}."));
                }
                let listed = |m: &Msg| {
                    let mut v = self.message_json(m);
                    if files {
                        v["attachments"] = files_json(&m.raw);
                    }
                    v
                };
                let attached = |m: &Msg| quatrelle_mime::parse(&m.raw).is_some_and(|p| !p.attachments.is_empty());
                if let Some(f) = q("$filter") {
                    let f = crate::oauth::unpct(&f);
                    // Filtered and sorted, Graph sorts only by the property the filter names first.
                    if let Some(by) = q("$orderby").map(|o| crate::oauth::unpct(&o)) {
                        let first = f.split_whitespace().next().unwrap_or_default();
                        if !by.split_whitespace().next().is_some_and(|p| p.eq_ignore_ascii_case(first)) {
                            return bad("InefficientFilter", "The restriction or sort order is too complex for this operation.");
                        }
                    }
                    for cond in f.split(" and ") {
                        // A message by its Message-ID, as it was written (angle brackets kept).
                        if let Some(id) = cond.strip_prefix("internetMessageId eq '").and_then(|c| c.strip_suffix('\'')) {
                            let id = id.replace("''", "'");
                            list.retain(|m| quatrelle_mime::parse(&m.raw).is_some_and(|p| format!("<{}>", p.message_id) == id));
                            continue;
                        }
                        if let Some(since) = received_since(cond) {
                            let Some(since) = since else { return bad("BadRequest", "Invalid filter clause") };
                            list.retain(|m| quatrelle_jmap::utc_date(&m.received).is_some_and(|r| r >= since));
                            continue;
                        }
                        match cond {
                            "isRead eq false" => list.retain(|m| !m.read),
                            "isRead eq true" => list.retain(|m| m.read),
                            "flag/flagStatus eq 'flagged'" => list.retain(|m| m.flagged),
                            "flag/flagStatus ne 'flagged'" => list.retain(|m| !m.flagged),
                            "hasAttachments eq true" => list.retain(|m| attached(m)),
                            "hasAttachments eq false" => list.retain(|m| !attached(m)),
                            _ => {}
                        }
                    }
                }
                list.sort_by(|a, b| b.received.cmp(&a.received));
                let top: usize = q("$top").and_then(|t| t.parse().ok()).unwrap_or(10);
                let skip: usize = q("$skip").and_then(|s| s.parse().ok()).unwrap_or(0);
                let Some(size) = self.page_messages.map(|n| n.min(top).max(1)) else {
                    let list: Vec<Value> = list.into_iter().skip(skip).take(top).map(listed).collect();
                    return ok(json!({ "value": list }));
                };
                // A page, and the link to the next one (the same query, further on).
                let page: Vec<Value> = list.iter().skip(skip).take(size).map(|m| listed(m)).collect();
                let mut v = json!({ "value": page });
                if skip + size < list.len() {
                    let rest: String = query.split('&').filter(|kv| !kv.starts_with("$skip=")).collect::<Vec<_>>().join("&");
                    v["@odata.nextLink"] = json!(format!("{base}{path}?{rest}&$skip={}", skip + size));
                }
                ok(v)
            }
            // A message made from its fields, in a folder: read and delivered when it carries
            // `PidTagMessageFlags` without `MSGFLAG_UNSENT` (8) (and the delivery time), a draft otherwise.
            ("POST", ["me", "mailFolders", _, "messages"]) if self.quota_after == Some(0) => {
                (507, json!({"error": {"code": "ErrorQuotaExceeded"}}).to_string().into_bytes(), "application/json")
            }
            ("POST", ["me", "mailFolders", id, "messages"]) => {
                let Some(folder) = self.resolve(id) else { return not_found() };
                self.quota_after = self.quota_after.map(|n| n - 1);
                let raw = filing::source_of(&input, self.files_dropped);
                // Refused as a change is: a due date goes with a start one.
                if input["flag"]["dueDateTime"].is_object() && !input["flag"]["startDateTime"].is_object() {
                    let e = json!({"error": {"code": "BadRequest", "message": "To set the due date, you must also specify the startDateTime."}});
                    return (400, e.to_string().into_bytes(), "application/json");
                }
                let prop = |name: &str| {
                    input["singleValueExtendedProperties"]
                        .as_array()
                        .and_then(|a| a.iter().find(|p| p["id"].as_str().is_some_and(|i| i.eq_ignore_ascii_case(name))))
                        .and_then(|p| p["value"].as_str().map(str::to_string))
                };
                let flags = prop("Integer 0x0E07").and_then(|v| v.parse::<u32>().ok());
                let received = prop("SystemTime 0x0E06").unwrap_or_else(|| "2030-01-01T00:00:00Z".into());
                let new = self.deliver(&folder, raw.as_bytes(), flags.is_some_and(|f| f & 1 != 0), &received);
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == new) {
                    m.draft = flags.is_none_or(|f| f & 8 != 0);
                    m.flagged = input["flag"]["flagStatus"] == "flagged";
                    m.complete = (input["flag"]["flagStatus"] == "complete").then(|| "2026-11-05T10:00:00.0000000".to_string());
                    let day = |key: &str| input["flag"][key]["dateTime"].as_str().map(str::to_string);
                    (m.start, m.due) = (day("startDateTime"), day("dueDateTime"));
                    (m.verb, m.icon) = (prop("Integer 0x1081"), prop("Integer 0x1080"));
                }
                ok(json!({ "id": new, "parentFolderId": folder }))
            }
            ("POST", ["me", "messages"]) => {
                let raw = unbase64(body);
                let drafts = self.resolve("drafts").unwrap_or_default();
                let id = self.deliver(&drafts, &raw, true, "2030-01-01T00:00:00Z");
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == id) {
                    m.draft = true;
                }
                ok(json!({ "id": id, "parentFolderId": drafts }))
            }
            // With its body and the list of its files, names and sizes but no bytes (a message's
            // text first); another mailbox's message comes the same way, through `/users/…`.
            ("GET", ["me", "messages", _]) if query.contains("$expand=attachments") && self.text_status.is_some() => {
                (self.text_status.unwrap_or(500), json!({"error": {"code": "ErrorServerBusy"}}).to_string().into_bytes(), "application/json")
            }
            ("GET", ["me", "messages", id]) if self.unsaid.iter().any(|(i, _)| i == plain_id(id)) => {
                let status = self.unsaid.iter().find(|(i, _)| i == plain_id(id)).map_or(0, |(_, s)| *s);
                (status, br#"{"error": {"code": "Unsaid", "message": "Not now."}}"#.to_vec(), "application/json")
            }
            ("GET", ["me", "messages", id]) if query.contains("$expand=attachments") => self.message(id).map_or_else(not_found, |m| {
                let mut v = self.message_json(m);
                let p = quatrelle_mime::parse(&m.raw);
                v["body"] = json!({"contentType": "text", "content": p.as_ref().map(|p| p.text.clone())});
                v["attachments"] = files_json(&m.raw);
                ok(v)
            }),
            ("GET", ["me", "messages", id]) => self.message(id).map_or_else(not_found, |m| {
                let mut v = self.message_json(m);
                // Its own header lines, when asked for.
                if q("$select").is_some_and(|s| s.split(',').any(|f| f == "internetMessageHeaders")) {
                    v["internetMessageHeaders"] = header_lines(&m.raw);
                }
                ok(v)
            }),
            ("PATCH", ["me", "messages", _]) if self.patch_conflicts > 0 => {
                self.patch_conflicts -= 1;
                let e = json!({"error": {"code": "ErrorIrresolvableConflict", "message": "The change key doesn't match the item's."}});
                (412, e.to_string().into_bytes(), "application/json")
            }
            ("PATCH", ["me", "messages", _]) if self.subject_refusal(&input).is_some() => self.subject_refusal(&input).unwrap_or_else(not_found),
            ("PATCH", ["me", "messages", id]) => match self.messages.iter_mut().find(|m| m.id == plain_id(id)) {
                Some(m) => {
                    // Graph refuses a due date without a start one ("To set the due date, you
                    // must also specify the startDateTime") when the message has no start yet:
                    // the fake refuses it too. One that already has a start takes a due-only
                    // change as it is.
                    if input["flag"].get("dueDateTime").is_some_and(Value::is_object)
                        && !input["flag"].get("startDateTime").is_some_and(Value::is_object)
                        && m.start.is_none()
                    {
                        let e = json!({"error": {"code": "BadRequest", "message": "To set the due date, you must also specify the startDateTime."}});
                        return (400, e.to_string().into_bytes(), "application/json");
                    }
                    if let Some(r) = input["isRead"].as_bool() {
                        m.read = r;
                    }
                    if let Some(f) = input["flag"]["flagStatus"].as_str() {
                        m.flagged = f == "flagged";
                        // Exchange notes when it was done (here, a fixed time).
                        m.complete = (f == "complete").then(|| "2026-11-05T10:00:00.0000000".to_string());
                        if f == "notFlagged" {
                            m.start = None;
                            m.due = None;
                        }
                    }
                    // Its follow-up dates: a time given, or an explicit null for none — a key
                    // left out is left as the server has it (indexing a missing key gives Null,
                    // so ask with `get`).
                    for (key, field) in [("startDateTime", &mut m.start), ("dueDateTime", &mut m.due)] {
                        match input["flag"].get(key) {
                            Some(Value::Null) => *field = None,
                            Some(Value::Object(_)) => {
                                *field = input["flag"][key]["dateTime"].as_str().map(str::to_string);
                            }
                            _ => {}
                        }
                    }
                    if let Some(subject) = input["subject"].as_str() {
                        m.raw = quatrelle_mime::with_subject(&m.raw, subject);
                    }
                    for p in input["singleValueExtendedProperties"].as_array().cloned().unwrap_or_default() {
                        let value = p["value"].as_str().map(str::to_string);
                        match p["id"].as_str().map(str::to_ascii_lowercase).as_deref() {
                            Some(id) if id.ends_with("id 0x8524") => m.vote = value.unwrap_or_default(),
                            // The last thing done with it, when, and its icon.
                            Some("integer 0x1081") => m.verb = value,
                            Some("systemtime 0x1082") => m.verb_time = value,
                            Some("integer 0x1080") => m.icon = value,
                            _ => {}
                        }
                    }
                    ok(json!({ "id": id }))
                }
                None => not_found(),
            },
            ("DELETE", ["me", "messages", id]) => {
                let id = plain_id(id).to_string();
                let (gone, kept): (Vec<Msg>, Vec<Msg>) = std::mem::take(&mut self.messages).into_iter().partition(|m| m.id == id);
                self.messages = kept;
                self.recoverable.extend(gone);
                (204, Vec::new(), "text/plain")
            }
            ("POST", ["me", "messages", id, "createReply"]) => {
                let Some(orig) = self.message(id).map(|m| quatrelle_mime::parse(&m.raw).unwrap_or_default()) else { return not_found() };
                let raw = format!(
                    "From: riley@contoso.example\r\nTo: {}\r\nSubject: RE: {}\r\nIn-Reply-To: <{}>\r\n\r\n",
                    orig.from.email, orig.subject, orig.message_id
                );
                let drafts = self.resolve("drafts").unwrap_or_default();
                let rid = self.deliver(&drafts, raw.as_bytes(), true, "2030-01-01T00:00:00Z");
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == rid) {
                    m.draft = true;
                }
                (201, json!({"id": rid, "parentFolderId": drafts}).to_string().into_bytes(), "application/json")
            }
            ("POST", ["me", "messages", id, "send"]) if self.deferred_at(id).is_some_and(|at| at > self.server_now()) => {
                self.deferred_send(id).unwrap_or_else(not_found)
            }
            ("POST", ["me", "messages", id, "send"]) => {
                let sent = self.resolve("sentitems").unwrap_or_default();
                match self.messages.iter_mut().find(|m| m.id == *id && m.draft) {
                    Some(m) => {
                        m.folder = sent;
                        m.draft = false;
                        let subject = quatrelle_mime::parse(&m.raw).map(|p| p.subject).unwrap_or_default();
                        let (raw, vote) = (m.raw.clone(), m.vote.clone());
                        self.sent.push(raw);
                        self.votes.push((subject, vote));
                        (202, Vec::new(), "text/plain")
                    }
                    None => not_found(),
                }
            }
            ("POST", ["me", "messages", id, "move"]) => {
                let dest = input["destinationId"].as_str().and_then(|d| self.resolve(d));
                match (dest, self.messages.iter_mut().find(|m| m.id == plain_id(id))) {
                    (Some(d), Some(m)) => {
                        m.folder = d;
                        ok(json!({ "id": id }))
                    }
                    _ => not_found(),
                }
            }
            ("POST", ["me", "messages", id, "copy"]) => {
                let dest = input["destinationId"].as_str().and_then(|d| self.resolve(d));
                match (dest, self.messages.iter().find(|m| m.id == plain_id(id)).cloned()) {
                    (Some(folder), Some(m)) => {
                        let new = self.id("I");
                        self.messages.push(Msg { id: new.clone(), folder, ..m });
                        (201, json!({ "id": new }).to_string().into_bytes(), "application/json")
                    }
                    _ => not_found(),
                }
            }
            ("GET", ["me", "messages", id, "$value"]) if self.unreadable.iter().any(|u| u == plain_id(id)) => {
                (500, json!({"error": {"code": "ErrorInternalServerError", "message": "can't read it"}}).to_string().into_bytes(), "application/json")
            }
            ("GET", ["me", "messages", id, "$value"]) => match self.message(id) {
                Some(m) => (200, m.raw.clone(), "text/plain"),
                None => not_found(),
            },
            ("POST", ["me", "sendMail"]) => {
                let raw = unbase64(body);
                if String::from_utf8_lossy(&raw).contains("nobody@") {
                    return (
                        400,
                        json!({"error": {"code": "ErrorInvalidRecipients", "message": "no such recipient"}}).to_string().into_bytes(),
                        "application/json",
                    );
                }
                if self.file_late {
                    self.late.push((std::time::Instant::now() + std::time::Duration::from_secs(1), raw.clone()));
                } else {
                    let sent = self.resolve("sentitems").unwrap_or_default();
                    self.deliver(&sent, &raw, true, "2030-01-01T00:00:00Z");
                }
                self.sent.push(raw);
                (202, Vec::new(), "text/plain")
            }
            ("GET", ["me", "mailboxSettings", "automaticRepliesSetting"]) => ok(self.replies.clone()),
            ("GET", ["me", "mailboxSettings", "workingHours"]) => ok(self.own_working_hours()),
            ("PATCH", ["me", "mailboxSettings"]) if input.get("workingHours").is_some() => self.patch_working_hours(&input),
            ("PATCH", ["me", "mailboxSettings"]) => {
                let r = input["automaticRepliesSetting"].clone();
                if r["internalReplyMessage"].as_str() == Some("refuse") {
                    return (400, json!({"error": {"message": "refused"}}).to_string().into_bytes(), "application/json");
                }
                self.replies = r;
                ok(json!({}))
            }
            ("GET", ["me", "calendars"]) => {
                if self.calendars_forbidden {
                    let e = json!({"error": {"code": "ServiceUnavailable", "message": "calendar discovery failed"}});
                    return (503, e.to_string().into_bytes(), "application/json");
                }
                let list: Vec<Value> = self
                    .calendars
                    .iter()
                    .enumerate()
                    .map(|(i, (id, name))| {
                        let owner = self.calendar_owners.iter().find(|(c, _)| c == id).map_or("me@contoso.example", |(_, o)| o.as_str());
                        json!({"id": id, "name": name, "canEdit": true, "isDefaultCalendar": i == 0, "owner": {"name": owner, "address": owner}})
                    })
                    .collect();
                ok(json!({ "value": list }))
            }
            ("GET", ["me", "calendarGroups"]) if self.groups_refused => (500, Vec::new(), "application/json"),
            // A calendar made, renamed or deleted, as Graph has it: a name taken refused, the
            // default calendar never deleted, one deleted going with its events.
            ("POST", ["me", "calendars"]) => {
                let name = input["name"].as_str().unwrap_or("").to_string();
                if name.trim().is_empty() || self.calendars.iter().any(|(_, n)| n.eq_ignore_ascii_case(&name)) {
                    let error = json!({"error": {"code": "ErrorFolderExists", "message": "A folder with the specified name already exists."}});
                    return (409, error.to_string().into_bytes(), "application/json");
                }
                let id = self.id("AAMkMade");
                self.calendars.push((id.clone(), name.clone()));
                let made = json!({"id": id, "name": name, "canEdit": true, "isDefaultCalendar": false});
                (201, made.to_string().into_bytes(), "application/json")
            }
            ("PATCH", ["me", "calendars", cal]) => {
                let Some(name) = input["name"].as_str() else { return (400, Vec::new(), "application/json") };
                let Some(entry) = self.calendars.iter_mut().find(|(c, _)| c == cal) else { return not_found() };
                entry.1 = name.to_string();
                ok(json!({"id": cal, "name": name}))
            }
            ("DELETE", ["me", "calendars", cal]) => match self.calendars.iter().position(|(c, _)| c == cal) {
                None => not_found(),
                Some(0) => {
                    let error = json!({"error": {"code": "ErrorCannotDeleteObject", "message": "The default calendar can't be deleted."}});
                    (400, error.to_string().into_bytes(), "application/json")
                }
                Some(i) => {
                    self.calendars.remove(i);
                    self.events.retain(|e| e["calendar"] != *cal);
                    (204, Vec::new(), "application/json")
                }
            },
            ("GET", ["me", "calendarGroups"]) => {
                let list: Vec<Value> = self.groups.iter().map(|(id, name, _)| json!({"id": id, "name": name})).collect();
                ok(json!({ "value": list }))
            }
            // A calendar group made, renamed or deleted, as Graph has it: a name taken refused,
            // and the group holding the account's default calendar never deleted.
            ("POST", ["me", "calendarGroups"]) => {
                let name = input["name"].as_str().unwrap_or("").trim().to_string();
                if name.is_empty() || self.groups.iter().any(|(_, n, _)| n.eq_ignore_ascii_case(&name)) {
                    let error = json!({"error": {"code": "ErrorFolderExists", "message": "A folder with the specified name already exists."}});
                    return (409, error.to_string().into_bytes(), "application/json");
                }
                let id = self.id("G");
                self.groups.push((id.clone(), name.clone(), Vec::new()));
                (201, json!({"id": id, "name": name}).to_string().into_bytes(), "application/json")
            }
            ("PATCH", ["me", "calendarGroups", gid]) => {
                let Some(name) = input["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) else {
                    return (400, Vec::new(), "application/json");
                };
                if self.groups.iter().any(|(g, n, _)| g != gid && n.eq_ignore_ascii_case(name)) {
                    let error = json!({"error": {"code": "ErrorFolderExists", "message": "A folder with the specified name already exists."}});
                    return (409, error.to_string().into_bytes(), "application/json");
                }
                let Some(group) = self.groups.iter_mut().find(|(g, _, _)| g == gid) else { return not_found() };
                group.1 = name.to_string();
                ok(json!({"id": gid, "name": name}))
            }
            ("DELETE", ["me", "calendarGroups", gid]) => {
                let default = self.calendars.first().map(|(id, _)| id.as_str());
                let Some(pos) = self.groups.iter().position(|(g, _, ids)| g == gid && !ids.iter().any(|id| Some(id.as_str()) == default)) else {
                    return not_found();
                };
                self.groups.remove(pos);
                (204, Vec::new(), "application/json")
            }
            ("GET", ["me", "calendarGroups", gid, "calendars"]) => {
                let Some((_, _, ids)) = self.groups.iter().find(|(g, _, _)| g == gid) else { return not_found() };
                let list: Vec<Value> = ids
                    .iter()
                    .filter_map(|id| match self.calendars.iter().find(|(c, _)| c == id) {
                        Some((c, name)) => Some(json!({"id": c, "name": name, "canEdit": true})),
                        None => self.group_calendars.iter().find(|(c, _, _, _)| c == id).map(|(c, name, owner, edit)| {
                            json!({"id": c, "name": name, "canEdit": edit, "owner": {"name": owner, "address": format!("{}@contoso.example", owner.to_lowercase())}})
                        }),
                    })
                    .collect();
                ok(json!({ "value": list }))
            }
            ("GET", ["me", "calendarGroups", gid, "calendars", cal, "events"]) => {
                if !self.groups.iter().any(|(g, _, ids)| g == gid && ids.iter().any(|c| c == cal)) {
                    return not_found();
                }
                let list: Vec<Value> = self.events.iter().filter(|e| e["calendar"] == *cal).cloned().collect();
                ok(json!({ "value": with_extended(list, query) }))
            }
            ("GET", ["me", "calendars", _, "events", id, "attachments"]) => event_attachments(&self.events, id, None),
            ("GET", ["me", "calendars", _, "events", id, "attachments", aid, "$value"]) => event_attachments(&self.events, id, Some(aid)),
            ("GET", ["me", "calendars", cal, "events"]) => {
                let list: Vec<Value> = self.events.iter().filter(|e| e["calendar"] == *cal).cloned().collect();
                ok(json!({ "value": with_extended(list, query) }))
            }
            ("POST", ["me", "calendars", cal, "events"]) => {
                let id = self.id("EV");
                let mut e = input.clone();
                e["id"] = json!(id);
                e["iCalUId"] = json!(format!("ical-{id}"));
                e["changeKey"] = json!("ck1");
                e["calendar"] = json!(cal);
                exchange_makes_meeting(&mut e, &id);
                self.events.push(e.clone());
                (201, e.to_string().into_bytes(), "application/json")
            }
            // Someone else's calendar, by their address: read when shared, changed when they allow it.
            ("GET" | "POST" | "PATCH" | "DELETE", ["users", who, ..]) => {
                let who = who.replace("%40", "@").to_ascii_lowercase();
                let Some(edit) = self.others.iter().find(|(e, _)| *e == who).map(|(_, e)| *e) else {
                    return (404, json!({"error": {"code": "ErrorItemNotFound"}}).to_string().into_bytes(), "application/json");
                };
                let denied = || {
                    (
                        403,
                        json!({"error": {"code": "ErrorAccessDenied", "message": "Access is denied."}}).to_string().into_bytes(),
                        "application/json",
                    )
                };
                let cal = format!("user:{who}");
                match (method, parts.get(2..).unwrap_or_default()) {
                    ("GET", ["calendar"]) => ok(json!({"id": cal, "canEdit": edit})),
                    ("GET", ["calendar", "events", id, "attachments"]) => event_attachments(&self.events, id, None),
                    ("GET", ["calendar", "events", id, "attachments", aid, "$value"]) => event_attachments(&self.events, id, Some(aid)),
                    ("GET", ["calendar", "events"]) => {
                        ok(json!({"value": with_extended(self.events.iter().filter(|e| e["calendar"] == cal.as_str()).cloned().collect(), query)}))
                    }
                    (_, _) if !edit => denied(),
                    ("POST", ["calendar", "events"]) => {
                        let id = self.id("EV");
                        let mut e = input.clone();
                        e["id"] = json!(id);
                        e["iCalUId"] = json!(format!("ical-{id}"));
                        e["changeKey"] = json!("ck1");
                        e["calendar"] = json!(cal);
                        exchange_makes_meeting(&mut e, &id);
                        self.events.push(e.clone());
                        (201, e.to_string().into_bytes(), "application/json")
                    }
                    ("PATCH", ["events", id]) => match self.events.iter_mut().find(|e| e["id"] == *id && e["calendar"] == cal.as_str()) {
                        Some(e) => {
                            for (k, v) in input.as_object().cloned().unwrap_or_default() {
                                e[k.as_str()] = v;
                            }
                            exchange_makes_meeting(e, id);
                            ok(e.clone())
                        }
                        None => not_found(),
                    },
                    ("DELETE", ["events", id]) => {
                        self.events.retain(|e| !(e["id"] == *id && e["calendar"] == cal.as_str()));
                        (204, Vec::new(), "text/plain")
                    }
                    _ => not_found(),
                }
            }
            // A reminder answered (issue #40).
            ("POST", ["me", "events", id, action @ ("dismissReminder" | "snoozeReminder")]) => {
                let known = self.events.iter().any(|e| e["id"] == *id) || self.instances.iter().flat_map(|(_, l)| l).any(|o| o["id"] == *id);
                if !known {
                    return not_found();
                }
                self.reminders.push(((*action).to_string(), (*id).to_string(), input.clone()));
                (202, Vec::new(), "text/plain")
            }
            // `/me/events` reaches only this mailbox's own events, as Graph's does.
            ("PATCH", ["me", "events", id]) => {
                self.event_patches.push(((*id).to_string(), input.clone()));
                match self.events.iter_mut().find(|e| e["id"] == *id && !e["calendar"].as_str().unwrap_or("").starts_with("user:")) {
                    Some(e) => {
                        for (k, v) in input.as_object().cloned().unwrap_or_default() {
                            e[k.as_str()] = v;
                        }
                        e["changeKey"] = json!("ck2");
                        exchange_makes_meeting(e, id);
                        ok(e.clone())
                    }
                    None => not_found(),
                }
            }
            ("DELETE", ["me", "events", id]) => {
                if !self.events.iter().any(|e| e["id"] == *id) {
                    return not_found();
                }
                self.events.retain(|e| e["id"] != *id || e["calendar"].as_str().unwrap_or("").starts_with("user:"));
                (204, Vec::new(), "text/plain")
            }
            // The organisation's rooms: the Places API (when the sign-in may), and the older
            // functions.
            ("GET", ["places", "microsoft.graph.roomList"]) if self.places_refused => (
                403,
                json!({"error": {"code": "ErrorAccessDenied", "message": "Access is denied. Check credentials and try again."}})
                    .to_string()
                    .into_bytes(),
                "application/json",
            ),
            ("GET", ["places", "microsoft.graph.roomList"]) => {
                let list: Vec<Value> =
                    self.room_lists.iter().map(|(name, email)| json!({"id": email, "displayName": name, "emailAddress": email})).collect();
                ok(json!({ "value": list }))
            }
            ("GET", ["places", list, "microsoft.graph.roomList", "rooms"]) => {
                let list = list.replace("%40", "@").to_ascii_lowercase();
                if self.places_refused || !self.room_lists.iter().any(|(_, e)| e.eq_ignore_ascii_case(&list)) {
                    return not_found();
                }
                let rooms: Vec<Value> = self
                    .rooms
                    .iter()
                    .filter(|(_, _, l)| l.eq_ignore_ascii_case(&list))
                    .map(|(name, email, _)| json!({"id": email, "displayName": name, "emailAddress": email, "capacity": 8}))
                    .collect();
                ok(json!({ "value": rooms }))
            }
            ("GET", ["me", "findRoomLists"]) => {
                let list: Vec<Value> = self.room_lists.iter().map(|(name, email)| json!({"name": name, "address": email})).collect();
                ok(json!({ "value": list }))
            }
            ("GET", ["me", rooms]) if rooms.starts_with("findRooms") => {
                let wanted = rooms.strip_prefix("findRooms(RoomList=").map(|w| crate::oauth::unpct(w).trim_matches(['\'', ')']).to_ascii_lowercase());
                let list: Vec<Value> = self
                    .rooms
                    .iter()
                    .filter(|(_, _, l)| wanted.as_deref().is_none_or(|w| l.eq_ignore_ascii_case(w)))
                    .map(|(name, email, _)| json!({"name": name, "address": email}))
                    .collect();
                ok(json!({ "value": list }))
            }
            ("POST", ["me", "calendar", "getSchedule"]) => {
                self.schedule_asked.push(input.clone());
                let at = |k: &str| input.get(k).and_then(|t| t.get("dateTime")).and_then(Value::as_str).and_then(quatrelle_jmap::utc_date);
                let (Some(from), Some(to)) = (at("startTime"), at("endTime")) else {
                    return (
                        400,
                        json!({"error": {"code": "ErrorInvalidRequest", "message": "the window is invalid"}}).to_string().into_bytes(),
                        "application/json",
                    );
                };
                let mut out = Vec::new();
                for email in input["schedules"].as_array().cloned().unwrap_or_default().iter().filter_map(Value::as_str) {
                    let email = email.trim().to_ascii_lowercase();
                    if self.no_freebusy.iter().any(|e| e.eq_ignore_ascii_case(&email)) {
                        out.push(json!({"scheduleId": email, "error": {"message": "No free/busy access.", "responseCode": "ErrorNoFreeBusyAccess"}}));
                        continue;
                    }
                    // The account's own calendars, or another's shared here, between the dates.
                    let own = email == "riley@contoso.example";
                    let theirs = format!("user:{email}");
                    let when =
                        |e: &Value, k: &str| e.get(k).and_then(|t| t.get("dateTime")).and_then(Value::as_str).and_then(quatrelle_jmap::utc_date);
                    let mut items: Vec<Value> = self
                        .events
                        .iter()
                        .filter(|e| {
                            let cal = e["calendar"].as_str().unwrap_or("");
                            if own { self.calendars.iter().any(|(c, _)| c == cal) } else { cal == theirs }
                        })
                        .filter(|e| when(e, "end").is_some_and(|x| x > from) && when(e, "start").is_some_and(|x| x < to))
                        .map(|e| json!({"status": e.get("showAs").and_then(Value::as_str).unwrap_or("busy"), "start": e["start"], "end": e["end"], "subject": e["subject"]}))
                        .collect();
                    items.extend(self.busy.iter().filter(|(e, ..)| e.eq_ignore_ascii_case(&email)).map(|(_, s, e, status, subject)| {
                        json!({"status": status, "start": {"dateTime": s, "timeZone": "UTC"}, "end": {"dateTime": e, "timeZone": "UTC"}, "subject": subject})
                    }));
                    let mut answer = json!({"scheduleId": email, "availabilityView": "", "scheduleItems": items});
                    if let Some((_, hours)) = self.schedule_hours.iter().find(|(e, _)| e.eq_ignore_ascii_case(&email)) {
                        answer["workingHours"] = hours.clone();
                    }
                    out.push(answer);
                }
                ok(json!({ "value": out }))
            }
            ("POST", ["me", "getMailTips"]) => {
                self.mail_tips_asked.push(input.clone());
                let asked = input["EmailAddresses"].as_array().cloned().unwrap_or_default();
                let out: Vec<Value> = asked
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(|email| self.mail_tips.iter().find(|t| t.email.eq_ignore_ascii_case(email.trim())))
                    .map(|t| {
                        let mut v = json!({
                            "emailAddress": {"address": t.email},
                            "mailboxFull": t.mailbox_full,
                            "deliveryRestricted": t.restricted,
                            "externalMemberCount": t.external_members,
                            "isModerated": t.moderated,
                            "maxMessageSize": t.max_message_size,
                        });
                        // A recipient the server doesn't know: Graph says so by an error.
                        if t.invalid {
                            v["error"] = json!({"code": "ErrorRecipientNotFound", "message": "The recipient wasn't found"});
                        }
                        if !t.automatic_replies.is_empty() {
                            v["automaticReplies"] = json!({"message": t.automatic_replies});
                        }
                        if !t.custom.is_empty() {
                            v["customMailTip"] = json!(t.custom);
                        }
                        if !t.scope.is_empty() {
                            v["recipientScope"] = json!(t.scope);
                        }
                        v
                    })
                    .collect();
                ok(json!({ "value": out }))
            }
            ("GET", ["me", "contacts"]) => ok(json!({ "value": self.contacts })),
            ("POST", ["me", "contacts"]) => {
                let id = self.id("CT");
                let mut c = input.clone();
                c["id"] = json!(id);
                c["changeKey"] = json!("ck1");
                self.contacts.push(c.clone());
                (201, c.to_string().into_bytes(), "application/json")
            }
            ("DELETE", ["me", "contacts", id]) => {
                if !self.contacts.iter().any(|c| c["id"] == *id) {
                    return not_found();
                }
                self.contacts.retain(|c| c["id"] != *id);
                (204, Vec::new(), "text/plain")
            }
            ("GET", ["me", "contacts", id, "photo", "$value"]) => {
                if self.contact_photos.iter().any(|p| p == id) {
                    // A JPEG marker: enough to be read as a picture.
                    (200, vec![0xFF, 0xD8, 0xFF], "image/jpeg")
                } else {
                    not_found()
                }
            }
            // Microsoft To Do's lists and tasks.
            ("GET", ["me", "todo", "lists"]) => {
                let known = |id: &str| self.well_known_lists.iter().find(|(l, _)| l == id).map_or("none", |(_, k)| k.as_str());
                let lists: Vec<Value> = self
                    .task_lists
                    .iter()
                    .map(|(id, name)| json!({"id": id, "displayName": name, "isOwner": !self.not_owned.iter().any(|o| o == id), "wellknownListName": known(id)}))
                    .collect();
                self.page(lists, path, query, base)
            }
            ("POST", ["me", "todo", "lists"]) => {
                let id = self.id("TL");
                let name = input.get("displayName").and_then(Value::as_str).unwrap_or("").to_string();
                self.task_lists.push((id.clone(), name.clone()));
                (201, json!({"id": id, "displayName": name}).to_string().into_bytes(), "application/json")
            }
            ("PATCH", ["me", "todo", "lists", list]) => {
                let Some(entry) = self.task_lists.iter_mut().find(|(id, _)| id == list) else { return not_found() };
                if let Some(name) = input.get("displayName").and_then(Value::as_str) {
                    entry.1 = name.to_string();
                }
                ok(json!({"id": list, "displayName": entry.1}))
            }
            ("DELETE", ["me", "todo", "lists", list]) => {
                let before = self.task_lists.len();
                self.task_lists.retain(|(id, _)| id != list);
                self.tasks.retain(|t| t["list"] != *list);
                if before == self.task_lists.len() { not_found() } else { (204, Vec::new(), "text/plain") }
            }
            ("GET", ["me", "todo", "lists", list, "tasks"]) => {
                let tasks: Vec<Value> = self.tasks.iter().filter(|t| t["list"] == *list).cloned().collect();
                self.page(tasks, path, query, base)
            }
            ("POST", ["me", "todo", "lists", list, "tasks"]) => {
                if !self.task_lists.iter().any(|(id, _)| id == list) {
                    return not_found();
                }
                let id = if self.huge_task_id { "x".repeat(600) } else { self.id("TD") };
                let mut task = input.clone();
                task["id"] = json!(id);
                task["list"] = json!(list);
                task["@odata.etag"] = json!("t1");
                task["lastModifiedDateTime"] = json!("2026-10-20T12:00:00Z");
                self.tasks.push(task.clone());
                (201, task.to_string().into_bytes(), "application/json")
            }
            ("GET", ["me", "todo", "lists", list, "tasks", id]) => match self.tasks.iter().find(|t| t["list"] == *list && t["id"] == *id) {
                Some(task) => ok(task.clone()),
                None => not_found(),
            },
            ("PATCH", ["me", "todo", "lists", list, "tasks", id]) => {
                let Some(task) = self.tasks.iter_mut().find(|t| t["list"] == *list && t["id"] == *id) else {
                    return not_found();
                };
                for (k, v) in input.as_object().cloned().unwrap_or_default() {
                    task[k.as_str()] = v;
                }
                task["@odata.etag"] = json!("t2");
                task["lastModifiedDateTime"] = json!("2026-10-20T13:00:00Z");
                ok(task.clone())
            }
            ("DELETE", ["me", "todo", "lists", list, "tasks", id]) => {
                let before = self.tasks.len();
                self.tasks.retain(|t| t["list"] != *list || t["id"] != *id);
                if before == self.tasks.len() { not_found() } else { (204, Vec::new(), "text/plain") }
            }
            _ => not_found(),
        }
    }

    /// A listing two items a page, with `@odata.nextLink` for the rest.
    fn page(&self, list: Vec<Value>, path: &str, query: &str, base: &str) -> (u16, Vec<u8>, &'static str) {
        let skip: usize = query.split('&').find_map(|kv| kv.strip_prefix("$skip=")).and_then(|s| s.parse().ok()).unwrap_or(0);
        let page: Vec<Value> = list.iter().skip(skip).take(2).cloned().collect();
        let mut v = json!({ "value": page });
        if skip + 2 < list.len() {
            let rest: String = query.split('&').filter(|kv| !kv.starts_with("$skip=")).collect::<Vec<_>>().join("&");
            v["@odata.nextLink"] = json!(format!("{base}{path}?{rest}&$skip={}", skip + 2));
        }
        (200, v.to_string().into_bytes(), "application/json")
    }
}

/// Events as Graph lists them: their extended properties only when asked for (`$expand`), their
/// attachments never (`…/attachments` lists them).
fn with_extended(mut events: Vec<Value>, query: &str) -> Vec<Value> {
    for e in &mut events {
        if let Some(o) = e.as_object_mut() {
            o.remove("attachments");
            if !query.contains("$expand=singleValueExtendedProperties") {
                o.remove("singleValueExtendedProperties");
            }
        }
    }
    events
}

/// Exchange Online making a Teams meeting for an event marked as one (`isOnlineMeeting` with the
/// `teamsForBusiness` provider): the link, and a block that joins in its notes, once. A meeting
/// made stays: an update that says `false` doesn't take it away.
fn exchange_makes_meeting(e: &mut Value, id: &str) {
    let made = e["onlineMeeting"]["joinUrl"].is_string();
    if !made && e["isOnlineMeeting"] == true && e["onlineMeetingProvider"] == "teamsForBusiness" {
        let url = format!("https://teams.microsoft.com/l/meetup-join/19%3ameeting_{id}%40thread.v2/0");
        let notes = e["body"]["content"].as_str().unwrap_or_default().to_string();
        e["body"] = json!({"contentType": "html", "content": format!("{notes}<p><a href=\"{url}\">Join the meeting now</a></p>")});
        e["onlineMeeting"] = json!({"joinUrl": url});
    }
    if e["onlineMeeting"]["joinUrl"].is_string() {
        e["isOnlineMeeting"] = json!(true);
        e["onlineMeetingProvider"] = json!("teamsForBusiness");
    }
}

/// An event's attachments (`aid`: one's bytes, its `$value`), as Graph gives them: listed without
/// their bytes. An event keeps them as they were put in it (`attachments`, each with its
/// `contentBytes`).
pub(super) fn event_attachments(events: &[Value], id: &str, aid: Option<&str>) -> (u16, Vec<u8>, &'static str) {
    let not_found = || (404, json!({"error": {"code": "ErrorItemNotFound", "message": "Not found."}}).to_string().into_bytes(), "application/json");
    let Some(list) = events.iter().find(|e| e["id"] == id).map(|e| e["attachments"].as_array().cloned().unwrap_or_default()) else {
        return not_found();
    };
    match aid {
        None => {
            let listed: Vec<Value> = list
                .into_iter()
                .map(|mut a| {
                    if let Some(o) = a.as_object_mut() {
                        o.remove("contentBytes");
                    }
                    a
                })
                .collect();
            (200, json!({ "value": listed }).to_string().into_bytes(), "application/json")
        }
        Some(aid) => match list.iter().find(|a| a["id"] == aid).and_then(|a| a["contentBytes"].as_str()) {
            Some(b64) => (200, unbase64(b64.as_bytes()), "application/octet-stream"),
            None => not_found(),
        },
    }
}
