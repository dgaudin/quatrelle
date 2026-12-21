// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Stable releases and test builds keep themselves up to date.
//!
//! The channel is decided when compiling ([`channel`]): a build made by the release workflow
//! (`GITHUB_ACTIONS=true` on the `release` branch) is on the stable channel, and one made by the
//! test-build workflow sets `QUATRELLE_UPDATE_CHANNEL=test`. A stable copy updates itself only
//! once a minisign key is built in (`quatrelle_net::updates::signed::KEYS`): it installs only what
//! that key signed. A developer's build never changes itself. `QUATRELLE_NO_AUTO_UPDATE=1`
//! turns it off for a run.
//!
//! The steps, the way browsers and code editors update themselves (fetch quietly, say when it's
//! ready, install on restart or as the app closes):
//!
//! 1. **Check** a minute after start (ten seconds when a download was left part way) and then
//!    about hourly while Quatrelle stays open, with jitter; asking GitHub with the last `ETag`
//!    so an unchanged list costs nothing against its anonymous quota. A check that fails is
//!    tried again sooner: 5 minutes, doubling up to the hour.
//! 2. **Pick** the newest release (a stable copy: never a test build) newer than this one ([`newer_release`]: never an older or
//!    the same one), and its installer of the kind this copy was installed from ([`Kind`]).
//! 3. **Download** it into `<data>/updates`, resumably (`quatrelle_net::updates::download`): the
//!    bytes go to a partial file as they come, a download cut off carries on from there with a
//!    range request (in this run, or the next one when Quatrelle was closed first), and the file
//!    is kept only if its SHA-256 matches GitHub's record of it (or the release's
//!    `SHA256SUMS.txt`) and its size the release's.
//! 4. **Say so**: the window shows a bar with Restart now, and the system a notification when
//!    Quatrelle isn't in front (`crates/ui-egui/src/app/updates.rs`). Closing asks first what
//!    becomes of it (installed as Quatrelle closes, or kept for the next time), and says when a
//!    download is still going (it carries on next time).
//! 5. **Install** as Quatrelle closes, or at once with Restart now: a small detached helper waits
//!    for this process to end, puts the new version in place the way this copy was installed,
//!    and (when restarting) opens it (`self_update/install.rs`).
//!
//! A marker remembers the version just installed for a day, so a release whose binary reports
//! something else can't make it install itself over and over.
//!
//! To try it against the newest test build, run a test build with
//! `QUATRELLE_UPDATE_PRETEND_VERSION=0.20.0` (it counts as that version, for this run only, and
//! the sample mailbox's run updates too) and `QUATRELLE_UPDATE_FIRST_CHECK=5` (seconds before
//! the first check).
//!
//! | Installed from | Installed by the helper |
//! |---|---|
//! | Windows `.msi` (Program Files) | `msiexec /i … /passive` on a copy under `%LOCALAPPDATA%`, held open until it's done (Windows asks for an administrator) |
//! | Windows portable `.zip` | unzipped over the app's folder; `QuatrelleData` stays |
//! | macOS `.dmg` | `Quatrelle.app` copied out of it in place of this one, where this user may write (`/Applications` for an administrator's account, `~/Applications`) |
//! | Linux `.AppImage` | the new file renamed over this one, where this user may write |
//!
//! Anything else (a `.deb`, `.rpm`, Flatpak, FreeBSD, an app macOS runs from a read-only
//! translocated copy) keeps File › About's Download link.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use quatrelle_engine::model::job::Release;
use quatrelle_engine::newer_release;
use quatrelle_net::updates::{self, Listing, Progress};
use quatrelle_ui_egui::{UpdateOutcome, UpdateState};

mod install;
mod outcome;
#[cfg(test)]
mod tests;

/// The first check, after start; sooner when a download waits to be carried on.
const FIRST_CHECK: Duration = Duration::from_secs(60);
const FIRST_RESUME: Duration = Duration::from_secs(10);
/// Between checks (give or take [`JITTER_SECS`]).
const EVERY: Duration = Duration::from_secs(60 * 60);
const JITTER_SECS: u64 = 10 * 60;
/// After a check fails: this, doubling each time, up to [`EVERY`].
const RETRY: Duration = Duration::from_secs(5 * 60);
/// How long the version just installed isn't offered again.
const JUST_INSTALLED_FOR: u64 = 24 * 3600;
/// The marker recording it, in the data folder.
const MARKER: &str = "update-installed.txt";
/// Where downloads wait, in the data folder.
const DOWNLOADS: &str = "updates";

