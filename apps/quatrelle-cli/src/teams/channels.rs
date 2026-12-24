// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `teams check --channels`, its sign-in: what is said when Microsoft refuses it for one of the six
//! channel permissions.
//!
//! The sign-in asks for the six together, and Microsoft's page refuses them all when one is missing
//! from the app registration or waits for an administrator: often it only says so in the browser,
//! and nothing comes back. So the refusal says which six they are, where an administrator adds them
//! and consents, and that the conversations go on without.

use quatrelle_net::{NetError, oauth};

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

#[cfg(test)]
mod tests {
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
}
