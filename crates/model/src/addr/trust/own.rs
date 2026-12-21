// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The hosts that are an account's own, for addresses discovery finds (GHSA-fqq8-f723-24r4).
//!
//! A site is a registrable domain, and at a shared host anyone may rent a host on the account's:
//! `vps123456.hoster.example` beside the mail server `ssl0.hoster.example`. An address a server or
//! a DNS answer chooses (a CalDAV principal or home, an Exchange address Autodiscover names, the
//! URLs of a JMAP session) gets the credentials only on a host of the account's own: one under the
//! address's domain, one of its servers, the domain its mail server is under, or a host that domain
//! names for a mail service (`caldav.hoster.example`), or on a site the user allowed.

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, Ipv6Addr};

use super::{SHARED_SUFFIXES, site, url_host};

/// The first labels a provider gives the servers of a mail service beside its mail server, under
/// the domain they share (`caldav.hoster.example` beside `ssl0.hoster.example`): the origin's
/// list, and the names hosted Exchange gives its EWS server (`exchange`, `ews`, `outlook`,
/// `owa`). A customer's host there is named for the customer (`vps123456`, `customer`), never one
/// of these.
const SERVICES: [&str; 15] = [
    "autodiscover",
    "caldav",
    "calendar",
    "carddav",
    "contacts",
    "dav",
    "ews",
    "exchange",
    "imap",
    "mail",
    "outlook",
    "owa",
    "smtp",
    "sync",
    "webdav",
];

/// The hosts an account's credentials may go to when discovery names them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// The address's domain.
    domain: Option<String>,
    /// The account's servers, each as it was set or kept.
    servers: BTreeSet<String>,
    /// The sites the user allowed: all of their hosts are the account's.
    accepted: BTreeSet<String>,
}

/// A host or URL's host, in lower case without a trailing dot; `None` if unreadable.
fn host_of(host_or_url: &str) -> Option<String> {
    url_host(host_or_url).map(|h| h.trim_end_matches('.').to_ascii_lowercase()).filter(|h| !h.is_empty())
}

/// The domain a server shares with its provider's other servers: the one its name is under
/// (`hoster.example` for `ssl0.hoster.example`), or the server's own name when it is a
/// registrable domain itself. None for an IP address, a single label, a public suffix or a
/// tenant of [`SHARED_SUFFIXES`] (each tenant is someone else).
fn provider_domain(server: &str) -> Option<&str> {
    if server.starts_with('[') || server.parse::<Ipv4Addr>().is_ok() || server.parse::<Ipv6Addr>().is_ok() {
        return None;
    }
    let registrable = |d: &str| psl::domain_str(d).is_some() && !SHARED_SUFFIXES.iter().any(|s| d == *s || d.ends_with(&format!(".{s}")));
    match server.split_once('.').map(|(_, p)| p) {
        Some(p) if registrable(p) => Some(p),
        _ if registrable(server) => Some(server),
        _ => None,
    }
}

impl Own {
    /// The address's domain: every host under it is the account's.
    pub(super) fn domain(&mut self, domain: &str) {
        self.domain = host_of(domain);
    }

    /// A server of the account's (a host, or a URL).
    pub(super) fn server(&mut self, host_or_url: &str) {
        if let Some(h) = host_of(host_or_url) {
            self.servers.insert(h);
        }
    }

    /// A site the user allowed (a host or URL on it).
    pub(super) fn accept(&mut self, host_or_url: &str) {
        if let Some(h) = host_of(host_or_url) {
            self.accepted.insert(site(&h));
        }
    }

    /// Whether this host (or URL's) is the account's own.
    pub fn allows(&self, host: &str) -> bool {
        let Some(h) = host_of(host) else { return false };
        if self.accepted.contains(&site(&h)) || self.servers.contains(&h) {
            return true;
        }
        if self.domain.as_deref().is_some_and(|d| h == d || h.strip_suffix(d).is_some_and(|r| r.ends_with('.'))) {
            return true;
        }
        self.servers
            .iter()
            .filter_map(|s| provider_domain(s))
            .any(|p| h == p || h.strip_suffix(p).and_then(|r| r.strip_suffix('.')).is_some_and(|label| SERVICES.contains(&label)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(domain: &str, servers: &[&str], accepted: &[&str]) -> Own {
        let mut o = Own::default();
        o.domain(domain);
        servers.iter().for_each(|s| o.server(s));
        accepted.iter().for_each(|a| o.accept(a));
        o
    }

    #[test]
    fn a_neighbour_at_a_shared_host_is_not_the_accounts() {
        let o = own("studio.example", &["ssl0.hoster.example", "https://ssl0.hoster.example:8443/jmap"], &[]);
        for host in [
            "vps123456.hoster.example",
            "customer.hoster.example",
            "caldav.vps123456.hoster.example",
            "evil-hoster.example",
            "hoster.example.evil.example",
        ] {
            assert!(!o.allows(host), "{host}");
        }
        for host in [
            "ssl0.hoster.example",
            "SSL0.Hoster.Example.",
            "https://ssl0.hoster.example/dav/",
            "hoster.example",
            "caldav.hoster.example",
            "carddav.hoster.example",
            "dav.hoster.example",
            "mail.hoster.example",
            "autodiscover.hoster.example",
            "exchange.hoster.example",
            "owa.hoster.example",
            "studio.example",
            "dav.studio.example",
            "a.b.studio.example",
        ] {
            assert!(o.allows(host), "{host}");
        }
        assert!(!o.allows("notstudio.example"), "a name that only ends the same");
    }

    #[test]
    fn a_provider_domain_is_never_a_public_suffix_nor_a_tenants_neighbour() {
        // A server that is itself a registrable domain: its own service hosts.
        assert!(own("", &["hoster.example"], &[]).allows("caldav.hoster.example"));
        // Under a public suffix that anyone registers under (the list's private part).
        let pages = own("", &["mail.someone.github.io"], &[]);
        assert!(pages.allows("someone.github.io") && pages.allows("caldav.someone.github.io"));
        assert!(!own("", &["someone.github.io"], &[]).allows("caldav.github.io"));
        assert!(!own("", &["someone.github.io"], &[]).allows("other.github.io"));
        // Microsoft 365 tenants are each someone else.
        let tenant = own("", &["contoso.onmicrosoft.com"], &[]);
        assert!(!tenant.allows("mail.onmicrosoft.com") && !tenant.allows("caldav.onmicrosoft.com"));
        // IP addresses and single labels: only themselves.
        let lan = own("", &["192.0.2.10", "[2001:db8::1]", "exchange01"], &[]);
        assert!(lan.allows("192.0.2.10") && lan.allows("2001:db8::1") && lan.allows("exchange01"));
        assert!(!lan.allows("192.0.2.11") && !lan.allows("caldav.0.2.10") && !lan.allows("mail.exchange01"));
    }

    #[test]
    fn a_site_allowed_is_the_accounts_whole() {
        let o = own("studio.example", &["ssl0.hoster.example"], &["hoster.example"]);
        assert!(o.allows("vps123456.hoster.example"));
        assert!(!Own::default().allows("vps123456.hoster.example"));
        assert!(!Own::default().allows(""), "an empty host is nobody's");
    }
}
