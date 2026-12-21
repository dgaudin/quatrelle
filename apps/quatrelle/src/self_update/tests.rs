// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
use super::install::*;
use super::*;

/// A SHA-256, as the updater keeps it with a file that was checked.
const SUM: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// A file's SHA-256, as the updater checked it.
fn sum_of(path: &Path) -> String {
    quatrelle_net::updates::sha256_file(path).unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-update-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn verbatim_paths_are_made_plain() {
    assert_eq!(plain(PathBuf::from(r"\\?\C:\Tools\Quatrelle\quatrelle.exe")), PathBuf::from(r"C:\Tools\Quatrelle\quatrelle.exe"));
    assert_eq!(plain(PathBuf::from(r"\\?\UNC\server\share\m.exe")), PathBuf::from(r"\\server\share\m.exe"));
    assert_eq!(plain(PathBuf::from("/Applications/Quatrelle.app")), PathBuf::from("/Applications/Quatrelle.app"));
}

/// A new AppImage takes the old one's place, runnable, and leaves nothing beside it; one left at
/// the name a copy used to be made under (a link, say) is never written through.
#[test]
fn an_appimage_is_replaced_through_a_file_of_its_own() {
    let dir = scratch("appimage-replace");
    let (new, image, other) = (dir.join("download.AppImage"), dir.join("MailCraft.AppImage"), dir.join("someone-elses"));
    std::fs::write(&new, b"the new version").unwrap();
    std::fs::write(&image, b"the old version").unwrap();
    std::fs::write(&other, b"not MailCraft's").unwrap();
    // The name the copy was made under before: a link there led the update elsewhere.
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other, dir.join(".MailCraft.AppImage.new")).unwrap();
    #[cfg(not(unix))]
    std::fs::write(dir.join(".MailCraft.AppImage.new"), b"left over").unwrap();
    replace_appimage(&new, &image, &sum_of(&new)).unwrap();
    assert_eq!(std::fs::read(&image).unwrap(), b"the new version");
    assert_eq!(std::fs::read(&other).unwrap(), b"not MailCraft's");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&image).unwrap().permissions().mode() & 0o777, 0o755);
    }
    let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left, [".MailCraft.AppImage.new", "MailCraft.AppImage", "download.AppImage", "someone-elses"]);
    // A download that can't be read changes nothing, and leaves nothing.
    assert!(replace_appimage(&dir.join("gone.AppImage"), &image, SUM).is_err());
    assert_eq!(std::fs::read(&image).unwrap(), b"the new version");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An AppImage that isn't what was checked (changed in the folder it waited in) never takes the
