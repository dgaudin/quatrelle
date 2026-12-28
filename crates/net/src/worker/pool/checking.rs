// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's settings checked before it's added, or before its servers change: its
//! incoming server and its outgoing one each signed in to once, as the account would connect,
//! then left, nothing read or written (an Exchange server found by Autodiscover isn't kept).
//! Each on a thread of its own, never the window's, and given so long ([`CAP`]): what failed is
//! said with where the fix is ([`CheckedAt`]), so the window can say it by the field it's
//! about, while it's still open.

use quatrelle_model::{Checked, CheckedAt};
use quatrelle_shield::Zeroizing;

use super::*;

/// How long each server has to answer a check. One that hasn't by then is said not to answer;
/// its thread is left to end on its own, and what it says after isn't heard.
#[cfg(not(test))]
const CAP: Duration = Duration::from_secs(30);
#[cfg(test)]
const CAP: Duration = Duration::from_secs(10);

impl Pool {
    /// Check `account`'s settings on a thread of its own (a server that doesn't answer takes its
    /// time), and answer with [`Event::AccountChecked`]. `password` as typed, or the one kept
    /// for the account; `smtp_password` the outgoing server's own likewise.
    pub(super) fn check_account(&self, check: u64, account: AccountConfig, password: Option<Secret>, smtp_password: Option<Secret>) {
        self.checked_sign_in.begin(check);
        if self.offline {
            let why = "Quatrelle is working offline: turn Work offline off to check the settings";
            let failed = || Checked::Failed { error: why.into(), at: CheckedAt::Other };
            return self.sink.emit(Event::AccountChecked { check, incoming: failed(), outgoing: failed() });
        }
        // An OpenID Connect account's check is its sign-in, then a probe of EWS with the token:
        // the issuer's page is discovered and the browser opens, exactly as the account connects;
        // the token it comes back with is checked against the account's address, then carried to
        // the Exchange server (Autodiscover when the address is to be found) and the Inbox is
        // asked for, as `Client::connect` does for a password. The sign-in is kept a moment, for
        // the account added right after ([`CheckedSignIn`]); the token is never logged.
        if account.oauth.as_deref() == Some("oidc") {
            let (sink, wanted, kept) = (self.sink.clone(), self.wanted.wants_check(check), self.checked_sign_in.clone());
            let spawned = std::thread::Builder::new().name("account-check-oidc".into()).spawn(move || {
                let mut open = |url: &str| -> std::result::Result<(), String> {
                    sink.emit(Event::OpenUrl { url: url.to_string() });
                    Ok(())
                };
                let done = crate::oauth::oidc::oidc_sign_in_while(&account, &mut open, &wanted, Duration::from_secs(5 * 60));
                let mut made = None;
                let incoming = match done {
                    Ok(s) => {
                        let probed = (|| {
                            let token = crate::oauth::unsealed(&s.tokens.access)?;
                            let url = match &account.ews {
                                Some(u) if u == crate::ews::AUTODISCOVER => crate::ews::autodiscover_bearer(
                                    &account.email,
                                    &token,
                                    None,
                                    account.user_agent.as_deref(),
                                    &Trust::of(&account, &[]),
                                )?,
                                Some(u) => u.clone(),
                                None => return Err(NetError::Auth("no Exchange server named".into())),
                            };
                            crate::ews::Client::connect_bearer(&url, &account.username, &token, &account.email, account.user_agent.as_deref())?;
                            Ok(())
                        })();
                        made = Some(s);
                        match probed {
                            Ok(()) => Checked::Ok,
                            Err(e) => Checked::Failed { error: e.to_string(), at: CheckedAt::Server },
                        }
                    }
                    Err(e) => Checked::Failed { error: e.to_string(), at: CheckedAt::Password },
                };
                // (Kept before it's said: the account is added as soon as it is.)
                let made = made.is_some_and(|s| kept.keep(check, &account, s));
                sink.emit(Event::AccountChecked { check, incoming, outgoing: Checked::Skipped });
                if made {
                    kept.wait_out(check);
                }
            });
            if let Err(e) = spawned {
                let failed = || Checked::Failed { error: format!("the check couldn't start: {e}"), at: CheckedAt::Other };
                self.sink.emit(Event::AccountChecked { check, incoming: failed(), outgoing: failed() });
            }
            return;
        }
        crate::exchange::ews::session_asked_again(&account);
        // Only an account that's kept has passwords in the keychain.
        let kept = !account.id.is_empty();
        let password =
            typed_password(&account, password).map(|p| p.0).or_else(|| kept.then(|| self.kept_password(&account)).flatten()).unwrap_or_default();
        let smtp_password = smtp_password.map(|p| p.0).or_else(|| kept.then(|| self.creds.get_smtp(&account)).flatten());
        let sink = self.sink.clone();
        let spawned = std::thread::Builder::new().name("account-check".into()).spawn(move || {
            let (incoming, outgoing) = settings(&account, &password, smtp_password.as_ref().map(|p| p.as_str()), CAP);
            sink.emit(Event::AccountChecked { check, incoming, outgoing });
        });
        if let Err(e) = spawned {
            let failed = || Checked::Failed { error: format!("the check couldn't start: {e}"), at: CheckedAt::Other };
            self.sink.emit(Event::AccountChecked { check, incoming: failed(), outgoing: failed() });
        }
    }
}

