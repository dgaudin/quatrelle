// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How the cache puts files on disk: a file is replaced in one step, so a reader sees the old
//! contents or the new ones and never half of either, and what Quatrelle writes stays its owner's.

use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{Result, io_err};

mod saved;
pub use saved::save_file;

/// Counts the writes this process has made, so that two writes of one file at the same moment
/// each get a scratch file of their own.
static SCRATCH_SERIAL: AtomicUsize = AtomicUsize::new(0);

/// The renames under way here, each holding it shared ([`renaming`]); a read that has to know none
/// is holds it alone ([`with_none_renaming`]). On Windows a rename over a file takes its old name
/// away before the new file gets it: the file is nowhere for a moment (microseconds, but up to
/// seconds measured while the disk is busy), and a read in that gap says "not found". The lock is
/// uncontended on Unix, where a rename is atomic and the gap never happens.
static RENAMES: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// One rename made, known to [`with_none_renaming`] while it lasts.
/// Never taken again inside itself: a second shared hold waits behind a read queued for it alone
/// ([`with_none_renaming`]), which waits for the first: the two threads stop for good.
pub(crate) fn renaming<T>(rename: impl FnOnce() -> T) -> T {
    let _under_way = RENAMES.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(test)]
    let _depth = tests::Depth::enter();
    rename()
}

/// `look` made while no rename is under way in this process: on Windows a file being replaced is
/// nowhere for a moment, and a file that isn't there may be just that. A file really missing stays
/// not found.
pub(crate) fn with_none_renaming<T>(look: impl FnOnce() -> T) -> T {
    let _none = RENAMES.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    look()
}

/// Replaces `path` with `bytes`: they go to a scratch file beside it, are flushed to the disk, and
/// the scratch file is then renamed over `path`. Missing folders are made first. On any failure
/// the scratch file is removed and `path` keeps what it had.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    write_atomic_with(path, |file| file.write_all(bytes))
}

/// [`write_atomic`] for what is written as it's made, never held whole: `fill` is given the
/// scratch file, and whatever it fails for leaves `path` as it was.
pub fn write_atomic_with(path: &Path, fill: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(io_err(folder))?;
    }
    let (scratch, file) = new_scratch(|| scratch_beside(path))?;
    let mut file = std::io::BufWriter::with_capacity(1 << 16, file);
    // Flushed before the rename, so a power cut can't leave the new name on an empty file.
    let filled = fill(&mut file).and_then(|()| file.flush()).and_then(|()| file.get_ref().sync_all());
    // (Without what is left in the buffer: a file that's going isn't written to again.)
    drop(file.into_parts());
    // A failure while filling is reported against the scratch file, one while renaming against
    // the target; either way the scratch file goes.
    let outcome = match filled {
        Err(e) => Err(io_err(&scratch)(e)),
        Ok(()) => rename(&scratch, path).map_err(io_err(path)),
    };
    if outcome.is_err() {
        let _ = fs::remove_file(&scratch);
    }
    outcome?;
    // Make the rename itself last too. Unix only: Windows can't open a folder to flush it.
    #[cfg(unix)]
    if let Some(folder) = path.parent()
        && let Ok(handle) = fs::File::open(folder)
    {
        let _ = handle.sync_all();
    }
    Ok(())
}

/// Renames `from` to `to`. On Windows a file another program has open for a moment (OneDrive
/// syncing Documents, an antivirus scan, the search indexer) refuses the rename with a sharing
/// or lock violation, or access denied: it's tried again for up to about a second (five on a
/// [`patient`] thread) before that counts as a failure (craft-libs' atomic writes found this).
pub(crate) fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    return held_rename(|| fs::rename(from, to), |ms| std::thread::sleep(std::time::Duration::from_millis(ms)));
    #[cfg(not(windows))]
    renaming(|| fs::rename(from, to))
}

/// A rename another program may hold ([`patiently`]), each try known to [`with_none_renaming`]
/// while it lasts, not the waits between: the file is nowhere only inside a rename, and a read of
/// a missing file (often the window's) would wait out every try, seconds on a [`patient`] thread.
#[cfg(any(windows, test))]
fn held_rename(mut attempt: impl FnMut() -> std::io::Result<()>, wait: impl FnMut(u64)) -> std::io::Result<()> {
    patiently(|| renaming(&mut attempt), wait)
}

