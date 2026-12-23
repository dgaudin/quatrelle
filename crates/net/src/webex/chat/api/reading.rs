// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is read: the spaces and one of them, a space's messages and one of them, its members, the
//! people. Each makes one request; the answers are read by [`super::super::read`].

use quatrelle_model::pim::teams::PEOPLE_FOUND;
use quatrelle_model::pim::webex::assumed::{LIST, PAGE, PEOPLE_AT_ONCE, WHOLE};
use quatrelle_model::pim::webex::{MAX_SPACE_MEMBERS, webex_id_ok};
use serde_json::Value;

use super::{Api, ApiError};
use crate::http::pct;
use crate::teams::sync::rfc3339;
use crate::webex::Pages;

/// The most pages read of a listing of spaces.
pub(in crate::webex::chat) const LIST_PAGES: usize = 10;
/// The most bytes of the ids of people asked for at once: an address has an end.
const IDS_BYTES: usize = 6_000;

/// The last millisecond of the year 9999: an address takes no later one.
const LAST_TIME: i64 = 253_402_300_799_999;

/// Rows as Webex gives them, and whether it has more than these.
#[derive(Debug, Default)]
pub(in crate::webex::chat) struct Rows {
    pub(in crate::webex::chat) items: Vec<Value>,
    pub(in crate::webex::chat) more: bool,
}

/// The people asked for.
pub(in crate::webex::chat) enum Asked<'a> {
    /// Those of these ids: as many of the first as one request takes ([`at_once`]).
    Of(&'a [String]),
    /// Those whose name begins so.
    Named(&'a str),
    /// The one with this address.
    At(&'a str),
}

/// How many of the first `ids` one request takes.
pub(in crate::webex::chat) fn at_once(ids: &[String]) -> usize {
    let mut bytes = 0usize;
    ids.iter()
        .take(PEOPLE_AT_ONCE)
        .take_while(|id| {
            bytes = bytes.saturating_add(id.len()).saturating_add(3);
            bytes <= IDS_BYTES
        })
        .count()
}

/// The listing of the spaces, the most recently active first: `whole`, for all of them.
pub(in crate::webex::chat) fn listing(whole: bool) -> Pages {
    Pages::new(&format!("rooms?sortBy=lastactivity&max={}", if whole { WHOLE } else { LIST }), LIST_PAGES)
}

/// `id`, as it goes in an address.
pub(super) fn step(id: &str) -> Result<String, ApiError> {
    if webex_id_ok(id) { Ok(pct(id)) } else { Err(ApiError::Damaged) }
}

impl Api {
    /// The next page of a listing of the spaces ([`listing`]): after it, `pages` says whether there is
    /// another, and whether Webex named one that isn't.
    pub(in crate::webex::chat) fn spaces(&mut self, pages: &mut Pages) -> Result<Vec<Value>, ApiError> {
        match self.client.page(pages) {
            None => Ok(Vec::new()),
            Some(page) => Ok(page?.items),
        }
    }

    pub(in crate::webex::chat) fn space(&mut self, id: &str) -> Result<Value, ApiError> {
        Ok(self.client.get(&format!("rooms/{}", step(id)?))?.body)
    }

    /// The newest messages of `chat`, or the newest created before `before`: a page of them.
    pub(in crate::webex::chat) fn messages(&mut self, chat: &str, before: Option<i64>) -> Result<Rows, ApiError> {
        let before = before.map(|at| format!("&before={}", pct(&rfc3339(at.clamp(0, LAST_TIME))))).unwrap_or_default();
        self.one_page(&format!("messages?roomId={}&max={PAGE}{before}", step(chat)?))
    }

    pub(in crate::webex::chat) fn message(&mut self, id: &str) -> Result<Value, ApiError> {
        Ok(self.client.get(&format!("messages/{}", step(id)?))?.body)
    }

    /// The members of `chat`, as many as are kept.
    pub(in crate::webex::chat) fn members(&mut self, chat: &str) -> Result<Rows, ApiError> {
        self.one_page(&format!("memberships?roomId={}&max={MAX_SPACE_MEMBERS}", step(chat)?))
    }

    pub(in crate::webex::chat) fn people(&mut self, asked: &Asked) -> Result<Rows, ApiError> {
        let which = match asked {
            Asked::Of(ids) => {
                let ids: Vec<String> = ids.iter().take(at_once(ids)).map(|id| step(id)).collect::<Result<_, _>>()?;
                format!("id={}", ids.join(","))
            }
            Asked::Named(name) => format!("displayName={}&max={PEOPLE_FOUND}", pct(name)),
            Asked::At(address) => format!("email={}&max={PEOPLE_FOUND}", pct(address)),
        };
        self.one_page(&format!("people?{which}"))
    }

    fn one_page(&mut self, path: &str) -> Result<Rows, ApiError> {
        let mut pages = Pages::new(path, 1);
        let items = self.spaces(&mut pages)?;
        Ok(Rows { items, more: pages.more() || pages.odd.is_some() })
    }
}
