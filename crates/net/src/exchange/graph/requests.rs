// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph: requests with the bearer token — one, a listing's pages, a `$batch`, and the retries its limits ask for.

use super::beside::Halted;
use super::*;
use quatrelle_shield::{Sealed, Zeroizing};

/// `Bearer <token>`, sealed, made in a buffer of exactly its size that is wiped once sealed.
pub(super) fn bearer_of(token: &str) -> Sealed {
    let mut header = Zeroizing::new(String::with_capacity(7usize.saturating_add(token.len())));
    header.push_str("Bearer ");
    header.push_str(token);
    Sealed::new(header.as_bytes())
}

impl Client {
    /// `r` with this session's `Authorization`, the token open only while it's added. A seal that
    /// can't be opened fails the request: it never goes out with an empty token. A redirect keeps
    /// it within Graph's site, which has no neighbours.
    pub(super) fn authorized(&self, r: Request) -> Result<Request> {
        let r = r.trusting(quatrelle_model::addr::trust::OwnHosts::on_site(&self.base));
        self.auth.open_str(|auth| r.header("Authorization", auth)).ok_or_else(|| NetError::No("the saved token couldn't be read".into()))
    }

    /// `r` sent on a connection kept open ([`Client::sent`]), and again while the server's limits
    /// ask for it ([`through_limits`]).
    pub(super) fn send_through_limits(&self, r: &Request) -> Result<Response> {
        through_limits(r, &|r| self.sent(r))
    }

    fn request(&self, r: Request) -> Result<Value> {
        self.request_as(r, false)
    }

    /// A request; `item`: about one item, whose `ErrorItemNotFound` (HTTP 404) says it was deleted
    /// on the server (`NetError::Gone`).
    fn request_as(&self, r: Request, item: bool) -> Result<Value> {
        self.request_by(r, item, &|r| self.sent(r))
    }

    /// [`Client::request_as`], each attempt sent by `send`.
    fn request_by(&self, r: Request, item: bool, send: &dyn Fn(&Request) -> Result<Response>) -> Result<Value> {
        self.request_counted(r, item, send).map(|(v, _)| v)
    }

    /// [`Client::request_by`], and how many bytes the answer's body was.
    fn request_counted(&self, mut r: Request, item: bool, send: &dyn Fn(&Request) -> Result<Response>) -> Result<(Value, usize)> {
        // Microsoft To Do rejects the mail preferences (`Prefer`), so they aren't sent there.
        let todo = r.url.split('?').next().unwrap_or_default().contains("/todo/");
        r = self.authorized(r)?.header("Accept", "application/json");
        if !todo {
            r = r.header("Prefer", PREFER);
        }
        let resp = through_limits(&r, send)?;
        if item && resp.status == 404 {
            let error = serde_json::from_slice::<Value>(&resp.body).ok().and_then(|v| v.get("error").cloned()).unwrap_or_default();
            if error.get("code").and_then(Value::as_str) == Some("ErrorItemNotFound") {
                let message = error.get("message").and_then(Value::as_str).unwrap_or("ErrorItemNotFound");
                return Err(NetError::Gone(message.to_string()));
            }
        }
        check(&resp)?;
        if resp.body.iter().all(u8::is_ascii_whitespace) {
            return Ok((Value::Null, resp.body.len()));
        }
        Ok((json_body(&resp.body)?, resp.body.len()))
    }

    pub(crate) fn get(&self, path: &str) -> Result<Value> {
        self.request(Request::get(&format!("{}{path}", self.base), MAX_JSON))
    }

