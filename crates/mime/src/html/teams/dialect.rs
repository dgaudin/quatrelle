// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whose HTML the chat reader reads. Teams has elements of its own (`at`, `emoji`, `attachment`) and
//! pictures; Webex has neither here: a picture is what it says it shows, and a mention is known by
//! whose it is, not by its element's name.

use html5ever::tokenizer::Tag;
use quatrelle_model::pim::teams::{ChatText, MAX_MENTIONS};
use quatrelle_model::pim::webex::{MAX_SPACE_MEMBERS, MAX_WRITTEN, assumed};

use super::{is_void, read, starts_block};

#[derive(Clone, Copy)]
pub(super) enum Dialect<'a> {
    /// A Teams message, by its chat's id and its own.
    Teams { chat: &'a str, message: &'a str },
    /// A Webex message, by the ids of the people it says it mentions, and whether it says everyone.
    Webex { people: &'a [String], everyone: bool },
}

impl<'a> Dialect<'a> {
    pub(super) fn is_teams(self) -> bool {
        matches!(self, Dialect::Teams { .. })
    }

    /// Whose mention `tag` is, when it means nothing else to the reader; none once `found`
    /// are [`MAX_MENTIONS`].
    pub(super) fn mentioned(self, tag: &Tag, found: usize) -> Option<&'a str> {
        let Dialect::Webex { people, everyone } = self else { return None };
        let name: &str = &tag.name;
        if found >= MAX_MENTIONS || starts_block(name) || is_void(name) {
            return None;
        }
        let people = people.get(..MAX_SPACE_MEMBERS).unwrap_or(people);
        tag.attrs.iter().find_map(|a| assumed::mentioned(&a.value, people, everyone))
    }
}

/// A Webex message's HTML as its text, at most [`MAX_WRITTEN`] bytes read and kept, and whose each of its
/// mentions is: a run's `mention` is its place in that list. No picture of it is offered.
///
/// The caller guards it, as [`teams_html`](super::teams_html).
pub(crate) fn webex_html(html: &str, people: &[String], everyone: bool) -> (ChatText, Vec<String>) {
    read(html, Dialect::Webex { people, everyone }, MAX_WRITTEN)
}
