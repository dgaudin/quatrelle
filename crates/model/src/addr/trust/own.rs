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
//! names for the service looked for (`caldav.hoster.example`, [`Service`]), or on a site the user
//! allowed. An address on a subdomain (`ana@eu.corp.example`) has the same of the domain above it:
//! `corp.example`, and the hosts it names for the service (`mail.corp.example`).

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, Ipv6Addr};

use super::{SHARED_SUFFIXES, site, url_host};

/// What an address is looked for: each service has its own names among a provider's hosts, so that
/// a neighbour who could take one (`calendar.hoster.example`) isn't the account's for the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// Calendars and address books (CalDAV, CardDAV).
    Dav,
    /// Exchange Web Services, and Autodiscover that names them.
    Exchange,
    /// JMAP: its session, and the addresses the session names.
    Jmap,
}

/// The first labels a provider gives the servers of its mail, beside the one the account has and
/// under the domain they share: any service may be on them (`mail.hoster.example/SOGo/dav` beside
/// `imap.hoster.example`). A customer's host there is named for the customer (`vps123456`,
/// `customer`), never one of these, nor one of [`Service::labels`].
const MAIL: [&str; 3] = ["imap", "mail", "smtp"];

impl Service {
    /// The first labels a provider gives this service's servers: the origin's list, sorted by
    /// service, with the names hosted Exchange gives its own (`exchange`, `ews`, `outlook`,
    /// `owa`) and those JMAP's have (`api`, `jmap`).
    fn labels(self) -> &'static [&'static str] {
        match self {
            Service::Dav => &["caldav", "calendar", "carddav", "contacts", "dav", "sync", "webdav"],
            Service::Exchange => &["autodiscover", "ews", "exchange", "outlook", "owa"],
            Service::Jmap => &["api", "jmap"],
        }
    }

    /// Whether a provider's host whose first label is `label` is one of this service's.
    fn names(self, label: &str) -> bool {
        MAIL.contains(&label) || self.labels().contains(&label)
    }
}

/// The hosts an account's credentials may go to when discovery names them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// The address's domain.
    domain: Option<String>,
    /// The registrable domain the address's is under, when it is on a subdomain.
    above: Option<String>,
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
    /// The address's domain: every host under it is the account's. Of the registrable domain above
    /// it (`corp.example` for `eu.corp.example`), only itself and the hosts it names for the
    /// service looked for: at a host that gives its customers a subdomain each, the others are
    /// someone else's.
    pub(super) fn domain(&mut self, domain: &str) {
        self.domain = host_of(domain);
        self.above = self.domain.as_deref().map(site).filter(|s| self.domain.as_ref() != Some(s));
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

    /// Whether this host (or URL's) is the account's own, where `service` was looked for.
    pub fn allows(&self, host: &str, service: Service) -> bool {
        self.takes(host, Some(service))
    }

    /// [`Own::allows`]; without a service, no host named for one.
    fn takes(&self, host: &str, service: Option<Service>) -> bool {
        let Some(h) = host_of(host) else { return false };
        if self.accepted.contains(&site(&h)) || self.servers.contains(&h) {
            return true;
        }
        if self.domain.as_deref().is_some_and(|d| h == d || h.strip_suffix(d).is_some_and(|r| r.ends_with('.'))) {
            return true;
        }
        let of_service = |label: &str| service.is_some_and(|s| s.names(label));
        self.servers
            .iter()
            .filter_map(|s| provider_domain(s))
            .chain(self.above.as_deref())
            .any(|p| h == p || h.strip_suffix(p).and_then(|r| r.strip_suffix('.')).is_some_and(of_service))
    }
}

/// The hosts a redirect may carry a request's credentials to, besides the one the request was
/// made for: none (the default), the account's own for one service ([`super::Trust::own_hosts`]),
/// or every host of one site ([`OwnHosts::on_site`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnHosts {
    own: Own,
    service: Option<Service>,
}

impl OwnHosts {
    pub(super) fn new(own: Own, service: Service) -> OwnHosts {
        OwnHosts { own, service: Some(service) }
    }

    /// Every host on the site of `host_or_url`: for the API of a company alone on its site, where
    /// nobody can rent a host (Microsoft Graph's, Webex's). Never for a server of the user's.
    pub fn on_site(host_or_url: &str) -> OwnHosts {
        let mut own = Own::default();
        own.accept(host_or_url);
        OwnHosts { own, service: None }
    }

    /// Whether the credentials may go along to this host (or URL's).
    pub fn allows(&self, host: &str) -> bool {
        self.own.takes(host, self.service)
    }
}

#[cfg(test)]
mod tests {
    use super::Service::{Dav, Exchange, Jmap};
    use super::*;

