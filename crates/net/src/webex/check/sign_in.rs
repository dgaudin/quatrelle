// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The check's sign-in: by the browser, as the meetings' (the same address to come back to, PKCE,
//! the integration's secret), with the chat's permissions in place of theirs. The tokens stay in
//! memory: no keychain, no file.

use std::time::Duration;

use quatrelle_model::{WEBEX_REDIRECT_PORT, WebexError};
use quatrelle_shield::Zeroizing;

use super::super::{CHAT_SCOPES, CHAT_WRITE_SCOPE, SignIn, provider};
use super::Grant;
use crate::NetError;
use crate::oauth::{self, Provider, Tokens};

/// The longest error code said.
const MAX_CODE: usize = 64;
/// The most said, on screen, of an error that is no code.
const MAX_SHOWN: usize = 200;

/// An access token held in memory, for as long as it's needed: never renewed, never kept.
pub struct Held(Option<Tokens>);

impl Held {
    pub fn new(tokens: Tokens) -> Held {
        // The renewal token is forgotten at once.
        Held(Some(Tokens { refresh: None, ..tokens }))
    }
}

impl SignIn for Held {
    fn bearer(&mut self) -> Result<Zeroizing<String>, WebexError> {
        self.0.as_ref().ok_or(WebexError::SignIn)?.bearer().map_err(|_| WebexError::SignIn)
    }

    fn refused(&mut self) {
        self.0 = None;
    }
}

/// A sign-in done.
pub struct SignedIn {
    pub held: Held,
    pub grant: Grant,
}

/// The error the browser came back with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// Its code, when it is one (`policy_denied`): letters, digits, `_`, `.` and `-`.
    pub code: Option<String>,
    /// It on one line, cut: for the person's eyes alone, as anything may be in it.
    pub shown: String,
}

/// Why nobody signed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInFailure {
    /// The client id couldn't be one, or the secret is empty: nothing was sent.
    Typed,
    /// Webex's page came back with an error.
    Refused(Refusal),
    /// The page was never finished: Webex may have shown why on it.
    Unfinished,
    /// Webex took the person's word and refused the integration's: its id or secret.
    Integration,
    /// Something else listens where the browser comes back.
    Port,
    /// No answer, or none that can be read.
    NoAnswer,
}

/// Sign in to Webex by the browser (`open` shows its page), within `wait`, for what the check
/// reads; and, `write`, for what it posts.
pub fn sign_in(
    client_id: &str,
    secret: &str,
    write: bool,
    open: &mut dyn FnMut(&str) -> Result<(), String>,
    wait: Duration,
) -> Result<SignedIn, SignInFailure> {
    let p = provider(client_id, secret).ok_or(SignInFailure::Typed)?;
    sign_in_at(p, WEBEX_REDIRECT_PORT, write, open, wait)
}

/// [`sign_in`] with this provider, the browser coming back to this port.
pub(super) fn sign_in_at(
    mut p: Provider,
    port: u16,
    write: bool,
    open: &mut dyn FnMut(&str) -> Result<(), String>,
    wait: Duration,
) -> Result<SignedIn, SignInFailure> {
    let asked: Vec<&'static str> = CHAT_SCOPES.into_iter().chain(write.then_some(CHAT_WRITE_SCOPE)).collect();
    p.scope = asked.join(" ");
    let tokens = oauth::authorize_on(&p, port, "", None, open, wait).map_err(|e| failure(&e))?;
    let grant = Grant { asked, given: tokens.granted.clone(), lasts: tokens.said };
    Ok(SignedIn { held: Held::new(tokens), grant })
}

fn failure(e: &NetError) -> SignInFailure {
    if let Some(error) = oauth::browser_error(e) {
        return SignInFailure::Refused(refusal(error));
    }
    match e {
        NetError::Refused(_) => SignInFailure::Unfinished,
        NetError::Auth(why) if why.starts_with("port ") => SignInFailure::Port,
        NetError::Auth(_) => SignInFailure::Integration,
        _ => SignInFailure::NoAnswer,
    }
}

/// The error the browser came back with, as hostile text.
fn refusal(error: &str) -> Refusal {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-');
    let code = (!error.is_empty() && error.len() <= MAX_CODE && error.bytes().all(plain)).then(|| error.to_string());
    let shown = error.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| shows(*c)).take(MAX_SHOWN).collect();
    Refusal { code, shown }
}

