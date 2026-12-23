// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The local files of a command looked at before they are handed to the worker: one that can't be
//! shared is said at once, and none goes.
//!
//! What is hostile here: the paths (an agent's too), and the disk they are on. One on a network share
//! that has just gone takes the system minutes to answer for, and commands are run on the window's
//! thread: they are asked for on another, waited for [`WAIT`] in all. Past it the command goes on: the
//! worker looks at every file again before it sends it, and says those it can't read.

use std::time::Duration;

use super::*;

/// How long the files of a command are waited for.
const WAIT: Duration = Duration::from_millis(300);

/// Whether the file at `path` (`name`: the param that names it) can be shared in a conversation: an
/// ordinary file, of 1 byte to [`FILE_MAX_UPLOAD`].
fn fits(name: &str, path: &str) -> Result<(), CmdError> {
    #[cfg(test)]
    slow::wait(path);
    let meta = std::fs::metadata(path).map_err(|_| CmdError::Failed("that file can't be read".into()))?;
    if !meta.is_file() {
        return Err(CmdError::Params(format!("`{name}` isn't a file")));
    }
    match meta.len() {
        0 => Err(CmdError::Failed("an empty file can't be shared in a conversation".into())),
        n if n > FILE_MAX_UPLOAD => Err(CmdError::Failed("files shared in a conversation are limited to 100 MB".into())),
        _ => Ok(()),
    }
}

/// Whether the files `paths` (`name`: the param that names them) can be shared in a conversation: full
/// paths of ordinary files, of 1 byte to [`FILE_MAX_UPLOAD`] each, or not known yet after [`WAIT`].
pub(super) fn shareable(name: &'static str, paths: &[String]) -> Result<(), CmdError> {
    if !paths.iter().all(|p| place_ok(p)) {
        return Err(CmdError::Params(format!("`{name}` is a full path of at most {PLACE_MAX} bytes, without a control character")));
    }
    let given = paths.to_vec();
    let look = move || given.iter().try_for_each(|path| fits(name, path));
    // The browser has neither files nor threads.
    if cfg!(target_arch = "wasm32") {
        return look();
    }
    let (told, answer) = std::sync::mpsc::sync_channel(1);
    let started = std::thread::Builder::new().name("talk-files".into()).spawn(move || drop(told.send(look())));
    match started {
        Ok(_) => answer.recv_timeout(WAIT).unwrap_or(Ok(())),
        // The worker looks.
        Err(_) => Ok(()),
    }
}

/// For the tests: a share that is slow to answer.
#[cfg(test)]
pub(crate) mod slow {
    use std::time::Duration;

    /// The files whose name starts so take this long to answer.
    pub(crate) const NAME: &str = "slow-share-";
    pub(crate) const TAKES: Duration = Duration::from_secs(3);

    pub(super) fn wait(path: &str) {
        if std::path::Path::new(path).file_name().is_some_and(|n| n.to_string_lossy().starts_with(NAME)) {
            std::thread::sleep(TAKES);
        }
    }
}
