// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file the user saves where they say ([`save_file`]): there whole or not at all, and the one it
//! takes the place of stays until it is. It is theirs, not the cache's: read by whoever may read
//! an ordinary file of theirs.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use super::*;

/// The highest number a file is given when its name is taken (`Plans (999).eml`).
const MOST_NUMBERED: usize = 999;
/// The longest name a numbered file is given, before its number, in bytes: a folder takes 255.
const LONGEST_STEM: usize = 240;

/// Saves `bytes` at `path`, the name the user gave: a file that has it is replaced (one that's
/// read-only is refused), keeping who may read it. `numbered`: the name is Quatrelle's own, and a
/// file that has it stays: this one is `name (2).eml`, `name (3).eml`… Where it went.
///
/// It is written beside, and put in its place at once: a full disk, or Quatrelle stopped halfway,
/// leaves what was there. Where that is refused (a folder that takes no other name, a file another
/// program holds open), it's written where it goes, as any program would. Down to the disk, but
/// for one of Quatrelle's own naming: nothing is replaced, and hundreds may be saved at once.
pub fn save_file(path: &Path, numbered: bool, bytes: &[u8]) -> io::Result<PathBuf> {
    save_with(path, numbered, |file| file.write_all(bytes))
}

/// Whether the system said no, rather than that there's no room or that the disk fails: writing a
/// file where it is, which cuts what was there first, is for that alone.
fn refused(e: &io::Error) -> bool {
    // (Windows: held open by another program, or a part of it locked.)
    e.kind() == io::ErrorKind::PermissionDenied || cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

fn save_with(path: &Path, numbered: bool, fill: impl Fn(&mut File) -> io::Result<()>) -> io::Result<PathBuf> {
    save_by(path, numbered, fill, beside, rename)
}

/// [`save_with`], given how a file is made beside another and how it's put in its place.
fn save_by(
    path: &Path,
    numbered: bool,
    fill: impl Fn(&mut File) -> io::Result<()>,
    beside: impl Fn(&Path) -> io::Result<(PathBuf, File)>,
    replace: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let before = if numbered { None } else { fs::metadata(path).ok() };
    // What a link leads to is replaced, not the link.
    let target = if before.is_some() { fs::canonicalize(path)? } else { path.to_path_buf() };
    if let Some(before) = &before {
        // Opened as the user's own programs would: refused when it's read-only.
        let mut there = OpenOptions::new().write(true).open(&target)?;
        // A device or a pipe: nothing to put in its place.
        if !before.is_file() {
            return fill(&mut there).map(|()| path.to_path_buf());
        }
    }
    let (scratch, mut file) = match beside(&target) {
        // A folder that takes no other name.
        Err(e) if refused(&e) && before.is_some() => return in_place(&target, &fill).map(|()| path.to_path_buf()),
        Err(e) if refused(&e) && !numbered => return made_there(&target, &fill).map(|()| path.to_path_buf()),
        made => made?,
    };
    if let Some(before) = &before {
        // Best effort: a USB key has no such thing.
        let _ = fs::set_permissions(&scratch, before.permissions());
    }
    // (Down to the disk: a full one, or a server's, may say so only then.)
    let written = fill(&mut file).and_then(|()| if numbered { Ok(()) } else { file.sync_all() });
    drop(file);
    let placed = written.and_then(|()| match before {
        Some(_) => match replace(&scratch, &target) {
            // Held open by another program, which on Windows keeps it from being replaced. The one
            // beside goes first: it leaves its room, and no copy of the message stays there.
            Err(e) if refused(&e) => fs::remove_file(&scratch).and_then(|()| in_place(&target, &fill)),
            done => done,
        }
        .map(|()| path.to_path_buf()),
        None => place_new(&scratch, &target, numbered),
    });
    if placed.is_err() {
        let _ = fs::remove_file(&scratch);
    }
    placed
}

/// The file at `target` written again where it is.
fn in_place(target: &Path, fill: impl Fn(&mut File) -> io::Result<()>) -> io::Result<()> {
    let mut there = OpenOptions::new().write(true).truncate(true).open(target)?;
    fill(&mut there).and_then(|()| there.sync_all())
}

/// A file made at `target`, where there's none: not there at all if it can't be whole.
fn made_there(target: &Path, fill: impl Fn(&mut File) -> io::Result<()>) -> io::Result<()> {
    let mut new = OpenOptions::new().write(true).create_new(true).open(target)?;
    let written = fill(&mut new).and_then(|()| new.sync_all());
    drop(new);
    if written.is_err() {
        let _ = fs::remove_file(target);
    }
    written
}

/// `scratch` put at `target`, or with a number when `numbered` and that's taken. The name is
/// taken first by an empty file made new, so no file made meanwhile is written over.
fn place_new(scratch: &Path, target: &Path, numbered: bool) -> io::Result<PathBuf> {
    let part = |s: Option<&std::ffi::OsStr>| s.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, extension) = (part(target.file_stem()), part(target.extension()));
    let end = (0..=LONGEST_STEM.min(stem.len())).rev().find(|i| stem.is_char_boundary(*i)).unwrap_or(0);
    let stem = stem.get(..end).unwrap_or_default();
    for n in 1..=if numbered { MOST_NUMBERED } else { 1 } {
        let at = match n {
            1 if !numbered => target.to_path_buf(),
            1 => target.with_file_name(format!("{stem}.{extension}")),
            _ => target.with_file_name(format!("{stem} ({n}).{extension}")),
        };
        match OpenOptions::new().write(true).create_new(true).open(&at) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
            Ok(taken) => {
                drop(taken);
                return match rename(scratch, &at) {
                    Ok(()) => Ok(at),
                    Err(e) => {
                        let _ = fs::remove_file(&at);
                        Err(e)
                    }
                };
            }
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// A file made new beside `target`, open to whoever any file made there is, under a short name
/// (`target`'s may be as long as a folder takes) that can't be told in advance.
fn beside(target: &Path) -> io::Result<(PathBuf, File)> {
    let mut tries = 1;
    loop {
        let at = scratch_beside(&target.with_file_name("quatrelle"));
        match OpenOptions::new().write(true).create_new(true).open(&at) {
            Ok(file) => return Ok((at, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < SCRATCH_TRIES => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_folder(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("quatrelle-saved-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// The disk full halfway: the file there before stays whole, and a new one isn't there at all.
    #[test]
    fn a_full_disk_leaves_what_was_there() {
        let dir = scratch_folder("full");
        let half = |file: &mut File| file.write_all(b"half of i").and_then(|()| Err(io::ErrorKind::StorageFull.into()));
        fs::write(dir.join("old.eml"), b"the message before").unwrap();
        for (name, numbered) in [("old.eml", false), ("new.eml", false), ("new.eml", true)] {
            assert_eq!(save_with(&dir.join(name), numbered, half).unwrap_err().kind(), io::ErrorKind::StorageFull);
            assert_eq!(names(&dir), ["old.eml"], "{name}, {numbered}");
            assert_eq!(fs::read(dir.join("old.eml")).unwrap(), b"the message before");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// While it is written, the file there before is whole and a new one has no name yet: whatever
    /// stops Quatrelle then, neither is cut.
    #[test]
    fn nothing_half_written_ever_has_the_name() {
        let dir = scratch_folder("half");
        let (old, new) = (dir.join("old.eml"), dir.join("new.eml"));
        fs::write(&old, b"before").unwrap();
        save_with(&old, false, |file| {
            file.write_all(b"after")?;
            assert_eq!(fs::read(&old).unwrap(), b"before");
            Ok(())
        })
        .unwrap();
        save_with(&new, false, |file| {
            assert!(!new.exists());
            file.write_all(b"new")
        })
        .unwrap();
        assert_eq!((fs::read(&old).unwrap(), fs::read(&new).unwrap(), names(&dir).len()), (b"after".to_vec(), b"new".to_vec(), 2));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A name of Quatrelle's own never costs a file: it gets a number, and one too long for a
    /// folder is cut.
    #[test]
    fn a_name_taken_gets_a_number() {
        let dir = scratch_folder("numbered");
        let at = dir.join("Plans v1.2.eml");
        fs::write(&at, b"another").unwrap();
        let save = |at: &Path| save_file(at, true, b"mail").unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!((save(&at), save(&at)), ("Plans v1.2 (2).eml".into(), "Plans v1.2 (3).eml".into()));
        assert_eq!(fs::read(&at).unwrap(), b"another");
        assert_eq!(save(&dir.join(format!("{}.msg", "😀".repeat(80)))), format!("{}.msg", "😀".repeat(60)));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A new file is open to whom any is; one replaced keeps who may read it; a link leads where
    /// it did; and a read-only file is refused.
    #[test]
    #[cfg(unix)]
    fn a_file_stays_who_it_was_for() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch_folder("mode");
        let mode = |at: &Path| fs::metadata(at).unwrap().permissions().mode() & 0o777;
        fs::write(dir.join("ordinary"), b"x").unwrap();
        save_file(&dir.join("new.eml"), false, b"mail").unwrap();
        assert_eq!(mode(&dir.join("new.eml")), mode(&dir.join("ordinary")));

        let shared = dir.join("shared.eml");
        fs::write(&shared, b"before").unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o664)).unwrap();
        std::os::unix::fs::symlink(&shared, dir.join("link.eml")).unwrap();
        save_file(&dir.join("link.eml"), false, b"after").unwrap();
        assert!(fs::symlink_metadata(dir.join("link.eml")).unwrap().is_symlink());
        assert_eq!((fs::read(&shared).unwrap(), mode(&shared)), (b"after".to_vec(), 0o664));

        fs::set_permissions(&shared, fs::Permissions::from_mode(0o444)).unwrap();
        // (Root may write anywhere: no refusal to see.)
        if OpenOptions::new().write(true).open(&shared).is_err() {
            assert_eq!(save_file(&shared, false, b"mail").unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(fs::read(&shared).unwrap(), b"after");
            // A folder that takes no new file: the one there is written all the same.
            fs::set_permissions(&shared, fs::Permissions::from_mode(0o644)).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
            let saved = save_file(&shared, false, b"again");
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!((saved.ok(), fs::read(&shared).unwrap()), (Some(shared.clone()), b"again".to_vec()));
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder that takes the name asked for and no other (a sandbox's portal): the file is made
    /// there, and nothing of it stays when it can't be whole.
    #[test]
    fn a_file_is_made_where_no_other_can_be() {
        let dir = scratch_folder("there");
        let new = dir.join("new.eml");
        made_there(&new, |file| file.write_all(b"mail")).unwrap();
        assert_eq!(fs::read(&new).unwrap(), b"mail");
        assert_eq!(made_there(&new, |_| Ok(())).unwrap_err().kind(), io::ErrorKind::AlreadyExists, "another's stays");
        assert_eq!(fs::read(&new).unwrap(), b"mail");
        let full = dir.join("full.eml");
        assert!(made_there(&full, |file| file.write_all(b"half").and_then(|()| Err(io::ErrorKind::StorageFull.into()))).is_err());
        assert!(!full.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The folder, or the file there before, refused: written where it is, and nothing left beside.
    /// No room, or a disk that fails: said, and what was there is whole.
    #[test]
    fn only_a_refusal_has_it_written_where_it_is() {
        let dir = scratch_folder("refusal");
        let at = dir.join("old.eml");
        let mail = |file: &mut File| file.write_all(b"after");
        for (why, there) in [(io::ErrorKind::PermissionDenied, true), (io::ErrorKind::StorageFull, false), (io::ErrorKind::Other, false)] {
            fs::write(&at, b"before").unwrap();
            let left: &[u8] = if there { b"after" } else { b"before" };
            let saved = save_by(&at, false, mail, |_| Err(why.into()), rename);
            assert_eq!((saved.is_ok(), fs::read(&at).unwrap().as_slice()), (there, left), "nothing made beside: {why}");
            fs::write(&at, b"before").unwrap();
            let saved = save_by(&at, false, mail, beside, |_, _| Err(why.into()));
            assert_eq!((saved.is_ok(), fs::read(&at).unwrap().as_slice()), (there, left), "not replaced: {why}");
            assert_eq!(names(&dir), ["old.eml"], "{why}");
            // A new one: made there when the folder takes no other, not at all when there's no room.
            let new = dir.join("new.eml");
            assert_eq!(save_by(&new, false, mail, |_| Err(why.into()), rename).is_ok(), there, "{why}");
            assert_eq!(new.exists(), there, "{why}");
            let _ = fs::remove_file(&new);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Held open by another program that lets it be written, and not replaced (the Explorer's
    /// preview): written where it is.
    #[test]
    #[cfg(windows)]
    fn a_file_held_open_is_written_where_it_is() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = scratch_folder("held");
        let at = dir.join("held.eml");
        fs::write(&at, b"before").unwrap();
        // Read and written by others (1 | 2), not deleted (4).
        let held = OpenOptions::new().read(true).share_mode(3).open(&at).unwrap();
        assert_eq!(save_file(&at, false, b"after").unwrap(), at);
        drop(held);
        assert_eq!((fs::read(&at).unwrap(), names(&dir)), (b"after".to_vec(), vec!["held.eml".to_string()]));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// What isn't a file is written to, never replaced.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_device_is_written_to() {
        assert!(save_file(Path::new("/dev/null"), false, b"mail").is_ok());
        assert_eq!(save_file(Path::new("/dev/full"), false, b"mail").unwrap_err().kind(), io::ErrorKind::StorageFull);
    }
}