    const EVERY: [Service; 3] = [Dav, Exchange, Jmap];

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
            assert!(EVERY.iter().all(|s| !o.allows(host, *s)), "{host}");
        }
        for host in [
            "ssl0.hoster.example",
            "SSL0.Hoster.Example.",
            "https://ssl0.hoster.example/dav/",
            "hoster.example",
            "mail.hoster.example",
            "imap.hoster.example",
            "studio.example",
            "dav.studio.example",
            "a.b.studio.example",
        ] {
            assert!(EVERY.iter().all(|s| o.allows(host, *s)), "{host}");
        }
        assert!(!o.allows("notstudio.example", Dav), "a name that only ends the same");
    }

    /// A host named for a service is the account's where that service was looked for, and a
    /// neighbour's like any other for the rest: who can take `calendar.hoster.example` gets no
    /// Exchange password with it.
    #[test]
    fn a_host_named_for_a_service_is_the_accounts_for_it_alone() {
        let o = own("studio.example", &["ssl0.hoster.example"], &[]);
        for (service, labels) in [
            (Dav, ["caldav", "calendar", "carddav", "contacts", "dav", "sync", "webdav"].as_slice()),
            (Exchange, &["autodiscover", "ews", "exchange", "outlook", "owa"]),
            (Jmap, &["api", "jmap"]),
        ] {
            for label in labels {
                let host = format!("{label}.hoster.example");
                for s in EVERY {
                    assert_eq!(o.allows(&host, s), s == service, "{host}, looking for {s:?}");
                }
            }
        }
    }

    #[test]
    fn a_provider_domain_is_never_a_public_suffix_nor_a_tenants_neighbour() {
        // A server that is itself a registrable domain: its own service hosts.
        assert!(own("", &["hoster.example"], &[]).allows("caldav.hoster.example", Dav));
        assert!(!own("", &["hoster.example"], &[]).allows("vps123456.hoster.example", Dav));
        // Under a public suffix that anyone registers under (the list's private part).
        let pages = own("", &["mail.someone.github.io"], &[]);
        assert!(pages.allows("someone.github.io", Dav) && pages.allows("caldav.someone.github.io", Dav));
        assert!(!own("", &["someone.github.io"], &[]).allows("caldav.github.io", Dav));
        assert!(!own("", &["someone.github.io"], &[]).allows("other.github.io", Dav));
        // Microsoft 365 tenants are each someone else, for a server and for an address.
        let tenant = own("contoso.onmicrosoft.com", &["contoso.onmicrosoft.com"], &[]);
        assert!(EVERY.iter().all(|s| !tenant.allows("mail.onmicrosoft.com", *s) && !tenant.allows("autodiscover.onmicrosoft.com", *s)));
        // IP addresses and single labels: only themselves.
        let lan = own("", &["192.0.2.10", "[2001:db8::1]", "exchange01"], &[]);
        assert!(lan.allows("192.0.2.10", Dav) && lan.allows("2001:db8::1", Dav) && lan.allows("exchange01", Exchange));
        assert!(!lan.allows("192.0.2.11", Dav) && !lan.allows("caldav.0.2.10", Dav) && !lan.allows("mail.exchange01", Exchange));
    }

    /// An address on a subdomain has its servers on the domain above it as often as on its own (a
    /// university's, a group's): the hosts that domain names for the service, not its others.
    #[test]
    fn the_domain_above_an_addresss_names_its_servers_too() {
        let o = own("eu.corp.example", &[], &[]);
        assert!(o.allows("mail.corp.example", Exchange) && o.allows("autodiscover.corp.example", Exchange) && o.allows("corp.example", Exchange));
        assert!(o.allows("caldav.corp.example", Dav) && o.allows("mail.corp.example", Dav) && o.allows("dav.eu.corp.example", Dav));
        for host in ["fr.corp.example", "vps123456.corp.example", "mail.fr.corp.example", "caldav.corp.example"] {
            assert!(!o.allows(host, Exchange), "{host}");
        }
        assert!(own("a.b.corp.example", &[], &[]).allows("mail.corp.example", Exchange), "however deep");
        assert!(!own("someone.github.io", &[], &[]).allows("mail.github.io", Exchange), "never a public suffix");
    }

    #[test]
    fn a_site_allowed_is_the_accounts_whole() {
        let o = own("studio.example", &["ssl0.hoster.example"], &["hoster.example"]);
        assert!(o.allows("vps123456.hoster.example", Dav));
        assert!(!Own::default().allows("vps123456.hoster.example", Dav));
        assert!(!Own::default().allows("", Dav), "an empty host is nobody's");
    }

    #[test]
    fn a_redirect_goes_to_the_accounts_hosts_or_one_site() {
        assert!(!OwnHosts::default().allows("studio.example") && !OwnHosts::default().allows(""));
        let own = OwnHosts::new(own("studio.example", &["ssl0.hoster.example"], &[]), Jmap);
        assert!(own.allows("jmap.hoster.example") && !own.allows("caldav.hoster.example") && !own.allows("vps123456.hoster.example"));
        let graph = OwnHosts::on_site("https://graph.vendor.example/v1.0");
        assert!(graph.allows("files.vendor.example") && graph.allows("vendor.example") && !graph.allows("vendor.example.evil.example"));
    }
}