/// How `account`'s incoming and outgoing servers check, signing in with `password` (the
/// outgoing server's own `smtp_password` where it has its own user name), each given `cap`. One
/// that signs in in the browser, or has no server, isn't checked here: signing in is its check.
pub(crate) fn settings(account: &AccountConfig, password: &str, smtp_password: Option<&str>, cap: Duration) -> (Checked, Checked) {
    if account.oauth.is_some() || account.graph.is_some() || account.is_local() {
        return (Checked::Skipped, Checked::Skipped);
    }
    let until = Instant::now() + cap;
    let (acc, secret) = (account.clone(), Zeroizing::new(password.to_string()));
    let incoming = on_its_own("account-check-in", move || incoming(&acc, &secret));
    // JMAP and Exchange send through their own connection: there's no SMTP server to check.
    let outgoing = (!account.is_api() && !account.smtp.host.trim().is_empty()).then(|| {
        let own = account.smtp_username.as_deref().map(str::trim).filter(|u| !u.is_empty());
        let (user, secret) = match own {
            Some(u) => (u.to_string(), Zeroizing::new(smtp_password.unwrap_or_default().to_string())),
            None => (login_name(account).to_string(), Zeroizing::new(password.to_string())),
        };
        let server = account.smtp.clone();
        on_its_own("account-check-out", move || smtp::sign_in_only(&server, &user, &secret))
    });
    let incoming = answered(&incoming, until, &incoming_name(account), cap);
    let outgoing = outgoing.map_or(Checked::Skipped, |o| answered(&o, until, &account.smtp.host, cap));
    (incoming, outgoing)
}

/// The name an account signs in with: its user name, or its address.
fn login_name(acc: &AccountConfig) -> &str {
    if acc.username.is_empty() { &acc.email } else { &acc.username }
}

/// The incoming server's name, as the window shows it.
fn incoming_name(acc: &AccountConfig) -> String {
    match (&acc.pop, &acc.ews, &acc.jmap) {
        (Some(pop), _, _) => pop.host.clone(),
        (_, Some(url), _) if url == crate::ews::AUTODISCOVER => "the Exchange server".into(),
        (_, Some(url), _) | (_, _, Some(url)) => url.clone(),
        _ => acc.imap.host.clone(),
    }
}

/// `work` on a thread of its own, its outcome to come on the channel; a panic in it is an error,
/// never the check's end.
fn on_its_own(name: &str, work: impl FnOnce() -> Result<()> + Send + 'static) -> Receiver<Result<()>> {
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
        let done = fenced(work).unwrap_or_else(|| Err(NetError::Protocol("the check stopped on an error of Quatrelle's own".into())));
        let _ = tx.send(done);
    });
    if let Err(e) = spawned {
        log::warn!("{name}: {e}");
    }
    rx
}

/// What a server's check came to by `until`: nothing by then is a server that doesn't answer,
/// which may be the network's doing as much as the settings'.
fn answered(rx: &Receiver<Result<()>>, until: Instant, name: &str, cap: Duration) -> Checked {
    match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(done) => checked(done),
        Err(RecvTimeoutError::Timeout) => Checked::Failed {
            error: format!("{name} didn't answer within {} seconds: check the server name and port, and that this computer is online", cap.as_secs()),
            at: CheckedAt::Port,
        },
        Err(RecvTimeoutError::Disconnected) => Checked::Failed { error: "the check couldn't be made".into(), at: CheckedAt::Other },
    }
}

/// Sign in to the incoming server as the account connects (the worker's `open_connection`),
/// and leave.
fn incoming(acc: &AccountConfig, secret: &str) -> Result<()> {
    let user = login_name(acc);
    if acc.pop.is_some() {
        return crate::pop::open(acc, secret)?.quit();
    }
    if let Some(url) = &acc.ews {
        let agent = acc.user_agent.as_deref();
        // Found as connecting finds it, asking before an answer leads to a site the account
        // doesn't trust; not kept.
        let url = if url == crate::ews::AUTODISCOVER {
            if let Some(k) = &acc.kerberos {
                crate::ews::autodiscover_kerberos(&acc.email, user, secret, None, agent, k, &Trust::of(acc, &[]))?
            } else {
                crate::ews::autodiscover_as(&acc.email, user, secret, None, agent, &Trust::of(acc, &[]))?
            }
        } else {
            url.clone()
        };
        if let Some(k) = &acc.kerberos {
            crate::ews::Client::connect_kerberos(&url, user, secret, &acc.email, agent, k)?;
        } else {
            crate::ews::Client::connect_as(&url, user, secret, &acc.email, agent)?;
        }
        return Ok(());
    }
    if let Some(url) = &acc.jmap {
        jmap::Client::connect(url, user, secret, false, &Trust::of(acc, &[]))?;
        return Ok(());
    }
    let mut c = Client::connect(&acc.imap)?;
    c.login(user, secret)?;
    c.logout();
    Ok(())
}

/// A server's check from how signing in went: a failure with where its fix is.
pub(crate) fn checked(r: Result<()>) -> Checked {
    let Err(e) = r else { return Checked::Ok };
    let at = match &e {
        NetError::Auth(_) => CheckedAt::Password,
        NetError::Tls(said) if crate::stream::certificate_refused(said) => CheckedAt::Certificate,
        NetError::Tls(_) => CheckedAt::Security,
        // `stream::no_such_server`'s words for a name that doesn't resolve.
        NetError::Io(io) if io.to_string().starts_with("no server called") => CheckedAt::Server,
        NetError::Io(io)
            if matches!(
                io.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::HostUnreachable
                    | std::io::ErrorKind::NetworkUnreachable
            ) =>
        {
            CheckedAt::Port
        }
        _ => CheckedAt::Other,
    };
    let error = match &e {
        // Autodiscover, or a JMAP session, leading to a site the account doesn't trust: asked
        // about once the account is added and connects, as it is now.
        NetError::Untrusted { site } => {
            format!("the server sent Quatrelle on to {site}, which isn't the account's own: once it's added, you're asked whether to trust it")
        }
        e => e.to_string(),
    };
    Checked::Failed { error, at }
}

#[cfg(test)]
mod tests;