    pub(crate) fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let bytes = serde_json::to_vec(body).map_err(|e| NetError::Protocol(e.to_string()))?;
        self.request(Request::post(&format!("{}{path}", self.base), "application/json", bytes, MAX_JSON))
    }

    /// An attachment's bytes (`path`: the attachment, under its item): its `$value`, a file's
    /// content or an attached item's source.
    pub(crate) fn attachment_value(&self, path: &str) -> Result<Vec<u8>> {
        let r = Request::get(&format!("{}{path}/$value", self.base), MAX_MIME).header("Prefer", PREFER);
        let resp = self.send_through_limits(&self.authorized(r)?)?;
        check(&resp)?;
        Ok(resp.body)
    }

    pub(crate) fn send_raw(&self, method: &str, path: &str, content_type: &str, body: Vec<u8>) -> Result<Value> {
        let mut r = Request::post(&format!("{}{path}", self.base), content_type, body, MAX_JSON);
        r.method = method.into();
        self.request(r)
    }

    /// A `POST` that mustn't go twice (a message to send): once it went out whole, an answer that
    /// doesn't come is `Unconfirmed` ([`http::send_once`]).
    pub(crate) fn post_once(&self, path: &str, content_type: &str, body: Vec<u8>) -> Result<Value> {
        self.request_by(Request::post(&format!("{}{path}", self.base), content_type, body, MAX_JSON), false, &http::send_once)
    }

    /// A `POST` about one item (`path`): one already gone on the server is `NetError::Gone`.
    pub(crate) fn post_item(&self, path: &str, body: Vec<u8>) -> Result<Value> {
        self.request_as(Request::post(&format!("{}{path}", self.base), "application/json", body, MAX_JSON), true)
    }

    /// A `POST` about one item that mustn't go twice (a meeting forwarded, which mails people):
    /// one already gone on the server is `NetError::Gone`; once it went out whole, an answer
    /// that doesn't come is `Unconfirmed` ([`http::send_once`]).
    pub(crate) fn post_item_once(&self, path: &str, body: Vec<u8>) -> Result<Value> {
        self.request_by(Request::post(&format!("{}{path}", self.base), "application/json", body, MAX_JSON), true, &http::send_once)
    }

    /// A change that mustn't go twice unasked, `item`: about one item, for a transfer: a server that asks
    /// to wait ([`through_limits`]) is said to at once, and nothing waits here.
    pub(super) fn ask_once(&self, method: &str, path: &str, body: Vec<u8>, item: bool) -> std::result::Result<Value, Halted> {
        let asked = std::cell::Cell::new(None);
        let send = |r: &Request| {
            let resp = http::send_once(r)?;
            if resp.status == 429 {
                asked.set(Some(resp.header("Retry-After").map(str::to_string)));
                return Err(NetError::Later("HTTP 429".into()));
            }
            Ok(resp)
        };
        let mut r = Request::post(&format!("{}{path}", self.base), "application/json", body, MAX_JSON);
        r.method = method.into();
        let r = self.request_by(r, item, &send);
        match asked.take() {
            Some(hint) => Err(Halted::Busy(hint)),
            None => r.map_err(Halted::from),
        }
    }

    /// An item changed (`PATCH`): one deleted on the server meanwhile is `NetError::Gone`.
    pub(crate) fn patch_item(&self, path: &str, body: Vec<u8>) -> Result<Value> {
        let mut r = Request::post(&format!("{}{path}", self.base), "application/json", body, MAX_JSON);
        r.method = "PATCH".into();
        self.request_as(r, true)
    }

    /// An item deleted (`DELETE`): one that isn't on the server (HTTP 404) is `NetError::Gone`.
    pub(crate) fn delete_item(&self, path: &str) -> Result<Value> {
        gone_on_404(self.send_raw("DELETE", path, "application/json", Vec::new()))
    }

    /// A `GET` about one item (`path`): one that isn't on the server (HTTP 404) is `NetError::Gone`.
    pub(crate) fn get_item(&self, path: &str) -> Result<Value> {
        gone_on_404(self.get(path))
    }

    /// Every item of a listing, following `@odata.nextLink` (on the same server only).
    pub(crate) fn all(&self, path: &str, limit: usize) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut url = format!("{}{path}", self.base);
        for _ in 0..MAX_PAGES {
            let v = self.request(Request::get(&url, MAX_JSON))?;
            out.extend(v.get("value").and_then(Value::as_array).cloned().unwrap_or_default());
            if out.len() >= limit {
                out.truncate(limit);
                break;
            }
            match next_link(&self.base, &v) {
                Some(next) => url = next,
                None => break,
            }
        }
        Ok(out)
    }

    /// One page of a listing (`url`, whole), and the link to the next one, on this server only
    /// ([`next_link`]).
    pub(super) fn page(&self, url: &str) -> Result<(Vec<Value>, Option<String>)> {
        let v = self.request(Request::get(url, MAX_JSON))?;
        let next = next_link(&self.base, &v);
        Ok((v.get("value").and_then(Value::as_array).cloned().unwrap_or_default(), next))
    }

    /// Every item of a listing, or `None` when it holds more than `limit` items, or its pages
    /// go on past [`MAX_PAGES`] or bring in more than the bytes a round may ([`super::ROUND_BYTES`]),
    /// or its next link leaves this server: taken whole or not at all.
    /// A listing cut short would lose the rest (a task list's tasks past a cap taken out of
    /// their list here, say), so one over its bound is refused, not truncated. The next links
    /// stay on this server only ([`next_link`]), as in [`Client::all`].
    pub(crate) fn all_whole(&self, path: &str, limit: usize) -> Result<Option<Vec<Value>>> {
        let mut out = Vec::new();
        let mut url = format!("{}{path}", self.base);
        let mut bytes = 0usize;
        for _ in 0..MAX_PAGES {
            let (v, size) = self.request_counted(Request::get(&url, MAX_JSON), false, &|r| self.sent(r))?;
            bytes = bytes.saturating_add(size);
            if bytes > self.round_bytes {
                return Ok(None);
            }
            out.extend(v.get("value").and_then(Value::as_array).cloned().unwrap_or_default());
            if out.len() > limit {
                return Ok(None);
            }
            match next_link(&self.base, &v) {
                Some(next) => url = next,
                None => return Ok(Some(out)),
            }
        }
        Ok(None)
    }

    /// A listing's first `limit` items, and whether it held more (or its pages go on past
    /// [`MAX_PAGES`]): past the bound, the first ones are still taken — a bound that refused the
    /// whole listing would leave none of them synced. The next links stay on this server only
    /// ([`next_link`]), as in [`Client::all`].
    pub(crate) fn all_capped(&self, path: &str, limit: usize) -> Result<(Vec<Value>, bool)> {
        let mut out = Vec::new();
        let mut over = false;
        let mut url = format!("{}{path}", self.base);
        for _ in 0..MAX_PAGES {
            let v = self.request(Request::get(&url, MAX_JSON))?;
            let items = v.get("value").and_then(Value::as_array).cloned().unwrap_or_default();
            let room = limit.saturating_sub(out.len());
            over |= items.len() > room;
            out.extend(items.iter().take(room).cloned());
            if out.len() >= limit {
                over |= next_link(&self.base, &v).is_some();
                break;
            }
            match next_link(&self.base, &v) {
                Some(next) => url = next,
                None => break,
            }
        }
        Ok((out, over))
    }

    /// Run requests through `$batch`, [`BATCH`] at a time, returning (status, body) per request
    /// in input order. Entries answered 429 are resubmitted on their own after the longest
    /// `Retry-After` among them, up to [`BUSY_ROUNDS`] times; whatever is still 429 is returned
    /// as such.
    pub(crate) fn batch(&self, requests: &[(&str, String, Option<Value>)]) -> Result<Vec<(u16, Value)>> {
        let mut out = Vec::with_capacity(requests.len());
        for (n, chunk) in requests.chunks(BATCH).enumerate() {
            let mut results: HashMap<usize, (u16, Value)> = HashMap::new();
            let mut todo: Vec<usize> = (0..chunk.len()).collect();
            let mut round = 0;
            while !todo.is_empty() && round < BUSY_ROUNDS {
                round += 1;
                let entries: Vec<Value> = todo.iter().filter_map(|&i| chunk.get(i).map(|req| batch_entry(i, req))).collect();
                let reply = self.post("/$batch", &json!({ "requests": entries }))?;
                let by_id: HashMap<&str, &Value> = reply
                    .get("responses")
                    .and_then(Value::as_array)
                    .map(|rs| rs.iter().filter_map(|r| Some((r.get("id")?.as_str()?, r))).collect())
                    .unwrap_or_default();
                let mut busy = Vec::new();
                let mut pause = 0;
                for &i in &todo {
                    let key = (i + 1).to_string();
                    let Some(r) = by_id.get(key.as_str()) else {
                        return Err(NetError::Protocol(format!("Graph: no answer in batch {n}")));
                    };
                    let Some(status) = r["status"].as_u64().and_then(|s| u16::try_from(s).ok()).filter(|s| *s != 0) else {
                        return Err(NetError::Protocol(format!("Graph: no answer in batch {n}")));
                    };
                    if status == 429 {
                        busy.push(i);
                        pause = pause.max(backoff_secs(entry_retry_after(r).as_deref(), round));
                    }
                    results.insert(i, (status, r.get("body").cloned().unwrap_or(Value::Null)));
                }
                todo = busy;
                if !todo.is_empty() && round < BUSY_ROUNDS {
                    std::thread::sleep(std::time::Duration::from_secs(pause));
                }
            }
            out.extend((0..chunk.len()).map(|i| results.remove(&i).unwrap_or((429, Value::Null))));
        }
        Ok(out)
    }

    /// Run requests as batches and fail on the first refusal.
    pub(super) fn batch_ok(&self, requests: &[(&str, String, Option<Value>)]) -> Result<()> {
        let mut gone = 0usize;
        for (status, body) in self.batch(requests)? {
            // Already gone is fine for a delete, a move or a mark (read, a flag, its follow-up):
            // the server wins, its next sync takes the message off the list. Said in the log only.
            if status == 404 {
                gone = gone.saturating_add(1);
                continue;
            }
            let bytes = serde_json::to_vec(&body).unwrap_or_default();
            status_error(status, &bytes)?;
        }
        if gone > 0 {
            log::info!("graph: {gone} item(s) not on the server any more, passed over");
        }
        Ok(())
    }
}

