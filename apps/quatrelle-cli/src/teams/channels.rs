// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `teams check --channels`, its sign-in: what is said when Microsoft refuses it for one of the six
//! channel permissions, and the renewal the check asks for once.
//!
//! The sign-in asks for the six together, and Microsoft's page refuses them all when one is missing
//! from the app registration or waits for an administrator: often it only says so in the browser,
//! and nothing comes back. So the refusal says which six they are, where an administrator adds them
//! and consents, and that the conversations go on without.

use quatrelle_net::oauth::{self, Provider};
use quatrelle_net::{NetError, Result};
use quatrelle_shield::Sealed;

use super::{CONSENT_CODES, codes, sign_in_error};

/// What says a permission is missing, besides consent ([`CONSENT_CODES`]): it isn't in the app
/// registration (AADSTS65005, and 650053 to 650057, which begin as it does), or only an
/// administrator can give it (90093, 90095).
const MISSING_CODES: [&str; 3] = ["AADSTS65005", "AADSTS90093", "AADSTS90095"];

/// Said before the browser opens: Microsoft's page can stop there, and nothing comes back.
pub(super) const BEFORE: &str = "The sign-in asks for the six channel permissions too. If Microsoft's page asks for an administrator's approval instead, \
                                 stop here with Ctrl+C and see docs/teams.md, section 10: the conversations go on without them.";

/// The six permissions by name, as the administrator reads them.
fn permissions() -> Vec<&'static str> {
    let all = oauth::TEAMS_CHANNELS_SCOPE.split(' ').chain(oauth::TEAMS_CHANNELS_WRITE_SCOPE.split(' '));
    all.map(|scope| scope.rsplit('/').next().unwrap_or(scope)).collect()
}

/// A failed sign-in of the channel check: refused for a permission, or stopped on Microsoft's page
/// (given up, or never finished), with what the administrator has to do; any other as
/// [`sign_in_error`] says it.
pub(super) fn refused(e: &NetError) -> String {
    let said = sign_in_error(e);
    let (NetError::Auth(text) | NetError::Refused(text)) = e else { return said };
    let start = if CONSENT_CODES.iter().chain(&MISSING_CODES).any(|c| text.contains(c)) {
        let codes = codes(text).join(", ");
        let codes = if codes.is_empty() { codes } else { format!(" ({codes})") };
        format!(
            "Microsoft refused the sign-in{codes}: a channel permission is missing from the app registration, or waits for an \
             administrator's consent, and its page then refuses them all."
        )
    } else if matches!(e, NetError::Refused(_)) || text.contains("access_denied") {
        format!(
            "{said}. If Microsoft's page asked for an administrator's approval: a channel permission is missing from the app \
             registration, or waits for consent, and the page then refuses them all."
        )
    } else {
        return said;
    };
    format!(
        "{start}\n\
         The six it needs, all of them delegated permissions of Microsoft Graph: {}.\n\
         An administrator adds them in the Microsoft Entra admin center (https://entra.microsoft.com), Entra ID › App registrations › the app › \
         API permissions › Add a permission, then clicks Grant admin consent on that page (docs/teams.md, section 1, steps 3 and 4).\n\
         Nothing was read. Teams conversations don't need these permissions: they go on without them, in Quatrelle and in teams check without --channels.",
        permissions().join(", ")
    )
}

