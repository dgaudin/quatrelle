// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The desktop's own style, for the window to follow: light or dark, the accent colour, and the
//! interface font.
//!
//! - **Linux and the BSDs:** the XDG settings portal (`org.freedesktop.appearance`), which GNOME
//!   and KDE both answer; winit doesn't tell egui whether the desktop is dark there.
//! - **Windows:** the accent colour in the user's registry (winit already follows dark mode).
//! - **macOS:** the accent colour from the global defaults.
//!
//! The style is read on a thread of its own every few seconds, so a change in the desktop's
//! settings shows without a restart.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use quatrelle_ui_egui::theme::SystemStyle;

mod text_scale;
pub(crate) use text_scale::SystemScale;
#[cfg(all(unix, not(target_os = "macos")))]
use text_scale::{GnomeSaid, GnomeText};

/// How often the desktop's settings are read again.
const EVERY: Duration = Duration::from_secs(3);

/// The style as last read, shared with the reading thread.
#[derive(Clone, Default)]
pub struct Watch {
    style: Arc<Mutex<SystemStyle>>,
    /// The text size the system asks for (issue #306), read with the style.
    scale: SystemScale,
    /// The window is drawn through X11, whose scale has the desktop's text factor already (#287).
    #[cfg(all(unix, not(target_os = "macos")))]
    x11: bool,
}

/// What one read of the desktop's settings gave.
#[derive(PartialEq)]
struct Read {
    style: SystemStyle,
    scale: Option<f32>,
}

/// What a read keeps for the next.
#[derive(Default)]
struct Reading {
    #[cfg(all(unix, not(target_os = "macos")))]
    gnome: GnomeText,
}

