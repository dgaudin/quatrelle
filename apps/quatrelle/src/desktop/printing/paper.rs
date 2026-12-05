// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The paper PDFs are laid out on (upstream issue #329: always A4, so on Letter in the US the
//! printer scaled every page down): the system's default paper where it can be read without
//! code outside Rust's safety, else its region's (Letter in CLDR's Letter countries, A4
//! elsewhere). Asked once, as the window makes its first PDF.
//!
//! - **Linux and the BSDs:** the default printer's paper in CUPS (`lpoptions`), else `PAPERSIZE`
//!   or `/etc/papersize` (libpaper's), else the locale's region (`LC_ALL`, `LC_PAPER`, `LANG`,
//!   the first one set, as the C library reads them).
//! - **macOS:** the default printer's paper in CUPS, else the Print & Scan default paper
//!   (`defaults read org.cups.PrintingPrefs DefaultPaperID`), else the region (`AppleLocale`).
//! - **Windows:** the region's paper size as Windows keeps it (`iPaperSize` in the user's
//!   regional settings), else the region (`LocaleName`).
//!
//! The programs are run by their full path (`lpoptions` found as `lp` is, `/usr/bin/defaults`),
//! with fixed arguments, no shell, two seconds at most, and 64 KB of what they print read.

use quatrelle_engine::Paper;

/// The paper PDFs are laid out on.
pub(crate) fn paper() -> Paper {
    system().unwrap_or_else(|| Paper::of_region(&region().unwrap_or_default()))
}

/// The system's own default paper, when it says one.
fn system() -> Option<Paper> {
    #[cfg(unix)]
    {
        let cups = super::direct::installed("lpoptions").and_then(|p| output(&p, &[]));
        if let Some(p) = cups.as_deref().and_then(cups_media) {
            return Some(p);
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let named = std::env::var("PAPERSIZE").ok().or_else(|| read_small("/etc/papersize").as_deref().and_then(papersize_file));
        named.as_deref().and_then(Paper::named)
    }
    #[cfg(target_os = "macos")]
    {
        let said = output(std::path::Path::new("/usr/bin/defaults"), &["read", "org.cups.PrintingPrefs", "DefaultPaperID"]);
        said.as_deref().and_then(Paper::named)
    }
    #[cfg(windows)]
    {
        windows_setting("iPaperSize").as_deref().and_then(windows_paper)
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

/// The region the system is set to (`US`), when it says.
fn region() -> Option<String> {
    #[cfg(unix)]
    {
        if let Some(r) = region_of_env(|k| std::env::var(k).ok()) {
            return Some(r);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let said = output(std::path::Path::new("/usr/bin/defaults"), &["read", "-g", "AppleLocale"]);
        if let Some(r) = said.as_deref().and_then(Paper::region_of_locale) {
            return Some(r);
        }
    }
    #[cfg(windows)]
    {
        if let Some(r) = windows_setting("LocaleName").as_deref().and_then(Paper::region_of_locale) {
            return Some(r);
        }
    }
    None
}

/// The region of the locale the C library would use for paper: the first of `LC_ALL`,
/// `LC_PAPER` and `LANG` set.
#[cfg(any(unix, test))]
fn region_of_env(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    let locale = ["LC_ALL", "LC_PAPER", "LANG"].into_iter().filter_map(var).find(|v| !v.trim().is_empty())?;
    Paper::region_of_locale(&locale)
}

/// The paper the CUPS options name (`lpoptions`' `media=na_letter_8.5x11in …`).
#[cfg(any(unix, test))]
fn cups_media(options: &str) -> Option<Paper> {
    options.split_whitespace().find_map(|o| o.strip_prefix("media=")).and_then(|m| m.split(',').take(8).find_map(Paper::named))
}

/// The paper `/etc/papersize` names: its first line that isn't a comment.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn papersize_file(text: &str) -> Option<String> {
    text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string)
}

/// A small text file (`/etc/papersize`), 4 KB of it at most.
#[cfg(all(unix, not(target_os = "macos")))]
fn read_small(path: &str) -> Option<String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(4096).read_to_string(&mut text).ok()?;
    Some(text)
}

/// The paper of Windows' `iPaperSize` (`LOCALE_IPAPERSIZE`: 1 Letter, 5 Legal, 9 A4).
#[cfg(any(windows, test))]
fn windows_paper(code: &str) -> Option<Paper> {
    match code.trim() {
        "1" => Some(Paper::LETTER),
        "5" => Some(Paper::LEGAL),
        "9" => Some(Paper::A4),
        _ => None,
    }
}

/// A value of the user's regional settings (`HKEY_CURRENT_USER\Control Panel\International`).
#[cfg(windows)]
fn windows_setting(name: &str) -> Option<String> {
    windows_registry::CURRENT_USER.open(r"Control Panel\International").and_then(|k| k.get_string(name)).ok()
}

/// What `program` prints with `args` (each on its own, no shell), when it ends well within two
/// seconds; 64 KB of it at most.
#[cfg(unix)]
fn output(program: &std::path::Path, args: &[&str]) -> Option<String> {
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    let mut child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if start.elapsed() < std::time::Duration::from_secs(2) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            _ => return None,
        }
    }
    let mut out = String::new();
    child.stdout.take()?.take(64 * 1024).read_to_string(&mut out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_papers_systems_name() {
        let options = "copies=1 device-uri=ipp://printer.example/ipp/print media=na_letter_8.5x11in printer-is-shared=false";
        assert_eq!(cups_media(options), Some(Paper::LETTER));
        assert_eq!(cups_media("media=iso_a4_210x297mm,tray-2"), Some(Paper::A4));
        assert_eq!(cups_media("media=tray-2,na_legal_8.5x14in"), Some(Paper::LEGAL));
        assert_eq!(cups_media("copies=1"), None);
        assert_eq!(papersize_file("# the default paper\n\nletter\n").as_deref(), Some("letter"));
        assert_eq!(papersize_file("# only a comment\n"), None);
        assert_eq!((windows_paper("1"), windows_paper("9"), windows_paper("8")), (Some(Paper::LETTER), Some(Paper::A4), None));
    }

    /// The locale that says the paper is the C library's: `LC_ALL` over `LC_PAPER` over `LANG`.
    #[test]
    fn the_locale_says_the_region() {
        let env = |vars: &'static [(&'static str, &'static str)]| move |k: &str| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(region_of_env(env(&[("LANG", "de_DE.UTF-8"), ("LC_PAPER", "en_US.UTF-8")])).as_deref(), Some("US"));
        assert_eq!(region_of_env(env(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "fr_FR.UTF-8")])).as_deref(), Some("FR"));
        assert_eq!(region_of_env(env(&[("LC_ALL", ""), ("LANG", "en_CA.UTF-8")])).as_deref(), Some("CA"));
        assert_eq!(region_of_env(env(&[("LANG", "C.UTF-8")])), None);
        assert_eq!(region_of_env(env(&[])), None);
        assert_eq!(Paper::of_region(&region_of_env(env(&[("LANG", "es_MX.UTF-8")])).unwrap_or_default()), Paper::LETTER);
        assert_eq!(Paper::of_region(&region_of_env(env(&[("LANG", "C")])).unwrap_or_default()), Paper::A4);
    }

    /// The paper this computer gives: one there is (A4, Letter or Legal).
    #[test]
    fn this_computers_paper() {
        let p = paper();
        assert!([Paper::A4, Paper::LETTER, Paper::LEGAL].contains(&p), "{p:?}");
    }
}
