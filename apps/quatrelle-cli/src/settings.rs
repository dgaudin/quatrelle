// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The app's settings (`ui.json` in the data folder), kept on the command line too. Read as a
//! command starts: it sees the preferences the app has (the working hours, the calendars
//! ticked, what was agreed with a mailbox's work time). Written back as it ends when the
//! command, or what a server said meanwhile, changed them: the preferences alone, each one
//! changed set over what the file has then, every other setting of the file (the window's, a
//! later version's) as it is. The app keeps them the same way.
//!
//! A file that can't be read (damaged, larger than any settings file, its preferences not what
//! they are) is said, the command runs on the defaults, and the file is never written over: it
//! may still be read by the version that wrote it, or put right by hand. A missing one is made.
//!
//! The data folder isn't the CLI's while the app has it open: the CLI stops before reading the
//! settings when an account's data file is held by the app (`main.rs`), and holds those files
//! itself while it runs, so the app can't start meanwhile.

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use quatrelle_engine::{Prefs, Session};
use serde_json::{Map, Value};

/// The settings file, in the data folder (the app's `ui.json`).
const SETTINGS_FILE: &str = "ui.json";
/// The largest settings file read (the MCP server's limit too): one larger isn't Quatrelle's.
const SETTINGS_MAX: u64 = 64 << 20;

/// What was read of the settings, to write back what changed.
pub(crate) struct Settings {
    path: PathBuf,
    max: u64,
    /// The preferences as the command found them, each by its saved name; `None` when the file
    /// can't be written over.
    start: Option<Map<String, Value>>,
}

/// The settings file as it is on disk.
enum OnDisk {
    Missing,
    /// It can't be read as settings: why, in words that carry none of its contents.
    Unreadable(String),
    Read(Map<String, Value>),
}

/// The settings file at `path`, `max` bytes at most.
fn on_disk(path: &Path, max: u64) -> OnDisk {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return OnDisk::Missing,
        Err(e) => return OnDisk::Unreadable(format!("it couldn't be opened ({:?})", e.kind())),
    };
    // One byte more than the most taken: a larger file is told apart without being read whole.
    let mut bytes = Vec::new();
    if let Err(e) = file.take(max.saturating_add(1)).read_to_end(&mut bytes) {
        return OnDisk::Unreadable(format!("it couldn't be read ({:?})", e.kind()));
    }
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max {
        return OnDisk::Unreadable(format!("it's larger than {} MB", max >> 20));
    }
    // Only where it went wrong is said: serde's words could quote what's in it (an address).
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => OnDisk::Read(m),
        Ok(_) => OnDisk::Unreadable("it isn't a settings file".into()),
        Err(e) => OnDisk::Unreadable(format!("it's damaged (line {}, column {})", e.line(), e.column())),
    }
}

