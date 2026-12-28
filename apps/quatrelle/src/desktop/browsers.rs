// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The Chromium-family browsers installed (Google Chrome, Chromium, Microsoft Edge), and opening
//! a link in one as an app window (`--app=<url>`): a window of its own, without tabs or address
//! bar, where Teams meetings run as they do in Teams' own app.
//!
//! - **Linux and the BSDs:** the first of each family's programs found on the `PATH`.
//! - **Windows:** under `%ProgramFiles%`, `%ProgramFiles(x86)%` and `%LocalAppData%`.
//! - **macOS:** the app bundles in `/Applications` and `~/Applications`.
//!
//! Finding is a pure function over what the platform offers, so each platform's is tested on
//! every platform.

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) mod forward;
pub(crate) mod profiles;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use quatrelle_engine::is_profile_dir;
use quatrelle_engine::model::ical::launchable_link;

/// A browser found: the name shown, and the program to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Browser {
    pub name: &'static str,
    pub program: PathBuf,
}

/// The names shown, in the order offered.
pub(super) const CHROME: &str = "Google Chrome";
pub(super) const CHROMIUM: &str = "Chromium";
pub(super) const EDGE: &str = "Microsoft Edge";

/// Linux and the BSDs: each family's programs, the preferred first.
const ON_PATH: [(&str, &[&str]); 3] = [
    (CHROME, &["google-chrome-stable", "google-chrome"]),
    (CHROMIUM, &["chromium", "chromium-browser"]),
    (EDGE, &["microsoft-edge-stable", "microsoft-edge"]),
];

/// The browsers in the `PATH` directories (`path_var`): for each family, the first of its
/// programs that is `executable` in one of them.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub(crate) fn on_path(path_var: Option<&OsStr>, executable: impl Fn(&Path) -> bool) -> Vec<Browser> {
    let dirs: Vec<PathBuf> = path_var.map(|p| std::env::split_paths(p).filter(|d| !d.as_os_str().is_empty()).collect()).unwrap_or_default();
    ON_PATH
        .iter()
        .filter_map(|(name, programs)| {
            programs.iter().find_map(|program| dirs.iter().map(|d| d.join(program)).find(|p| executable(p))).map(|program| Browser { name, program })
        })
        .collect()
}

/// The browsers where Windows' and macOS's installers put them: `env` reads an environment
/// variable (`ProgramFiles`), `home` is the user's folder, `exists` says whether a program is
/// there. One entry per name, the first place found.
#[cfg_attr(all(unix, not(target_os = "macos")), allow(dead_code))]
pub(crate) fn at_known_places(home: Option<&Path>, env: impl Fn(&str) -> Option<PathBuf>, exists: impl Fn(&Path) -> bool) -> Vec<Browser> {
    let windows = |vars: &[&str], tail: &[&str]| -> Vec<PathBuf> {
        vars.iter().filter_map(|v| env(v)).map(|base| tail.iter().fold(base, |p, part| p.join(part))).collect()
    };
    let mac = |bundle: &str, program: &str| -> Vec<PathBuf> {
        let inside = |base: PathBuf| base.join("Applications").join(bundle).join("Contents").join("MacOS").join(program);
        std::iter::once(inside(PathBuf::from("/"))).chain(home.map(|h| inside(h.to_path_buf()))).collect()
    };
    let places = [
        (
            CHROME,
            [
                windows(&["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"], &["Google", "Chrome", "Application", "chrome.exe"]),
                mac("Google Chrome.app", "Google Chrome"),
            ],
        ),
        (CHROMIUM, [Vec::new(), mac("Chromium.app", "Chromium")]),
        (
            EDGE,
            [
                windows(&["ProgramFiles", "ProgramFiles(x86)"], &["Microsoft", "Edge", "Application", "msedge.exe"]),
                mac("Microsoft Edge.app", "Microsoft Edge"),
            ],
        ),
    ];
    places.into_iter().filter_map(|(name, lists)| lists.into_iter().flatten().find(|p| exists(p)).map(|program| Browser { name, program })).collect()
}

/// Whether `path` is a file that can be run (on Unix, one with an execute bit).
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub(crate) fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// The browsers installed on this computer.
pub(crate) fn found() -> Vec<Browser> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        on_path(std::env::var_os("PATH").as_deref(), is_executable)
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
        at_known_places(home.as_deref(), |v| std::env::var_os(v).map(PathBuf::from), Path::is_file)
    }
}

