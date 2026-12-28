// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The pool's end: every change made here written, the accounts' threads told to stop, and how long a program
//! about to go waits for them. The window never does ([`Pool::shutdown`]): it's what comes after it that gives
//! them a moment ([`Ending`]), for a folder's list just written to have its messages' numbers with it.

use super::*;

/// The end of the accounts' threads, for whoever outlives the pool to wait for.
#[derive(Clone, Default)]
pub struct Ending {
    threads: Arc<Mutex<Vec<JoinHandle<()>>>>,
    /// The pool is shut down: what has several things to do stops at the next.
    pub(in crate::worker) begun: Arc<AtomicBool>,
}

impl Ending {
    pub(in crate::worker) fn add(&self, t: JoinHandle<()>) {
        let mut threads = self.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        threads.retain(|t| !t.is_finished());
        threads.push(t);
    }

    /// Wait for the threads of a pool shut down to end, `within` at most: one in a slow network call may outlast
    /// it. Whether they all ended.
    pub fn wait(&self, within: Duration) -> bool {
        let until = Instant::now() + within;
        let over = || self.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().all(JoinHandle::is_finished);
        while !over() {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }
}

impl Pool {
    /// The end of this pool's threads, to wait for once it's gone.
    pub fn ending(&self) -> Ending {
        self.ending.clone()
    }

    /// Tell an account's threads to stop; the threads, to wait for. They notice the closed
    /// channel within half a second (IDLE slices), or once a slow network call ends: never
    /// waited for on the window's thread.
    pub(super) fn stopping(&mut self, account: &str) -> Vec<JoinHandle<()>> {
        self.nextcloud_jobs.tokens.drop_current(account);
        self.sign_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(account);
        self.leave_pop_edits(account);
        let Some(mut h) = self.workers.remove(account) else { return Vec::new() };
        h.stop.store(true, Ordering::SeqCst);
        h.opened.close();
        drop(h.tx);
        drop(h.quick.take());
        [h.thread.take(), h.quick_thread.take()].into_iter().flatten().collect()
    }

    pub fn shutdown(&mut self) {
        self.ending.begun.store(true, Ordering::SeqCst);
        self.checked_sign_in.let_go();
        // Every edit made is written before the app goes (closing must not drop one).
        self.workers.keys().for_each(|id| self.leave_pop_edits(id));
        drop(self.edits.take());
        if let Some(t) = self.edits_thread.take() {
            let _ = t.join();
        }
        let ids: Vec<String> = self.workers.keys().cloned().collect();
        let threads: Vec<JoinHandle<()>> = ids.iter().flat_map(|id| self.stopping(id)).collect();
        self.wait_given_back();
        // No service ticket stays in memory past the clean stop: now, and again once the threads
        // that were signing in are over (one that deposits later is refused anyway).
        crate::exchange::kerberos::clear_tickets();
        if threads.is_empty() {
            return;
        }
        let end = std::thread::Builder::new().name("worker-end".into()).spawn(move || {
            for t in threads {
                let _ = t.join();
            }
            crate::exchange::kerberos::clear_tickets();
        });
        match end {
            Ok(t) => self.ending.add(t),
            Err(e) => log::warn!("{e}"),
        }
    }

    /// Shut down as [`Pool::shutdown`] does, then wait for every account's threads to end,
    /// `within` at most: a program about to end (the CLI) doesn't cut one off in the middle of
    /// writing the cache. Whether they all ended.
    pub fn shutdown_within(mut self, within: Duration) -> bool {
        self.shutdown();
        self.ending.wait(within)
    }
}

#[cfg(test)]
impl Pool {
    /// Shut down, waiting for every account's threads to end (by a deadline): nothing writes in
    /// the test's folder after, when it's removed.
    pub(crate) fn shutdown_and_wait(self) {
        assert!(self.shutdown_within(Duration::from_secs(60)), "the pool's account threads didn't end");
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shutdown();
    }
}