/// The preferences as they're saved, each by its name.
fn saved(p: &Prefs) -> Map<String, Value> {
    match p.to_saved() {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// Read the settings in the data folder `root` into `s`, as the app does as it starts.
pub(crate) fn load(root: &Path, s: &mut Session) -> Settings {
    load_from(root.join(SETTINGS_FILE), SETTINGS_MAX, s)
}

fn load_from(path: PathBuf, max: u64, s: &mut Session) -> Settings {
    let writable = match on_disk(&path, max) {
        OnDisk::Missing => true,
        OnDisk::Unreadable(why) => {
            errln!("{}: {why}: the settings' defaults are used, and the file is left as it is", path.display());
            false
        }
        OnDisk::Read(m) => match m.get("prefs") {
            None => true,
            Some(prefs) => match Prefs::from_saved(prefs) {
                Some((p, unread)) => {
                    // Only names are said: a value could be an address.
                    if !unread.is_empty() {
                        errln!("{} saved settings couldn't be read, and start from their defaults: {}", unread.len(), unread.join(", "));
                    }
                    restore(s, p);
                    true
                }
                None => {
                    errln!("{}: its preferences couldn't be read: their defaults are used, and the file is left as it is", path.display());
                    false
                }
            },
        },
    };
    // The calendars kept on this computer were seen before the settings came, as the app has them
    // once it has read its own: those that come with calendar groups, unticked. With no settings
    // kept yet (the sample mailbox's first runs) they were all ticked, rooms and colleagues alike.
    s.note_new_calendars();
    let start = writable.then(|| saved(&s.prefs));
    Settings { path, max, start }
}

/// The preferences read put in the session, as the app's start puts them, but for what only
/// connects (the command line reaches a server only when asked: working offline is the app's).
fn restore(s: &mut Session, mut p: Prefs) {
    p.work_offline = false;
    s.prefs = p;
    s.cal_mode = s.prefs.calendar_look.mode();
    s.prefs.carry_over_webex_rooms();
    s.junk_level_chosen();
    s.refresh_list();
}

impl Settings {
    /// Write back the preferences the run changed, over what the file has now; the rest of it as
    /// it is. Nothing is written when none changed, nor over a file that can't be read.
    pub(crate) fn keep(&self, s: &Session) {
        let Some(start) = &self.start else { return };
        let now = saved(&s.prefs);
        if &now == start {
            return;
        }
        // Read again: another run may have written it meanwhile.
        let mut whole = match on_disk(&self.path, self.max) {
            OnDisk::Missing => Map::new(),
            OnDisk::Read(m) => m,
            OnDisk::Unreadable(why) => {
                errln!("{}: {why}: the settings changed weren't kept", self.path.display());
                return;
            }
        };
        let mut prefs = match whole.remove("prefs") {
            None => start.clone(),
            Some(Value::Object(m)) => m,
            Some(_) => {
                errln!("{}: its preferences couldn't be read: the settings changed weren't kept", self.path.display());
                return;
            }
        };
        let names: BTreeSet<&String> = start.keys().chain(now.keys()).collect();
        for name in names {
            match (start.get(name), now.get(name)) {
                (was, is) if was == is => {}
                (_, Some(is)) => {
                    prefs.insert(name.clone(), is.clone());
                }
                (_, None) => {
                    prefs.remove(name);
                }
            }
        }
        whole.insert("prefs".into(), Value::Object(prefs));
        let written = serde_json::to_vec_pretty(&Value::Object(whole))
            .map_err(|e| e.to_string())
            .and_then(|bytes| quatrelle_engine::store::write_atomic(&self.path, &bytes).map_err(|e| e.to_string()));
        if let Err(e) = written {
            errln!("the settings changed weren't kept: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("quatrelle-cli-settings-unit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn session() -> Session {
        Session::open(None, quatrelle_engine::model::dates::Clock::new(1_790_000_000, 0))
    }

    /// A file larger than any settings file is said and never written over, even when what it
    /// holds would read; one just within the limit is read.
    #[test]
    fn a_file_too_large_is_left_as_it_is() {
        let dir = folder("large");
        let path = dir.join(SETTINGS_FILE);
        let text = br#"{"prefs": {"calendarLook": {"timeScale": 15}}}"#;
        std::fs::write(&path, text).unwrap();
        let small = u64::try_from(text.len()).unwrap() - 1;
        let mut s = session();
        let kept = load_from(path.clone(), small, &mut s);
        assert_ne!(s.prefs.calendar_look.time_scale, 15);
        s.prefs.calendar_look.time_scale = 10;
        kept.keep(&s);
        assert_eq!(std::fs::read(&path).unwrap(), text);
        let mut s = session();
        let kept = load_from(path.clone(), small + 1, &mut s);
        assert_eq!(s.prefs.calendar_look.time_scale, 15);
        s.prefs.calendar_look.time_scale = 10;
        kept.keep(&s);
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap()).unwrap()["prefs"]["calendarLook"]["timeScale"], 10);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Written meanwhile by another run: what that one changed stays, beside this one's change.
    #[test]
    fn a_change_made_meanwhile_elsewhere_stays() {
        let dir = folder("meanwhile");
        let path = dir.join(SETTINGS_FILE);
        std::fs::write(&path, br#"{"prefs": {"keepDays": 30}, "dark": false}"#).unwrap();
        let mut s = session();
        let kept = load_from(path.clone(), SETTINGS_MAX, &mut s);
        assert_eq!(s.prefs.keep_days, 30);
        std::fs::write(&path, br#"{"prefs": {"keepDays": 90, "fontSize": 13}, "dark": true}"#).unwrap();
        s.prefs.calendar_look.time_scale = 10;
        kept.keep(&s);
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((v["prefs"]["keepDays"].clone(), v["prefs"]["fontSize"].clone(), v["dark"].clone()), (90.into(), 13.into(), true.into()), "{v}");
        assert_eq!(v["prefs"]["calendarLook"]["timeScale"], 10, "{v}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Working offline is the app's: the command line still connects when asked, and the
    /// setting saved stays as it is.
    #[test]
    fn working_offline_stays_the_apps() {
        let dir = folder("offline");
        let path = dir.join(SETTINGS_FILE);
        std::fs::write(&path, br#"{"prefs": {"workOffline": true}}"#).unwrap();
        let mut s = session();
        let kept = load_from(path.clone(), SETTINGS_MAX, &mut s);
        assert!(!s.prefs.work_offline);
        s.prefs.calendar_look.time_scale = 10;
        kept.keep(&s);
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["prefs"]["workOffline"], true, "{v}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No file: one is made, with the preferences, readable by the user alone.
    #[test]
    fn a_missing_file_is_made() {
        let dir = folder("missing");
        let path = dir.join(SETTINGS_FILE);
        let mut s = session();
        let kept = load_from(path.clone(), SETTINGS_MAX, &mut s);
        s.prefs.calendar_look.time_scale = 10;
        kept.keep(&s);
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["prefs"]["calendarLook"]["timeScale"], 10, "{v}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
