// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a Webex message's text: each with the hostile input it guards against.

use quatrelle_model::pim::teams::{Block, BlockKind, MAX_BLOCKS, MAX_MENTIONS, Run};
use quatrelle_model::pim::webex::assumed::{EVERYONE, LONGEST};

use super::*;
use crate::{Typed, teams_compose_typed, teams_typed};

mod reading;
mod writing;

const ANA: &str = "UEVPUExFL0FuYQ==";
const KARIM: &str = "UEVPUExFL0thcmlt";

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

fn plain(text: &str) -> WebexText {
    webex_text(&WebexBody { text: Some(text), ..WebexBody::default() })
}

fn html(html: &str, people: &[&str]) -> WebexText {
    webex_text(&WebexBody { html: Some(html), people: &ids(people), ..WebexBody::default() })
}

fn markdown(markdown: &str, people: &[&str], everyone: bool) -> WebexText {
    webex_text(&WebexBody { markdown: Some(markdown), people: &ids(people), everyone, ..WebexBody::default() })
}

fn runs(t: &WebexText) -> Vec<&Run> {
    t.body.blocks.iter().flat_map(|b| &b.runs).collect()
}

/// The words mentioning someone, and whom.
fn mentioned(t: &WebexText) -> Vec<(&str, &str)> {
    let whose = |id| t.mentions.iter().find(|m| m.id == id).and_then(|m| m.user_id.as_deref());
    runs(t).into_iter().filter_map(|r| Some((r.text.as_str(), whose(r.mention?)?))).collect()
}

/// `text` without its white space, each character in its look.
fn looks(t: &ChatText) -> Vec<(char, bool, bool)> {
    let runs = t.blocks.iter().flat_map(|b| &b.runs);
    runs.flat_map(|r| r.text.chars().map(|c| (c, r.bold, r.italic))).filter(|(c, ..)| !c.is_whitespace()).collect()
}

/// What the box holds, as it is sent.
fn sent(typed: &Typed) -> WebexOut {
    let (body, mentions) = teams_compose_typed(typed);
    webex_write(&body, &mentions).unwrap()
}
