// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Issue #336: the folders files are handed to other apps in are cleared of what's old enough, and
//! of the folders that leaves empty; what was handed a moment ago, or is held, stays. Each
//! Quatrelle clears its own and those of Quatrelles that ended, never one running's; nothing
//! through a link, nothing in a data folder.

use std::time::{Duration, SystemTime};

use super::*;
use crate::scratch::handed::{clear_at, lock_new};

/// This Quatrelle's tag in these tests, and another's.
const OWN: &str = "100-a1";
const OTHER: &str = "200-b2";

/// A test's own folder standing for the user's folders of files handed to other apps.
fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-handed-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("handed")).unwrap();
    dir
}

/// A clear of the folders under `root`, as the Quatrelle tagged `own`.
fn clear(root: &Path, own: &str, older_than: Duration, keep: &[PathBuf], now: SystemTime) -> usize {
    clear_at(&|name: &str| Some(root.join(name)), own, older_than, keep, now)
}

/// A file at `path` (its folder made) last written `ago` before `now`.
fn written(path: &Path, ago: Duration, now: SystemTime) {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(path, b"%PDF").unwrap();
    dated(path, now.checked_sub(ago).unwrap());
}

fn dated(path: &Path, at: SystemTime) {
    fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
}

/// The files under `dir`, by their paths under it with `/`, in order.
fn left(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap().map(std::result::Result::unwrap) {
            if e.file_type().unwrap().is_dir() {
                walk(&e.path(), root, out);
            } else {
                out.push(e.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// A lock file for the Quatrelle tagged `tag` (held by no one).
fn lock_of(root: &Path, tag: &str) -> PathBuf {
    let path = root.join("handed").join(format!("{tag}.lock"));
    fs::write(&path, b"").unwrap();
    path
}

const fn minutes(n: u64) -> Duration {
    Duration::from_secs(n * 60)
}

const fn days(n: u64) -> Duration {
    Duration::from_secs(n * 86_400)
}

/// As Quatrelle closes: what it handed out before goes, numbered folders left empty with it; a
/// file handed a moment ago stays (its app may not have opened it yet). A file dated well after
/// now (a clock put back since) goes as an old one. Its own folder stays, for what it hands next.
#[test]
fn closing_clears_all_but_what_was_just_handed() {
    let root = root("closing");
    let now = SystemTime::now();
    let own = root.join("open").join(OWN);
    written(&own.join("old.pdf"), minutes(3), now);
    written(&own.join("2").join("held before.docx"), minutes(30), now);
    written(&own.join("3").join("just printed.pdf"), Duration::from_secs(5), now);
    written(&own.join("just opened.pdf"), Duration::ZERO, now);
    let later = own.join("from a clock ahead.pdf");
    written(&later, Duration::ZERO, now);
    dated(&later, now + Duration::from_secs(48 * 3600));

    assert_eq!(clear(&root, OWN, JUST_HANDED, &[], now), 3);
    assert_eq!(left(&own), ["3/just printed.pdf", "just opened.pdf"]);
    assert!(!own.join("2").exists(), "a numbered folder left empty goes");

    // Nothing to leave behind (a portable copy): all of it; the folder stays, empty.
    clear(&root, OWN, Duration::ZERO, &[], now);
    assert!(own.is_dir() && left(&own).is_empty());
    let _ = fs::remove_dir_all(root);
}

/// As Quatrelle starts: what a Quatrelle that ended left goes once a day old; at a close, all
/// but what it handed a moment ago, and then its lock goes with its last folder.
#[test]
fn what_an_ended_quatrelle_left_goes_a_day_on_or_at_a_close() {
    let root = root("ended");
    let now = SystemTime::now();
    let lock = lock_of(&root, OTHER);
    written(&root.join("thumbs").join(OTHER).join("this morning.png"), Duration::from_secs(3 * 3600), now);
    written(&root.join("frames").join(OTHER).join("last week.png"), days(7), now);

    clear(&root, OWN, JUST_HANDED, &[], now);
    assert!(root.join("frames").join(OTHER).exists(), "a lock this new may be a Quatrelle starting");
    dated(&lock, now.checked_sub(days(8)).unwrap());

    clear(&root, OWN, LEFT_OVER, &[], now);
    assert!(root.join("thumbs").join(OTHER).join("this morning.png").exists(), "younger than a day");
    assert!(!root.join("frames").join(OTHER).exists(), "a week old: gone, its folder with it");
    assert!(lock.exists(), "its lock stays while a folder of it does");

    clear(&root, OWN, JUST_HANDED, &[], now);
    assert!(!root.join("thumbs").join(OTHER).exists(), "at a close, all of it");
    assert!(!lock.exists(), "its lock goes with its last folder");
    let _ = fs::remove_dir_all(root);
}

/// Two Quatrelles running (two data folders) never clear each other's files, even a portable
/// copy leaving nothing behind; nor the pictures pasted in Teams while the other runs. Once it has
/// ended, its files go.
#[test]
fn two_quatrelles_dont_clear_each_others_files() {
    let root = root("two");
    let now = SystemTime::now();
    let other = root.join("open").join(OTHER).join("report.docx");
    let own = root.join("open").join(OWN).join("budget.xlsx");
    let pasted = root.join("teams").join("pasted-1.png");
    for f in [&other, &own, &pasted] {
        written(f, days(7), now);
    }
    // Each holds its lock while it runs, as `instance` does.
    let running = |tag: &str| {
        let lock = fs::File::create(root.join("handed").join(format!("{tag}.lock"))).unwrap();
        lock.lock().unwrap();
        lock
    };
    let (held_other, held_own) = (running(OTHER), running(OWN));

    clear(&root, OWN, Duration::ZERO, &[], now);
    assert!(other.exists(), "the other Quatrelle's file stays");
    assert!(pasted.exists(), "the pictures pasted stay while another Quatrelle runs");
    assert!(!own.exists(), "its own goes");

    written(&own, days(7), now);
    clear(&root, OTHER, Duration::ZERO, &[], now);
    assert!(own.exists() && !other.exists(), "the same the other way");

    written(&other, days(7), now);
    drop(held_other);
    dated(&root.join("handed").join(format!("{OTHER}.lock")), now.checked_sub(days(7)).unwrap());
    clear(&root, OWN, Duration::ZERO, &[], now);
    assert!(!other.exists() && !root.join("open").join(OTHER).exists(), "ended: its files go");
    assert!(!pasted.exists(), "no other Quatrelle: the pictures pasted go with a portable copy");
    drop(held_own);
    let _ = fs::remove_dir_all(root);
}

/// What an older Quatrelle left (no tag, no lock) goes once a day old, even when nothing is to be
/// left behind: it can't be told from another Quatrelle's.
#[test]
fn an_older_quatrelles_files_go_once_a_day_old() {
    let root = root("older");
    let now = SystemTime::now();
    let open = root.join("open");
    written(&open.join("report.pdf"), Duration::from_secs(3 * 3600), now);
    written(&open.join("old.pdf"), days(2), now);
    written(&open.join("2").join("notes.txt"), days(3), now);
    written(&open.join("300-c3").join("no lock.pdf"), Duration::from_secs(3600), now);
    assert_eq!(clear(&root, OWN, Duration::ZERO, &[], now), 2);
    assert_eq!(left(&open), ["300-c3/no lock.pdf", "report.pdf"]);
    let _ = fs::remove_dir_all(root);
}

/// A link in these folders is removed as itself: the file or folder it names, outside them, is
/// never followed nor touched; nor is a kind's folder, or a lock, that is a link.
#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    use std::os::unix::fs::symlink;
    let root = root("links");
    let now = SystemTime::now();
    let outside = root.join("outside");
    written(&outside.join("secret.txt"), days(30), now);
    written(&outside.join("folder").join("old.txt"), days(30), now);
    let own = root.join("open").join(OWN);
    fs::create_dir_all(&own).unwrap();
    symlink(outside.join("secret.txt"), own.join("link.txt")).unwrap();
    symlink(outside.join("folder"), own.join("linked folder")).unwrap();
    // A kind's folder, a Quatrelle's folder and a lock that are links.
    symlink(&outside, root.join("frames")).unwrap();
    fs::create_dir_all(root.join("thumbs")).unwrap();
    symlink(outside.join("folder"), root.join("thumbs").join(OTHER)).unwrap();
    symlink(outside.join("secret.txt"), root.join("handed").join(format!("{OTHER}.lock"))).unwrap();

    clear(&root, OWN, Duration::ZERO, &[], now);
    assert_eq!(left(&outside), ["folder/old.txt", "secret.txt"], "nothing reached through a link");
    assert_eq!(fs::read(outside.join("secret.txt")).unwrap(), b"%PDF");
    assert!(fs::symlink_metadata(own.join("link.txt")).is_err(), "the link itself goes");
    assert!(fs::symlink_metadata(own.join("linked folder")).is_err());
    assert!(fs::symlink_metadata(root.join("frames")).is_ok_and(|m| m.file_type().is_symlink()), "a kind's link isn't looked in");
    let _ = fs::remove_dir_all(root);
}

/// A data folder is never touched nor walked, even inside these folders, even when nothing is
/// to be left behind; one that holds them keeps all of it.
#[test]
fn a_data_folder_is_never_touched() {
    let root = root("data");
    let now = SystemTime::now();
    let old_layout = root.join("open").join("older copy");
    let data = old_layout.join("data");
    written(&data.join("accounts.json"), days(7), now);
    written(&data.join("Quatrelle Files").join("work.quatrelle"), days(7), now);
    written(&old_layout.join("old.pdf"), days(7), now);
    let own = root.join("open").join(OWN);
    written(&own.join("kept").join("ui.json"), days(7), now);
    written(&own.join("opened.pdf"), days(7), now);

    clear(&root, OWN, Duration::ZERO, &[data.clone(), own.join("kept")], now);
    assert_eq!(left(&data), ["Quatrelle Files/work.quatrelle", "accounts.json"]);
    assert!(own.join("kept").join("ui.json").exists());
    assert!(!old_layout.join("old.pdf").exists() && !own.join("opened.pdf").exists(), "beside them, what's old goes");

    written(&own.join("opened.pdf"), days(7), now);
    assert_eq!(clear(&root, OWN, Duration::ZERO, std::slice::from_ref(&root), now), 0, "in a data folder: nothing");
    assert!(own.join("opened.pdf").exists());
    let _ = fs::remove_dir_all(root);
}

/// On Windows, a file an app holds open (as Word holds the one it shows) can't be removed: it
/// stays, nothing else is held up, and it goes at a later clear once let go.
#[cfg(windows)]
#[test]
fn a_file_an_app_holds_stays_for_later() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = root("held-open");
    let now = SystemTime::now();
    let own = root.join("open").join(OWN);
    let held = own.join("report.docx");
    written(&held, minutes(10), now);
    written(&own.join("other.pdf"), minutes(10), now);
    let app = fs::OpenOptions::new().read(true).share_mode(0).open(&held).unwrap();
    clear(&root, OWN, JUST_HANDED, &[], now);
    assert!(held.exists() && !own.join("other.pdf").exists());
    drop(app);
    clear(&root, OWN, JUST_HANDED, &[], now);
    assert!(!held.exists());
    let _ = fs::remove_dir_all(root);
}

/// Review 1.8, Z4-1: an attachment is handed over read-only (changed in its app, it's saved
/// elsewhere); a clear still removes it, on Windows too, where a read-only file is refused
/// removal on a disk but NTFS's.
#[test]
fn a_file_handed_read_only_still_goes() {
    let root = root("read-only");
    let now = SystemTime::now();
    let own = root.join("open").join(OWN);
    let handed = own.join("report.docx");
    written(&handed, minutes(10), now);
    let mut perms = fs::metadata(&handed).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&handed, perms).unwrap();
    assert_eq!(clear(&root, OWN, JUST_HANDED, &[], now), 1);
    assert!(!handed.exists());
    let _ = fs::remove_dir_all(root);
}

/// Review 1.8, Z4-3: a Quatrelle starting that can't take its new lock (held elsewhere a while)
/// removes the file: with no lock at all, its folders are another's whose lock is gone, cleared
/// once a day old, not those of one that ended.
#[test]
fn a_lock_not_taken_leaves_no_file() {
    let root = root("not-taken");
    let path = root.join("handed").join(format!("{OTHER}.lock"));
    let made = fs::File::create(&path).unwrap();
    let elsewhere = fs::File::open(&path).unwrap();
    elsewhere.lock().unwrap();
    assert!(lock_new(made, &path, 3).is_none());
    assert!(!path.exists(), "a lock not taken is removed, not left free");
    drop(elsewhere);
    let _ = fs::remove_dir_all(root);
}

/// Review 1.8, Z4-3: a lock made a moment ago may be a Quatrelle starting, about to take it. A
/// clear leaves it alone (holding it would leave that one without) and keeps its files as a
/// running one's, the pictures pasted in Teams too.
#[test]
fn a_lock_just_made_is_a_quatrelle_starting() {
    let root = root("starting");
    let now = SystemTime::now();
    let lock = lock_of(&root, OTHER);
    let handed = root.join("open").join(OTHER).join("report.pdf");
    written(&handed, minutes(10), now);
    let pasted = root.join("teams").join("pasted-1.png");
    written(&pasted, days(1), now);
    clear(&root, OWN, JUST_HANDED, &[], now);
    assert!(handed.exists(), "its files stay");
    clear(&root, OWN, Duration::ZERO, &[], now);
    assert!(handed.exists() && pasted.exists(), "even for a copy leaving nothing behind");
    assert!(lock.exists());
    let _ = fs::remove_dir_all(root);
}

/// The user's recorded voice is no other app's to open: a Quatrelle's own goes as it closes,
/// however recent, for everyone and not only for a copy leaving nothing behind. While it runs, and
/// as it starts, it stays: a recording may be under way, or kept to be sent again.
#[test]
fn the_voice_recorded_goes_as_quatrelle_closes() {
    let root = root("voice-closing");
    let now = SystemTime::now();
    let own = root.join("voice").join(OWN);
    let recorded = own.join("voice-1.wav");
    for (older_than, stays) in [(LEFT_OVER, true), (JUST_HANDED, false), (Duration::ZERO, false)] {
        written(&recorded, Duration::ZERO, now);
        clear(&root, OWN, older_than, &[], now);
        assert_eq!(recorded.exists(), stays, "{older_than:?}");
    }
    let _ = fs::remove_dir_all(root);
}

/// What a Quatrelle that ended without closing (killed, a crash) had recorded goes at the next
/// start, at once and not a week later: nothing on screen says it is there any more. So it is when
/// that one had only just started: its folder of recordings is made once its lock is taken, so a
/// free lock beside one isn't a Quatrelle about to take it. Never another's that runs.
#[test]
fn the_voice_an_ended_quatrelle_left_goes_at_the_next_start() {
    let root = root("voice-ended");
    let now = SystemTime::now();
    let left_by = |tag: &str| {
        let recorded = root.join("voice").join(tag).join("voice-1.wav");
        written(&recorded, Duration::from_secs(5), now);
        recorded
    };
    let (ended, just_started, running, untold) = (left_by(OTHER), left_by("300-c3"), left_by("400-d4"), left_by("500-e5"));
    dated(&lock_of(&root, OTHER), now.checked_sub(days(1)).unwrap());
    lock_of(&root, "300-c3");
    let held = fs::File::create(root.join("handed").join("400-d4.lock")).unwrap();
    held.lock().unwrap();
    clear(&root, OWN, LEFT_OVER, &[], now);
    assert!(!ended.exists() && !just_started.exists(), "ended: gone");
    assert!(!root.join("handed").join(format!("{OTHER}.lock")).exists() && !root.join("voice").join(OTHER).exists());
    assert!(running.exists(), "another that runs keeps its own");
    assert!(untold.exists(), "without a lock it can't be told: it may run");
    clear(&root, OWN, LEFT_OVER, &[], now + days(2));
    assert!(running.exists() && !untold.exists(), "a day old, it goes");
    drop(held);
    let _ = fs::remove_dir_all(root);
}

/// Replaced by a link, the folder of recordings isn't looked in.
#[cfg(unix)]
#[test]
fn a_link_in_the_place_of_the_recordings_isnt_followed() {
    let root = root("voice-link");
    let now = SystemTime::now();
    let outside = root.join("outside").join(OWN).join("letter.txt");
    written(&outside, days(30), now);
    std::os::unix::fs::symlink(root.join("outside"), root.join("voice")).unwrap();
    clear(&root, OWN, Duration::ZERO, &[], now);
    assert!(outside.exists());
    let _ = fs::remove_dir_all(root);
}
