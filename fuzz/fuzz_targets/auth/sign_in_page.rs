// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An organisation's sign-in page found from what its mail server says, as hostile: the
//! `WWW-Authenticate` headers of a `401` (one a line, up to a form feed), then the discovery
//! document of the authority they announce. The authority asked is over https, on the address's
//! own site, read alike by whoever reads its address; the issuer proposed is one an account can
//! be given, over https, at a host shown whole for what it is.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::addr::sign_in_page::{microsoft_host, named_host, page_shown};
use quatrelle_model::addr::trust::{site, url_host};
use quatrelle_net::http::Url;
use quatrelle_net::oauth::oidc::finding::{authority_announced, authority_of, issuer_in};

const DOMAIN: &str = "example.org";
const EMAIL: &str = "ana@example.org";

fuzz_target!(|data: &[u8]| {
    let at = data.iter().position(|b| *b == 0x0c).unwrap_or(data.len());
    let (headers, document) = (&data[..at], data.get(at + 1..).unwrap_or_default());
    let headers: Vec<String> = String::from_utf8_lossy(headers).split('\n').map(str::to_string).collect();
    let asked = [format!("autodiscover.{DOMAIN}"), DOMAIN.to_string()];
    for uri in authority_announced(&headers).into_iter().chain(headers.iter().cloned()) {
        let Some(authority) = authority_of(&uri, DOMAIN, &asked) else { continue };
        assert!(uri.starts_with(&authority), "what is asked was announced");
        let host = url_host(&authority).expect("a host").to_ascii_lowercase();
        assert!(site(&host) == DOMAIN && !microsoft_host(&host), "{host}");
        let url = Url::parse(&format!("{authority}/.well-known/openid-configuration")).expect("an address");
        assert!(url.https && url.host == host, "asked elsewhere than looked at");
        assert!(url.path.ends_with("/.well-known/openid-configuration") && !url.path.contains(".."), "{}", url.path);
    }
    if let Some(issuer) = issuer_in(document) {
        assert!(quatrelle_model::valid_oidc_issuer_with(&issuer, false) && issuer.is_ascii());
        assert_eq!(quatrelle_model::oidc_issuer_typed(&issuer), issuer, "kept with the account as it was said");
        let shown = page_shown(EMAIL, &issuer).expect("a page proposed can be shown");
        assert!(named_host(&shown.host) && !microsoft_host(&shown.host), "{}", shown.host);
        assert_eq!(Url::parse(&issuer).expect("an address").host, shown.host, "opened elsewhere than shown");
        assert_eq!(shown.off.is_none(), site(&shown.host) == DOMAIN);
        assert!(!(shown.imitates && shown.off.is_none()));
    }
});