/// The channel from what was set when compiling: the one named (`QUATRELLE_UPDATE_CHANNEL`), else
/// `stable` for a build the release workflow made (on GitHub Actions, from the `release` branch).
fn channel_from<'a>(explicit: Option<&'a str>, actions: Option<&str>, git_ref: Option<&str>) -> Option<&'a str> {
    match explicit.filter(|c| !c.is_empty()) {
        Some(c) => Some(c),
        None if actions == Some("true") && git_ref == Some("refs/heads/release") => Some("stable"),
        None => None,
    }
}

/// This build's update channel: `stable`, `test`, or none (a developer's build).
pub fn channel() -> Option<&'static str> {
    channel_from(option_env!("QUATRELLE_UPDATE_CHANNEL"), option_env!("GITHUB_ACTIONS"), option_env!("GITHUB_REF"))
}

/// Whether this build is on the stable channel (it is offered no test build).
pub fn stable() -> bool {
    channel() == Some("stable")
}

/// [`enabled`] for a channel, the keys built in, and whether this run opted out.
fn enabled_from(channel: Option<&str>, keys: &[&str], opt_out: bool) -> bool {
    !opt_out
        && match channel {
            Some("test") => true,
            Some("stable") => !keys.is_empty(),
            _ => false,
        }
}

/// Whether a key is built in, for a stable copy to check what it installs against.
pub fn keyed() -> bool {
    !quatrelle_net::updates::signed::KEYS.is_empty()
}

/// Whether this build updates itself.
pub fn enabled() -> bool {
    let opt_out = std::env::var_os("QUATRELLE_NO_AUTO_UPDATE").is_some_and(|v| !(v.is_empty() || v == "0"));
    enabled_from(channel(), quatrelle_net::updates::signed::KEYS, opt_out)
}

/// Whether this run tries the updater out (`QUATRELLE_UPDATE_PRETEND_VERSION`): the sample
/// mailbox's run then updates too.
pub fn trying_out() -> bool {
    std::env::var_os("QUATRELLE_UPDATE_PRETEND_VERSION").is_some_and(|v| !v.is_empty())
}

/// How this copy was installed, among the kinds the updater can replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The Windows Installer package, in Program Files: the exe.
    Msi(PathBuf),
    /// The Windows portable zip: the exe, with `portable.txt` beside it.
    Portable(PathBuf),
    /// `Quatrelle.app`, somewhere this user may replace it.
    MacApp(PathBuf),
    /// The AppImage file.
    AppImage(PathBuf),
}

impl Kind {
    /// How the release names this kind's file for this machine (the end of its name).
    pub fn suffix(&self) -> String {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else if cfg!(target_arch = "x86") {
            "x86"
        } else {
            "x64"
        };
        match self {
            Kind::Msi(_) => format!("-windows-{arch}.msi"),
            Kind::Portable(_) => format!("-windows-{arch}-portable.zip"),
            Kind::MacApp(_) => "-macos-universal.dmg".into(),
            Kind::AppImage(_) => format!("-linux-{}.AppImage", if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" }),
        }
    }
}

/// How the running copy was installed, if the updater can replace it.
pub fn detect() -> Option<Kind> {
    let exe = std::env::current_exe().ok()?;
    let exe = plain(exe.canonicalize().unwrap_or(exe));
    detect_at(&exe, &|k| std::env::var_os(k).map(PathBuf::from))
}

/// A path without Windows' `\\?\` prefix, which `canonicalize` adds and PowerShell's archive
/// commands (and many programs) don't take.
fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p,
    }
}

