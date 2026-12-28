// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An organisation's own sign-in page (OpenID Connect) found from an address: which hosts may be
//! one, and what the window says of it before the browser opens there.
//!
//! What is hostile here: the page's address, which whoever answers for the domain's mail server
//! chose. What is protected: the choice of the person asked to sign in there. The host is shown
//! whole and in ASCII (a name written with look-alike letters shows as the `xn--…` it is), and
//! one off the address's own domain says so.

use std::collections::BTreeSet;

use super::trust::{site, url_host};
use crate::lookalike::imitates;

/// The application (client) ID offered for a page found: no server says it, and it's the one the
/// documentation gives administrators.
pub const OIDC_CLIENT_ID: &str = "quatrelle";

/// Whether a host is a name of a server on a network with names: ASCII letters, digits and
/// hyphens in at least two labels, the last starting with a letter. Neither this computer's
/// (`localhost`) nor an address in figures, however it's written (`127.1`, `0x7f.1`, `[::1]`).
pub fn named_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let label = |l: &&str| {
        !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let last = labels.last().copied().unwrap_or_default();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(label)
        && last.starts_with(|c: char| c.is_ascii_alphabetic())
        && !last.eq_ignore_ascii_case("localhost")
}

/// Whether a host is Microsoft's own: its accounts sign in with Microsoft (Graph, or IMAP's
/// browser sign-in), never on a page found this way.
pub fn microsoft_host(host: &str) -> bool {
    const MICROSOFT: [&str; 12] = [
        "microsoftonline.com",
        "microsoftonline.us",
        "microsoftonline.cn",
        "microsoftonline.de",
        "microsoftonline-p.com",
        "microsoft.com",
        "microsoft.us",
        "windows.net",
        "windows-ppe.net",
        "office.com",
        "office365.com",
        "live.com",
    ];
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    MICROSOFT.iter().any(|m| h == *m || h.strip_suffix(m).is_some_and(|r| r.ends_with('.')))
}

/// A sign-in page as the window shows it before the browser opens there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageShown {
    /// Its host, whole, in lower case and in ASCII.
    pub host: String,
    /// The domain of the address, when the page isn't on it: usual (an organisation's sign-in is
    /// often elsewhere), and said all the same.
    pub off: Option<String>,
    /// The page's name is made to look like that domain.
    pub imitates: bool,
}

/// What the window says of the page `issuer` for the account `email`: `None` when its host isn't
/// plain ASCII or can't be read, and so can't be shown for what it is.
pub fn page_shown(email: &str, issuer: &str) -> Option<PageShown> {
    let host = url_host(issuer).filter(|h| h.is_ascii())?.trim_end_matches('.').to_ascii_lowercase();
    let domain = email.trim().rsplit_once('@').map(|(_, d)| d.trim_end_matches('.').to_ascii_lowercase()).unwrap_or_default();
    if host.is_empty() || !domain.is_empty() && site(&host) == site(&domain) {
        return (!host.is_empty()).then_some(PageShown { host, off: None, imitates: false });
    }
    let known: BTreeSet<String> = [domain.clone(), site(&domain)].into_iter().filter(|d| !d.is_empty()).collect();
    let imitates = imitates(&host, &known).is_some() || imitates(&site(&host), &known).is_some();
    Some(PageShown { host, off: Some(domain), imitates })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name is one; this computer and an address in figures, in any of the ways a resolver
    /// takes them, are not.
    #[test]
    fn a_host_in_figures_or_this_computer_is_no_name() {
        for name in ["auth.example.org", "mail.example.org", "xn--bcher-kva.example.org", "a-b.example.org", "example.org", "AUTH.Example.ORG"] {
            assert!(named_host(name), "{name}");
        }
        for other in [
            "",
            "localhost",
            "mail.localhost",
            "exchange01",
            "127.0.0.1",
            "127.1",
            "0x7f.1",
            "1.0x7f",
            "2130706433",
            "192.0.2.7",
            "[::1]",
            "::1",
            "auth..example.org",
            ".example.org",
            "auth.example.org.",
            "-auth.example.org",
            "аuth.example.org",
            "auth.example.org\\",
            "auth example.org",
            "auth_1.example.org",
        ] {
            assert!(!named_host(other), "{other}");
        }
        assert!(!named_host(&format!("{}.example.org", "a".repeat(64))));
        assert!(!named_host(&format!("{}example.org", "a.".repeat(130))));
    }

    /// Microsoft's sign-in hosts are told, and a name that only ends like one isn't.
    #[test]
    fn microsoft_hosts_are_told() {
        for h in ["login.microsoftonline.com", "LOGIN.Windows.NET", "sts.windows.net.", "login.partner.microsoftonline.cn", "outlook.office365.com"] {
            assert!(microsoft_host(h), "{h}");
        }
        for h in ["auth.example.org", "notwindows.net", "login.microsoftonline.com.example.org", ""] {
            assert!(!microsoft_host(h), "{h}");
        }
    }

    /// The page's host is shown whole; on the address's site nothing is added, off it the
    /// address's domain is named, and a name made to look like it is said to be.
    #[test]
    fn a_page_off_the_addresss_domain_says_so() {
        let shown = |issuer: &str| page_shown("ana@example.org", issuer);
        let on = |host: &str| Some(PageShown { host: host.into(), off: None, imitates: false });
        assert_eq!(shown("https://auth.example.org/realms/exemple"), on("auth.example.org"));
        assert_eq!(shown("https://AUTH.Example.org:8443/realms/exemple"), on("auth.example.org"));
        assert_eq!(page_shown("ana@eu.example.org", "https://auth.example.org/realms/exemple"), on("auth.example.org"));
        let off = |host: &str, imitates: bool| Some(PageShown { host: host.into(), off: Some("example.org".into()), imitates });
        assert_eq!(shown("https://login.example.net/realms/exemple"), off("login.example.net", false));
        // The address's domain worn inside another, a digit for a letter, a look-alike letter in
        // punycode: shown as they are.
        assert_eq!(shown("https://auth.example.org.example.net/realms"), off("auth.example.org.example.net", true));
        for (email, host, domain) in [
            ("ana@printshop.example", "auth.printsh0p.example", "printshop.example"),
            ("ana@example.example", "auth.xn--exmple-cua.example", "example.example"),
        ] {
            let off = PageShown { host: host.into(), off: Some(domain.into()), imitates: true };
            assert_eq!(page_shown(email, &format!("https://{host}/realms")), Some(off));
        }
        // One that isn't ASCII can't be shown for what it is.
        assert_eq!(shown("https://auth.ex\u{430}mple.example/realms"), None);
        assert_eq!(shown("https://auth.example.org\\.example.net/realms"), None);
        assert_eq!(shown(""), None);
    }
}
