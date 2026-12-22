// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's Delay Delivery, as Exchange keeps it: a message sent (`SendItem` on a
//! draft given `PidTagDeferredSendTime`, `0x3FEF`, or `CreateItem` with `SendAndSaveCopy`
//! carrying it) while that time is later than the server's clock is filed in the account's Outbox
//! and not sent; once the clock passes its time (looked at as each request comes) it is sent, and
//! moved to Sent Items. One taken out of the Outbox before then (moved, deleted) is never sent,
//! but one submitted through MAPI, which goes unless it was called off (grommunio's way aside). A
//! time already past sends it at once. A draft's time is given back when asked for (`GetItem`).

use super::*;

/// What the server does with messages sent for later, and what a test scripts on it.
#[derive(Default)]
pub struct Deferred {
    /// The server's clock, in Unix seconds (`None`: this computer's): a test moves it on to a
    /// held message's time.
    pub clock: Option<i64>,
    /// The time each draft was given (`CreateItem`, `SaveOnly`), by its item id, as written.
    pub given: Vec<(String, String)>,
    /// Messages held in the Outbox: their item id, and when they go.
    pub held: Vec<(String, i64)>,
    /// Messages taken out of the Outbox before their time, by the id they were held under:
    /// never sent.
    pub cancelled: Vec<String>,
    /// The times the messages sent for later carried, in order, as the requests wrote them.
    pub times: Vec<String>,
    /// A message sent or saved with a time is refused (`ErrorInvalidPropertyValue`), nothing kept.
    pub refused: bool,
    /// The server goes by `PidTagDeferredDeliveryTime` alone: a message submitted without it goes
    /// at once.
    pub by_delivery_time: bool,
    /// The messages that carried it, by their item id, and what it said.
    pub delivery: Vec<(String, String)>,
    /// The time is taken but not kept: a server that doesn't know the property (a draft reads
    /// back without it; a message sent with it goes at once).
    pub ignored: bool,
    /// The next messages sent with a time are held, then answered with something that isn't
    /// EWS (an HTML page, HTTP 200), this many times.
    pub garbled: usize,
}

/// `0x3FEF`, as a request may write the tag (hex or decimal).
fn deferred_tag(t: &str) -> bool {
    let t = t.trim();
    t.eq_ignore_ascii_case("0x3FEF") || t == "16367"
}

impl Data {
    /// The server's clock now.
    pub(crate) fn server_now(&self) -> i64 {
        self.deferred.clock.unwrap_or_else(crate::worker::now)
    }

    /// The time a message sent carries, as written; `None` for none.
    fn deferred_value(m: &El) -> Option<&str> {
        Self::time_value(m, deferred_tag)
    }

    /// `PidTagDeferredDeliveryTime` of a message saved, kept by its item id.
    pub(super) fn delivery_given(&mut self, m: &El, id: &str) {
        if let Some(at) = Self::time_value(m, |t| crate::ews::is_tag(t, "0x000F")) {
            self.deferred.delivery.push((id.to_string(), at.to_string()));
        }
    }

    fn time_value(m: &El, tag: impl Fn(&str) -> bool) -> Option<&str> {
        let p = m.children("ExtendedProperty").find(|p| {
            let uri = p.child("ExtendedFieldURI");
            uri.and_then(|u| u.attr("PropertyTag")).is_some_and(&tag)
                && uri.and_then(|u| u.attr("PropertyType")).is_some_and(|t| t.eq_ignore_ascii_case("SystemTime"))
        })?;
        Some(p.text_of("Value").unwrap_or_default())
    }