impl Watch {
    /// Start reading the desktop's style and text size; `changed` is called when one changes (to
    /// repaint). `x11`: the window is drawn through X11.
    pub fn start(changed: impl Fn() + Send + 'static, #[cfg(all(unix, not(target_os = "macos")))] x11: bool) -> Watch {
        let w = Watch {
            #[cfg(all(unix, not(target_os = "macos")))]
            x11,
            ..Watch::default()
        };
        let shared = w.style.clone();
        let scale = w.scale.clone();
        let mut reading = Reading::default();
        #[cfg(all(unix, not(target_os = "macos")))]
        let first = read(&mut reading, w.x11);
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        let first = read(&mut reading);
        if let Ok(mut s) = shared.lock() {
            *s = first.style;
        }
        scale.set_scale(first.scale);
        let spawned = std::thread::Builder::new().name("appearance".into()).spawn(move || {
            let mut last = first;
            loop {
                std::thread::sleep(EVERY);
                #[cfg(all(unix, not(target_os = "macos")))]
                let now = read(&mut reading, w.x11);
                #[cfg(not(all(unix, not(target_os = "macos"))))]
                let now = read(&mut reading);
                if now != last {
                    last = now;
                    if let Ok(mut s) = shared.lock() {
                        *s = last.style;
                    }
                    scale.set_scale(last.scale);
                    changed();
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("the desktop's style won't be followed: {e}");
        }
        w
    }

    pub fn get(&self) -> SystemStyle {
        self.style.lock().map(|s| *s).unwrap_or_default()
    }

    /// How much larger the system asks text to be (issue #306): 1 for none said.
    pub fn text_scale(&self) -> f32 {
        self.scale.scale()
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read(reading: &mut Reading, x11: bool) -> Read {
    let style = portal::read();
    // A portal that didn't answer isn't asked GNOME's settings too (a start waits on it).
    let answered = style.is_some();
    Read { style: style.unwrap_or_default(), scale: desktop_text_scale(&mut reading.gnome, answered, x11) }
}

#[cfg(target_os = "windows")]
fn read(_: &mut Reading) -> Read {
    // DWM's accent colour: 0xAABBGGRR.
    let accent = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\DWM")
        .and_then(|k| k.get_u32("AccentColor"))
        .ok()
        .map(|v| egui::Color32::from_rgb((v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8));
    // Accessibility › Text size (`TextScaleFactor`, a percent), until it's changed: none.
    let scale = text_scale::from_windows(
        windows_registry::CURRENT_USER.open(r"Software\Microsoft\Accessibility").and_then(|k| k.get_u32("TextScaleFactor")).ok(),
    );
    Read { style: SystemStyle { dark: None, accent }, scale }
}

#[cfg(target_os = "macos")]
fn read(_: &mut Reading) -> Read {
    // System Settings › Appearance › Accent colour: a number, or nothing for Multicolour
    // (which is blue in other apps' controls).
    let out = std::process::Command::new("defaults").args(["read", "-g", "AppleAccentColor"]).output().ok();
    let n = out.filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<i32>().ok());
    let rgb = match n {
        Some(-1) => [0x8C, 0x8C, 0x8C],
        Some(0) => [0xFF, 0x52, 0x57],
        Some(1) => [0xF7, 0x82, 0x1B],
        Some(2) => [0xFF, 0xC6, 0x00],
        Some(3) => [0x62, 0xBA, 0x46],
        Some(5) => [0xA5, 0x50, 0xA7],
        Some(6) => [0xF7, 0x4F, 0x9E],
        _ => [0x00, 0x7A, 0xFF],
    };
    Read { style: SystemStyle { dark: None, accent: Some(egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2])) }, scale: None }
}

#[cfg(not(any(unix, target_os = "windows")))]
fn read(_: &mut Reading) -> Read {
    Read { style: SystemStyle::default(), scale: None }
}

/// The XDG settings portal (`org.freedesktop.portal.Settings`).
#[cfg(all(unix, not(target_os = "macos")))]
mod portal {
    use quatrelle_ui_egui::theme::SystemStyle;
    use zbus::{OwnedVariant, Variant};

    const NS: &str = "org.freedesktop.appearance";
    /// GNOME's own settings, which the portal of GNOME and of its relatives has too.
    const GNOME_NS: &str = "org.gnome.desktop.interface";

    /// How long a call to the portal is waited for. The first read is on the window's thread
    /// as Quatrelle starts: a portal that took the call and never answered held the start for
    /// good (as `printing.rs` gives its own calls a limit).
    const CALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

    /// The session bus, opened once (`None` without one: no desktop settings to follow).
    static BUS: std::sync::OnceLock<Option<zbus::Connection>> = std::sync::OnceLock::new();

    /// zbus 6 has no blocking calls: each read runs in `zbus::block_on`, on the thread that
    /// reads (the window's for the first, then the watcher's). The connection's own work in
    /// between is run by zbus's runtime, on a thread of its own while no read is under way.
    /// The style; `None` without a bus, or when the portal didn't answer in time.
    pub fn read() -> Option<SystemStyle> {
        zbus::block_on(read_from(bus()?))
    }

    fn bus() -> Option<&'static zbus::Connection> {
        BUS.get_or_init(|| zbus::block_on(connect(zbus::connection::Builder::session()))).as_ref()
    }

    /// GNOME's interface font and text scaling factor, where the portal has them: `None` where
    /// it hasn't their font (or didn't answer).
    pub fn gnome_text() -> Option<super::GnomeSaid> {
        let bus = bus()?;
        zbus::block_on(async {
            let font = setting(bus, GNOME_NS, "font-name").await.ok()??;
            let font = String::try_from(font).ok().map(|f| f.trim().to_string()).filter(|f| !f.is_empty())?;
            let factor = setting(bus, GNOME_NS, "text-scaling-factor").await.ok().flatten().and_then(|v| f64::try_from(&v).ok());
            Some((Some(font), factor))
        })
    }

    /// The bus `builder` opens, each call on it given up after [`CALL_LIMIT`].
    pub(super) async fn connect(builder: zbus::connection::Builder<'_>) -> Option<zbus::Connection> {
        builder.method_timeout(CALL_LIMIT).build().await.ok()
    }

    /// The style `bus`'s portal says. One that doesn't answer in time isn't asked the rest:
    /// a read costs [`CALL_LIMIT`] once at most, and gives `None`.
    pub(super) async fn read_from(bus: &zbus::Connection) -> Option<SystemStyle> {
        let dark = match setting(bus, NS, "color-scheme").await {
            Ok(v) => scheme(&v),
            Err(e) => {
                log::debug!("colour scheme: the desktop's portal didn't answer: {e}");
                return None;
            }
        };
        Some(SystemStyle { dark, accent: setting(bus, NS, "accent-color").await.ok().and_then(|v| accent(&v)) })
    }

    /// One setting: `ReadOne` (portal version 2), else the older `Read`, which wraps the value
    /// in one more variant. An error only when the portal didn't answer in time.
    async fn setting(bus: &zbus::Connection, ns: &str, key: &str) -> zbus::Result<Option<OwnedVariant>> {
        let call = async |method: &str| -> zbus::Result<Option<OwnedVariant>> {
            let reply = bus
                .call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    "/org/freedesktop/portal/desktop",
                    Some("org.freedesktop.portal.Settings"),
                    method,
                    &(ns, key),
                )
                .await;
            match reply {
                Ok(m) => Ok(m.body().deserialize::<OwnedVariant>().ok()),
                Err(e) if timed_out(&e) => Err(e),
                Err(_) => Ok(None),
            }
        };
        let value = match call("ReadOne").await? {
            Some(v) => Some(v),
            None => call("Read").await?,
        };
        Ok(value.map(unwrap))
    }

    /// Whether a call was given up for want of an answer.
    fn timed_out(e: &zbus::Error) -> bool {
        matches!(e, zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut)
    }

    /// The value inside any variants around it (at most a few: the reply is the desktop's).
    fn unwrap(v: OwnedVariant) -> OwnedVariant {
        let mut v = v;
        for _ in 0..4 {
            let inner = match &*v {
                Variant::Variant(inner) => inner.try_to_owned().ok(),
                _ => None,
            };
            match inner {
                Some(i) => v = i,
                None => break,
            }
        }
        v
    }

    /// `color-scheme`: 1 prefers dark, 2 prefers light, 0 says nothing.
    pub(super) fn scheme(v: &Option<OwnedVariant>) -> Option<bool> {
        match v.as_ref().and_then(|v| u32::try_from(v).ok()) {
            Some(1) => Some(true),
            Some(2) => Some(false),
            _ => None,
        }
    }

    /// `accent-color`: red, green and blue from 0 to 1; outside that range, none was chosen.
    pub(super) fn accent(v: &Option<OwnedVariant>) -> Option<egui::Color32> {
        let (r, g, b) = v.as_ref().and_then(|v| <(f64, f64, f64)>::try_from(v.try_clone().ok()?).ok())?;
        let ch = |c: f64| (0.0..=1.0).contains(&c).then(|| (c * 255.0).round() as u8);
        Some(egui::Color32::from_rgb(ch(r)?, ch(g)?, ch(b)?))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn owned(v: Variant<'_>) -> Option<OwnedVariant> {
            v.try_to_owned().ok()
        }

        #[test]
        fn reads_the_portal_values() {
            assert_eq!(scheme(&owned(Variant::U32(1))), Some(true));
            assert_eq!(scheme(&owned(Variant::U32(2))), Some(false));
            assert_eq!(scheme(&owned(Variant::U32(0))), None);
            assert_eq!(scheme(&owned(Variant::from("dark"))), None);
            assert_eq!(scheme(&None), None);
            let blue = owned(Variant::from((0.208_f64, 0.518_f64, 0.894_f64)));
            assert_eq!(accent(&blue), Some(egui::Color32::from_rgb(53, 132, 228)));
            // Out of range: no accent chosen.
            assert_eq!(accent(&owned(Variant::from((-1.0_f64, 0.5_f64, 0.5_f64)))), None);
            assert_eq!(accent(&owned(Variant::U32(3))), None);
            // `Read`'s extra variant comes off.
            let wrapped = owned(Variant::Variant(Box::new(Variant::Variant(Box::new(Variant::U32(1))))));
            assert_eq!(scheme(&wrapped.map(unwrap)), Some(true));
        }

        /// The bus started for a test, ended with it (a panic too: it would outlive the test).
        struct Daemon(std::process::Child);

        impl Drop for Daemon {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        /// A desktop portal that takes the call and never answers (its name owned on the bus,
        /// nothing served behind it): a read gives up after the limit with nothing said, where
        /// it held Quatrelle's start for good. On a session bus of its own (`dbus-daemon`; skipped
        /// without one), so the desktop's own portal is never asked.
        #[test]
        fn a_portal_that_never_answers_is_given_up() {
            use std::io::BufRead;
            let dir = std::env::temp_dir().join(format!("quatrelle-mute-portal-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            // The socket where its path needs no escaping in a bus address (zbus doesn't undo it).
            let plain = |p: &std::path::Path| p.to_str().is_some_and(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_/.".contains(&b)));
            let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|p| plain(p) && p.is_dir());
            // Named apart from the folder: without XDG_RUNTIME_DIR (FreeBSD) both are in /tmp, and
            // a bus can't listen on a folder's path.
            let socket = runtime.unwrap_or_else(|| std::path::PathBuf::from("/tmp")).join(format!("quatrelle-mute-bus-{}", std::process::id()));
            let _ = std::fs::remove_file(&socket);
            let config = format!(
                "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
                 \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
                 <busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>\
                 <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
                 <allow own=\"*\"/></policy></busconfig>\n",
                socket.display()
            );
            std::fs::write(dir.join("bus.conf"), config).unwrap();
            let started = std::process::Command::new("dbus-daemon")
                .arg(format!("--config-file={}", dir.join("bus.conf").display()))
                .args(["--nofork", "--print-address=1"])
                .stdout(std::process::Stdio::piped())
                .spawn();
            let Ok(mut daemon) = started.map(Daemon) else {
                eprintln!("no dbus-daemon here: skipped");
                return;
            };
            let mut address = String::new();
            let read = daemon.0.stdout.take().map(|out| std::io::BufReader::new(out).read_line(&mut address));
            assert!(matches!(read, Some(Ok(n)) if n > 0), "dbus-daemon gave no address");
            let address = address.trim().to_string();
            // The mute portal: the name taken, no object server, so a call is never answered.
            let mute = zbus::block_on(async {
                let mute = zbus::connection::Builder::address(address.as_str()).build().await.unwrap();
                mute.request_name("org.freedesktop.portal.Desktop").await.unwrap();
                mute
            });
            let bus = zbus::block_on(connect(zbus::connection::Builder::address(address.as_str()))).expect("the bus");
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let began = std::time::Instant::now();
                let style = zbus::block_on(read_from(&bus));
                let _ = tx.send((style, began.elapsed()));
            });
            let got = rx.recv_timeout(std::time::Duration::from_secs(15));
            drop(daemon);
            drop(mute);
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_file(&socket);
            let (style, took) = got.expect("the read never came back: Quatrelle's start would wait on it for good");
            assert_eq!(style, None);
            assert!(took < std::time::Duration::from_secs(5), "one call waited for, not every one: {took:?}");
        }
    }
}

/// The desktop's interface font on Linux and the BSDs: GNOME's (and its relatives') setting,
/// KDE's, else fontconfig's sans-serif; as a regular and a bold file. Only when both are their
/// own files (egui can't make a variable font bold), else `None` and the usual fonts are used.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn desktop_font_files() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let family = gnome_font().or_else(kde_font).unwrap_or_else(|| "sans-serif".to_string());
    let regular = fc_match(&format!("{family}:weight=regular"))?;
    let bold = fc_match(&format!("{family}:weight=bold"))?;
    (regular != bold).then_some((regular, bold))
}

/// The text size the desktop asks for (issue #306): GNOME's interface font size against 11
/// points (its relatives' sizes aren't known), times its text scaling factor; KDE's general font
/// size against 10. GNOME's as `gnome` reads them (the portal, when it `answered`; else
/// gsettings, now and then).
#[cfg(all(unix, not(target_os = "macos")))]
fn desktop_text_scale(gnome: &mut GnomeText, answered: bool, x11: bool) -> Option<f32> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase();
    let sized = text_scale::gnome_sized(&desktop);
    let portal = || if answered { portal::gnome_text() } else { None };
    let (font, factor) =
        if gnome_like(&desktop) { gnome.read(portal, || (gnome_font_desc(), gnome_factor()), std::time::Instant::now()) } else { (None, None) };
    let (_, scale) = text_scale::chosen(font.as_deref(), sized, factor, kde_font_value().as_deref(), x11);
    scale
}