/// Open `url` in `program` as an app window (`--app=<url>`), without a shell and without
/// waiting: in the `profile` folder when one is given (`--profile-directory`, before the link),
/// else in the profile the browser used last. A link that isn't a plain web address with a host,
/// or a profile that isn't one folder's name, is refused before anything runs.
pub(crate) fn launch(program: &Path, profile: Option<&str>, url: &str) -> Result<(), String> {
    if !launchable_link(url) {
        return Err("This meeting link can't be opened".into());
    }
    if profile.is_some_and(|p| !is_profile_dir(p)) {
        return Err("This browser profile can't be used".into());
    }
    let mut cmd = Command::new(program);
    if let Some(profile) = profile {
        cmd.arg(format!("--profile-directory={profile}"));
    }
    cmd.arg(format!("--app={url}")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up.
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // A group of its own, as `open::that_detached` does: Ctrl-C on the terminal Quatrelle was
        // started from, or a kill of its group, leaves the meeting open.
        cmd.process_group(0);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    forward::allow(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    // A browser already running takes the link and this process ends at once; reaped here, so it
    // isn't left a zombie. A thread the OS refuses only leaves that zombie until Quatrelle exits.
    let _ = std::thread::Builder::new().name("browser-reaper".into()).spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    /// A temporary folder, removed when the test ends (a failed assertion too).
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("quatrelle-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::create_dir_all(&dir);
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(found: &[Browser]) -> Vec<&'static str> {
        found.iter().map(|b| b.name).collect()
    }

    #[test]
    fn the_browsers_on_the_path_are_found_in_order() {
        let dir = TempDir::new("browsers-path");
        let other = TempDir::new("browsers-path-other");
        for program in ["chromium", "google-chrome", "microsoft-edge"] {
            let _ = std::fs::write(dir.0.join(program), b"");
        }
        // A second Chrome later on the PATH: the first is kept, one entry per name.
        let _ = std::fs::write(other.0.join("google-chrome-stable"), b"");
        let path: OsString = std::env::join_paths([&dir.0, &other.0]).unwrap_or_default();
        // Edge's file is there but can't be run.
        let executable = |p: &Path| p.is_file() && p.file_name().is_some_and(|n| n != "microsoft-edge");
        let found = on_path(Some(&path), executable);
        assert_eq!(names(&found), ["Google Chrome", "Chromium"]);
        assert_eq!(found[0].program, other.0.join("google-chrome-stable"));
        assert_eq!(found[1].program, dir.0.join("chromium"));
        // An empty PATH, or none: nothing.
        assert!(on_path(Some(std::ffi::OsStr::new("")), |p: &Path| p.is_file()).is_empty());
        assert!(on_path(None, |_: &Path| true).is_empty());
    }

    /// The real check: an executable file (Unix permission bits).
    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_run_is_not_a_browser() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("browsers-exec");
        let run = dir.0.join("chromium");
        let plain = dir.0.join("microsoft-edge");
        let _ = std::fs::write(&run, b"");
        let _ = std::fs::write(&plain, b"");
        let _ = std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644));
        assert!(is_executable(&run));
        assert!(!is_executable(&plain));
        assert!(!is_executable(&dir.0));
        let found = on_path(Some(dir.0.as_os_str()), is_executable);
        assert_eq!(names(&found), ["Chromium"]);
    }

    #[test]
    fn the_known_places_are_looked_at() {
        let files = PathBuf::from("C:/Program Files");
        let files86 = PathBuf::from("C:/Program Files (x86)");
        let local = PathBuf::from("C:/Users/me/AppData/Local");
        let env = |name: &str| match name {
            "ProgramFiles" => Some(files.clone()),
            "ProgramFiles(x86)" => Some(files86.clone()),
            "LocalAppData" => Some(local.clone()),
            _ => None,
        };
        // Windows: Edge where every Windows has it.
        let edge = files86.join("Microsoft").join("Edge").join("Application").join("msedge.exe");
        let found = at_known_places(None, env, |p: &Path| p == edge);
        assert_eq!(names(&found), ["Microsoft Edge"]);
        assert_eq!(found[0].program, edge);
        // Chrome installed for the user only, and Edge: Chrome first.
        let chrome = local.join("Google").join("Chrome").join("Application").join("chrome.exe");
        let found = at_known_places(None, env, |p: &Path| p == edge || p == chrome);
        assert_eq!(names(&found), ["Google Chrome", "Microsoft Edge"]);
        assert_eq!(found[0].program, chrome);
        // macOS: the program inside the app bundle, in /Applications or the user's own.
        let mac_chrome = Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        let found = at_known_places(None, |_: &str| None, |p: &Path| p == mac_chrome);
        assert_eq!(names(&found), ["Google Chrome"]);
        assert_eq!(found[0].program, mac_chrome);
        let home = Path::new("/Users/me");
        let mine = home.join("Applications/Chromium.app/Contents/MacOS/Chromium");
        let found = at_known_places(Some(home), |_: &str| None, |p: &Path| p == mine);
        assert_eq!(names(&found), ["Chromium"]);
        assert_eq!(found[0].program, mine);
        // Nothing there: nothing found.
        assert!(at_known_places(Some(home), env, |_: &Path| false).is_empty());
    }

    #[test]
    fn a_doubtful_link_is_never_launched() {
        assert!(launch(Path::new("/bin/true"), None, "https://x.example/a b").is_err());
        assert!(launch(Path::new("/bin/true"), None, "file:///etc/passwd").is_err());
        assert!(launch(Path::new("/bin/true"), None, "https://x.example/a\n--disable-web-security").is_err());
    }

    /// The group id `ps` reports for a process (works on Linux and macOS).
    #[cfg(unix)]
    fn group_of(pid: &str) -> Option<u32> {
        let out = Command::new("ps").args(["-o", "pgid=", "-p", pid]).output().ok()?;
        String::from_utf8_lossy(&out.stdout).trim().parse().ok()
    }

    /// A fake browser in `dir` running `body` (a shell script's), and `launch` until it starts:
    /// another test forking at the very moment the script was written can hold it open for an
    /// instant ("text file busy").
    #[cfg(unix)]
    fn fake_browser(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let program = dir.join("fake-browser");
        let _ = std::fs::write(&program, format!("#!/bin/sh\n{body}\n"));
        let _ = std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755));
        program
    }

    #[cfg(unix)]
    fn launch_until_started(program: &Path, profile: Option<&str>, url: &str) -> Result<(), String> {
        let mut launched = launch(program, profile, url);
        for _ in 0..20 {
            if launched.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            launched = launch(program, profile, url);
        }
        launched
    }

    /// What the fake browser wrote to `report`, waited for (bounded).
    #[cfg(unix)]
    fn reported(report: &Path) -> Option<String> {
        for _ in 0..100 {
            if let Ok(text) = std::fs::read_to_string(report)
                && text.ends_with('\n')
            {
                return Some(text);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        None
    }

    /// A meeting window is a process group of its own: Ctrl-C on a terminal Quatrelle was started
    /// from, or a kill of its group, must not take the meeting with it.
    #[cfg(unix)]
    #[test]
    fn the_browser_is_a_process_group_of_its_own() {
        let dir = TempDir::new("browsers-group");
        let report = dir.0.join("group");
        let program = fake_browser(&dir.0, &format!("ps -o pgid= -p $$ > '{}'", report.display()));
        let launched = launch_until_started(&program, None, "https://x.example/a");
        assert!(launched.is_ok(), "{launched:?}");
        let theirs = reported(&report).and_then(|t| t.trim().parse::<u32>().ok());
        let theirs = theirs.expect("the fake browser reported its process group");
        let ours = group_of(&std::process::id().to_string()).expect("our process group");
        assert_ne!(theirs, ours, "the browser stayed in Quatrelle's process group");
    }

    /// The profile chosen is named before the link (a browser reads its flags before the
    /// address); none chosen, no flag: the profile the browser used last.
    #[cfg(unix)]
    #[test]
    fn the_profile_comes_before_the_link() {
        let dir = TempDir::new("browsers-profile");
        let report = dir.0.join("args");
        // Written whole, then renamed: never read half-written.
        let program = fake_browser(&dir.0, &format!("printf '%s\\n' \"$@\" > '{0}.part' && mv '{0}.part' '{0}'", report.display()));
        let launched = launch_until_started(&program, Some("Profile 2"), "https://x.example/a");
        assert!(launched.is_ok(), "{launched:?}");
        assert_eq!(reported(&report).as_deref(), Some("--profile-directory=Profile 2\n--app=https://x.example/a\n"));
        let _ = std::fs::remove_file(&report);
        let launched = launch_until_started(&program, None, "https://x.example/b");
        assert!(launched.is_ok(), "{launched:?}");
        assert_eq!(reported(&report).as_deref(), Some("--app=https://x.example/b\n"));
    }

    /// A profile that isn't one folder's name never reaches the browser: refused before anything
    /// runs.
    #[cfg(unix)]
    #[test]
    fn a_doubtful_profile_is_never_launched() {
        let dir = TempDir::new("browsers-bad-profile");
        let report = dir.0.join("ran");
        let program = fake_browser(&dir.0, &format!("touch '{}'", report.display()));
        for profile in ["../../x", "a/b", "", "..", "x\n--disable-web-security", " Default"] {
            assert!(launch(&program, Some(profile), "https://x.example/a").is_err(), "{profile:?}");
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!report.exists(), "the browser ran");
    }

    /// A program that isn't there: an error, not a crash.
    #[test]
    fn a_missing_browser_is_an_error() {
        let dir = TempDir::new("browsers-missing");
        assert!(launch(&dir.0.join("no-such-browser"), None, "https://x.example/a").is_err());
    }
}