/// The permissions a renewal of the sign-in says it grants, asked for as Quatrelle renews it
/// (`provider` asks for the same ones); `None` when the sign-in gave no refresh token.
pub(super) fn renewal(provider: Provider, refresh: Option<Sealed>) -> Option<Box<dyn Fn() -> Result<String>>> {
    let refresh = refresh?;
    Some(Box::new(move || Ok(oauth::refresh(&provider, &oauth::unsealed(&refresh)?)?.granted)))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::super::channels_scope;
    use super::*;

    const SIX: [&str; 6] = [
        "Team.ReadBasic.All",
        "Channel.ReadBasic.All",
        "ChannelMessage.Read.All",
        "ChannelMember.Read.All",
        "ChannelMessage.Send",
        "ChannelMessage.ReadWrite",
    ];

    /// What someone needs to go on: the six permissions, where they are added and consented to, and
    /// that the conversations don't wait for it.
    fn says_what_to_do(said: &str) {
        for p in SIX {
            assert!(said.contains(p), "{p}: {said}");
        }
        for w in [
            "https://entra.microsoft.com",
            "API permissions",
            "Add a permission",
            "delegated",
            "Grant admin consent",
            "docs/teams.md, section 1, steps 3 and 4",
            "conversations don't need these permissions",
            "without --channels",
        ] {
            assert!(said.contains(w), "{w}: {said}");
        }
    }

    #[test]
    fn a_missing_permission_says_the_six_and_what_the_administrator_does() {
        // Refused at the page (its error, then the code of its description), or for the tokens (the
        // provider's name, then Microsoft's words, which name the app and the account).
        for (text, code) in [
            ("Microsoft Teams sign-in was cancelled (access_denied, AADSTS90094)", "(access_denied, AADSTS90094)"),
            ("Microsoft Teams sign-in was cancelled (access_denied, AADSTS90095)", "(access_denied, AADSTS90095)"),
            ("Microsoft Teams sign-in was cancelled (access_denied, AADSTS65004)", "(access_denied, AADSTS65004)"),
            ("Microsoft Teams sign-in was cancelled (consent_required)", "sign-in: a channel permission"),
            ("Microsoft Teams: AADSTS650053: The application 'Contoso Mail' asked for scope 'X' that doesn't exist. Trace ID: x", "(AADSTS650053)"),
            ("Microsoft Teams: AADSTS650057: Invalid resource. ana@contoso.example", "(AADSTS650057)"),
            ("Microsoft Teams: AADSTS65001: The user or administrator has not consented to use 'Contoso Mail'.", "(AADSTS65001)"),
        ] {
            let said = refused(&NetError::Auth(text.into()));
            assert!(said.starts_with("Microsoft refused the sign-in") && said.contains(code), "{text}: {said}");
            assert!(!said.contains("ontoso") && !said.contains("Trace"), "{said}");
            says_what_to_do(&said);
        }
        // The page only said it in the browser: closed, or left without consenting.
        let said = refused(&NetError::Refused("the sign-in wasn't finished in time".into()));
        assert!(said.starts_with("the sign-in wasn't finished within 5 minutes. If Microsoft's page asked"), "{said}");
        says_what_to_do(&said);
        let said = refused(&NetError::Auth("Microsoft Teams sign-in was cancelled (access_denied)".into()));
        assert!(said.starts_with("the sign-in was refused: access_denied") && said.contains("If Microsoft's page asked"), "{said}");
        says_what_to_do(&said);
        // Anything else is said as it is without `--channels`.
        for e in [
            NetError::Auth("Microsoft Teams: AADSTS50020: User account 'ana@contoso.example' (invalid_grant)".into()),
            NetError::Closed("HTTP 503".into()),
        ] {
            assert_eq!(refused(&e), sign_in_error(&e));
        }
        assert!(BEFORE.contains("section 10") && BEFORE.contains("administrator"));
        assert_eq!(permissions(), SIX);
    }

    /// One answer of a sign-in service on this computer: its address, and the request it got.
    fn service(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
        let answer =
            format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/token", listener.local_addr().unwrap());
        let got = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while !String::from_utf8_lossy(&got).split_once("\r\n\r\n").is_some_and(|(_, body)| body.contains("scope=")) {
                match sock.read(&mut buf).unwrap() {
                    0 => break,
                    n => got.extend_from_slice(&buf[..n]),
                }
            }
            sock.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        (at, got)
    }

    #[test]
    fn the_renewal_asks_for_the_six_again_and_says_what_is_granted() {
        let provider = |token_url: String| {
            let p = oauth::teams_provider("11111111-2222-3333-4444-555555555555", "contoso.example", false).unwrap();
            Provider { scope: channels_scope(&p.scope), token_url, ..p }
        };
        let token = || Some(Sealed::new(b"the-refresh-token"));
        let (at, got) = service("200 OK", r#"{"access_token":"a","expires_in":3600,"scope":"User.Read ChannelMessage.Read.All"}"#);
        assert_eq!(renewal(provider(at), token()).unwrap()().unwrap(), "User.Read ChannelMessage.Read.All");
        let got = got.join().unwrap();
        assert!(got.contains("grant_type=refresh_token") && got.contains("the-refresh-token"), "{got}");
        for p in SIX {
            assert!(got.contains(p), "{p}: {got}");
        }
        // Refused: the check says it by its code.
        let (at, got) = service("400 Bad Request", r#"{"error":"invalid_grant","error_description":"AADSTS65001: no consent."}"#);
        let e = renewal(provider(at), token()).unwrap()().unwrap_err();
        assert!(matches!(&e, NetError::Auth(m) if m.contains("AADSTS65001")), "{e}");
        got.join().unwrap();
        // Nothing to renew it with.
        assert!(renewal(provider(String::new()), None).is_none());
    }
}
