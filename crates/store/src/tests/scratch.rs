// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The folders of files handed to other apps (and of pictures pasted in a Teams conversation's
//! box): the user's own, cleared as Quatrelle goes, and their old files let go at its start.

use std::time::{Duration, SystemTime};

use super::*;

/// Files handed to other apps go in a folder of the user's own, made when missing; on Linux
/// and the BSDs not in the shared /tmp, and owner-only.
#[test]
fn scratch_folders_are_the_users_own() {
    let a = scratch_dir("test-scratch").unwrap();
    assert!(a.is_dir());
    assert_eq!(scratch_dir("test-scratch"), Some(a.clone()), "the same folder each time");
    if cfg!(all(unix, not(target_os = "macos"))) {
        assert!(!a.starts_with("/tmp"), "{}", a.display());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let parent = a.parent().unwrap();
            assert_eq!(fs::metadata(parent).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }
    let _ = fs::remove_dir(&a);
}

/// The files handed to other apps go in a folder of this Quatrelle's own inside the user's, by
/// kind, messages printed at once among them; it holds its lock while it runs. The others' stay
/// shared.
#[test]
fn handed_files_go_in_a_folder_of_this_quatrelles_own() {
    assert_eq!(HANDED, ["open", "thumbs", "frames", "print"]);
    let own = scratch_dir("open").unwrap();
    let tag = own.file_name().unwrap().to_string_lossy().into_owned();
    assert!(crate::scratch::handed::is_tag(&tag), "{tag}");
    assert_eq!(own.parent(), crate::scratch::scratch_path("open").as_deref());
    assert_eq!(scratch_dir("print").unwrap().file_name(), own.file_name(), "one tag for every kind");
    let lock = crate::scratch::scratch_path(crate::scratch::handed::LOCKS).unwrap().join(format!("{tag}.lock"));
    let other = fs::File::open(&lock).unwrap();
    assert!(matches!(other.try_lock(), Err(fs::TryLockError::WouldBlock)), "held while it runs");
    assert_eq!(scratch_dir("teams"), crate::scratch::scratch_path("teams"), "pasted pictures stay shared, kept across starts");
    // Its own folders, and a numbered one in them (a print preview beside the one the viewer
    // has), are where a copy handed before is written over; nowhere else.
    let print = scratch_dir("print").unwrap();
    for dir in [own.clone(), print.clone(), print.join("1"), print.join("19")] {
        assert!(handed_folder(&dir), "{dir:?}");
    }
    let shared = crate::scratch::scratch_path("open").unwrap();
    for dir in [shared.clone(), shared.join("1"), print.join("1x"), print.join("1").join("2"), crate::scratch::scratch_path("teams").unwrap()] {
        assert!(!handed_folder(&dir), "{dir:?}");
    }
}

/// Quatrelle starting lets go of the pictures pasted more than a week ago, and only of them: a
/// message still waiting may name a younger one (one too big to go inside its message goes up as a
/// file, read when its turn comes); the folder, and what's in it that isn't a file, stay.
#[test]
fn only_pasted_pictures_older_than_a_week_go_at_the_start() {
    let dir = std::env::temp_dir().join(format!("quatrelle-remove-older-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("folder")).unwrap();
    let now = SystemTime::now();
    let aged = |name: &str, days: u64| {
        let path = dir.join(name);
        fs::write(&path, b"png").unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_modified(now - Duration::from_secs(days * 86_400)).unwrap();
        path
    };
    let (new, six, eight) = (aged("pasted-1.png", 0), aged("pasted-2.png", 6), aged("pasted-3.png", 8));
    assert_eq!(PASTED_KEPT, Duration::from_secs(7 * 86_400));
    assert_eq!(remove_older(&dir, PASTED_KEPT, now), 1);
    assert!(new.exists() && six.exists(), "younger than a week: kept");
    assert!(!eight.exists(), "older: gone");
    assert!(dir.join("folder").is_dir(), "a folder in it stays");
    let _ = fs::remove_dir_all(&dir);
}