/// One `$batch` entry: numbered from 1, with the [`PREFER`] header (and a JSON body if any).
fn batch_entry(i: usize, (method, url, body): &(&str, String, Option<Value>)) -> Value {
    let mut headers = serde_json::Map::new();
    headers.insert("Prefer".into(), json!(PREFER));
    let mut e = json!({"id": (i + 1).to_string(), "method": method, "url": url});
    if let Some(b) = body {
        headers.insert("Content-Type".into(), json!("application/json"));
        e["body"] = b.clone();
    }
    e["headers"] = Value::Object(headers);
    e
}

/// A batch entry's `Retry-After`, whatever case the key has and whether it's a string or number.
fn entry_retry_after(r: &Value) -> Option<String> {
    let headers = r.get("headers")?.as_object()?;
    match ["Retry-After", "retry-after", "RETRY-AFTER"].iter().find_map(|k| headers.get(*k))? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `r` sent by `send`, and again while the answer is 429 (which says nothing was done), up to
/// [`BUSY_ROUNDS`] attempts.
fn through_limits(r: &Request, send: &dyn Fn(&Request) -> Result<Response>) -> Result<Response> {
    let mut round = 0;
    loop {
        round += 1;
        let resp = send(r)?;
        if resp.status != 429 || round >= BUSY_ROUNDS {
            return Ok(resp);
        }
        std::thread::sleep(std::time::Duration::from_secs(backoff_secs(resp.header("Retry-After"), round)));
    }
}

/// Seconds to pause before attempt `round + 1`: a numeric `Retry-After` hint if present,
/// otherwise 2 s per round so far; clamped to 1..=[`BUSY_WAIT_CAP`].
pub(crate) fn backoff_secs(hint: Option<&str>, round: u32) -> u64 {
    let fallback = 2 * u64::from(round.max(1));
    hint.and_then(|h| h.trim().parse().ok()).unwrap_or(fallback).clamp(1, BUSY_WAIT_CAP)
}

/// An answer about one item (or calendar) whose HTTP 404 says it isn't on the server: `Gone`.
pub(crate) fn gone_on_404(r: Result<Value>) -> Result<Value> {
    match r {
        Err(NetError::No(why)) if why.starts_with("HTTP 404") => Err(NetError::Gone(why)),
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::fake_graph::{Data, TOKEN, serve};

    /// The token is kept sealed, as the whole `Authorization` value, by the session and its
    /// copies: it reads back whole (the fake server takes it), a renewed one replaces it, and no
    /// `Debug` of it shows it.
    #[test]
    fn graph_client_keeps_its_token_sealed() {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"));
        let server = serve(d);
        let mut c = Client::connect(&server.base, TOKEN).expect("the fake server takes the token");
        let auth = |c: &Client| c.auth.open_str(str::to_string);
        assert_eq!(auth(&c).as_deref(), Some("Bearer test-token"));
        assert!(!format!("{:?}", c.auth).contains(TOKEN));
        let renewed = "a-fabricated-renewed-token-3309";
        c.set_token(renewed);
        for c in [&c, &c.sibling()] {
            assert_eq!(auth(c), Some(format!("Bearer {renewed}")));
            let shown = format!("{:?}", c.auth);
            assert!(!shown.contains(renewed) && shown.starts_with("Sealed("), "{shown}");
        }
    }
}
