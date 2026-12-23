// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written: a message posted, its words changed, it deleted. Each makes one request. A post goes
//! once: whatever answer to it can't be read, it may have been done ([`ApiError::Unconfirmed`]).

use quatrelle_mime::rich::webex::WebexOut;
use serde_json::{Value, json};

use super::reading::step;
use super::{Api, ApiError};
use crate::webex::CallError;

/// Where a message goes.
#[derive(Clone, Copy, Debug)]
pub(in crate::webex::chat) enum To<'a> {
    Space(&'a str),
    /// The one-to-one conversation with someone, by their id or their address: made if there is none.
    Person(&'a str),
    Address(&'a str),
}

/// The words of a message, as their field.
fn words(body: &mut Value, out: &WebexOut) {
    body[if out.markdown { "markdown" } else { "text" }] = json!(out.words);
}

/// Done, whatever Webex said of it.
fn done(r: Result<Value, CallError>) -> Result<Value, ApiError> {
    match r {
        Err(CallError::Unreadable) => Ok(Value::Null),
        r => Ok(r?),
    }
}

impl Api {
    /// `out` posted, as an answer to `parent` when there is one: the message, as Webex has it.
    pub(in crate::webex::chat) fn post(&mut self, to: To, out: &WebexOut, parent: Option<&str>) -> Result<Value, ApiError> {
        let mut body = match to {
            To::Space(id) => json!({"roomId": id}),
            To::Person(id) => json!({"toPersonId": id}),
            To::Address(address) => json!({"toPersonEmail": address}),
        };
        words(&mut body, out);
        if let Some(parent) = parent {
            body["parentId"] = json!(parent);
        }
        match self.client.post("messages", &body) {
            Err(CallError::Unreadable | CallError::TooBig) => Err(ApiError::Unconfirmed),
            r => Ok(r?.body),
        }
    }

    /// The words of `message`, of the space `chat`, are now `out`: the message, as Webex has it (`null`:
    /// it didn't say).
    pub(in crate::webex::chat) fn put(&mut self, chat: &str, message: &str, out: &WebexOut) -> Result<Value, ApiError> {
        let mut body = json!({"roomId": chat});
        words(&mut body, out);
        done(self.client.put(&format!("messages/{}", step(message)?), &body).map(|a| a.body))
    }

    pub(in crate::webex::chat) fn delete(&mut self, message: &str) -> Result<(), ApiError> {
        done(self.client.delete(&format!("messages/{}", step(message)?)).map(|a| a.body)).map(drop)
    }
}
