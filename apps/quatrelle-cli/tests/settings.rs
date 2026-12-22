// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `quatrelle-cli` keeps the app's settings (`ui.json` in the data folder): read as it starts,
//! so a command sees the preferences the app has; written back as it ends when a command, or
//! what a server said, changed them, the preferences alone, every other setting as it was. A
//! file that can't be read is never written over. And `run --online` waits for an Exchange
//! mailbox's work time, which is then kept. With no settings kept yet, the calendars that come
//! with calendar groups start unticked, as in the app, and aren't searched.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

/// The CLI on `data`, its input a pipe left open (as in a script), killed after `within`.
fn cli(data: &Path, args: &[&str], password: Option<&str>, within: Duration) -> Ran {
    let mut c = Command::new(env!("CARGO_BIN_EXE_quatrelle-cli"));
    c.arg("--data").arg(data).args(args).env_remove("QUATRELLE_DATA").env_remove("MAILCRAFT_DATA").env_remove("QUATRELLE_PASSWORD");
    if let Some(p) = password {
        c.env("QUATRELLE_PASSWORD", p);
    }
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let input = child.stdin.take();
    let end = Instant::now() + within;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > end {
            let _ = child.kill();
            let out = child.wait_with_output().unwrap();
            panic!("still running after {within:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    Ran { ok: out.status.success(), stdout: String::from_utf8_lossy(&out.stdout).into(), stderr: String::from_utf8_lossy(&out.stderr).into() }
}

/// An empty data folder of the test's own.
fn folder(name: &str) -> PathBuf {
    let data = std::env::temp_dir().join(format!("quatrelle-cli-settings-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    data
}

fn settings(data: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(data.join("ui.json")).unwrap()).unwrap()
}

const SHORT: Duration = Duration::from_secs(30);

/// The app's settings are what a command sees (the working day starts at 07:00 there); a run
/// that changes nothing leaves the file as it was, byte for byte; one that changes a preference
/// writes it, and keeps every other one, those of a later version, and the window's settings.
#[test]
fn the_apps_settings_are_used_and_only_the_preferences_changed_are_written() {
    let data = folder("kept");
    let saved = json!({
        "prefs": {
            "calendarLook": {"workStart": 420, "workEnd": 930, "workDays": 31, "workSet": true},
            "aSettingOfALaterVersion": {"on": true},
        },
        "dark": true,
        "windows": {"main": [10, 20, 800, 600]},
        "aKeyOfALaterVersion": "kept",
    });
    let bytes = serde_json::to_vec(&saved).unwrap();
    std::fs::write(data.join("ui.json"), &bytes).unwrap();
    let r = cli(&data, &["run", "calendar.workHours"], None, SHORT);
    assert!(r.ok, "{}", r.stderr);
    let hours: Value = serde_json::from_str(&r.stdout).unwrap();
    assert_eq!((hours["start"].as_str(), hours["end"].as_str()), (Some("07:00"), Some("15:30")), "{}", r.stdout);
    assert_eq!(std::fs::read(data.join("ui.json")).unwrap(), bytes, "a run that changes nothing writes nothing");
    let r = cli(&data, &["run", "calendar.timeScale", r#"{"minutes":15}"#], None, SHORT);
    assert!(r.ok, "{}", r.stderr);
    let now = settings(&data);
    assert_eq!(now["prefs"]["calendarLook"]["timeScale"], json!(15), "{now}");
    assert_eq!(now["prefs"]["calendarLook"]["workStart"], json!(420), "{now}");
    assert_eq!(now["prefs"]["aSettingOfALaterVersion"], json!({"on": true}), "{now}");
    for key in ["dark", "windows", "aKeyOfALaterVersion"] {
        assert_eq!(now[key], saved[key], "{key}: {now}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(data.join("ui.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    }
    // And the next run reads it.
    let r = cli(&data, &["run", "calendar.timeScale"], None, SHORT);
    assert!(r.ok && r.stdout.contains("15"), "{} / {}", r.stdout, r.stderr);
    let _ = std::fs::remove_dir_all(&data);
}

/// A settings file that can't be read (cut short, its preferences not an object) is said, the
/// command runs on the defaults, and the file is left as it is: never written over.
#[test]
fn settings_that_cant_be_read_are_never_written_over() {
    for (name, damaged) in [("cut", br#"{"prefs": {"calendarLook": {"workSt"#.to_vec()), ("not-an-object", br#"{"prefs": [1, 2]}"#.to_vec())] {
        let data = folder(name);
        std::fs::write(data.join("ui.json"), &damaged).unwrap();
        let r = cli(&data, &["run", "calendar.timeScale", r#"{"minutes":15}"#], None, SHORT);
        assert!(r.ok, "{name}: {}", r.stderr);
        assert!(r.stderr.contains("ui.json"), "{name}: said: {}", r.stderr);
        assert_eq!(std::fs::read(data.join("ui.json")).unwrap(), damaged, "{name}: written over");
        let _ = std::fs::remove_dir_all(&data);
    }
}

/// A work hours document as Outlook keeps it: 10:00 to 12:00 in Paris, Monday to Friday.
const TEN_TO_NOON: &str = "<?xml version=\"1.0\"?><Root xmlns=\"WorkingHours.xsd\"><WorkHoursVersion1><TimeZone><Bias>-60</Bias>\
<Standard><Bias>0</Bias><ChangeDate><Time>03:00:00</Time><Date>0000/10/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate></Standard>\
<DaylightSavings><Bias>-60</Bias><ChangeDate><Time>02:00:00</Time><Date>0000/03/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate></DaylightSavings>\
<Name>Romance Standard Time</Name></TimeZone><TimeSlot><Start>10:00:00</Start><End>12:00:00</End></TimeSlot>\
<WorkDays>Monday Tuesday Wednesday Thursday Friday</WorkDays></WorkHoursVersion1></Root>";

/// `run --online` on an Exchange account waits for its mailbox's work time too: the command
/// then sees the hours Outlook keeps there (two hours a day, wherever this computer is), and
/// the agreement with the mailbox is kept in the settings, so the next run doesn't take it for
/// a change made here. (Before, the run went on as the calendars were read, its answer came
/// after the command, and was lost.)
#[test]
fn run_online_waits_for_the_mailboxs_work_time_and_keeps_it() {
    let ews = quatrelle_net::ews_sample();
    ews.set_work_hours(TEN_TO_NOON);
    let data = folder("work-time");
    let add = format!(r#"{{"email":"{}","ews":"{}","username":"{}","deferSignIn":true}}"#, ews.email, ews.url, ews.username.replace('\\', "\\\\"));
    let r = cli(&data, &["run", "account.add", &add], None, SHORT);
    assert!(r.ok, "{}", r.stderr);
    let r = cli(&data, &["run", "--online", "a1", "calendar.workHours"], Some(ews.password), Duration::from_secs(150));
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    let hours: Value = serde_json::from_str(&r.stdout).unwrap();
    let minutes = |t: &Value| {
        let (h, m) = t.as_str().and_then(|t| t.split_once(':')).unwrap();
        h.parse::<i64>().unwrap() * 60 + m.parse::<i64>().unwrap()
    };
    assert_eq!(minutes(&hours["end"]) - minutes(&hours["start"]), 120, "{} / {}", r.stdout, r.stderr);
    let kept = settings(&data);
    assert!(kept["prefs"]["calendarLook"]["mailboxWork"].get("a1").is_some(), "{kept}");
    let _ = std::fs::remove_dir_all(&data);
}

/// What the last command of a run printed (each prints its answer in turn).
fn last_answer(out: &str) -> Value {
    serde_json::Deserializer::from_str(out).into_iter::<Value>().filter_map(Result::ok).last().unwrap_or(Value::Null)
}

/// The summaries and calendars of a calendar search's answer.
fn hits(answer: &Value) -> Vec<(String, String)> {
    let field = |h: &Value, k: &str| h[k].as_str().unwrap_or_default().to_string();
    answer.as_array().map(|a| a.iter().map(|h| (field(h, "summary"), field(h, "calendar"))).collect()).unwrap_or_default()
}

/// The sample mailbox, no settings kept yet: the rooms' and a colleague's calendars come with
/// calendar groups, unticked, as the app has them once it has read its settings. A calendar
/// search lists the user's Storyboard review once, never the room's booking beside it, even
/// after the calendar was read (what was set aside away from it brought back); and a
/// colleague's calendar ticked is searched, what was set aside of it too.
#[test]
fn a_calendar_search_covers_the_calendars_ticked_and_lists_a_meeting_once() {
    let data = folder("sample-search");
    let r = cli(&data, &["sample"], None, SHORT);
    assert!(r.ok, "{}", r.stderr);
    let r = cli(&data, &["run", "calendar.events", "{}", "calendar.search", r#"{"query":"Storyboard"}"#], None, SHORT);
    assert!(r.ok, "{}", r.stderr);
    assert_eq!(hits(&last_answer(&r.stdout)), [("Storyboard review".to_string(), "local".to_string())], "{}", r.stdout);
    let zoe = "shared:zoe@studio.example";
    let r = cli(&data, &["run", "calendar.search", r#"{"query":"Producers"}"#], None, SHORT);
    assert_eq!(hits(&last_answer(&r.stdout)), Vec::<(String, String)>::new(), "Zoe's calendar unticked: {}", r.stdout);
    let show = json!({"account": "sample", "calendar": zoe, "shown": true}).to_string();
    let r = cli(&data, &["run", "calendar.show", &show], None, SHORT);
    assert!(r.ok, "{}", r.stderr);
    let r = cli(&data, &["run", "calendar.search", r#"{"query":"Producers"}"#], None, SHORT);
    assert_eq!(hits(&last_answer(&r.stdout)), [("Producers' call".to_string(), zoe.to_string())], "{}", r.stdout);
    let _ = std::fs::remove_dir_all(&data);
}