thread_local! {
    /// This thread may wait seconds for a file another program holds ([`patient`]).
    static PATIENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Let this thread wait out a file held for seconds before a write to it counts as failed: the
/// thread writing changes to mail into the cache (a message read, flagged, marked complete),
/// which the window never waits on; an export waits ten seconds at most for it, and closing for
/// what it was handed. An antivirus scanning a list just written, on a busy computer, held it
/// past a rename's own retries (under a second), and the mark wasn't made in the cache. Other
/// threads, the window's first, keep the short retries: a file held for good never stops a
/// frame for long.
pub fn patient() {
    PATIENT.set(true);
}

/// Puts `from`, a file just written whole beside `to`, in its place: a download or an export, made
/// on a thread the window never waits on. On Windows an antivirus reads a file as soon as it is
/// written, the more so one come from the internet, and refuses the rename meanwhile: it is tried
/// again for up to about five seconds, as on a [`patient`] thread. Refused all the same, `from` is
/// still there and `to` keeps what it had.
///
/// Unlike the cache's own renames, reads don't wait for this one ([`with_none_renaming`]): it is
/// made where the user chose, on a network share as well, which can take as long as it likes.
pub fn put_in_place(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    return tried_again(PATIENT_TRIES, || fs::rename(from, to), |ms| std::thread::sleep(std::time::Duration::from_millis(ms)));
    #[cfg(not(windows))]
    fs::rename(from, to)
}

/// How many times a held rename is tried again where seconds may go by: about 5 s in all.
#[cfg(any(windows, test))]
const PATIENT_TRIES: u32 = 30;

/// How many times a held rename is tried again on this thread: 7 (about 0.7 s in all), or on a
/// [`patient`] thread [`PATIENT_TRIES`].
#[cfg(any(windows, test))]
fn held_tries() -> u32 {
    if PATIENT.get() { PATIENT_TRIES } else { 7 }
}

/// `attempt` until it works, fails for good, or has been held up seven times (waiting 10, 20,
/// 40… ms between, at most 200), thirty on a [`patient`] thread.
#[cfg(any(windows, test))]
fn patiently(attempt: impl FnMut() -> std::io::Result<()>, wait: impl FnMut(u64)) -> std::io::Result<()> {
    tried_again(held_tries(), attempt, wait)
}

/// [`patiently`], tried again `left` times at most.
#[cfg(any(windows, test))]
fn tried_again(mut left: u32, mut attempt: impl FnMut() -> std::io::Result<()>, mut wait: impl FnMut(u64)) -> std::io::Result<()> {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    let held =
        |e: &std::io::Error| e.kind() == std::io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(SHARING_VIOLATION | LOCK_VIOLATION));
    let mut delay = 10u64;
    loop {
        match attempt() {
            Err(e) if held(&e) && left > 0 => {
                left -= 1;
                wait(delay);
                delay = delay.saturating_mul(2).min(200);
            }
            done => return done,
        }
    }
}

/// Proves a file can be made in `dir` (a folder can be there yet not writable): one is made new
/// under a name nobody can tell in advance, as [`write_atomic`]'s scratch files are, and removed
/// again. Whatever the folder already holds, a file or a link planted to point elsewhere, is never
/// opened, written through or removed (portable mode's and the updater's check).
pub fn check_writable(dir: &Path) -> Result<()> {
    let (probe, file) = new_scratch(|| scratch_beside(&dir.join("write-test")))?;
    drop(file);
    let _ = fs::remove_file(&probe);
    Ok(())
}

/// How many names a scratch file is tried under before the write gives up. A name already taken
/// is passed over, never opened: it may be a link someone planted to have the write go elsewhere.
const SCRATCH_TRIES: u32 = 16;