/// [`detect`] for an exe at `exe`, with environment variables from `env`.
fn detect_at(exe: &Path, env: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Kind> {
    let dir = exe.parent()?;
    if cfg!(windows) {
        if crate::portable::MARKERS.iter().any(|m| dir.join(m).is_file()) {
            return Some(Kind::Portable(exe.to_path_buf()));
        }
        // The MSI installs into Program Files\Quatrelle (packaging/windows/quatrelle.wxs).
        let same = |a: &Path, b: &Path| a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy());
        let installed = ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|k| env(k)).any(|p| same(dir, &p.join("Quatrelle")));
        return installed.then(|| Kind::Msi(exe.to_path_buf()));
    }
    if cfg!(target_os = "macos") {
        let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))?;
        // Run from where it was downloaded, macOS runs a read-only copy of it elsewhere.
        if bundle.to_string_lossy().contains("/AppTranslocation/") {
            log::info!("updates: macOS runs this Quatrelle from a read-only copy; moved to Applications, it updates itself");
            return None;
        }
        // Replacing the bundle needs its folder to be ours to write.
        let parent = bundle.parent()?;
        return writable(parent).then(|| Kind::MacApp(bundle.to_path_buf()));
    }
    if cfg!(target_os = "linux") {
        // Replaced by a rename beside it: its folder must be ours to write (an AppImage kept in
        // /opt by root keeps File › About's Download link). Only Quatrelle's own: an AppImage that
        // opens a link or a file passes its `APPIMAGE` on to the program it starts, so a Quatrelle
        // started by another AppImage (a browser's `mailto:` link) would put its update over that
        // one's file. Quatrelle's own runs from inside its image (`APPDIR`).
        let image = env("APPIMAGE").filter(|p| p.is_file())?;
        if !runs_from_image(exe, env("APPDIR").as_deref()) {
            log::info!("updates: {} belongs to another program, so it isn't taken for Quatrelle's", image.display());
            return None;
        }
        if !image.parent().is_some_and(writable) {
            log::info!("updates: {} is in a folder this user can't write, so it isn't replaced", image.display());
            return None;
        }
        return Some(Kind::AppImage(image));
    }
    None
}

/// Whether `exe` runs from the AppImage mounted at `appdir`; anything unclear counts as not. One
/// inherited from another program then isn't taken for Quatrelle's: this copy is updated as what
/// it is, or not at all, never over that program's file.
fn runs_from_image(exe: &Path, appdir: Option<&Path>) -> bool {
    let Some(appdir) = appdir.filter(|d| d.has_root()).and_then(|d| d.canonicalize().ok()) else { return false };
    // No image is mounted at the root, where every program would count as inside it.
    appdir.parent().is_some() && exe.starts_with(&appdir)
}

/// Whether a file can be made in `dir` (made new and removed again to find out, never through
/// anything already there: `store::check_writable`).
fn writable(dir: &Path) -> bool {
    quatrelle_engine::store::check_writable(dir).is_ok()
}

/// Where the updater is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Waiting,
    /// A newer version is downloading: its tag.
    Downloading { tag: String },
    /// A newer version is downloaded and checked: its tag, file and the SHA-256 it was checked
    /// against (the file is read again against it just before it's installed).
    Ready { tag: String, file: PathBuf, sha256: String },
}

/// What the window and the updater's thread share.
#[derive(Default)]
struct Shared {
    status: Mutex<Status>,
    progress: Progress,
    /// The helper has been started (once per run).
    started: AtomicBool,
    /// Restart now was chosen: the new version opens once installed.
    restart: AtomicBool,
    /// Close without updating was chosen: not installed as Quatrelle closes this time.
    later: AtomicBool,
    /// Quatrelle is closing: a download stops between reads (what came is kept).
    stop: AtomicBool,
    /// Wakes the thread from its wait between checks as Quatrelle closes.
    asleep: Mutex<()>,
    wake: Condvar,
    /// Wakes the window when where the updater is changes: an idle window draws no frames, and a
    /// minimized one only looks (`eframe::App::logic`) when woken.
    waker: Mutex<Option<Waker>>,
    /// "Update Quatrelle automatically" is off: nothing is looked for or downloaded by itself
    /// ([`Updater::follow_choice`]). Not set until the window says so: on is the default.
    held: AtomicBool,
    /// File › About's Download was clicked: the update is looked for and downloaded at once, and
    /// installed as an automatic one is, whatever the setting says.
    asked: AtomicBool,
    /// Looked for at once: the thread's next check is now, not at its time.
    now: AtomicBool,
    /// Why the update asked for couldn't be had, until the window takes it.
    failed: Mutex<Option<String>>,
    /// The releases whose installer came twice unlike their checksums: not downloaded again by
    /// the hourly check in this run (each time was up to two downloads of the installer).
    /// File › About's Download still tries.
    mismatched: Mutex<Vec<String>>,
    /// How the install started as Quatrelle last closed ended, until the window takes it.
    outcome: Mutex<Option<UpdateOutcome>>,
}

