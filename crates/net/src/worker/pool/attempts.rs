// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's browser sign-ins, several at once when one is begun again while the page of the
//! one before is still open: whichever is finished signs the account in, and what became of the
//! others isn't said. And whether the account is no more, which a page left open and a token
//! being refreshed ([`Auth::access_within`]) both look at before they keep what they were given.

use super::*;

/// The browser sign-ins of an account, counted: how many began, the last of those begun when one
/// came through, and whether the account is no more.
#[derive(Default)]
pub(in crate::worker) struct Asked {
    begun: u64,
    through: u64,
    over: bool,
}

impl Asked {
    /// Whether the account is no more. Never waits on a sign-in: this lock is held for an instant.
    pub(in crate::worker) fn is_over(all: &Mutex<Asked>) -> bool {
        locked(all).over
    }
}

/// Those of every account, by its id.
pub(in crate::worker) type AllAsked = HashMap<String, Arc<Mutex<Asked>>>;

/// One of them. A page left open (its tab closed, the sign-in begun again) ends minutes later,
/// and its end is no one's.
pub(super) struct Attempt {
    all: Arc<Mutex<Asked>>,
    number: u64,
}

impl Attempt {
    fn begin(all: &Arc<Mutex<Asked>>) -> Attempt {
        let mut asked = locked(all);
        asked.begun = asked.begun.saturating_add(1);
        Attempt { all: all.clone(), number: asked.begun }
    }

    /// Its page was finished: what it gave is kept by `keep`, and the others begun by now have
    /// nothing more to say. `None` when the account went meanwhile: nothing is kept (`undo` takes
    /// away what was being kept as it went).
    pub(super) fn finish(
        &self,
        keep: impl FnOnce() -> std::result::Result<(), String>,
        undo: impl FnOnce(),
    ) -> Option<std::result::Result<(), String>> {
        if locked(&self.all).over {
            return None;
        }
        // (Not under the lock: a keychain may ask the user to open it.)
        let kept = keep();
        let mut asked = locked(&self.all);
        if asked.over {
            drop(asked);
            undo();
            return None;
        }
        if kept.is_ok() {
            asked.through = asked.begun;
        }
        Some(kept)
    }

    /// `say` something of this one (its page, or how it failed), unless another was begun after it
    /// or came through since, or the account is no more.
    pub(super) fn say(&self, say: impl FnOnce()) -> bool {
        self.say_if(say, |asked| asked.begun == self.number)
    }

    /// `say` what went wrong once its page was finished: whether or not another was begun after
    /// it, unless one came through since.
    pub(super) fn say_finished(&self, say: impl FnOnce()) -> bool {
        self.say_if(say, |_| true)
    }

    /// (Said under the lock: before another that comes through says so.)
    fn say_if(&self, say: impl FnOnce(), more: impl FnOnce(&Asked) -> bool) -> bool {
        let asked = locked(&self.all);
        let on = !asked.over && asked.through < self.number && more(&asked);
        if on {
            say();
        }
        on
    }
}

fn locked(all: &Mutex<Asked>) -> std::sync::MutexGuard<'_, Asked> {
    all.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Pool {
    /// A browser sign-in of the account's begun.
    pub(super) fn attempt(&mut self, account: &str) -> Attempt {
        Attempt::begin(self.attempts.entry(account.to_string()).or_default())
    }

    /// `auth` is what `account` signs in with from now on: shared by its connections and by what
    /// the pool does for it (Nextcloud), and told when the account is no more. (Not one being
    /// refreshed: just made, or an access token alone, which has nothing to refresh with.)
    pub(in crate::worker) fn hold_sign_in(&mut self, account: &str, auth: Arc<Mutex<Auth>>) {
        let asked = self.attempts.entry(account.to_string()).or_default().clone();
        auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner).account = Some(asked);
        self.sign_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(account.to_string(), auth);
    }

    /// The account is no more (removed, or moved to Microsoft Graph, which signs in anew), or
    /// signs in elsewhere from now on: a page of its still open signs nothing in, and a token
    /// being refreshed isn't kept. Before its secrets are forgotten.
    pub(super) fn attempts_over(&mut self, account: &str) {
        if let Some(all) = self.attempts.remove(account) {
            locked(&all).over = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An account gone while its token was being kept: it's taken away again.
    #[test]
    fn a_token_kept_as_its_account_goes_is_taken_away() {
        let all = Arc::new(Mutex::new(Asked::default()));
        let attempt = Attempt::begin(&all);
        let mut undone = false;
        let kept = attempt.finish(
            || {
                locked(&all).over = true;
                Ok(())
            },
            || undone = true,
        );
        assert!(kept.is_none() && undone);
        assert!(attempt.finish(|| panic!("kept"), || {}).is_none());
        assert!(!attempt.say(|| {}) && !attempt.say_finished(|| {}));
    }

    /// A finished page whose token the keychain won't keep says so, though another was begun after
    /// it, but not once that one came through.
    #[test]
    fn a_finished_page_that_isnt_kept_is_said() {
        let all = Arc::new(Mutex::new(Asked::default()));
        let (older, newer) = (Attempt::begin(&all), Attempt::begin(&all));
        assert_eq!(older.finish(|| Err("locked".into()), || {}), Some(Err("locked".into())));
        assert!(!older.say(|| {}) && older.say_finished(|| {}));
        assert_eq!(newer.finish(|| Ok(()), || {}), Some(Ok(())));
        assert!(!older.say_finished(|| {}));
    }
}