/// old one's place: the bytes copied are the bytes summed, and nothing is left beside it.
#[test]
fn an_appimage_changed_since_it_was_checked_isnt_put_in_place() {
    let dir = scratch("appimage-changed");
    let (new, image) = (dir.join("download.AppImage"), dir.join("Quatrelle.AppImage"));
    std::fs::write(&image, b"the old version").unwrap();
    // SUM is the empty file's: what waits now isn't it.
    std::fs::write(&new, b"something else").unwrap();
    let err = replace_appimage(&new, &image, SUM).unwrap_err();
    assert!(err.contains(CHANGED), "{err}");
    assert_eq!(std::fs::read(&image).unwrap(), b"the old version");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing left beside it");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A release whose installer came unlike its checksums isn't downloaded again by the hourly
/// check in this run (each try was up to two downloads); Download asked for by hand tries again.
#[test]
fn a_release_unlike_its_checksums_isnt_downloaded_again_by_the_hour() {
    let mut kept = Vec::new();
    remember_mismatch(&mut kept, "v1.10.0");
    assert!(passed_over(&kept, "v1.10.0", false), "the hourly check passes it over");
    assert!(!passed_over(&kept, "v1.10.0", true), "asked for by hand: tried again");
    assert!(!passed_over(&kept, "v1.10.1", false), "a newer one is downloaded");
    for n in 0..40 {
        remember_mismatch(&mut kept, &format!("v2.0.{n}"));
    }
    remember_mismatch(&mut kept, "v2.0.39");
    assert!(kept.len() <= 16 && passed_over(&kept, "v2.0.39", false) && !passed_over(&kept, "v1.10.0", false), "{kept:?}");
}

#[test]
fn checks_spread_around_the_hour() {
    let waits: Vec<u64> = [0, 1, 599, 600, 1200, u64::MAX].iter().map(|s| next_wait(*s).as_secs()).collect();
    assert!(waits.iter().all(|w| (50 * 60..=70 * 60).contains(w)), "{waits:?}");
    assert_ne!(waits[0], waits[2]);
}

/// A check that fails (no connection, GitHub's quota used up) is tried again sooner than the
/// hour, then less and less often.
#[test]
fn failed_checks_back_off_up_to_the_hour() {
    let waits: Vec<u64> = (1..=8).map(|n| retry_wait(n).as_secs() / 60).collect();
    assert_eq!(waits, [5, 10, 20, 40, 60, 60, 60, 60]);
    assert_eq!(retry_wait(u32::MAX), EVERY);
}

#[test]
fn the_version_just_installed_isnt_offered_again_for_a_day() {
    let dir = scratch("marker");
    let (old, new) = ("0.21.0 1111111", "0.21.0 2222222");
    assert!(!just_installed(&dir, "v0.21.0-test.19", 1_000_000, new));
    // Written by the build that installed it; read by the new one.
    std::fs::write(dir.join(MARKER), format!("v0.21.0-test.19\n1000000\n{old}\n")).unwrap();
    assert!(just_installed(&dir, "v0.21.0-test.19", 1_000_000 + 3600, new));
    assert!(!just_installed(&dir, "v0.21.0-test.20", 1_000_000 + 3600, new), "another version is offered");
    assert!(!just_installed(&dir, "v0.21.0-test.19", 1_000_000 + JUST_INSTALLED_FOR, new), "a day later it may be again");
    assert!(!just_installed(&dir, "v0.21.0-test.19", 999_000, new), "a clock gone back proves nothing");
    // Read by the build that wrote it, still running: the install didn't take (refused, failed,
    // or put off while Quatrelle still ran), and the version is offered again.
    assert!(!just_installed(&dir, "v0.21.0-test.19", 1_000_000 + 3600, old));
    // A marker from before it named its build holds as it did.
    std::fs::write(dir.join(MARKER), "v0.21.0-test.19\n1000000\n").unwrap();
    assert!(just_installed(&dir, "v0.21.0-test.19", 1_000_000 + 3600, old));
    std::fs::write(dir.join(MARKER), "junk").unwrap();
    assert!(!just_installed(&dir, "junk", 1_000_000, new));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A download left part way is carried on soon after start.
#[test]
fn a_partial_download_is_noticed() {
    let dir = scratch("part");
    assert!(!has_part(&dir) && !has_part(&dir.join("missing")));
    std::fs::write(dir.join("quatrelle-0.25.0-windows-x64.msi"), b"").unwrap();
    assert!(!has_part(&dir));
    std::fs::write(dir.join("quatrelle-0.25.0-windows-x64.msi.42.part"), b"").unwrap();
    assert!(has_part(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Paths with quotes and spaces stay one word in the helper's scripts.
#[test]
fn helper_scripts_quote_their_paths() {
    let odd = Path::new(r"C:\Users\O'Brien\My Apps\quatrelle-0.21.0-windows-x64.msi");
    let msi = msi_step(odd, Path::new(r"C:\Data\x.msi"), SUM, Path::new("/w/why")).unwrap();
    // The installer by its full path, never through `%SystemRoot%` (whoever starts Quatrelle may set it).
    // Where Windows says its folders are, in its own case (`system32` on a real Windows).
    let lower = msi.to_lowercase();
    assert!(
        lower.contains("-filepath 'c:\\windows\\system32") && lower.contains("msiexec.exe' -argumentlist") && !lower.contains("systemroot"),
        "{msi}"
    );
    assert!(msi.contains(r#"'"C:\Users\O''Brien\My Apps\quatrelle-0.21.0-windows-x64.msi"'"#), "{msi}");
    let zip = portable_step(Path::new(r"C:\Tools\Quatrelle\x.zip"), Path::new(r"C:\Tools\Mail'Craft"), SUM, Path::new("/w/why"));
    assert!(zip.contains(r"-Destination 'C:\Tools\Mail''Craft'"), "{zip}");
    // PowerShell ends a quoted string at a typographic quote as well: doubled too.
    assert_eq!(ps_quote("D:\\Zoë’s ‘mail’ ‚x‛"), "'D:\\Zoë’’s ‘‘mail’’ ‚‚x‛‛'");
    assert_eq!(sh_quote("/Applications/Mail'Craft.app"), r"'/Applications/Mail'\''Craft.app'");
    let mac = mac_step(Path::new("/tmp/m.dmg"), Path::new("/Applications/Quatrelle.app"), SUM, Path::new("/w/why"));
    assert!(mac.contains("ditto \"$m/Quatrelle.app\" '/Applications/Quatrelle.app'.new"), "{mac}");
    // Only a whole copy takes the app's place, and a failed move puts the old one back.
    assert!(mac.contains("else rm -rf '/Applications/Quatrelle.app'.new;"), "a copy left by an earlier try goes first: {mac}");
    assert!(mac.contains("[ $ok -eq 0 ] &&") && mac.contains("|| mv '/Applications/Quatrelle.app'.old '/Applications/Quatrelle.app'"), "{mac}");
}

/// The helper installs nothing while Quatrelle still runs (it waited and Quatrelle didn't end):
/// copied over a running copy, some files would be new and some old. Once Quatrelle has ended,
/// the step runs. The helper's own shell runs the script, with the wait cut to a second.
#[test]
fn nothing_is_installed_while_quatrelle_still_runs() {
    let dir = scratch("still-running");
    let done = dir.join("installed");
    let log = dir.join("install.log");
    let ended = {
        let mut child = if cfg!(windows) {
            std::process::Command::new("cmd").args(["/C", "exit"]).spawn().unwrap()
        } else {
            std::process::Command::new("true").spawn().unwrap()
        };
        let pid = child.id();
        child.wait().unwrap();
        pid
    };
    for (pid, installs) in [(std::process::id(), false), (ended, true)] {
        let _ = std::fs::remove_file(&done);
        let status = if cfg!(windows) {
            let step = format!("Set-Content -LiteralPath {} -Value yes", ps_quote(&done.display().to_string()));
            let script = windows_script(pid, &step, Path::new(r"C:\nowhere\quatrelle.exe"), false, &log, &dir.join("why"), 1);
            std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]).status().unwrap()
        } else {
            let step = format!("echo yes > {}", sh_quote(&done));
            std::process::Command::new("sh").arg("-c").arg(unix_script(pid, &step, None, &log, &dir.join("why"), 1)).status().unwrap()
        };
        assert!(status.success());
        assert_eq!(done.exists(), installs, "pid {pid}: {}", std::fs::read_to_string(&log).unwrap_or_default());
        if !installs {
            assert!(std::fs::read_to_string(&log).unwrap_or_default().contains("still running"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `Wait-Process` that fails at once (stood in for; seen upstream on a tester's Windows, the
/// update put off each time Quatrelle closed): the helper still waits for Quatrelle to end, then
/// installs, and the transcript says what `Wait-Process` said.
#[cfg(windows)]
#[test]
fn the_update_waits_when_wait_process_fails() {
    let dir = scratch("wait-fails");
    let done = dir.join("installed");
    let log = dir.join("install.log");
    // Quatrelle, ending two seconds or so after the helper starts.
    let mut running = std::process::Command::new("ping").args(["-n", "3", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    let step = format!("Set-Content -LiteralPath {} -Value yes", ps_quote(&done.display().to_string()));
    let refuses = "function Wait-Process { [CmdletBinding()] param($Id, $Timeout) Write-Error 'Access is denied' }; ";
    let script =
        refuses.to_string() + &windows_script(running.id(), &step, Path::new(r"C:\nowhere\quatrelle.exe"), false, &log, &dir.join("why"), 30);
    let status = std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]).status().unwrap();
    running.wait().unwrap();
    assert!(status.success());
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(done.exists(), "installed once it ended: {said}");
    assert!(!dir.join("why").exists(), "{said}");
    // Its lines (the transcript's head has the whole script, the words for one still running too).
    let line = |l: &str| said.lines().any(|s| s.trim() == l);
    assert!(line("Wait-Process: Access is denied") && !line("Quatrelle is still running: the update waits for next time"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The updater's check that it can write in the app's folder never goes through a link planted
/// at the name it used to write (`.quatrelle-update-probe-<process>`): the file the link points
/// at keeps its contents, and the link stays.
#[cfg(unix)]
#[test]
fn the_updaters_write_check_never_goes_through_a_link() {
    let dir = scratch("probe-link");
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    let other = dir.join("elsewhere.txt");
    std::fs::write(&other, b"keep me").unwrap();
    let planted = app.join(format!(".quatrelle-update-probe-{}", std::process::id()));
    std::os::unix::fs::symlink(&other, &planted).unwrap();
    let ok = writable(&app);
    let (kept, link) = (std::fs::read(&other).unwrap(), std::fs::symlink_metadata(&planted).map(|m| m.is_symlink()));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok);
    assert_eq!(kept, b"keep me");
    assert!(link.is_ok_and(|l| l), "the link stays");
}

/// The Mac step run by a shell, `hdiutil` and `ditto` stood in for: a disk image refused twice
/// (the system still busy with it) is attached the third time and the app replaced; one refused
/// every time leaves the app as it was.
#[cfg(unix)]
#[test]
fn a_busy_disk_image_is_attached_again() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("busy-dmg");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let tries = dir.join("tries");
    let tool = |name: &str, body: &str| {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // attach: refused while `tries` has no more than $REFUSE lines, then "mounts" the new app.
    let t = tries.display();
    tool(
        "hdiutil",
        &format!(
            "[ \"$1\" = attach ] || exit 0; echo x >> '{t}'; [ $(wc -l < '{t}') -gt $REFUSE ] || exit 1; mkdir -p \"$5/Quatrelle.app\" && echo new > \"$5/Quatrelle.app/v\""
        ),
    );
    tool("ditto", "cp -R \"$1\" \"$2\"");
    // The waits are cut short.
    tool("sleep", "exit 0");
    for (refuse, want) in [("2", "new"), ("99", "old")] {
        let _ = std::fs::remove_file(&tries);
        let app = dir.join("Quatrelle.app");
        let _ = std::fs::remove_dir_all(&app);
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("v"), "old").unwrap();
        let dmg = dir.join("m.dmg");
        std::fs::write(&dmg, "").unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        std::process::Command::new("sh")
            .arg("-c")
            .arg(mac_step(&dmg, &app, SUM, &dir.join("why")))
            .env("PATH", path)
            .env("REFUSE", refuse)
            .status()
            .unwrap();
        assert_eq!(std::fs::read_to_string(app.join("v")).unwrap().trim(), want, "refused {refuse} times");
        assert_eq!(dmg.exists(), want == "old", "refused {refuse} times: the download is kept only when it wasn't used");
        assert_eq!(dir.join("why").exists(), want == "old", "refused {refuse} times: the reason is written when the app wasn't put in place");
        let _ = std::fs::remove_file(dir.join("why"));
        let attempts = std::fs::read_to_string(&tries).unwrap().lines().count();
        assert_eq!(attempts, if refuse == "2" { 3 } else { 7 }, "refused {refuse} times");
    }
    // A disk image that isn't what was checked (SUM is the empty file's) is never attached: the
    // app stays, the image goes, and why is said.
    let _ = std::fs::remove_file(&tries);
    let (app, dmg) = (dir.join("Quatrelle.app"), dir.join("m.dmg"));
    std::fs::write(&dmg, "changed").unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    std::process::Command::new("sh")
        .arg("-c")
        .arg(mac_step(&dmg, &app, SUM, &dir.join("why")))
        .env("PATH", path)
        .env("REFUSE", "0")
        .status()
        .unwrap();
    assert_eq!(std::fs::read_to_string(app.join("v")).unwrap().trim(), "old");
    assert!(!tries.exists(), "never attached");
    assert!(!dmg.exists(), "the image that changed goes");
    assert!(std::fs::read_to_string(dir.join("why")).unwrap_or_default().contains(CHANGED));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A portable zip that can't be unpacked changes nothing and stays, to be tried again from (the
/// check takes a file already there and right as it is, rather than downloading it again); one
/// that unpacks is put in place and goes.
#[cfg(windows)]
#[test]
fn a_damaged_portable_zip_is_kept() {
    let dir = scratch("zip-damaged");
    let app = dir.join("Quatrelle");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("quatrelle.exe"), b"old").unwrap();
    let ps =
        |script: &str| std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]).status().unwrap();
    let bad = dir.join("bad.zip");
    std::fs::write(&bad, b"not a zip").unwrap();
    ps(&portable_step(&bad, &app, &sum_of(&bad), Path::new("/w/why")));
    assert_eq!(std::fs::read(app.join("quatrelle.exe")).unwrap(), b"old");
    assert!(bad.is_file(), "kept, to be tried again");
    assert!(!app.join(".quatrelle-update").exists());
    let top = dir.join("pack").join("quatrelle-0.40.0-windows-x64");
    std::fs::create_dir_all(&top).unwrap();
    std::fs::write(top.join("quatrelle.exe"), b"new").unwrap();
    let good = dir.join("good.zip");
    let q = |p: &std::path::Path| ps_quote(&p.display().to_string());
    assert!(ps(&format!("Compress-Archive -Path {} -DestinationPath {}", q(&top), q(&good))).success());
    ps(&portable_step(&good, &app, &sum_of(&good), Path::new("/w/why")));
    assert_eq!(std::fs::read(app.join("quatrelle.exe")).unwrap(), b"new");
    assert!(!good.exists(), "installed: the download goes");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The kind of copy is told from where the exe is (Windows: beside a portable marker, or in
/// Program Files\Quatrelle); the names pick the matching file of a release.
#[test]
fn the_install_kind_follows_where_quatrelle_is() {
    if cfg!(windows) {
        let dir = scratch("kind");
        std::fs::create_dir_all(dir.join("Quatrelle")).unwrap();
        let exe = dir.join("Quatrelle").join("quatrelle.exe");
        let pf = dir.clone();
        let env = move |k: &str| (k == "ProgramFiles").then(|| pf.clone());
        assert_eq!(detect_at(&exe, &env), Some(Kind::Msi(exe.clone())));
        std::fs::write(dir.join("Quatrelle").join("portable.txt"), "").unwrap();
        assert_eq!(detect_at(&exe, &env), Some(Kind::Portable(exe.clone())), "the marker wins");
        let elsewhere = dir.join("Downloads").join("quatrelle.exe");
        assert_eq!(detect_at(&elsewhere, &env), None, "a copy run from elsewhere isn't replaced");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(Kind::Msi(exe.clone()).suffix().ends_with(".msi") && Kind::Portable(exe).suffix().ends_with("-portable.zip"));
    }
    assert_eq!(Kind::MacApp(PathBuf::from("/Applications/Quatrelle.app")).suffix(), "-macos-universal.dmg");
    assert!(Kind::AppImage(PathBuf::from("/x")).suffix().ends_with(".AppImage"));
    // An AppImage is replaced only where this user may write beside it (/proc: nobody may, not
    // even root, as in CI's containers).
    if cfg!(target_os = "linux") {
        let dir = scratch("appimage");
        let image = dir.join("Quatrelle-x86_64.AppImage");
        std::fs::write(&image, b"").unwrap();
        // Where the image is mounted, as the AppImage runtime says (`APPDIR`).
        let mount = dir.join("mount");
        std::fs::create_dir_all(mount.join("usr/bin")).unwrap();
        // As the AppImage runtime's APPDIR is canonicalized before it's compared: a TMPDIR
        // reached through a link must not make this test fail for the code's sake.
        let mount = mount.canonicalize().unwrap();
        let exe = mount.join("usr/bin/quatrelle");
        let (image_at, mount_at) = (image.clone(), mount.clone());
        let own = move |k: &str| match k {
            "APPIMAGE" => Some(image_at.clone()),
            "APPDIR" => Some(mount_at.clone()),
            _ => None,
        };
        assert_eq!(detect_at(&exe, &own), Some(Kind::AppImage(image.clone())));
        // Another program's AppImage, passed on to the Quatrelle it started (a browser's
        // mailto: link): never taken for Quatrelle's, this copy isn't updated over it.
        let browser = dir.join("Browser.AppImage");
        std::fs::write(&browser, b"").unwrap();
        for (exe_at, appdir) in [
            (Path::new("/usr/bin/quatrelle"), Some(mount.clone())),
            (exe.as_path(), None),
            (exe.as_path(), Some(PathBuf::from("/"))),
            (exe.as_path(), Some(PathBuf::from("tmp/x"))),
        ] {
            let (browser_at, appdir_at) = (browser.clone(), appdir.clone());
            let env = move |k: &str| match k {
                "APPIMAGE" => Some(browser_at.clone()),
                "APPDIR" => appdir_at.clone(),
                _ => None,
            };
            assert_eq!(detect_at(exe_at, &env), None, "{appdir:?}");
        }
        let mount_at = mount.clone();
        let env = move |k: &str| match k {
            "APPIMAGE" => Some(PathBuf::from("/proc/version")),
            "APPDIR" => Some(mount_at.clone()),
            _ => None,
        };
        assert_eq!(detect_at(&exe, &env), None, "a folder it can't write");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The window's view of it: what's said, and that Close without updating keeps it for later.
#[test]
fn the_window_sees_where_the_update_is() {
    let dir = scratch("state");
    let u = Updater {
        kind: Kind::Msi(PathBuf::from(r"C:\Program Files\Quatrelle\quatrelle.exe")),
        data: dir.clone(),
        version: "0.21.0".into(),
        build_sha: Some("aaaa".into()),
        shared: Arc::default(),
    };
    assert_eq!(u.state(), UpdateState::None);
    assert!(!u.restart_after_close(), "nothing to restart into");
    // Each change wakes the window, which an idle or minimized one needs to see it.
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let w = woken.clone();
    u.set_waker(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    u.set_status(Status::Downloading { tag: "v0.25.0-test.22".into() });
    assert_eq!(woken.load(Ordering::SeqCst), 1);
    u.shared.progress.done.store(10, Ordering::Relaxed);
    u.shared.progress.total.store(40, Ordering::Relaxed);
    assert_eq!(u.state(), UpdateState::Downloading { version: "0.25.0-test.22".into(), done: 10, total: 40 });
    u.set_status(Status::Ready { tag: "v0.25.0-test.22".into(), file: dir.join("x.msi"), sha256: SUM.into() });
    assert_eq!(u.state(), UpdateState::Ready { version: "0.25.0-test.22".into(), admin: true }, "the MSI asks for an administrator");
    let portable = Updater {
        kind: Kind::Portable(PathBuf::from("m.exe")),
        data: dir.clone(),
        version: "0.21.0".into(),
        build_sha: Some("bbbb".into()),
        shared: Arc::default(),
    };
    portable.set_status(Status::Ready { tag: "v0.25.0-test.22".into(), file: dir.join("x.zip"), sha256: SUM.into() });
    assert_eq!(portable.state(), UpdateState::Ready { version: "0.25.0-test.22".into(), admin: false });
    // Closing without updating: nothing is started.
    u.keep_for_later();
    u.closing();
    assert!(!u.shared.started.load(Ordering::SeqCst) && u.shared.stop.load(Ordering::SeqCst));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Test builds are Linux's only since 28/10 (Windows, macOS and FreeBSD have the stable releases):
/// a copy installed from a Windows test build passes over one without its installer, rather than
/// failing to update every hour, and takes the next one that has it. A stable copy takes none of
/// them. The channel is named, not the one this test was compiled with: compiled on the release
/// branch (FreeBSD's tests run there), the copy is a stable one.
#[test]
fn a_test_build_without_this_installer_is_passed_over() {
    let build = |n: u32, download: &str| Release {
        tag: format!("v0.22.0-test.{n}"),
        version: "0.22.0".into(),
        build: n,
        commit: format!("{n}{n}{n}{n}abcdef"),
        download: download.into(),
        ..Default::default()
    };
    let mine = "88888888abcdef";
    let linux_only = [build(88, "https://example.com/quatrelle-0.22.0-windows-x64.msi"), build(89, "")];
    assert_eq!(pick("0.22.0", Some(mine), &linux_only, false), None, "nothing newer to install");
    let later = [linux_only[0].clone(), linux_only[1].clone(), build(90, "https://example.com/quatrelle-0.22.0-windows-x64.msi")];
    assert_eq!(pick("0.22.0", Some(mine), &later, false).map(|r| r.tag), Some("v0.22.0-test.90".into()));
    assert_eq!(pick("0.22.0", Some(mine), &later, true), None, "a stable copy takes no test build");
}

#[test]
fn the_channel_is_the_release_branch_or_the_one_named() {
    let on = Some("true");
    assert_eq!(channel_from(None, on, Some("refs/heads/release")), Some("stable"));
    assert_eq!(channel_from(None, on, Some("refs/heads/main")), None);
    assert_eq!(channel_from(None, None, Some("refs/heads/release")), None, "outside Actions");
    assert_eq!(channel_from(Some("test"), on, Some("refs/heads/main")), Some("test"));
    assert_eq!(channel_from(Some(""), on, Some("refs/heads/release")), Some("stable"), "an empty name names nothing");
}

#[test]
fn a_stable_copy_without_keys_never_updates() {
    assert!(!enabled_from(Some("stable"), &[], false));
    assert!(enabled_from(Some("stable"), &["RWQkey"], false));
    assert!(!enabled_from(Some("stable"), &["RWQkey"], true), "opted out");
    assert!(enabled_from(Some("test"), &[], false), "test builds need no key");
    assert!(!enabled_from(Some("test"), &[], true));
    assert!(!enabled_from(None, &["RWQkey"], false), "a developer's build never changes itself");
}

/// The portable zip is checked on the handle it is unpacked from, held so nothing writes it
/// meanwhile (as the MSI is); one that changed goes, said. Its files are copied by their literal
/// names: `-Path` read `[` and `]` as wildcards, so a folder named `Quatrelle [portable]` matched
/// nothing, and the update was taken for done with no file changed.
#[test]
fn the_portable_zip_is_checked_where_it_is_unpacked_and_copied_by_literal_names() {
    let s = portable_step(Path::new(r"C:\T\x.zip"), Path::new(r"C:\T\Quatrelle [portable]"), SUM, Path::new("/w/why"));
    assert!(s.contains("[System.IO.File]::Open('C:\\T\\x.zip', 'Open', 'Read', 'Read')"), "{s}");
    assert!(s.contains(&format!("if ($h -ne '{SUM}')")) && s.contains(CHANGED), "{s}");
    assert!(s.contains("[System.IO.Compression.ZipArchive]::new($s"), "unpacked from the handle checked: {s}");
    assert!(!s.contains("-Path (Join-Path") && !s.contains("ExtractToDirectory('C:"), "{s}");
    assert!(s.contains("Get-ChildItem -LiteralPath $top.FullName -Force") && s.contains("Copy-Item -LiteralPath $_.FullName"), "{s}");
}

#[test]
fn the_portable_copy_is_tried_again_while_windows_holds_it() {
    let s = portable_step(Path::new(r"C:\T\x.zip"), Path::new(r"C:\T\App"), SUM, Path::new("/w/why"));
    assert!(s.contains("catch [System.IO.IOException]") && s.contains("Start-Sleep -Milliseconds 500") && s.contains("$n -ge 60"), "{s}");
    // Another error isn't retried: it ends the loop at once and the zip stays.
    assert!(s.contains("if ($ok) { Remove-Item -LiteralPath 'C:\\T\\x.zip'"), "{s}");
}

/// With "Update Quatrelle automatically" off the hourly look waits: nothing is asked of the feed
/// and nothing downloads, but File › About's Download gets the update all the same, and an update
/// asked for by hand is installed as Quatrelle closes, unless kept for later.
#[test]
fn the_hourly_check_waits_while_the_setting_is_off() {
    assert!(looks_now(true, false), "on: by itself");
    assert!(!looks_now(false, false), "off: waits");
    assert!(looks_now(false, true), "off, but Download was clicked");
    let dir = scratch("setting-off");
    let u = Updater {
        kind: Kind::Msi(PathBuf::from(r"C:\Program Files\Quatrelle\quatrelle.exe")),
        data: dir.clone(),
        version: "0.21.0".into(),
        build_sha: None,
        shared: Arc::default(),
    };
    assert!(u.installs_on_close(), "on at first");
    u.follow_choice(false);
    let mut etag = None;
    assert_eq!(u.check(None, &mut etag), Ok(()));
    assert_eq!(etag, None, "the list wasn't asked for");
    assert_eq!(u.status(), Status::Waiting);
    assert!(!u.installs_on_close(), "off: nothing installs as Quatrelle closes");
    u.update_now();
    assert!(u.installs_on_close(), "asked for by hand: installed as an automatic one is");
    u.keep_for_later();
    assert!(!u.installs_on_close(), "kept for later");
    assert_eq!(u.take_failed(), None);
    u.follow_choice(true);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A marker as `install` writes it: the tag, when, the build that wrote it, and maybe `told`.
fn marker(data: &Path, tag: &str, at: u64, by: &str, told: bool) {
    let told = if told { "told\n" } else { "" };
    std::fs::write(data.join(MARKER), format!("{tag}\n{at}\n{by}\n{told}")).unwrap();
}

const THEN: u64 = 1_000_000;

#[test]
fn an_update_that_went_in_is_told_once() {
    let dir = scratch("outcome-installed");
    marker(&dir, "v1.10.0", THEN, "1.9.0 aaaa", false);
    let said = outcome::outcome(&dir, "1.10.0", "1.10.0 bbbb", THEN + 60);
    assert_eq!(said, Some(UpdateOutcome::Installed { version: "1.10.0".into() }));
    assert_eq!(outcome::outcome(&dir, "1.10.0", "1.10.0 bbbb", THEN + 120), None, "said once");
    // The marker still keeps the version for `just_installed`.
    assert!(just_installed(&dir, "v1.10.0", THEN + 120, "1.10.0 bbbb"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// An administrator's approval refused to the MSI: the helper wrote why, the version is still the
/// old one, and the next start says it wasn't installed, with that reason.
#[test]
fn a_refused_msi_is_told_as_not_installed() {
    let dir = scratch("outcome-refused");
    marker(&dir, "v1.10.0", THEN, "1.9.0 aaaa", false);
    std::fs::write(dir.join(outcome::WHY), "the installer stopped with code 1602 (cancelled)\r\n").unwrap();
    let said = outcome::outcome(&dir, "1.9.0", "1.9.0 aaaa", THEN + 600);
    assert_eq!(said, Some(UpdateOutcome::NotInstalled { version: "1.10.0".into(), why: "the installer stopped with code 1602 (cancelled)".into() }));
    assert_eq!(outcome::outcome(&dir, "1.9.0", "1.9.0 aaaa", THEN + 700), None);
    // Without a reason from the helper, a plain one; and a hostile file is bounded.
    marker(&dir, "v1.11.0", THEN, "1.9.0 aaaa", false);
    std::fs::write(dir.join(outcome::WHY), "x".repeat(10_000)).unwrap();
    let Some(UpdateOutcome::NotInstalled { why, .. }) = outcome::outcome(&dir, "1.9.0", "1.9.0 aaaa", THEN + 600) else { panic!() };
    assert!(why.chars().count() <= 200, "{}", why.len());
    marker(&dir, "v1.12.0", THEN, "1.9.0 aaaa", false);
    let _ = std::fs::remove_file(dir.join(outcome::WHY));
    let Some(UpdateOutcome::NotInstalled { why, .. }) = outcome::outcome(&dir, "1.9.0", "1.9.0 aaaa", THEN + 600) else { panic!() };
    assert!(!why.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_outcome_is_not_told_twice() {
    let dir = scratch("outcome-twice");
    marker(&dir, "v1.10.0", THEN, "1.9.0 aaaa", true);
    assert_eq!(outcome::outcome(&dir, "1.10.0", "1.10.0 bbbb", THEN + 60), None, "already told");
    assert_eq!(outcome::outcome(&dir, "1.9.0", "1.9.0 aaaa", THEN + 600), None, "already told");
    // Too soon (the install may still be going), too old, or another build's: nothing said.
    marker(&dir, "v1.10.0", THEN, "1.9.0 aaaa", false);
    assert_eq!(outcome::outcome(&dir, "1.9.0", "1.9.0 aaaa", THEN + 30), None, "may still be installing");
    assert_eq!(outcome::outcome(&dir, "1.10.0", "1.10.0 bbbb", THEN + 2 * 24 * 3600), None, "a day old");
    assert_eq!(outcome::outcome(&dir, "1.8.0", "1.8.0 cccc", THEN + 600), None, "not this build's install");
    assert_eq!(outcome::outcome(&dir.join("none"), "1.10.0", "x", THEN), None, "no marker");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the helper's scripts write when the install doesn't take.
#[test]
fn the_helper_scripts_write_why_an_install_failed() {
    let why = Path::new(r"C:\Data\update-why.txt");
    let msi = msi_step(Path::new(r"C:\x.msi"), Path::new(r"C:\Data\x.msi"), SUM, why).unwrap();
    assert!(msi.contains("1602") && msi.contains("'C:\\Data\\update-why.txt'") && msi.contains("ExitCode"), "{msi}");
    let zip = portable_step(Path::new(r"C:\x.zip"), Path::new(r"C:\App"), SUM, why);
    assert!(zip.contains("Set-Content -LiteralPath 'C:\\Data\\update-why.txt'"), "{zip}");
    let mac = mac_step(Path::new("/tmp/m.dmg"), Path::new("/Applications/Quatrelle.app"), SUM, Path::new("/data/update-why.txt"));
    assert!(mac.contains("/data/update-why.txt"), "{mac}");
    // Still running: both scripts say it in the same file.
    let w = windows_script(1, "", Path::new(r"C:\q.exe"), false, Path::new(r"C:\l.txt"), why, 1);
    assert!(w.contains("Set-Content -LiteralPath 'C:\\Data\\update-why.txt'"), "{w}");
    let u = unix_script(1, "", None, Path::new("/l"), Path::new("/data/update-why.txt"), 1);
    assert!(u.contains("/data/update-why.txt"), "{u}");
}

/// What was checked at download is checked again just before the installer runs: the folder it
/// waits in can be written by anyone running as the user.
#[test]
fn install_refuses_a_file_changed_since_it_was_checked() {
    let dir = scratch("changed");
    let updates = dir.join(DOWNLOADS);
    std::fs::create_dir_all(&updates).unwrap();
    let file = updates.join("quatrelle.msi");
    std::fs::write(&file, b"the checked installer").unwrap();
    let sum = updates::sha256_file(&file).unwrap();
    let u = Updater {
        kind: Kind::Msi(PathBuf::from(r"C:\Q\quatrelle.exe")),
        data: dir.clone(),
        version: "1.0.0".into(),
        build_sha: None,
        shared: Arc::default(),
    };
    u.set_status(Status::Ready { tag: "v1.1.0".into(), file: file.clone(), sha256: sum });
    std::fs::write(&file, b"another installer").unwrap();
    let e = u.install(false).unwrap_err();
    assert!(e.contains("changed since it was checked"), "{e}");
    assert!(!file.exists(), "the changed file is removed");
    assert!(!u.shared.started.load(Ordering::SeqCst), "nothing was started");
    assert!(!dir.join(MARKER).exists(), "nothing was noted as installing");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The MSI's script checks the copy again before `msiexec`, whose elevation is the point, on a
/// handle that lets others only read it, and holds that handle until `msiexec` is done: read by
/// its path once more (as `Get-FileHash -LiteralPath` did), the file could be swapped between the
/// check and the install, or while the administrator's approval was awaited.
#[test]
fn the_msi_step_holds_the_file_it_checked_until_msiexec_is_done() {
    let why = Path::new(r"C:\Data\update-why.txt");
    let msi = msi_step(Path::new(r"C:\Local\copy.msi"), Path::new(r"C:\Roaming\x.msi"), SUM, why).unwrap();
    let at = |what: &str| msi.find(what).unwrap_or_else(|| panic!("no {what}: {msi}"));
    let open = at("$s = [System.IO.File]::Open('C:\\Local\\copy.msi', 'Open', 'Read', 'Read')");
    let check = at("ComputeHash($s)");
    let start = at("Start-Process");
    let close = at("$s.Dispose()");
    let gone = at("Remove-Item -LiteralPath 'C:\\Local\\copy.msi'");
    assert!(open < check && check < start && start < close && close < gone, "opened, checked, installed, let go, removed: {msi}");
    assert!(!msi.contains("Get-FileHash"), "never read again by its path: {msi}");
    assert!(msi.contains(r#"'/i','"C:\Local\copy.msi"'"#), "msiexec installs the copy: {msi}");
    assert!(msi.contains(&format!("'{SUM}'")) && msi.contains("-ne"), "{msi}");
    // A copy that changed: the download it came from goes too; installed, the download goes.
    assert!(
        msi.contains("the downloaded update changed since it was checked") && msi.contains("Remove-Item -LiteralPath 'C:\\Roaming\\x.msi'"),
        "{msi}"
    );
    // Only 64 hexadecimal digits go into a script.
    for bad in ["", "abc", "'; calc; '", &SUM.replace('e', "g"), &format!("{SUM}0")] {
        assert!(msi_step(Path::new(r"C:\x.msi"), Path::new(r"C:\y.msi"), bad, why).is_err(), "{bad}");
    }
    let upper = SUM.to_uppercase();
    assert!(msi_step(Path::new(r"C:\x.msi"), Path::new(r"C:\y.msi"), &upper, why).is_ok());
}

/// The copy the installer reads goes on a disk of this computer's own: the drive of a path as
/// `canonicalize` gives it, and none for a share.
#[test]
fn a_share_has_no_drive_of_its_own() {
    assert_eq!(drive_letter(Path::new(r"C:\Users\Zoe\AppData\Local\Quatrelle")), Some('C'));
    assert_eq!(drive_letter(Path::new(r"\\?\d:\Data\copy.msi")), Some('D'));
    for share in [
        r"\\server\profiles$\zoe\AppData\Roaming\x.msi",
        r"\\?\UNC\server\profiles$\x.msi",
        r"C:relative.msi",
        r"Quatrelle\x.msi",
        "/home/zoe/x.msi",
        "",
    ] {
        assert_eq!(drive_letter(Path::new(share)), None, "{share}");
    }
}

/// The reason is shown in the window: no direction marks or invisible characters (one could make
/// the text read as something else), as no control characters.
#[test]
fn a_reason_loses_direction_marks_and_invisible_characters() {
    let dir = scratch("outcome-bidi");
    marker(&dir, "v1.10.0", THEN, "1.9.0 aaaa", false);
    std::fs::write(dir.join(outcome::WHY), "it\u{202e}s \u{2066}no\u{2069} \u{200b}go\u{200f}od\u{feff}\u{202a}\u{202d}\u{200e}\u{1b}\n").unwrap();
    let Some(UpdateOutcome::NotInstalled { why, .. }) = outcome::outcome(&dir, "1.9.0", "1.9.0 aaaa", THEN + 600) else { panic!() };
    assert_eq!(why, "its no good");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An MSI that no longer matches what was checked (changed while it waited in a folder the user
/// can write) isn't handed to the elevated installer: it goes, and the reason is left for the
/// next start.
#[cfg(windows)]
#[test]
fn a_changed_msi_is_not_run_and_says_why() {
    let dir = scratch("msi-changed");
    let msi = dir.join("quatrelle-9.9.9-windows-x64.msi");
    std::fs::write(&msi, b"not what was checked").unwrap();
    let download = dir.join("download.msi");
    std::fs::write(&download, b"the download").unwrap();
    let why = dir.join("why");
    let script = msi_step(&msi, &download, SUM, &why).unwrap();
    let status = std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]).status().unwrap();
    assert!(status.success());
    assert!(!msi.exists() && !download.exists(), "a file that changed goes, with its download");
    assert!(std::fs::read_to_string(&why).unwrap_or_default().contains(CHANGED));
    let _ = std::fs::remove_dir_all(&dir);
}

/// While the installer runs, the copy it reads can't be changed: a program that tries to write
/// it in the installer's place (here `cmd /c copy NUL`) is refused, says so in its exit code,
/// and the download stays to be tried again. The copy goes once the program has ended.
#[cfg(windows)]
#[test]
fn the_msi_being_installed_cant_be_changed() {
    let dir = scratch("msi-held");
    let copy = dir.join("quatrelle-update.1-0.msi");
    std::fs::write(&copy, b"the checked installer").unwrap();
    let sum = updates::sha256_file(&copy).unwrap();
    let download = dir.join("download.msi");
    std::fs::write(&download, b"the download").unwrap();
    let why = dir.join("why");
    let cmd = crate::desktop::windows_programs::path("cmd.exe");
    let args = format!("'/c','copy','/y','NUL',{}", ps_quote(&format!("\"{}\"", copy.display())));
    let script = held_step(&copy, &download, &sum, &why, &cmd, &args).unwrap();
    let status = std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]).status().unwrap();
    assert!(status.success());
    let said = std::fs::read_to_string(&why).unwrap_or_default();
    assert!(said.contains("the installer stopped with code 1"), "the write was refused: {said:?}");
    assert!(download.exists(), "not installed: the download stays");
    assert!(!copy.exists(), "the copy goes in the end");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The copy is made under `%LOCALAPPDATA%`, on this computer's own disk, as checked; one that
/// doesn't match what was checked isn't left there.
#[cfg(windows)]
#[test]
fn the_msi_is_copied_to_a_local_disk() {
    let dir = scratch("msi-copy");
    let download = dir.join("quatrelle-9.9.9-windows-x64.msi");
    std::fs::write(&download, b"the checked installer").unwrap();
    let sum = updates::sha256_file(&download).unwrap();
    let copy = msi_copy(&download, &sum).unwrap();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap();
    assert!(copy.starts_with(local.join("Quatrelle").join("updates")), "{}", copy.display());
    assert!(copy.extension().is_some_and(|e| e == "msi"));
    assert_eq!(std::fs::read(&copy).unwrap(), b"the checked installer");
    assert!(download.exists(), "the download stays until it's installed");
    // Another try: the copy left by this one goes, the new one is made.
    let again = msi_copy(&download, &sum).unwrap();
    assert!(!copy.exists() && again.exists());
    let _ = std::fs::remove_file(&again);
    assert_eq!(msi_copy(&download, SUM).unwrap_err(), CHANGED);
    let left = std::fs::read_dir(local.join("Quatrelle").join("updates")).unwrap().flatten();
    assert!(!left.into_iter().any(|e| e.file_name().to_string_lossy().starts_with("quatrelle-update")), "nothing left");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Windows (or an antivirus) can hold the exe a moment after its process has ended: the copy is
/// tried again until it's let go, and the new version is in place.
#[cfg(windows)]
#[test]
fn a_portable_copy_held_a_moment_is_still_replaced() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = scratch("zip-held");
    let app = dir.join("Quatrelle");
    std::fs::create_dir_all(&app).unwrap();
    let exe = app.join("quatrelle.exe");
    std::fs::write(&exe, b"old").unwrap();
    let top = dir.join("pack").join("quatrelle-0.40.0-windows-x64");
    std::fs::create_dir_all(&top).unwrap();
    std::fs::write(top.join("quatrelle.exe"), b"new").unwrap();
    let zip = dir.join("good.zip");
    let q = |p: &std::path::Path| ps_quote(&p.display().to_string());
    let ps =
        |script: &str| std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]).status().unwrap();
    assert!(ps(&format!("Compress-Archive -Path {} -DestinationPath {}", q(&top), q(&zip))).success());
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&exe).unwrap();
    let let_go = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        drop(held);
    });
    ps(&portable_step(&zip, &app, &sum_of(&zip), &dir.join("why")));
    let_go.join().unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    assert!(!zip.exists(), "installed: the download goes");
    assert!(!dir.join("why").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A portable copy in a folder whose name holds `[` and `]` is updated: its files were copied by a
/// `-Path` pattern, which read the brackets as wildcards and matched nothing, the update taken for
/// done. A zip that changed since it was checked isn't unpacked, and goes.
#[cfg(windows)]
#[test]
fn a_portable_copy_in_a_bracketed_folder_is_replaced() {
    let dir = scratch("zip-brackets");
    let app = dir.join("Quatrelle [portable]");
    std::fs::create_dir_all(&app).unwrap();
    let exe = app.join("quatrelle.exe");
    std::fs::write(&exe, b"old").unwrap();
    let top = dir.join("pack").join("quatrelle-0.40.0-windows-x64");
    std::fs::create_dir_all(&top).unwrap();
    std::fs::write(top.join("quatrelle.exe"), b"new").unwrap();
    let zip = dir.join("good.zip");
    let q = |p: &std::path::Path| ps_quote(&p.display().to_string());
    let ps =
        |script: &str| std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]).status().unwrap();
    assert!(ps(&format!("Compress-Archive -Path {} -DestinationPath {}", q(&top), q(&zip))).success());
    // Checked as something else: never unpacked, and the zip goes.
    ps(&portable_step(&zip, &app, SUM, &dir.join("why")));
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    assert!(!zip.exists(), "a zip that changed goes");
    assert!(std::fs::read_to_string(dir.join("why")).unwrap().contains(CHANGED));
    let _ = std::fs::remove_file(dir.join("why"));
    assert!(ps(&format!("Compress-Archive -Path {} -DestinationPath {}", q(&top), q(&zip))).success());
    ps(&portable_step(&zip, &app, &sum_of(&zip), &dir.join("why")));
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    assert!(!zip.exists(), "installed: the download goes");
    assert!(!dir.join("why").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