/// Whether the desktop (`XDG_CURRENT_DESKTOP`, lowercased) is GNOME or one of its relatives, which
/// keep their interface font in GNOME's setting.
#[cfg(all(unix, not(target_os = "macos")))]
fn gnome_like(desktop: &str) -> bool {
    ["gnome", "unity", "cinnamon", "mate", "budgie", "pantheon", "xfce"].iter().any(|d| desktop.contains(d))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn gnome_font() -> Option<String> {
    gnome_font_desc().and_then(|d| font_family(&d))
}

/// GNOME's interface font description, as gsettings keeps it (`'Cantarell 11'`).
#[cfg(all(unix, not(target_os = "macos")))]
fn gnome_font_desc() -> Option<String> {
    if !gnome_like(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase()) {
        return None;
    }
    let out = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "font-name"]).output().ok()?;
    out.status.success().then_some(())?;
    let desc = String::from_utf8(out.stdout).ok()?.trim().trim_matches('\'').to_string();
    (!desc.is_empty()).then_some(desc)
}

/// GNOME's text scaling factor.
#[cfg(all(unix, not(target_os = "macos")))]
fn gnome_factor() -> Option<f64> {
    if !gnome_like(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase()) {
        return None;
    }
    let out = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "text-scaling-factor"]).output().ok()?;
    out.status.success().then_some(())?;
    String::from_utf8(out.stdout).ok()?.trim().parse().ok()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn kde_font() -> Option<String> {
    kde_font_value().and_then(|v| text_scale::kde_font(&v).map(|(family, _)| family))
}

