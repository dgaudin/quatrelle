// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Pictures and calendars the page reads by their links.

use super::*;

/// Download a picture a message links to (once the user asked to see pictures).
pub(super) async fn fetch_url(sh: Rcs, url: String) {
    use quatrelle_jmap::Http as _;
    let r = Fetch.send(quatrelle_jmap::Request::get(&url, MAX_PICTURE)).await;
    let e = match r {
        Ok(resp) if (200..300).contains(&resp.status) => Event::Fetched { url, data: Some(resp.body), error: None },
        Ok(resp) => Event::Fetched { url, data: None, error: Some(format!("HTTP {}", resp.status)) },
        Err(e) => Event::Fetched { url, data: None, error: Some(e.to_string()) },
    };
    emit(&sh, e);
}

/// A calendar subscribed to by its link (issue #7), read by the page: only from servers that
/// let web pages read their calendars (CORS); the desktop app reads any.
pub(super) async fn fetch_calendar(sh: Rcs, account: String, calendar: String, url: String) {
    use quatrelle_jmap::Http as _;
    let r = Fetch.send(quatrelle_jmap::Request::get(&url, MAX_CALENDAR)).await;
    let (ics, error) = match r {
        Ok(resp) if (200..300).contains(&resp.status) => (Some(String::from_utf8_lossy(&resp.body).into_owned()), None),
        Ok(resp) => (None, Some(format!("the calendar's server answered HTTP {}", resp.status))),
        Err(_) => (None, Some("the calendar's server doesn't let web pages read it; the desktop app can".to_string())),
    };
    let e = Event::CalendarFetched { account, calendar, ics, etag: String::new(), modified: String::new(), unchanged: false, error };
    emit(&sh, e);
}

/// Largest calendar read in the browser.
pub(super) const MAX_CALENDAR: usize = 20 << 20;
