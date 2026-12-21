// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph: messages' sources downloaded ahead of reading, a few at a time.

use std::collections::HashSet;
use std::sync::mpsc;

use super::*;

/// Sources downloaded at once. Exchange Online takes four requests at once from an app in a
/// mailbox ([`BATCH`]): one is left for a message being opened.
pub(super) const LANES: usize = 3;
/// Sources each lane may have waiting to be taken: one big message doesn't hold up the others at
/// once, and little is downloaded for nothing when it stops.
const LANE_AHEAD: usize = 1;
/// Sources written at once, one transaction in a data file: this many, or fewer once they make
/// this many bytes.
const WRITTEN: usize = 16;
const WRITTEN_BYTES: usize = 4 << 20;

/// The lanes of one connection while `parallel` others read folders beside it: all of them
/// together stay under what Exchange Online takes.
pub(super) fn lanes_beside(parallel: usize) -> usize {
    LANES.checked_div(parallel.saturating_add(1)).unwrap_or(1).max(1)
}

/// Download these messages' sources (key, server id) into the cache, and fill their list
/// entries from them, saved with the folder's list (`fs`). A source larger than `cap` isn't kept,
/// but its size is, so it isn't asked for again. How many entries were filled. What came before
/// an error is kept, and listed: its source is here, so no later sync would fill it in. `lanes` at
/// once.
pub(super) fn download_into(
    c: &Client,
    st: &State,
    store: &Store,
    (account, folder): (&str, &str),
    fs: &mut FolderState,
    wanted: &[(MessageKey, String)],
    (cap, lanes): (Option<usize>, usize),
) -> Result<usize> {
    let mut filled = HashSet::new();
    let mut failures = crate::sync::AheadFailures::new();
    let mut waiting: Vec<(MessageKey, Vec<u8>)> = Vec::new();
    let mut bytes = 0usize;
    let came = sources(c, st, wanted, lanes, |key, source| {
        let raw = match source {
            Ok(raw) => {
                failures.ok();
                raw
            }
            Err(e) => return failures.failed(&format!("{account}/{folder}: message {}", key.uid), e),
        };
        if cap.is_some_and(|cap| raw.len() > cap) {
            if let Some(m) = fs.find_mut(key.uid).filter(|m| m.size == 0) {
                m.size = u32::try_from(raw.len()).unwrap_or(u32::MAX);
                filled.insert(key.uid);
            }
            return Ok(());
        }
        bytes = bytes.saturating_add(raw.len());
        waiting.push((key.clone(), raw));
        if waiting.len() >= WRITTEN || bytes >= WRITTEN_BYTES {
            bytes = 0;
            write(store, fs, &mut waiting, &mut filled)?;
        }
        Ok(())
    });
    let written = write(store, fs, &mut waiting, &mut filled);
    if !filled.is_empty() {
        store.save_folder_changed(account, folder, fs, &filled)?;
    }
    came.and(written)?;
    Ok(filled.len())
}

/// The sources `waiting` written, then their list entries filled from them.
fn write(store: &Store, fs: &mut FolderState, waiting: &mut Vec<(MessageKey, Vec<u8>)>, filled: &mut HashSet<u32>) -> Result<()> {
    let bodies = std::mem::take(waiting);
    if bodies.is_empty() {
        return Ok(());
    }
    store.keep_bodies(&bodies)?;
    for (key, raw) in &bodies {
        if let Some(m) = fs.find_mut(key.uid) {
            fill_from_source(m, raw);
            filled.insert(key.uid);
        }
    }
    Ok(())
}

/// Each source of `wanted`, `lanes` downloaded at once, handed to `take` in their order: failures
/// are counted running, and messages here and there the server won't give, quicker to fail than
/// the others to come, would look like a lost connection. An error of `take` stops it.
fn sources(
    c: &Client,
    st: &State,
    wanted: &[(MessageKey, String)],
    lanes: usize,
    mut take: impl FnMut(&MessageKey, Result<Vec<u8>>) -> Result<()>,
) -> Result<()> {
    let asked: Vec<(&MessageKey, &str, Option<&str>)> = wanted.iter().map(|(key, id)| (key, id.as_str(), st.owner(&key.folder))).collect();
    let asked = asked.as_slice();
    // (One at a time, no thread is started for it.)
    let lanes = Some(asked.len().min(lanes)).filter(|n| *n > 1).unwrap_or(0);
    std::thread::scope(|scope| {
        // Lane 0 takes the first, the fourth, the seventh…
        let mut came = Vec::with_capacity(lanes);
        let mut threads = Vec::with_capacity(lanes);
        for lane in 0..lanes {
            let (tx, rx) = mpsc::sync_channel(LANE_AHEAD);
            let work = move || {
                for (_, id, owner) in asked.iter().skip(lane).step_by(lanes) {
                    // Stopped: what comes next has nowhere to go.
                    if tx.send(c.download(id, *owner)).is_err() {
                        return;
                    }
                }
            };
            match std::thread::Builder::new().name(format!("graph-ahead-{lane}")).spawn_scoped(scope, work) {
                Ok(t) => {
                    threads.push(t);
                    came.push(Some(rx));
                }
                Err(_) => came.push(None),
            }
        }
        let mut done = Ok(());
        for (i, (key, id, owner)) in asked.iter().enumerate() {
            let lane = i.checked_rem(lanes).and_then(|lane| came.get(lane)).and_then(Option::as_ref);
            // No lane (one at a time, or a thread that couldn't start): downloaded here.
            let source = lane.and_then(|rx| rx.recv().ok()).unwrap_or_else(|| c.download(id, *owner));
            done = take(key, source);
            if done.is_err() {
                break;
            }
        }
        drop(came);
        for t in threads {
            // (Joined here, a lane that failed unexpectedly doesn't take this thread with it.)
            if t.join().is_err() {
                log::error!("a download ahead failed unexpectedly");
            }
        }
        done
    })
}

/// Readers beside the main connection, and their lanes, stay under what the mailbox takes.
#[test]
fn readers_and_their_lanes_stay_under_the_mailboxs_limit() {
    assert_eq!(lanes_beside(0), LANES);
    for parallel in 1..=3 {
        assert!(parallel * lanes_beside(parallel) < BATCH, "{parallel} readers");
    }
    assert_eq!(lanes_beside(usize::MAX), 1);
}
