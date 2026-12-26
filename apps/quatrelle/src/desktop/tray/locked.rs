// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether the computer's screen is locked, for the notifications that must not be answered by
//! whoever stands in front of it. Asked off the window's thread, and only when it matters.
//!
//! - **Linux and the BSDs:** what the desktop tells systemd's logind (`LockedHint` of the session
//!   Quatrelle is in, [org.freedesktop.login1]), and its screen saver (`GetActive`). A screen
//!   locker that tells neither isn't seen.
//! - **Windows:** the desktop that takes the keyboard isn't one of the user's (the sign-in screen's
//!   can't be opened), or the program in front is the lock screen.
//!
//! [org.freedesktop.login1]: https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html

#[cfg(not(windows))]
use std::time::Duration;

/// How long each is waited for.
#[cfg(not(windows))]
const LIMIT: Duration = Duration::from_secs(2);

/// Whether the screen is locked; `None` when nothing says so.
#[cfg(windows)]
pub(crate) fn locked() -> Option<bool> {
    use winsafe::{HDESK, HPROCESS, HWND, co};
    if HDESK::OpenInputDesktop(None, false, co::DESKTOP_RIGHTS::READOBJECTS).is_err() {
        return Some(true);
    }
    let (_, front) = HWND::GetForegroundWindow()?.GetWindowThreadProcessId();
    let program = HPROCESS::OpenProcess(co::PROCESS::QUERY_LIMITED_INFORMATION, false, front).ok()?;
    let path = program.QueryFullProcessImageName(co::PROCESS_NAME::WIN32).ok()?;
    Some(locks(&path))
}

/// Whether the program at `path` is one that locks Windows' screen.
#[cfg(any(windows, test))]
fn locks(path: &str) -> bool {
    path.rsplit(['\\', '/']).next().is_some_and(|name| ["LockApp.exe", "LogonUI.exe"].iter().any(|l| l.eq_ignore_ascii_case(name)))
}

/// Whether the screen is locked; `None` when nothing says so.
#[cfg(not(windows))]
pub(crate) fn locked() -> Option<bool> {
    zbus::block_on(async {
        let mut said = Vec::new();
        if let Ok(bus) = zbus::connection::Builder::system().method_timeout(LIMIT).build().await {
            said.push(
                property(&bus, "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", "LockedHint")
                    .await,
            );
        }
        if let Ok(bus) = zbus::connection::Builder::session().method_timeout(LIMIT).build().await {
            for (name, path) in [("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"), ("org.freedesktop.ScreenSaver", "/ScreenSaver")] {
                said.push(active(&bus, name, path).await);
            }
        }
        agreed(&said)
    })
}

/// Locked as soon as one says so; unlocked when one does and none says otherwise.
#[cfg(any(not(windows), test))]
fn agreed(said: &[Option<bool>]) -> Option<bool> {
    if said.contains(&Some(true)) { Some(true) } else { said.contains(&Some(false)).then_some(false) }
}

#[cfg(not(windows))]
async fn property(bus: &zbus::Connection, name: &str, path: &str, interface: &str, property: &str) -> Option<bool> {
    let object = zbus::Proxy::new(bus, name, path, interface).await.ok()?;
    object.get_property::<bool>(property).await.ok()
}

/// A screen saver running already (one that isn't is not started for the question).
#[cfg(not(windows))]
async fn active(bus: &zbus::Connection, name: &str, path: &str) -> Option<bool> {
    let owned =
        bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &name).await.ok()?;
    if !owned.body().deserialize::<bool>().ok()? {
        return None;
    }
    bus.call_method(Some(name), path, Some(name), "GetActive", &()).await.ok()?.body().deserialize::<bool>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One that says it's locked is enough; nothing said isn't "unlocked".
    #[test]
    fn it_is_unlocked_only_when_something_says_so() {
        assert_eq!(agreed(&[Some(false), Some(true), None]), Some(true));
        assert_eq!(agreed(&[None, Some(false)]), Some(false));
        assert_eq!(agreed(&[None, None]), None);
        assert_eq!(agreed(&[]), None);
    }

    #[test]
    fn the_programs_that_lock_windows_are_known() {
        assert!(locks(r"C:\Windows\SystemApps\Microsoft.LockApp_cw5n1h2txyewy\LockApp.exe") && locks(r"C:\WINDOWS\system32\logonui.exe"));
        assert!(!locks(r"C:\Windows\explorer.exe") && !locks(r"C:\LockApp.exe\other.exe") && !locks(""));
    }

    /// Run by hand: `cargo test -p quatrelle what_this_computer_says -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks the desktop it runs on"]
    fn what_this_computer_says() {
        println!("locked: {:?}", locked());
    }
}
