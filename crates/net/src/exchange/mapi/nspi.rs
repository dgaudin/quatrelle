// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's address book through MAPI over HTTP ([MS-OXCMAPIHTTP] 2.2.5, [MS-OXNSPI]):
//! the one documented way to list it without a name (EWS's `FindPeople` "does not allow for
//! browsing of the GAL"). A page is the rows from the `offset`th ([`Book::page`]); a name's start
//! is looked for where the table is sorted by it ([`Book::beginning`]), for a server that
//! resolves whole addresses only.
//!
//! The same for every server: one that doesn't offer it, or refuses it, is told by what it
//! answers, never by its name, and isn't asked again while the account runs ([`Book::is_off`]).
//!
//! What's hostile: every answer. Read through [`Cut`] ([`table`]), each count checked against
//! what was asked, each text cleaned and cut; the total is only ever a number.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use quatrelle_model::addr::directory::{Colleague, MAX_PEOPLE, PAGE};
use quatrelle_model::search::fold_word;

use super::submit::{Known, Session};
use super::{Cut, Fail, Read, discover};
use crate::NetError;
use crate::ews::Client;

pub mod table;

/// The largest answer taken: a page of people, their texts at most 255 characters each.
const MAX_ANSWER: usize = 1 << 20;
/// A session not asked for this long is left for a new one (the server lets go of it by itself).
const IDLE: Duration = Duration::from_secs(300);

/// What the account's worker knows of its server's address book over MAPI, as long as it runs.
#[derive(Default)]
pub(crate) struct Book {
    url: Option<String>,
    off: bool,
    named: Known,
    open: Option<(Session, Instant)>,
}

impl Book {
    /// Whether the server refused it, and isn't asked again.
    pub(crate) fn is_off(&self) -> bool {
        self.off
    }

    /// The [`PAGE`] people from the `offset`th, sorted as the server sorts them, and how many
    /// there are in all.
    pub(crate) fn page(&mut self, c: &Client, offset: u32) -> Read<(u32, Vec<Colleague>)> {
        self.with(c, |s| {
            let stat = table::Stat { delta: i32::try_from(offset.min(MAX_PEOPLE)).unwrap_or(0), ..Default::default() };
            let (after, people) = table::rows(&s.ask("QueryRows", table::query_rows(&stat, PAGE))?)?;
            let total = after.total.min(MAX_PEOPLE);
            // Past the end, a server answers empty rows.
            let left = usize::try_from(total.saturating_sub(offset)).unwrap_or(usize::MAX);
            Ok((total, people.into_iter().take(left).collect()))
        })
    }

    /// The people whose name begins with `query`, a page at most, and whether there are more.
    pub(crate) fn beginning(&mut self, c: &Client, query: &str) -> Read<(Vec<Colleague>, bool)> {
        self.with(c, |s| {
            let found = s.ask("SeekEntries", table::seek_entries(query))?;
            let Some(at) = table::sought(&found)? else { return Ok((Vec::new(), false)) };
            let (_, people) = table::rows(&s.ask("QueryRows", table::query_rows(&at, PAGE))?)?;
            let q = fold_word(query.trim()).into_owned();
            let listed = people.len();
            let people: Vec<Colleague> = people.into_iter().take_while(|p| fold_word(&p.name).starts_with(&q)).collect();
            let more = people.len() == listed && listed >= usize::try_from(PAGE).unwrap_or(usize::MAX);
            Ok((people, more))
        })
    }

    /// `ask` in a session, the one open or a new one; one let go of meanwhile is opened again,
    /// once. Refused by the server's own word, it's not asked again.
    fn with<T>(&mut self, c: &Client, ask: impl Fn(&mut Session) -> Read<T>) -> Read<T> {
        if self.off {
            return Err(Fail::NotOffered("refused before"));
        }
        let kept = self.open.take().filter(|(_, at)| at.elapsed() < IDLE).map(|(s, _)| s);
        let again = kept.is_some();
        let mut done = self.once(c, kept, &ask);
        // Whatever a session kept a while fails with says nothing of a new one.
        if again && done.is_err() {
            done = self.once(c, None, &ask);
        }
        if let Err(why) = &done {
            // A token refused may only be an old one: it's renewed with the account's.
            self.off = refusal(why) && !(c.signs_with_token() && matches!(why, Fail::Net(NetError::Auth(_))));
            log::info!("mapi: {}: the address book: {why}{}", c.host(), if self.off { "; not asked again" } else { "" });
        }
        done
    }

    fn once<T>(&mut self, c: &Client, kept: Option<Session>, ask: &impl Fn(&mut Session) -> Read<T>) -> Read<T> {
        let mut s = match kept {
            Some(s) => s,
            None => self.bind(c)?,
        };
        let done = catch_unwind(AssertUnwindSafe(|| ask(&mut s))).unwrap_or(Err(Fail::Unreadable("reading it failed unexpectedly")))?;
        self.open = Some((s, Instant::now()));
        Ok(done)
    }

    /// A new session ([MS-OXCMAPIHTTP] 2.2.5.1 `Bind`).
    fn bind(&mut self, c: &Client) -> Read<Session> {
        let url = match &self.url {
            Some(url) => url.clone(),
            None => {
                let xml = c.ask_mapi_address()?;
                self.url.insert(discover::address_book(c.url(), &xml)?).clone()
            }
        };
        let mut s = Session::open(c, &url, &mut self.named, MAX_ANSWER)?;
        let bound = s.ask("Bind", table::bind())?;
        table::bound(&bound)?;
        Ok(s)
    }

    /// Told it's over, as well as can be.
    pub(crate) fn close(&mut self) {
        if let Some((mut s, at)) = self.open.take()
            && at.elapsed() < IDLE
            && let Err(why) = s.ask("Unbind", vec![0; 8])
        {
            log::info!("mapi: Unbind: {why}");
        }
    }
}

/// Whether the server's answer is its last word: it doesn't offer the address book so, or not to
/// this account. The network's failures, and a server that's busy, are not.
fn refusal(why: &Fail) -> bool {
    match why {
        Fail::NotOffered(_) | Fail::Rop { .. } => true,
        // Not that the context was lost, this question too large, or the endpoint stopping
        // ([MS-OXCMAPIHTTP] 2.2.3.3.3).
        Fail::Code(code) => !matches!(code, 1 | 6 | 9 | 10 | 13 | 15 | 17 | 18),
        // `MAPI_E_NO_ACCESS`, `MAPI_E_NO_SUPPORT`, `MAPI_E_LOGON_FAILED`: any other may be this answer's alone.
        Fail::Status(code) | Fail::Error(code) => matches!(code, 0x8007_0005 | 0x8004_0102 | 0x8004_0111),
        // One answer that can't be read says nothing of the next.
        Fail::Unreadable(_) => false,
        Fail::Http(status) => (400..500).contains(status) && !matches!(status, 408 | 429),
        // Refused here alone: EWS took the same sign-in.
        Fail::Net(NetError::Auth(_)) => true,
        Fail::Net(_) => false,
    }
}