/// A scratch file made new under the first free name `name` gives (the idea of craft-libs'
/// craft-atomic): a file or link already there is never written through, never emptied, and a
/// name that's taken is followed by another, up to [`SCRATCH_TRIES`] in all.
fn new_scratch(mut name: impl FnMut() -> PathBuf) -> Result<(PathBuf, fs::File)> {
    let mut tries = 1;
    loop {
        let at = name();
        match owner_only_new_file(&at) {
            Ok(file) => return Ok((at, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < SCRATCH_TRIES => tries += 1,
            Err(e) => return Err(io_err(&at)(e)),
        }
    }
}

/// `.<name>.<16 hex digits>.part`, in the same folder as `path` so the rename stays on one file
/// system. The digits come from a hasher std seeds from the system's randomness, over this
/// process's count of writes: another program can't tell the next name in advance, as it could
/// one made of the process number and a count.
fn scratch_beside(path: &Path) -> PathBuf {
    use std::hash::BuildHasher as _;
    let serial = SCRATCH_SERIAL.fetch_add(1, Ordering::Relaxed);
    let unguessable = std::collections::hash_map::RandomState::new().hash_one(serial);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{unguessable:016x}.part"))
}

/// Creates a new file that, on Unix, only its owner may read or write (the cache holds mail, and
/// the computer may be shared). Fails if anything, a link included, is already at `at`.
pub(crate) fn owner_only_new_file(at: &Path) -> std::io::Result<fs::File> {
    let mut how = fs::File::options();
    #[cfg(unix)]
    how.mode(OWNER_READ_WRITE);
    how.write(true).create_new(true);
    how.open(at)
}

/// `rw-------`.
#[cfg(unix)]
const OWNER_READ_WRITE: u32 = 0o600;

/// Makes the cache's folder if it isn't there. On Unix a folder that others can get into is
/// closed to everyone but its owner (0700); one already closed is left as it is.
pub(crate) fn private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).map_err(io_err(dir))?;
    #[cfg(unix)]
    close_to_others(dir);
    Ok(())
}

/// A data file, there or about to be made, that on Unix only its owner may read or write: one
/// not there yet is made empty and closed (whatever fills it then never has it open to others),
/// and one others can read (an earlier version made them so) is closed. Best effort: a file that
/// can't be closed is still used.
pub(crate) fn owner_only_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match fs::symlink_metadata(path) {
            Ok(m) if m.is_file() && m.permissions().mode() & OTHERS != 0 => {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(OWNER_READ_WRITE));
            }
            Ok(_) => {}
            Err(_) => drop(owner_only_new_file(path)),
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Group and world access, of any kind.
#[cfg(unix)]
const OTHERS: u32 = 0o077;