    /// Where a message sent with `m`'s properties goes: `Ok(None)` sent now, `Ok(Some((outbox,
    /// at)))` held in the Outbox until `at`, `Err(code)` refused.
    pub(super) fn deferred_route(&mut self, m: &El) -> Result<Option<(String, i64)>, &'static str> {
        let Some(value) = Self::deferred_value(m) else { return Ok(None) };
        if self.deferred.times.len() < 1000 {
            self.deferred.times.push(value.to_string());
        }
        let at = quatrelle_jmap::utc_date(value).ok_or("ErrorInvalidPropertyValue")?;
        if self.deferred.refused {
            return Err("ErrorInvalidPropertyValue");
        }
        if self.deferred.ignored || at <= self.server_now() {
            return Ok(None);
        }
        let outbox = self.folders.iter().find(|f| f.owner.is_empty() && f.known.as_deref() == Some("outbox")).map(|f| f.id.clone());
        outbox.map(|o| Some((o, at))).ok_or("ErrorFolderNotFound")
    }

    /// The time a message saved (not sent) carries, to keep with it: `Ok(None)` none (or not
    /// kept, [`Deferred::ignored`]), `Err(code)` refused.
    pub(super) fn deferred_given(&mut self, m: &El) -> Result<Option<String>, &'static str> {
        let Some(value) = Self::deferred_value(m) else { return Ok(None) };
        if self.deferred.times.len() < 1000 {
            self.deferred.times.push(value.to_string());
        }
        quatrelle_jmap::utc_date(value).ok_or("ErrorInvalidPropertyValue")?;
        if self.deferred.refused {
            return Err("ErrorInvalidPropertyValue");
        }
        Ok((!self.deferred.ignored).then(|| value.to_string()))
    }

    /// When the item `id` is to go, as it was given (`None`: not given).
    fn deferred_at(&self, id: &str) -> Option<i64> {
        self.deferred.given.iter().rev().find(|(i, _)| i == id).and_then(|(_, at)| quatrelle_jmap::utc_date(at))
    }

    /// `SendItem` on the draft `id` whose time is still ahead: moved to the Outbox and held
    /// there, not sent. `false` when it isn't such a draft (it goes as any other).
    pub(super) fn deferred_send(&mut self, id: &str) -> bool {
        let Some(at) = self.deferred_at(id).filter(|at| *at > self.server_now()) else { return false };
        let outbox = self.folders.iter().find(|f| f.owner.is_empty() && f.known.as_deref() == Some("outbox")).map(|f| f.id.clone());
        let (Some(outbox), Some(it)) = (outbox, self.items.iter_mut().find(|i| i.id == id && i.draft)) else { return false };
        it.folder = outbox;
        it.draft = false;
        self.deferred.held.push((id.to_string(), at));
        true
    }

    /// A message `GetItem` gives (`x`, the item `id`) with what it asks of Delay Delivery: whether
    /// it's a draft (`item:IsDraft`), and the time it was given (`0x3FEF`), as Exchange gives them.
    pub(super) fn deferred_fields(&self, op: &El, id: &str, x: String) -> String {
        let mut uris = Vec::new();
        op.all("FieldURI", &mut uris);
        let mut asked = Vec::new();
        op.all("ExtendedFieldURI", &mut asked);
        let tags: Vec<&str> = asked.iter().filter_map(|u| u.attr("PropertyTag")).collect();
        let mut extra = String::new();
        // Its EntryID, which MAPI opens it by.
        if tags.iter().any(|t| crate::ews::is_tag(t, "0x0FFF"))
            && let Some(it) = self.items.iter().find(|i| i.id == id)
        {
            extra.push_str(&format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0xfff\" PropertyType=\"Binary\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                crate::imap::base64(&super::mapi::entry_id(&it.folder, &it.id))
            ));
        }
        if let Some(at) = self.deferred.given.iter().rev().find(|(i, _)| i == id).map(|(_, at)| at)
            && tags.iter().any(|t| deferred_tag(t))
        {
            extra.push_str(&format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x3fef\" PropertyType=\"SystemTime\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                esc(at)
            ));
        }
        if uris.iter().any(|u| u.attr("FieldURI") == Some("item:IsDraft")) {
            let draft = self.items.iter().find(|i| i.id == id).is_some_and(|i| i.draft);
            extra.push_str(&format!("<t:IsDraft>{draft}</t:IsDraft>"));
        }
        if extra.is_empty() { x } else { x.replacen("</t:Message>", &format!("{extra}</t:Message>"), 1) }
    }

    /// The held messages whose time has come, sent: out of the Outbox into Sent Items, counted
    /// in `sent` and `delivered`. One no longer in the Outbox was cancelled.
    pub(super) fn release_due(&mut self) {
        let now = self.server_now();
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.deferred.held).into_iter().partition(|(_, at)| *at <= now);
        self.deferred.held = later;
        let outbox = self.folders.iter().find(|f| f.owner.is_empty() && f.known.as_deref() == Some("outbox")).map(|f| f.id.clone());
        let sent = self.folders.iter().find(|f| f.owner.is_empty() && f.known.as_deref() == Some("sentitems")).map(|f| f.id.clone());
        for (id, _) in due {
            let Some(it) = self.items.iter_mut().find(|i| i.id == id && Some(&i.folder) == outbox.as_ref()) else {
                // Submitted through MAPI and never called off.
                let given = self.mapi.submitted_raw.iter().find(|(i, _)| *i == id).map(|(_, raw)| raw.clone());
                match given.filter(|_| !self.grommunio.deleting_cancels) {
                    Some(raw) => {
                        self.delivered.push(self.grommunio.delivered(&raw));
                        self.sent.push(raw);
                        self.sent_from.push(String::new());
                    }
                    None => self.deferred.cancelled.push(id),
                }
                continue;
            };
            it.folder = sent.clone().unwrap_or_default();
            it.draft = false;
            it.read = true;
            let raw = it.raw.clone();
            // Submitted through MAPI without saying where its copy goes: Exchange keeps none.
            if !self.grommunio.always_files_sent && self.mapi.submitted.iter().any(|(i, filed)| *i == id && !filed) {
                self.items.retain(|i| i.id != id);
            }
            self.delivered.push(self.grommunio.delivered(&raw));
            self.sent.push(raw);
            self.sent_from.push(String::new());
        }
    }

    /// Whether a message sent for later is answered with a page that isn't EWS (taken all the
    /// same): `deferred.garbled`, counted down. Asked once the request was carried out.
    pub(crate) fn garbles(&mut self, op: &El) -> bool {
        let timed = match op.name.as_str() {
            "CreateItem" => {
                op.attr("MessageDisposition").is_some_and(|d| d.starts_with("Send"))
                    && op.child("Items").is_some_and(|i| i.kids.iter().any(|m| Self::deferred_value(m).is_some()))
            }
            "SendItem" => {
                let mut ids = Vec::new();
                op.all("ItemId", &mut ids);
                ids.iter().filter_map(|i| i.attr("Id")).any(|id| self.deferred.held.iter().any(|(h, _)| h == id))
            }
            _ => false,
        };
        timed && super::super::server::take_one(&mut self.deferred.garbled)
    }
}
