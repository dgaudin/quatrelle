// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sign-in an OpenID Connect account's check made in the browser, for the account added right
//! after: the page is shown once, not once to check and once to add.
//!
//! What's protected here: a sign-in that works, in the hands of whoever asks for it. So it's kept in
//! memory alone, sealed as every token is, for [`KEPT`] at most, one at a time; it's given once, and
//! only to the account it was made for: the same issuer, client, address, user name and server. A
//! check left, or its window closed, leaves none. The
//! issuer isn't told of one let go: with some, giving a token back ends every sign-in of the same
//! person to the same program, that of an account already here among them.

use std::sync::Condvar;

use quatrelle_model::AccountConfig;

use super::*;
use crate::oauth::oidc::OidcSignIn;

/// How long one waits for its account.
const KEPT: Duration = Duration::from_secs(120);
/// How long an access token must still run to begin an account with, when the sign-in left nothing
/// to renew it with: the account's first sync at least. (In seconds.)
const STILL_RUNS: i64 = 60;

/// The last check's sign-in, while it may still serve.
#[derive(Clone, Default)]
pub(in crate::worker) struct Checked(Arc<(Mutex<Held>, Condvar)>);

#[derive(Default)]
struct Held {
    /// The check under way or just over: only its own sign-in is kept. 0: none.
    check: u64,
    made: Option<Made>,
}

impl Held {
    fn is_for(&self, account: &AccountConfig) -> bool {
        self.made.as_ref().is_some_and(|m| !m.is_over(KEPT) && m.serves() && Asked::of(account).as_ref() == Some(&m.asked))
    }
}

struct Made {
    asked: Asked,
    sign_in: OidcSignIn,
    at: Instant,
    /// The same moment by the clock, in Unix seconds: `at` stands still while the computer sleeps.
    clock: i64,
}

impl Made {
    fn is_over(&self, kept: Duration) -> bool {
        self.at.elapsed() >= kept || !(0..kept.as_secs().cast_signed()).contains(&crate::oauth::now_unix().saturating_sub(self.clock))
    }

    /// Whether an account can begin with it: it can be renewed, or runs long enough.
    fn serves(&self) -> bool {
        let t = &self.sign_in.tokens;
        t.refresh.is_some() || t.expires_at > crate::oauth::now_unix().saturating_add(STILL_RUNS)
    }
}

/// What a sign-in was made with.
#[derive(PartialEq, Eq)]
struct Asked {
    issuer: String,
    client: String,
    email: String,
    username: String,
    server: Option<String>,
}

impl Asked {
    fn of(a: &AccountConfig) -> Option<Asked> {
        let (issuer, client) = a.oidc().filter(|_| a.oauth.as_deref() == Some("oidc"))?;
        let email = a.email.trim().to_ascii_lowercase();
        // (An account's user name is its address when none was given.)
        let username = Some(a.username.trim()).filter(|u| !u.is_empty()).map_or_else(|| email.clone(), str::to_ascii_lowercase);
        Some(Asked { issuer: issuer.to_string(), client: client.to_string(), email, username, server: a.ews.clone() })
    }
}

impl Checked {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set(&self, check: u64, made: Option<Made>) {
        *self.held() = Held { check, made };
        self.0.1.notify_all();
    }

    /// The check `check` begins: what the one before made is let go of, and what it makes later.
    pub(in crate::worker) fn begin(&self, check: u64) {
        self.set(check, None);
    }

    /// None kept any more: the check was left, or its account went.
    pub(in crate::worker) fn let_go(&self) {
        self.set(0, None);
    }

    /// `sign_in`, which `check`, of `account`, made. Not kept when that one was left meanwhile, or
    /// another begun. Whether it is.
    pub(in crate::worker) fn keep(&self, check: u64, account: &AccountConfig, sign_in: OidcSignIn) -> bool {
        let mut held = self.held();
        let its = check != 0 && held.check == check;
        if its {
            held.made = Asked::of(account).map(|asked| Made { asked, sign_in, at: Instant::now(), clock: crate::oauth::now_unix() });
        }
        its && held.made.is_some()
    }

    /// Whether `account` can begin with the one kept.
    #[cfg(test)]
    fn is_for(&self, account: &AccountConfig) -> bool {
        self.held().is_for(account)
    }

    /// The sign-in to begin `account` with, if its check just made one: it's given once.
    pub(in crate::worker) fn take(&self, account: &AccountConfig) -> Option<OidcSignIn> {
        let mut held = self.held();
        let made = if held.is_for(account) { held.made.take() } else { None };
        drop(held);
        self.0.1.notify_all();
        made.map(|m| m.sign_in)
    }

    /// Wait until the one `check` made is taken or let go of, `kept` at most, and let go of it then
    /// (the check's own thread, its answer given).
    fn wait_out_for(&self, check: u64, kept: Duration) {
        let waits = |h: &mut Held| h.check == check && h.made.is_some();
        let (mut held, _) = self.0.1.wait_timeout_while(self.held(), kept, waits).unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.check == check {
            held.made = None;
        }
    }