/// What wakes the window.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// The updater, shared by the window (to show and start it) and its own thread.
#[derive(Clone)]
pub struct Updater {
    kind: Kind,
    data: PathBuf,
    /// The version this build counts as.
    version: String,
    /// The commit this build was made from, when known.
    build_sha: Option<String>,
    shared: Arc<Shared>,
}

impl Updater {
    /// Start checking in the background, when this build updates itself and knows how this copy
    /// was installed. `data` is Quatrelle's data folder; `build_sha` the commit it was built from.
    pub fn start(data: PathBuf, build_sha: Option<String>) -> Option<Updater> {
        if !enabled() {
            return None;
        }
        let Some(kind) = detect() else {
            log::info!("updates: this copy wasn't installed in a way Quatrelle can update by itself");
            return None;
        };
        let u = Updater { kind, data, version: current_version(), build_sha: build_sha.clone(), shared: Arc::default() };
        // Said before the thread can change the marker (an install starts only once it has a download).
        let said = outcome::outcome(&u.data, &u.version, &u.build(), now());
        *u.shared.outcome.lock().unwrap_or_else(PoisonError::into_inner) = said;
        let worker = u.clone();
        let spawned = std::thread::Builder::new().name("updates".into()).spawn(move || worker.run(build_sha.as_deref()));
        if let Err(e) = spawned {
            log::warn!("updates: {e}");
            return None;
        }
        Some(u)
    }

