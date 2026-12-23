// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Links to the Webex application, made here from an address that was checked, for a click: never one
//! a message carries. An address that isn't plainly one makes no link, so that nothing it holds is read
//! by the application as something else to do.

/// The longest address, in bytes.
const MAX_ADDRESS: usize = 254;

/// What the application is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppLink {
    /// The conversation with someone.
    Im,
    /// A call to them.
    Call,
}

impl AppLink {
    fn head(self) -> &'static str {
        match self {
            AppLink::Im => "webexteams://im?email=",
            AppLink::Call => "webexteams://meet?sip=",
        }
    }
}

/// Whether `address` is plainly someone's address: letters, digits and `.`, `_`, `-`, `+`, `'` before
/// one `@`, then a domain of two names at least. Anything else is refused, though a server may take it.
pub fn webex_address_ok(address: &str) -> bool {
    let Some((who, domain)) = address.split_once('@') else { return false };
    let named = |name: &str| (1..=63).contains(&name.len()) && !name.starts_with('-') && !name.ends_with('-');
    address.len() <= MAX_ADDRESS
        && (1..=64).contains(&who.len())
        && who.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+' | b'\''))
        && domain.contains('.')
        && domain.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        && domain.split('.').all(named)
}

/// The link that opens the conversation with `address`, or calls it, in the Webex application; none for
/// what isn't an address ([`webex_address_ok`]).
pub fn app_link(to: AppLink, address: &str) -> Option<String> {
    if !webex_address_ok(address) {
        return None;
    }
    // A `+` would be read as a space; a quote has no business in what a system hands over.
    let address = address.replace('+', "%2B").replace('\'', "%27");
    Some(format!("{}{address}", to.head()))
}

/// The address in a link that [`app_link`] makes, to the letter; none for any other link.
pub fn app_address(link: &str) -> Option<String> {
    [AppLink::Im, AppLink::Call].into_iter().find_map(|to| {
        let address = link.strip_prefix(to.head())?.replace("%2B", "+").replace("%27", "'");
        app_link(to, &address).filter(|made| made == link).map(|_| address)
    })
}

/// Whether `link` is one that [`app_link`] makes, to the letter: checked again where it is opened.
pub fn app_link_ok(link: &str) -> bool {
    app_address(link).is_some()
}