/// KDE's general font as `kdeglobals` keeps it (`Noto Sans,10,-1,5,400,…`), from its file.
#[cfg(all(unix, not(target_os = "macos")))]
fn kde_font_value() -> Option<String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase();
    if !desktop.contains("kde") {
        return None;
    }
    let home = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")))?;
    kde_font_line(&std::fs::read_to_string(home.join("kdeglobals")).ok()?)
}

/// `font=` in kdeglobals' `[General]` group, as it's written there.
#[cfg(all(unix, not(target_os = "macos")))]
fn kde_font_line(text: &str) -> Option<String> {
    let mut general = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            general = line == "[General]";
        } else if general && let Some(value) = line.strip_prefix("font=") {
            return (!value.trim().is_empty()).then(|| value.to_string());
        }
    }
    None
}

/// The family in a GTK font description (`Cantarell 11`, `Noto Sans Bold 10`): the words before
/// the size and any style words.
#[cfg(all(unix, not(target_os = "macos")))]
fn font_family(desc: &str) -> Option<String> {
    const STYLES: [&str; 8] = ["bold", "italic", "oblique", "light", "medium", "semibold", "regular", "condensed"];
    let mut words: Vec<&str> = desc.split_whitespace().collect();
    if words.last().is_some_and(|w| w.parse::<f32>().is_ok()) {
        words.pop();
    }
    while words.len() > 1 && words.last().is_some_and(|w| STYLES.contains(&w.to_ascii_lowercase().as_str())) {
        words.pop();
    }
    let family = words.join(" ");
    // A name fontconfig takes as a pattern: no characters that start its own syntax.
    (!family.is_empty() && !family.contains([':', '=', ','])).then_some(family)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn fc_match(pattern: &str) -> Option<std::path::PathBuf> {
    fc_match_named(pattern).map(|(_, path)| path)
}

/// fontconfig's match for a pattern: the family it found, and its file.
#[cfg(all(unix, not(target_os = "macos")))]
fn fc_match_named(pattern: &str) -> Option<(String, std::path::PathBuf)> {
    let out = std::process::Command::new("fc-match").args(["--format=%{family}|%{file}", pattern]).output().ok()?;
    out.status.success().then_some(())?;
    let text = String::from_utf8(out.stdout).ok()?;
    let (family, file) = text.trim().split_once('|')?;
    let path = std::path::PathBuf::from(file.trim());
    path.is_file().then(|| (family.split(',').next().unwrap_or("").trim().to_string(), path))
}

/// The files of a typeface by name (`Arial`, `Calibri`), for the message editor: its regular
/// face, and its bold when there's one of its own. On Linux fontconfig answers, with the font
/// standing in for one that isn't installed (Liberation Sans for Arial, Carlito for Calibri),
/// but not with its last resort for a name it doesn't know; on Windows and macOS the usual
/// files are looked for by name.
pub fn typeface_files(family: &str) -> Option<(std::path::PathBuf, Option<std::path::PathBuf>)> {
    let family = family.trim();
    if family.is_empty() || family.len() > 64 || family.contains([':', '=', ',', '/', '\\']) {
        return None;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let (found, regular) = fc_match_named(&format!("{family}:weight=regular"))?;
        let named = found.eq_ignore_ascii_case(family);
        // The last resort (the default sans, serif or monospace) isn't the typeface asked for.
        // The same three for every typeface: asked of fontconfig once, not three processes
        // more per name, run on the window's thread as a message opens.
        static LAST_RESORT: std::sync::OnceLock<Vec<std::path::PathBuf>> = std::sync::OnceLock::new();
        let last_resort =
            LAST_RESORT.get_or_init(|| ["sans-serif", "serif", "monospace"].iter().filter_map(|g| fc_match(g)).collect()).contains(&regular);
        if !named && last_resort {
            return None;
        }
        let bold = fc_match(&format!("{family}:weight=bold")).filter(|b| *b != regular);
        return Some((regular, bold));
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let (dir, files): (std::path::PathBuf, &[(&str, &str, &str)]) = if cfg!(target_os = "windows") {
            (
                std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts"),
                &[
                    ("arial", "arial.ttf", "arialbd.ttf"),
                    ("calibri", "calibri.ttf", "calibrib.ttf"),
                    ("cambria", "cambria.ttc", "cambriab.ttf"),
                    ("courier new", "cour.ttf", "courbd.ttf"),
                    ("georgia", "georgia.ttf", "georgiab.ttf"),
                    ("segoe ui", "segoeui.ttf", "segoeuib.ttf"),
                    ("tahoma", "tahoma.ttf", "tahomabd.ttf"),
                    ("times new roman", "times.ttf", "timesbd.ttf"),
                    ("verdana", "verdana.ttf", "verdanab.ttf"),
                ],
            )
        } else {
            (
                std::path::PathBuf::from("/System/Library/Fonts/Supplemental"),
                &[
                    ("arial", "Arial.ttf", "Arial Bold.ttf"),
                    ("courier new", "Courier New.ttf", "Courier New Bold.ttf"),
                    ("georgia", "Georgia.ttf", "Georgia Bold.ttf"),
                    ("tahoma", "Tahoma.ttf", "Tahoma Bold.ttf"),
                    ("times new roman", "Times New Roman.ttf", "Times New Roman Bold.ttf"),
                    ("verdana", "Verdana.ttf", "Verdana Bold.ttf"),
                ],
            )
        };
        let lower = family.to_ascii_lowercase();
        let (_, regular, bold) = files.iter().find(|(name, _, _)| *name == lower)?;
        let regular = dir.join(regular);
        let bold = dir.join(bold);
        return regular.is_file().then(|| (regular, bold.is_file().then_some(bold)));
    }
    #[allow(unreachable_code)]
    None
}

/// The system's colour emoji font, for emoji drawn as pictures: `QUATRELLE_EMOJI_FONT` (a font
/// file, to try another), else Segoe UI Emoji on Windows, Apple Color Emoji on macOS, and on
/// Linux and the BSDs fontconfig's answer for `emoji` and the places Noto Color Emoji is
/// packaged in; the first that has colour glyphs. Its file and the face index in a collection.
pub fn emoji_font_file() -> Option<(std::path::PathBuf, u32)> {
    let mut candidates: Vec<std::path::PathBuf> = std::env::var_os("QUATRELLE_EMOJI_FONT").map(std::path::PathBuf::from).into_iter().collect();
    if cfg!(target_os = "windows") {
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        candidates.push(std::path::PathBuf::from(dir).join("Fonts").join("seguiemj.ttf"));
    } else if cfg!(target_os = "macos") {
        candidates.push("/System/Library/Fonts/Apple Color Emoji.ttc".into());
    } else {
        #[cfg(all(unix, not(target_os = "macos")))]
        candidates.extend(fc_match("emoji"));
        candidates.extend(
            [
                "/usr/share/fonts/google-noto-color-emoji-fonts/NotoColorEmoji.ttf",
                "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
                "/usr/share/fonts/noto-emoji/NotoColorEmoji.ttf",
                "/usr/share/fonts/noto/NotoColorEmoji.ttf",
                "/usr/share/fonts/TTF/NotoColorEmoji.ttf",
            ]
            .map(std::path::PathBuf::from),
        );
    }
    candidates.into_iter().find(|p| p.is_file() && std::fs::File::open(p).ok().is_some_and(|f| colour_font(f, 0))).map(|p| (p, 0))
}

/// Whether a font file's face `index` has colour glyphs (a `CBDT`, `sbix` or `COLR` table):
/// read from its table directory, the first few kilobytes, so a monochrome font (fontconfig
/// may answer `emoji` with one) costs no more than that.
fn colour_font(mut file: impl std::io::Read, index: u32) -> bool {
    let mut head = vec![0_u8; 16 << 10];
    let mut read = 0;
    while read < head.len() {
        match file.read(&mut head[read..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => read += n,
        }
    }
    head.truncate(read);
    has_colour_tables(&head, index)
}

/// Whether the font (or face `index` of a collection) in `bytes` lists a colour table.
fn has_colour_tables(bytes: &[u8], index: u32) -> bool {
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    // A collection: its faces' offset tables are listed after the header.
    let start = if bytes.starts_with(b"ttcf") { u32_at(12 + 4 * index as usize).map(|o| o as usize) } else { Some(0) };
    let Some(start) = start else { return false };
    let Some(count) = u16_at(start + 4) else { return false };
    (0..usize::from(count).min(512))
        .filter_map(|i| bytes.get(start + 12 + 16 * i..start + 16 + 16 * i))
        .any(|tag| matches!(tag, b"CBDT" | b"sbix" | b"COLR"))
}

#[cfg(test)]
mod colour_tests {
    use super::*;

    /// A font with a `COLR`, `sbix` or `CBDT` table in its directory is a colour font, in a
    /// collection too; a text font, garbage or a truncated file is not.
    #[test]
    fn reads_colour_tables_from_the_directory() {
        let sfnt = |tags: &[&[u8; 4]]| -> Vec<u8> {
            let mut v = vec![0, 1, 0, 0];
            v.extend_from_slice(&(tags.len() as u16).to_be_bytes());
            v.extend_from_slice(&[0; 6]);
            for t in tags {
                v.extend_from_slice(*t);
                v.extend_from_slice(&[0; 12]);
            }
            v
        };
        assert!(has_colour_tables(&sfnt(&[b"cmap", b"CBDT", b"glyf"]), 0));
        assert!(has_colour_tables(&sfnt(&[b"COLR", b"CPAL"]), 0));
        assert!(has_colour_tables(&sfnt(&[b"sbix"]), 0));
        assert!(!has_colour_tables(&sfnt(&[b"cmap", b"glyf", b"hmtx"]), 0));
        assert!(!has_colour_tables(b"not a font", 0));
        assert!(!has_colour_tables(&sfnt(&[b"CBDT"])[..10], 0), "truncated");
        // A collection of two: text, then colour.
        let (text, colour) = (sfnt(&[b"glyf"]), sfnt(&[b"sbix"]));
        let mut ttc = b"ttcf\0\x01\0\0\0\0\0\x02".to_vec();
        let first = 12 + 8;
        ttc.extend_from_slice(&(first as u32).to_be_bytes());
        ttc.extend_from_slice(&((first + text.len()) as u32).to_be_bytes());
        ttc.extend_from_slice(&text);
        ttc.extend_from_slice(&colour);
        assert!(!has_colour_tables(&ttc, 0));
        assert!(has_colour_tables(&ttc, 1));
        assert!(!has_colour_tables(&ttc, 2), "past the end");
        assert!(colour_font(std::io::Cursor::new(&ttc), 1));
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn reads_the_desktop_font_names() {
        assert_eq!(font_family("Cantarell 11").as_deref(), Some("Cantarell"));
        assert_eq!(font_family("Adwaita Sans 11").as_deref(), Some("Adwaita Sans"));
        assert_eq!(font_family("Noto Sans Bold 10").as_deref(), Some("Noto Sans"));
        assert_eq!(font_family("Ubuntu").as_deref(), Some("Ubuntu"));
        assert_eq!(font_family("").as_deref(), None);
        assert_eq!(font_family("Evil:weight=0 11").as_deref(), None);
        let ini = "[Colors:View]\nfont=Wrong,1\n[General]\nColorScheme=BreezeDark\nfont=Noto Sans,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1\n";
        assert_eq!(kde_font_line(ini).as_deref(), Some("Noto Sans,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"));
        assert_eq!(kde_font_line("[General]\nfont=\n"), None);
        assert_eq!(kde_font_line("font=Noto Sans,10\n"), None, "no [General]");
    }
}