/// Takes away group and world access to `dir`, when it has any. Best effort.
#[cfg(unix)]
fn close_to_others(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let open_to_others = fs::metadata(dir).map(|m| m.permissions().mode() & OTHERS != 0).unwrap_or(false);
    if open_to_others {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// How many [`renaming`] holds this thread has at once, and the most it has had.
        static DEPTH: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
    }

    /// One [`renaming`] hold, counted on its thread while it lasts.
    pub(super) struct Depth;

    impl Depth {
        pub(super) fn enter() -> Self {
            DEPTH.with(|d| {
                let (now, most) = d.get();
                d.set((now + 1, most.max(now + 1)));
            });
            Self
        }
    }

    impl Drop for Depth {
        fn drop(&mut self) {
            DEPTH.with(|d| {
                let (now, most) = d.get();
                d.set((now.saturating_sub(1), most));
            });
        }
    }

    /// A file put where the user chose keeps no read waiting, however long its disk takes.
    #[test]
    fn a_file_put_in_place_holds_no_lock() {
        let root = std::env::temp_dir().join(format!("quatrelle-put-free-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let (made, target) = (root.join("made.part"), root.join("plan.pdf"));
        fs::write(&made, b"new").unwrap();
        fs::write(&target, b"old").unwrap();
        DEPTH.with(|d| d.set((0, 0)));
        put_in_place(&made, &target).unwrap();
        assert_eq!(DEPTH.with(std::cell::Cell::get), (0, 0));
        assert_eq!((fs::read(&target).unwrap().as_slice(), made.exists()), (b"new".as_slice(), false));
        assert!(put_in_place(&made, &target).is_err() && target.exists(), "nothing to put: what is there stays");
        let _ = fs::remove_dir_all(&root);
    }

    /// A write holds the renames' lock once: held twice by one thread, a read of a missing file
    /// queued between the two holds (it waits for the lock alone) stops both threads for good. Four
    /// tests seeding the sample mailbox at once stopped so for hours.
    #[test]
    fn a_write_holds_the_renames_lock_once() {
        let root = std::env::temp_dir().join(format!("quatrelle-rename-once-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        DEPTH.with(|d| d.set((0, 0)));
        write_atomic(&root.join("folders.json"), b"[]").unwrap();
        assert_eq!(DEPTH.with(std::cell::Cell::get), (0, 1), "held once, and let go");
        let _ = fs::remove_dir_all(&root);
    }

    /// Written whole or not at all, readable by its owner only on Unix.
    #[test]
    fn written_whole_and_private() {
        let root = std::env::temp_dir().join(format!("quatrelle-replace-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let target = root.join("nested").join("state.json");
        for contents in [&b"first"[..], b"second, longer", b"third"] {
            write_atomic(&target, contents).unwrap();
            assert_eq!(fs::read(&target).unwrap(), contents);
        }
        let names: Vec<_> = fs::read_dir(root.join("nested")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("state.json")], "scratch files are gone");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bits = |at: &Path| 0o777 & fs::metadata(at).map(|m| m.permissions().mode()).unwrap();
            assert_eq!(bits(&target), OWNER_READ_WRITE);
            fs::set_permissions(&root, fs::Permissions::from_mode(0o750)).unwrap();
            private_dir(&root).unwrap();
            assert_eq!(bits(&root), 0o700, "a folder others could enter is closed");
        }
        let _ = fs::remove_dir_all(&root);
    }

    /// A file being replaced is nowhere for a moment (on Windows, inside the rename): a read in
    /// that gap is made again once no rename is under way, and gets the file — it was taken for one
    /// that isn't there, and the store read it as empty. A file really missing stays not found.
    /// (The gap is simulated here: on Unix a rename is atomic, the first read already has the file.)
    #[test]
    fn a_file_being_replaced_is_never_read_as_missing() {
        let root = std::env::temp_dir().join(format!("quatrelle-rename-gap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let (file, aside) = (root.join("rules.json"), root.join("rules.aside"));
        fs::write(&file, b"[1,2,3]").unwrap();
        let (half_way, at_half) = std::sync::mpsc::channel();
        let (in_thread, back) = (file.clone(), aside.clone());
        let replacing = std::thread::spawn(move || {
            renaming(|| {
                fs::rename(&in_thread, &back).unwrap();
                half_way.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(200));
                fs::rename(&back, &in_thread).unwrap();
            });
        });
        at_half.recv().unwrap();
        assert_eq!(crate::files::read_settled(&file).unwrap(), b"[1,2,3]", "read in the gap: the file, not \"not found\"");
        replacing.join().unwrap();
        assert!(crate::files::read_settled(&root.join("none.json")).is_err(), "a file really missing stays not found");
        let _ = fs::remove_dir_all(&root);
    }

    /// A rename another program holds is tried again for up to seconds; a read of a file that
    /// isn't there (often the window's) doesn't wait out those tries, only a rename under way: the
    /// file is nowhere only inside one.
    #[test]
    fn a_read_of_a_missing_file_doesnt_wait_out_a_held_rename() {
        let root = std::env::temp_dir().join(format!("quatrelle-rename-held-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let (paused, at_pause) = std::sync::mpsc::channel();
        let (read, was_read) = std::sync::mpsc::channel::<()>();
        let held = std::thread::spawn(move || {
            let mut pause = Some((paused, was_read));
            let mut read_meanwhile = false;
            let outcome = held_rename(
                || Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
                |_| {
                    // The first pause between tries lasts until the read is made: ten seconds if
                    // the read waits for the tries to end. The others are skipped.
                    if let Some((p, w)) = pause.take() {
                        p.send(()).unwrap();
                        read_meanwhile = w.recv_timeout(std::time::Duration::from_secs(10)).is_ok();
                    }
                },
            );
            (outcome, read_meanwhile)
        });
        at_pause.recv().unwrap();
        assert!(crate::files::read_settled(&root.join("none.json")).is_err());
        // Gone if the read only ended with the tries.
        let _ = read.send(());
        let (outcome, read_meanwhile) = held.join().unwrap();
        assert!(outcome.is_err());
        assert!(read_meanwhile, "the read waited for the held rename's tries to end");
        let _ = fs::remove_dir_all(&root);
    }

    /// Links planted beside the file at the names the next scratch files would take, were those
    /// names made of the process and a count, are never written through nor renamed into place:
    /// the file they point at keeps its contents, and the target is a file of its own.
    #[cfg(unix)]
    #[test]
    fn a_planted_link_is_never_written_through() {
        let root = std::env::temp_dir().join(format!("quatrelle-planted-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let victim = root.join("victim");
        fs::write(&victim, b"keep").unwrap();
        let next = SCRATCH_SERIAL.load(Ordering::Relaxed);
        for serial in next..next + 256 {
            let name = format!(".state.json.{}.{serial}.part", std::process::id());
            std::os::unix::fs::symlink(&victim, root.join(name)).unwrap();
        }
        let target = root.join("state.json");
        write_atomic(&target, b"new").unwrap();
        let (kept, written, is_link) = (fs::read(&victim).unwrap(), fs::read(&target).unwrap(), fs::symlink_metadata(&target).unwrap().is_symlink());
        let _ = fs::remove_dir_all(&root);
        assert_eq!(kept, b"keep", "the linked file is untouched");
        assert!(!is_link, "the target is a file, not the planted link");
        assert_eq!(written, b"new");
    }

    /// Written as it's made: whatever stops it, the file there stays whole and nothing half-made is
    /// left; done, it's all there and its owner's alone.
    #[test]
    fn what_stops_halfway_leaves_the_old_file() {
        let root = std::env::temp_dir().join(format!("quatrelle-halfway-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let target = root.join("contacts.vcf");
        fs::write(&target, b"old").unwrap();
        let stopped = write_atomic_with(&target, |file| {
            file.write_all(&[b'x'; 200_000])?;
            Err(std::io::Error::other("stopped"))
        });
        assert!(stopped.is_err_and(|e| e.to_string().contains("stopped")));
        assert_eq!((fs::read(&target).unwrap(), fs::read_dir(&root).unwrap().count()), (b"old".to_vec(), 1));
        write_atomic_with(&target, |file| (0..50_000).try_for_each(|_| file.write_all(b"card"))).unwrap();
        let written = fs::read(&target).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = fs::remove_dir_all(&root);
        assert_eq!((written.len(), written.starts_with(b"cardcard")), (200_000, true));
    }

    /// A taken name is passed over and what's there left as it was; names taken without end give
    /// up after a few tries with an error, never by opening one. Two scratch names never match,
    /// nor say which process made them.
    #[test]
    fn a_taken_scratch_name_is_passed_over() {
        let root = std::env::temp_dir().join(format!("quatrelle-scratch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let taken = root.join("taken");
        fs::write(&taken, b"someone else's").unwrap();
        let mut names = vec![root.join("free"), taken.clone(), taken.clone()];
        let (at, file) = new_scratch(|| names.pop().unwrap()).unwrap();
        drop(file);
        assert_eq!(at, root.join("free"));
        let mut tries = 0;
        let endless = new_scratch(|| {
            tries += 1;
            taken.clone()
        });
        let kept = fs::read(&taken).unwrap();
        let _ = fs::remove_dir_all(&root);
        assert!(endless.is_err());
        assert_eq!(tries, SCRATCH_TRIES);
        assert_eq!(kept, b"someone else's");
        let (a, b) = (scratch_beside(Path::new("d/state.json")), scratch_beside(Path::new("d/state.json")));
        assert_ne!(a, b);
        for s in [&a, &b] {
            let name = s.file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.starts_with(".state.json.") && name.ends_with(".part") && s.parent() == Some(Path::new("d")), "{name}");
            assert!(!name.contains(&format!(".{}.", std::process::id())), "{name}");
        }
    }

    /// The write check makes and removes its own file only: what the folder holds stays as it
    /// was, and a folder that can't be written (or isn't there) fails.
    #[test]
    fn the_write_check_leaves_the_folder_as_it_was() {
        let root = std::env::temp_dir().join(format!("quatrelle-writable-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(".write-test"), b"someone else's").unwrap();
        check_writable(&root).unwrap();
        let names: Vec<_> = fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from(".write-test")]);
        assert_eq!(fs::read(root.join(".write-test")).unwrap(), b"someone else's");
        assert!(check_writable(&root.join("missing")).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o500)).unwrap();
            // Root writes anywhere: the refusal is only checked for other users.
            let probe_ok = fs::File::options().write(true).create_new(true).open(root.join("x")).is_ok();
            let refused = check_writable(&root);
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
            assert!(probe_ok || refused.is_err(), "a read-only folder isn't writable");
        }
        let _ = fs::remove_dir_all(&root);
    }

    /// A rename another program holds up a few times goes through; one refused for another
    /// reason, or held up for good, fails, after waiting a second at most.
    #[test]
    fn a_held_rename_is_tried_again() {
        use std::io::{Error, ErrorKind};
        let mut waited = Vec::new();
        let mut tries = 0;
        let r = patiently(
            || {
                tries += 1;
                if tries < 4 { Err(Error::from_raw_os_error(32)) } else { Ok(()) }
            },
            |ms| waited.push(ms),
        );
        assert!(r.is_ok());
        assert_eq!(waited, vec![10, 20, 40]);
        let mut waited = Vec::new();
        let r = patiently(|| Err(Error::from(ErrorKind::PermissionDenied)), |ms| waited.push(ms));
        assert_eq!(r.unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert_eq!(waited, vec![10, 20, 40, 80, 160, 200, 200]);
        assert!(waited.iter().sum::<u64>() < 1000);
        let mut tries = 0;
        let r = patiently(
            || {
                tries += 1;
                Err(Error::from(ErrorKind::NotFound))
            },
            |_| panic!("no wait for a file that isn't there"),
        );
        assert!(r.is_err() && tries == 1);
        // On a patient thread (the one writing changes to mail): thirty times, about five
        // seconds, no wait longer than 200 ms. The thread that made none patient keeps its seven.
        let waited = std::thread::spawn(|| {
            patient();
            let mut waited = Vec::new();
            let r = patiently(|| Err(Error::from_raw_os_error(32)), |ms| waited.push(ms));
            assert!(r.is_err());
            waited
        })
        .join()
        .unwrap();
        assert_eq!(waited.len(), 30, "{waited:?}");
        assert!(waited.iter().all(|&ms| ms <= 200), "{waited:?}");
        let all: u64 = waited.iter().sum();
        assert!((5_000..6_000).contains(&all), "{all} ms");
        let mut waited = Vec::new();
        let r = patiently(|| Err(Error::from(ErrorKind::PermissionDenied)), |ms| waited.push(ms));
        assert!(r.is_err());
        assert_eq!(waited.len(), 7, "this thread wasn't made patient");
    }

    /// On Windows itself: a file held open by another program (no delete sharing, as OneDrive or
    /// an antivirus holds one) refuses a plain rename; held for 150 ms, it's written once let go.
    #[cfg(windows)]
    #[test]
    fn a_file_held_for_a_moment_is_still_written() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("quatrelle-held-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let target = d.join("accounts.json");
        fs::write(&target, b"old").unwrap();
        const SHARE_READ: u32 = 1;
        let held = fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&target).unwrap();
        let scratch = d.join("scratch.part");
        fs::write(&scratch, b"new").unwrap();
        assert!(fs::rename(&scratch, &target).is_err(), "Windows refuses a plain rename over it");
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            drop(held);
        });
        write_atomic(&target, b"new").unwrap();
        letting_go.join().unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        let _ = fs::remove_dir_all(&d);
    }

    /// A download an antivirus reads for longer than a write's own retries is waited for.
    #[cfg(windows)]
    #[test]
    fn a_file_held_for_seconds_is_still_put_in_place() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("quatrelle-put-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let (made, target) = (d.join("made.part"), d.join("plan.pdf"));
        fs::write(&made, b"new").unwrap();
        fs::write(&target, b"old").unwrap();
        const SHARE_READ: u32 = 1;
        let held = fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&made).unwrap();
        assert!(rename(&made, &target).is_err(), "it is held for longer than a write waits");
        assert_eq!(fs::read(&target).unwrap(), b"old");
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            drop(held);
        });
        put_in_place(&made, &target).unwrap();
        letting_go.join().unwrap();
        assert_eq!((fs::read(&target).unwrap().as_slice(), made.exists()), (b"new".as_slice(), false));
        let _ = fs::remove_dir_all(&d);
    }
}