    fn status(&self) -> Status {
        self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_status(&self, status: Status) {
        *self.shared.status.lock().unwrap_or_else(PoisonError::into_inner) = status;
        self.wake_window();
    }

    fn wake_window(&self) {
        let waker = self.shared.waker.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = waker {
            wake();
        }
    }

    /// What wakes the window when the update starts downloading, is ready, or goes.
    pub fn set_waker(&self, waker: Waker) {
        *self.shared.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    /// Where it is, for the window.
    pub fn state(&self) -> UpdateState {
        let version = |tag: &str| tag.trim_start_matches('v').to_string();
        match self.status() {
            Status::Waiting => UpdateState::None,
            Status::Downloading { tag } => {
                let (done, total) = self.shared.progress.get();
                UpdateState::Downloading { version: version(&tag), done, total }
            }
            // The MSI installs for everyone: Windows asks for an administrator.
            Status::Ready { tag, .. } => UpdateState::Ready { version: version(&tag), admin: matches!(self.kind, Kind::Msi(_)) },
        }
    }

    /// What the setting says (File › Options › General, "Update Quatrelle automatically"), told
    /// at each frame: off, nothing is looked for or downloaded by itself, but [`Updater::update_now`]
    /// still gets the update.
    pub fn follow_choice(&self, automatic: bool) {
        self.shared.held.store(!automatic, Ordering::SeqCst);
    }

    /// File › About's Download: the newest release looked for and downloaded now, checked, and
    /// offered with Restart now, as an automatic update is, whatever the setting says (it decides
    /// only whether Quatrelle does it by itself). The window shows its progress
    /// ([`Updater::state`]), or why it couldn't be had ([`Updater::take_failed`]).
    pub fn update_now(&self) {
        *self.shared.failed.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.shared.asked.store(true, Ordering::SeqCst);
        self.shared.now.store(true, Ordering::SeqCst);
        let _held = self.shared.asleep.lock().unwrap_or_else(PoisonError::into_inner);
        self.shared.wake.notify_all();
    }

    /// How the install started as Quatrelle last closed ended ([`outcome::outcome`]), the first
    /// time it's asked: the first start after an update says so once.
    pub fn take_outcome(&self) -> Option<UpdateOutcome> {
        self.shared.outcome.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Why the update asked for with [`Updater::update_now`] couldn't be had, once.
    pub fn take_failed(&self) -> Option<String> {
        self.shared.failed.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Whether what's waiting is installed as Quatrelle closes: updating is on, or the update was
    /// asked for by hand; and it wasn't kept for later.
    fn installs_on_close(&self) -> bool {
        (!self.shared.held.load(Ordering::SeqCst) || self.shared.asked.load(Ordering::SeqCst)) && !self.shared.later.load(Ordering::SeqCst)
    }

    /// Restart now: the waiting version is installed as Quatrelle closes and then opened. False
    /// when nothing is waiting.
    pub fn restart_after_close(&self) -> bool {
        let ready = matches!(self.status(), Status::Ready { .. });
        if ready {
            self.shared.later.store(false, Ordering::SeqCst);
            self.shared.restart.store(true, Ordering::SeqCst);
        }
        ready
    }

    /// Close without updating: not installed as Quatrelle closes this time (the next time is
    /// asked again).
    pub fn keep_for_later(&self) {
        self.shared.later.store(true, Ordering::SeqCst);
    }

    /// Quatrelle is closing: install what's waiting (unless kept for later), and stop a download
    /// (what came of it is carried on from next time).
    pub fn closing(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify_all();
        // Downloaded before the setting was turned off, and not asked for by hand: it stays put.
        if !self.installs_on_close() {
            if self.shared.later.load(Ordering::SeqCst) {
                log::info!("updates: the update waits for the next time Quatrelle closes");
            }
            return;
        }
        if let Err(e) = self.install(self.shared.restart.load(Ordering::SeqCst)) {
            log::warn!("updates: {e}");
        }
    }

    fn run(&self, build_sha: Option<&str>) {
        let dir = self.data.join(DOWNLOADS);
        let first = std::env::var("QUATRELLE_UPDATE_FIRST_CHECK").ok().and_then(|v| v.trim().parse::<u64>().ok()).map(Duration::from_secs);
        let first = first.unwrap_or(if has_part(&dir) { FIRST_RESUME } else { FIRST_CHECK });
        if !self.sleep(first) {
            return;
        }
        let mut etag: Option<String> = None;
        let mut failed = 0u32;
        loop {
            // Asked for by hand: looked for whatever the setting says, the list asked for whole.
            let asked = self.shared.now.swap(false, Ordering::SeqCst);
            if asked {
                etag = None;
            }
            match self.check_asked(build_sha, &mut etag, asked) {
                Ok(()) => {
                    failed = 0;
                    if asked && self.status() == Status::Waiting {
                        self.say_failed("there's no newer version to update to".into());
                    }
                }
                Err(e) => {
                    log::info!("updates: {e}");
                    if asked {
                        self.say_failed(e);
                    }
                    failed = failed.saturating_add(1);
                    // The list is asked for whole again: its ETag would say "unchanged" and the
                    // download that failed would never be tried again in this run.
                    etag = None;
                }
            }
            let wait = if failed > 0 { retry_wait(failed) } else { next_wait(seed()) };
            if !self.sleep(wait) {
                return;
            }
        }
    }

    /// Why the update asked for couldn't be had, for the window.
    fn say_failed(&self, why: String) {
        *self.shared.failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
        self.wake_window();
    }

    /// Wait `d`, or until an update is asked for: false when Quatrelle is closing.
    fn sleep(&self, d: Duration) -> bool {
        let deadline = std::time::Instant::now() + d;
        let mut asleep = self.shared.asleep.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if self.shared.stop.load(Ordering::SeqCst) {
                return false;
            }
            let now = std::time::Instant::now();
            if now >= deadline || self.shared.now.load(Ordering::SeqCst) {
                return true;
            }
            asleep = match self.shared.wake.wait_timeout(asleep, deadline - now) {
                Ok((g, _)) => g,
                Err(e) => e.into_inner().0,
            };
        }
    }

    /// One look at the releases, and the download of a newer one, as the thread takes it.
    #[cfg(test)]
    fn check(&self, build_sha: Option<&str>, etag: &mut Option<String>) -> Result<(), String> {
        self.check_asked(build_sha, etag, false)
    }

    /// [`Updater::check`]; `asked`: by hand, whatever the setting says.
    fn check_asked(&self, build_sha: Option<&str>, etag: &mut Option<String>, asked: bool) -> Result<(), String> {
        if !looks_now(!self.shared.held.load(Ordering::SeqCst), asked) {
            return Ok(());
        }
        let releases = match updates::releases_since(Some(&self.kind.suffix()), etag.as_deref()).map_err(|e| e.to_string())? {
            Listing::Unchanged => return Ok(()),
            Listing::Changed(list, tag) => {
                *etag = tag;
                list
            }
        };
        let Some(release) = pick(&current_version(), build_sha, &releases, stable()) else { return Ok(()) };
        if passed_over(&self.shared.mismatched.lock().unwrap_or_else(PoisonError::into_inner), &release.tag, asked) {
            return Ok(());
        }
        if just_installed(&self.data, &release.tag, now(), &self.build()) {
            return Ok(());
        }
        if let Status::Ready { tag, .. } = self.status()
            && tag == release.tag
        {
            return Ok(());
        }
        self.download(&release)
    }

    /// Fetch and check `release`'s installer into the downloads folder, carrying on from what an
    /// earlier try left there.
    fn download(&self, release: &Release) -> Result<(), String> {
        let dir = self.data.join(DOWNLOADS);
        let expected = updates::expected_sum(release).map_err(|e| e.to_string())?;
        // An older version ready to install stays so while a newer one downloads.
        let ready = self.status();
        if !matches!(ready, Status::Ready { .. }) {
            self.set_status(Status::Downloading { tag: release.tag.clone() });
        }
        let fetched = updates::download_installer(release, &expected, &dir, &self.shared.progress, &self.shared.stop);
        match fetched {
            Ok(Some(file)) => {
                // Under the status's lock, so that closing (which reads it) either finds the older
                // version still ready with its file, or this one: never an older one whose file is
                // gone. Once Quatrelle is closing, what's ready stays as it is.
                let mut status = self.shared.status.lock().unwrap_or_else(PoisonError::into_inner);
                if self.shared.stop.load(Ordering::SeqCst) {
                    return Ok(());
                }
                // Anything older waiting there goes.
                if let Ok(list) = std::fs::read_dir(&dir) {
                    for e in list.flatten().filter(|e| e.path() != file) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
                log::info!("updates: {} is downloaded and checked; it installs when Quatrelle closes", release.tag);
                *status = Status::Ready { tag: release.tag.clone(), file, sha256: expected };
                drop(status);
                self.wake_window();
                Ok(())
            }
            // Quatrelle is closing: carried on from next time.
            Ok(None) => Ok(()),
            Err(e) => {
                if matches!(&e, quatrelle_net::NetError::Protocol(m) if m == updates::NOT_ITS_SUM) {
                    remember_mismatch(&mut self.shared.mismatched.lock().unwrap_or_else(PoisonError::into_inner), &release.tag);
                }
                // Whatever was ready before still is.
                self.set_status(if matches!(ready, Status::Ready { .. }) { ready } else { Status::Waiting });
                Err(e.to_string())
            }
        }
    }

    /// This build, as the marker names it: its version and commit.
    fn build(&self) -> String {
        format!("{} {}", self.version, self.build_sha.as_deref().unwrap_or("-"))
    }

    /// Install what's waiting once this process has ended; `restart` opens the new version then.
    /// Nothing waiting, or started already: nothing to do.
    pub fn install(&self, restart: bool) -> Result<bool, String> {
        let Status::Ready { tag, file, sha256 } = self.status() else { return Ok(false) };
        if self.shared.started.swap(true, Ordering::SeqCst) {
            return Ok(false);
        }
        // The file waited in a folder anything running as the user can write: it's the one that
        // was checked, or nothing is run. (An MSI is checked once more on a copy of this
        // computer's own, which the script holds open until the elevated installer is done.)
        if !install::is_sha256(&sha256) || !updates::sha256_file(&file).is_ok_and(|h| h.eq_ignore_ascii_case(&sha256)) {
            let _ = std::fs::remove_file(&file);
            self.shared.started.store(false, Ordering::SeqCst);
            self.set_status(Status::Waiting);
            return Err(install::CHANGED.into());
        }
        // With the build that wrote it: that build, still running later (the install refused,
        // failed, or put off while Quatrelle still ran), isn't held back by it.
        let marker = format!("{tag}\n{}\n{}\n", now(), self.build());
        if let Err(e) = quatrelle_engine::store::write_atomic(&self.data.join(MARKER), marker.as_bytes()) {
            log::warn!("updates: couldn't note the update: {e}");
        }
        let log = self.data.join(DOWNLOADS).join("install.log");
        // A reason from an install before this one isn't this one's.
        let _ = std::fs::remove_file(self.data.join(outcome::WHY));
        let result = install::helper(&self.kind, &file, &sha256, std::process::id(), restart, &log, &self.data.join(outcome::WHY));
        if result.is_err() {
            self.shared.started.store(false, Ordering::SeqCst);
        }
        result.map(|()| {
            log::info!("updates: installing {tag}{}", if restart { " and restarting" } else { " as Quatrelle closes" });
            true
        })
    }
}

/// The version this build counts as: its own, or `QUATRELLE_UPDATE_PRETEND_VERSION` (to try the
/// updater against the newest release; the restarted copy reports its own again).
fn current_version() -> String {
    std::env::var("QUATRELLE_UPDATE_PRETEND_VERSION")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| v.split('.').count() == 3 && v.split('.').all(|p| !p.is_empty() && p.len() < 7 && p.bytes().all(|b| b.is_ascii_digit())))
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

/// The newest release (a `stable` copy's: no test build) newer than this one with an installer of this copy's kind: since
/// 28/10 the test builds are Linux's only (Windows, macOS and FreeBSD have the stable releases),
/// and one without it is passed over rather than failed on at every check.
fn pick(version: &str, build_sha: Option<&str>, releases: &[Release], stable: bool) -> Option<Release> {
    let usable: Vec<Release> = releases.iter().filter(|r| !r.download.is_empty()).cloned().collect();
    newer_release(version, build_sha, &usable, stable).cloned()
}

/// Whether the updater looks at the releases: by itself when "Update Quatrelle automatically" is
/// on, and always when the update was asked for by hand.
fn looks_now(automatic: bool, asked: bool) -> bool {
    automatic || asked
}

/// Whether a download was left part way in `dir`.
fn has_part(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|l| l.flatten().any(|e| e.file_name().to_string_lossy().ends_with(".part")))
}

/// Whether `tag` was installed by the updater within [`JUST_INSTALLED_FOR`] of `now`, as build
/// `me` ([`Updater::build`]) sees it. The marker is written as the install starts: when the
/// build that wrote it is the one running, the install didn't take, and `tag` is offered again
/// (its download, kept, is taken as it is) rather than a day later.
fn just_installed(data: &Path, tag: &str, now: u64, me: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(data.join(MARKER)) else { return false };
    let mut lines = text.lines();
    let (Some(done), Some(at)) = (lines.next(), lines.next().and_then(|a| a.trim().parse::<u64>().ok())) else { return false };
    let by = lines.next().map(str::trim).filter(|b| !b.is_empty());
    done.trim() == tag && by != Some(me) && now.checked_sub(at).is_some_and(|age| age < JUST_INSTALLED_FOR)
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Something different each time, to spread checks out.
fn seed() -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    u64::from(t) ^ u64::from(std::process::id()).rotate_left(17)
}

/// The wait before the next check: [`EVERY`], give or take [`JITTER_SECS`], from `seed`.
fn next_wait(seed: u64) -> Duration {
    let spread = seed % (2 * JITTER_SECS + 1);
    Duration::from_secs((EVERY.as_secs() + spread).saturating_sub(JITTER_SECS))
}

/// Most releases remembered as unlike their checksums in one run.
const MISMATCHED_KEPT: usize = 16;

/// Whether the hourly check passes over `tag`: its installer came unlike its checksums in this
/// run. Asked for by hand, it is tried again.
fn passed_over(mismatched: &[String], tag: &str, asked: bool) -> bool {
    !asked && mismatched.iter().any(|t| t == tag)
}

/// Remember `tag` as unlike its checksums, the oldest let go past [`MISMATCHED_KEPT`].
fn remember_mismatch(mismatched: &mut Vec<String>, tag: &str) {
    mismatched.retain(|t| t != tag);
    mismatched.push(tag.to_string());
    let over = mismatched.len().saturating_sub(MISMATCHED_KEPT);
    mismatched.drain(..over);
}

/// The wait after `failed` checks in a row failed: [`RETRY`], doubling, at most [`EVERY`].
fn retry_wait(failed: u32) -> Duration {
    RETRY.saturating_mul(1 << failed.saturating_sub(1).min(6)).min(EVERY)
}
