// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's answers read into the common types: a space, a message, a member. All of it is hostile: ids
//! are checked, names and titles put on one line, dates bounded, and what can't be read is left out
//! alone, the rest of its page kept. Not written yet.

use quatrelle_model::pim::webex::{AppLink, app_link, app_link_ok, webex_id_ok};
use serde_json::Value;

use crate::webex::{API, next_page_of};

/// The most texts of an answer looked at by [`fuzz_answers`].
const LOOKED: usize = 1_000;

/// An answer of Webex's as hostile JSON (the `webex_chat` fuzz target): what of it passes for an id
/// stays one step of an address of the API, and an address that makes a link makes one that is opened.
/// `Err` says what doesn't hold.
pub fn fuzz_answers(data: &[u8]) -> Result<(), String> {
    let Ok(v) = serde_json::from_slice::<Value>(data) else { return Ok(()) };
    let (mut left, mut looked) = (vec![&v], 0);
    while let Some(v) = left.pop().filter(|_| looked < LOOKED) {
        looked += 1;
        match v {
            Value::Array(items) => left.extend(items),
            Value::Object(fields) => left.extend(fields.values()),
            Value::String(text) => {
                let address = format!("{API}/{text}");
                if webex_id_ok(text) && next_page_of(API, &address, &format!("<{address}>; rel=\"next\"")).as_deref() != Some(&address) {
                    return Err(format!("an id that isn't one step of an address: {text:?}"));
                }
                for to in [AppLink::Im, AppLink::Call] {
                    if let Some(link) = app_link(to, text).filter(|link| !app_link_ok(link) || link.matches(['&', '=', '?', '#', ' ']).count() != 2) {
                        return Err(format!("a link to the application that says more: {link:?}"));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
