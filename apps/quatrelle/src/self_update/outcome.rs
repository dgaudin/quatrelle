// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How an install ended, said at the first start after it (adapted from upstream 8fd65475c).

use std::path::Path;

use quatrelle_ui_egui::UpdateOutcome;

/// The marker's last line once the outcome has been said.
pub(super) const TOLD: &str = "told";
/// The file the install helper writes beside the marker when the install didn't take: why, in a
/// line, without a path.
pub(super) const WHY: &str = "update-why.txt";

/// How long after an install started a start of the same build counts it as failed: one sooner
/// may come while it's still installing (Quatrelle opened again at once).
const INSTALL_TIME: u64 = 5 * 60;
/// How much of the helper's reason is kept: the file is a stranger's as far as size goes.
const WHY_CHARS: usize = 200;

/// How the install the marker in `data` names ended, as build `me` (version `version`) sees it,
/// once: a marker under a day old naming the version that runs means the update went in; one this
/// very build wrote (at least [`INSTALL_TIME`] ago) naming another version means it didn't, and
/// why is what the helper wrote ([`WHY`]). The marker then notes it was said (`told`), so it's
/// said the once.
pub(super) fn outcome(data: &Path, version: &str, me: &str, now: u64) -> Option<UpdateOutcome> {
    let path = data.join(super::MARKER);
    let text = std::fs::read_to_string(&path).ok()?;
    let mut lines = text.lines().map(str::trim);
    let (tag, at) = (lines.next()?, lines.next()?.parse::<u64>().ok()?);
    let by = lines.next().unwrap_or_default();
    if lines.next() == Some(TOLD) {
        return None;
    }
    let age = now.checked_sub(at).filter(|age| *age < super::JUST_INSTALLED_FOR)?;
    let named = tag.trim_start_matches('v');
    let said = if named == version {
        UpdateOutcome::Installed { version: named.to_string() }
    } else if by == me && age >= INSTALL_TIME {
        UpdateOutcome::NotInstalled { version: named.to_string(), why: why(data) }
    } else {
        return None;
    };
    if let Err(e) = quatrelle_engine::store::write_atomic(&path, format!("{tag}\n{at}\n{by}\n{TOLD}\n").as_bytes()) {
        log::warn!("updates: couldn't note the update was told: {e}");
    }
    let _ = std::fs::remove_file(data.join(WHY));
    Some(said)
}

/// A format character that changes how text reads without showing: direction marks and
/// isolates, zero-width characters, the byte order mark.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// What the helper wrote about why the install didn't take: its first line, cleaned and short.
fn why(data: &Path) -> String {
    use std::io::Read;
    let mut raw = Vec::new();
    if let Ok(f) = std::fs::File::open(data.join(WHY)) {
        let _ = f.take(4096).read_to_end(&mut raw);
    }
    let text = String::from_utf8_lossy(&raw);
    let line: String = text.lines().next().unwrap_or_default().chars().filter(|c| !c.is_control() && !is_invisible(*c)).take(WHY_CHARS).collect();
    let line = line.trim();
    if line.is_empty() { "the installer gave no reason".to_string() } else { line.to_string() }
}
