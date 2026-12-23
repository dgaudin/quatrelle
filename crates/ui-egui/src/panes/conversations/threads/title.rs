// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A thread being begun: its title typed over the box ([`field`]), then what the box holds goes with
//! it ([`way`]), and comes back with it when it is refused ([`put_back`]). Neither in a thread nor in
//! an answer.
//!
//! Not written yet: no box has a title.

use egui::Ui;
use serde_json::{Map, Value};

use super::super::writing::ChatDraft;
use crate::theme::Tokens;

/// The field of the title over the box of `d`, while a thread is being begun; `d.title` is `None`
/// again once it is dropped.
pub(in super::super) fn field(_ui: &mut Ui, _t: &Tokens, _d: &mut ChatDraft) {}

/// What `params`, a message's (`text`, `mentions`; the files are `d.parts`), are asked with to begin the
/// thread called `d.title`, and the verb that asks it: `startThread`, or `attach` for one file alone.
/// None, and why said under the box, when it can't go so. Called only with a title.
pub(in super::super) fn way(_d: &mut ChatDraft, _params: Map<String, Value>) -> Option<(&'static str, Map<String, Value>)> {
    None
}

/// The title of what was refused, back over the box unless another is being typed.
pub(in super::super) fn put_back(d: &mut ChatDraft, params: &Value) {
    let title = params.get("title").and_then(Value::as_str).map(str::to_string);
    d.title = d.title.take().or(title);
}