    /// [`Checked::wait_out_for`], for as long as one is kept.
    pub(in crate::worker) fn wait_out(&self, check: u64) {
        self.wait_out_for(check, KEPT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> AccountConfig {
        AccountConfig {
            email: "ana@example.org".into(),
            username: "ana@example.org".into(),
            oauth: Some("oidc".into()),
            oidc_issuer: Some("https://login.example.org/realms/demo".into()),
            oidc_client_id: Some("quatrelle".into()),
            ews: Some("https://mail.example.org/EWS/Exchange.asmx".into()),
            ..Default::default()
        }
    }

    fn sign_in() -> OidcSignIn {
        let seal = |t: &str| quatrelle_shield::Sealed::new(t.as_bytes());
        let tokens = crate::oauth::Tokens {
            access: seal("access"),
            refresh: Some(seal("refresh")),
            expires_at: i64::MAX,
            granted: String::new(),
            user: None,
            tenant: None,
            id_token: None,
            said: Default::default(),
        };
        OidcSignIn { tokens, lasting: true }
    }

    fn kept() -> Checked {
        let kept = Checked::default();
        kept.begin(1);
        assert!(kept.keep(1, &account(), sign_in()));
        kept
    }

    /// Given once, to the account it was made for, its address in any case. The id is the account's
    /// own, and its user name the address when the check had none: the check knew neither.
    #[test]
    fn its_given_once_to_its_own_account() {
        let kept = kept();
        let added = AccountConfig { id: "a7".into(), email: "Ana@Example.org".into(), username: String::new(), ..account() };
        assert!(kept.is_for(&added) && kept.take(&added).is_some());
        assert!(!kept.is_for(&added) && kept.take(&added).is_none(), "once");
    }

    /// Never to another: another address, user name, issuer, client or server, or one that doesn't
    /// sign in so. It still waits for its own.
    #[test]
    fn no_other_account_gets_it() {
        let kept = kept();
        let another = |change: fn(&mut AccountConfig)| {
            let mut a = account();
            change(&mut a);
            a
        };
        let others = [
            another(|a| a.email = "bo@example.org".into()),
            another(|a| a.username = "bo".into()),
            another(|a| a.oidc_issuer = Some("https://login.example.com/realms/demo".into())),
            another(|a| a.oidc_client_id = Some("another".into())),
            another(|a| a.ews = Some("https://mail.example.com/EWS/Exchange.asmx".into())),
            another(|a| a.oauth = Some("google".into())),
            another(|a| a.oauth = None),
        ];
        for (n, other) in others.iter().enumerate() {
            assert!(!kept.is_for(other) && kept.take(other).is_none(), "{n}");
        }
        assert!(kept.take(&account()).is_some());
    }

    /// Left, or another check begun, it's gone; and a check left or passed by keeps nothing when its
    /// page is over at last.
    #[test]
    fn a_check_left_or_passed_by_keeps_none() {
        let kept = kept();
        kept.let_go();
        assert!(kept.take(&account()).is_none());
        assert!(!kept.keep(1, &account(), sign_in()), "left before its page was over");
        kept.begin(2);
        assert!(!kept.keep(1, &account(), sign_in()), "another begun");
        assert!(kept.keep(2, &account(), sign_in()));
        kept.begin(3);
        assert!(kept.take(&account()).is_none(), "the one before goes as another begins");
    }

    /// Its time over by either clock, it isn't given; nor an access token about to run out with
    /// nothing to renew it.
    #[test]
    fn one_too_old_isnt_given() {
        let change = |how: fn(&mut Made)| {
            let kept = kept();
            how(kept.held().made.as_mut().unwrap());
            kept.is_for(&account())
        };
        assert!(change(|_| {}));
        assert!(!change(|m| m.clock -= 121), "the computer slept");
        assert!(!change(|m| m.clock += 60), "the clock was put back");
        assert!(!kept().held().made.as_ref().unwrap().is_over(KEPT) && kept().held().made.as_ref().unwrap().is_over(Duration::ZERO));
        assert!(change(|m| m.sign_in.tokens.expires_at = 0), "it's renewed");
        assert!(!change(|m| (m.sign_in.tokens.refresh, m.sign_in.tokens.expires_at) = (None, crate::oauth::now_unix() + 30)));
        assert!(change(|m| (m.sign_in.tokens.refresh, m.sign_in.tokens.expires_at) = (None, crate::oauth::now_unix() + 300)));
    }

    /// Its thread lets go of it once its time is over, and doesn't stay once it was taken. One of a
    /// check begun since is left alone.
    #[test]
    fn its_thread_lets_go_of_it() {
        let kept = kept();
        kept.wait_out_for(1, Duration::from_millis(50));
        assert!(kept.held().made.is_none());
        kept.begin(2);
        kept.keep(2, &account(), sign_in());
        kept.wait_out_for(1, Duration::from_secs(600));
        assert!(kept.is_for(&account()));
        let (waiting, began) = (kept.clone(), Instant::now());
        let thread = std::thread::spawn(move || waiting.wait_out_for(2, Duration::from_secs(600)));
        assert!(kept.take(&account()).is_some());
        thread.join().unwrap();
        assert!(began.elapsed() < Duration::from_secs(60));
    }
}