/// Whether a character says what it seems to: no control, nothing that turns the line around or
/// can't be seen.
fn shows(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_webex::{self, Data, SECRET, Server, TOKEN};

    /// The integration, at the fake.
    fn at(server: &Server, secret: &str) -> Provider {
        Provider { token_url: format!("{}/access_token", server.base), ..provider("C1", secret).unwrap() }
    }

    /// A browser whose page comes back with this query, and the address it was given.
    fn browser(back: &'static str) -> (impl FnMut(&str) -> Result<(), String>, std::sync::Arc<std::sync::Mutex<String>>) {
        let opened = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let kept = opened.clone();
        let open = move |url: &str| {
            *kept.lock().unwrap() = url.to_string();
            let get = |k: &str| url.split(['?', '&']).find_map(|kv| kv.strip_prefix(&format!("{k}="))).map(crate::oauth::unpct).unwrap_or_default();
            let (redirect, state) = (get("redirect_uri"), get("state"));
            std::thread::spawn(move || {
                let _ = crate::http::get(&format!("{redirect}?{back}&state={state}"), 10_000);
            });
            Ok(())
        };
        (open, opened)
    }

    const WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn it_asks_for_the_chats_permissions_and_holds_the_token() {
        let server = fake_webex::serve(Data { scope: Some("spark:rooms_read spark:kms".into()), ..Default::default() });
        for (write, asked) in [(false, ""), (true, "%20spark%3Amessages_write")] {
            let (mut open, opened) = browser("code=the-code");
            let mut s = sign_in_at(at(&server, SECRET), 0, write, &mut open, WAIT).unwrap_or_else(|e| panic!("{e:?}"));
            let opened = opened.lock().unwrap().clone();
            let scope =
                format!("&scope=spark%3Arooms_read%20spark%3Amessages_read%20spark%3Amemberships_read%20spark%3Apeople_read%20spark%3Akms{asked}&");
            assert!(opened.starts_with("https://webexapis.com/v1/authorize?") && opened.contains(&scope), "{opened}");
            assert!(opened.contains("code_challenge_method=S256") && !opened.contains(SECRET), "{opened}");
            assert_eq!(*s.held.bearer().unwrap(), format!("Bearer {TOKEN}"));
            assert_eq!(s.grant.given, "spark:rooms_read spark:kms");
            assert_eq!((s.grant.lasts.access, s.grant.lasts.refresh), (Some(1_209_600), Some(7_775_999)));
            // Refused, the token is gone: there is nothing to renew it with.
            assert!(s.held.0.as_ref().is_some_and(|t| t.refresh.is_none()));
            s.held.refused();
            assert_eq!(s.held.bearer().unwrap_err(), WebexError::SignIn);
        }
    }

    #[test]
    fn a_refusal_keeps_its_code_to_the_letter() {
        let server = fake_webex::serve(Data::default());
        let refused = |back| {
            let (mut open, _) = browser(back);
            match sign_in_at(at(&server, SECRET), 0, false, &mut open, WAIT) {
                Err(SignInFailure::Refused(r)) => r,
                other => panic!("{:?}", other.map(|_| ()).err()),
            }
        };
        assert_eq!(
            refused("error=policy_denied&error_description=zoe%40contoso.example"),
            Refusal { code: Some("policy_denied".into()), shown: "policy_denied".into() }
        );
        assert_eq!(refused("error=access_denied").code.as_deref(), Some("access_denied"));
        // Hostile: what isn't a code is shown to the person alone, cut and on one line.
        let odd = refused("error=denied%1b%5b31m%0d%0azoe%40contoso.example%e2%80%ae");
        assert_eq!(odd, Refusal { code: None, shown: "denied[31m zoe@contoso.example".into() });
        assert_eq!(refused("error=").code, None);
        assert_eq!(refusal(&"x".repeat(65)).code, None);
        assert_eq!(refusal(&"x ".repeat(5000)).shown.chars().count(), 200);
        assert_eq!(server.data.lock().unwrap().calls, [""; 0]);
    }

    #[test]
    fn what_else_stops_a_sign_in_is_told_apart() {
        let server = fake_webex::serve(Data::default());
        let failed = |p: Provider, port: u16, back: &'static str, wait: Duration| {
            let (mut open, _) = browser(back);
            sign_in_at(p, port, false, &mut open, wait).map(|_| ()).unwrap_err()
        };
        // A secret that isn't the integration's.
        assert_eq!(failed(at(&server, "another"), 0, "code=c", WAIT), SignInFailure::Integration);
        // A page never finished.
        assert_eq!(failed(at(&server, SECRET), 0, "stray=1", Duration::from_millis(300)), SignInFailure::Refused(refusal("")));
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert_eq!(failed(at(&server, SECRET), held.local_addr().unwrap().port(), "code=c", WAIT), SignInFailure::Port);
        let nobody = Provider { token_url: "http://127.0.0.1:1/token".into(), ..at(&server, SECRET) };
        assert_eq!(failed(nobody, 0, "code=c", WAIT), SignInFailure::NoAnswer);
        assert_eq!(sign_in("C 1", "s", false, &mut |_| panic!("opened"), WAIT).map(|_| ()).unwrap_err(), SignInFailure::Typed);
        assert_eq!(sign_in("C1", " ", false, &mut |_| panic!("opened"), WAIT).map(|_| ()).unwrap_err(), SignInFailure::Typed);
        assert_eq!(failure(&NetError::Refused("the sign-in wasn't finished in time".into())), SignInFailure::Unfinished);
    }
}
