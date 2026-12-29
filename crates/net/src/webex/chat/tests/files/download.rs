// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file fetched and saved, or not.

use quatrelle_model::pim::webex::WEBEX_FILE_MAX;

use super::*;
use crate::http::tests::{credentials_seen, serve};
use crate::webex::chat::api::contents::{NotFetched, Place};

const PLAN: (&str, &str) = ("Content-Disposition", "attachment; filename=\"plan.pdf\"");

impl Harness {
    fn wants(&mut self, to: Option<&Path>, unscanned: bool) {
        let to = to.map(|p| p.to_str().unwrap().to_string());
        self.job(Job::File { chat: space_id("s0"), message: message_id("roof"), attachment: file_id("plan"), to, unscanned });
    }

    /// The file asked for, and what came of it.
    fn gets(&mut self, to: Option<&Path>, unscanned: bool) -> FileOutcome {
        self.told();
        self.wants(to, unscanned);
        self.ends()
    }

    fn ends(&mut self) -> FileOutcome {
        for _ in 0..500 {
            if let Some(o) = outcomes(&self.told()).pop() {
                return o;
            }
            // On its thread, or waiting for the antivirus.
            if self.w.files.on_its_way() {
                let news = self.hears();
                self.w.hear(news);
            } else {
                self.during(1);
            }
        }
        panic!("it was never answered");
    }
}

fn outcomes(told: &[Event]) -> Vec<FileOutcome> {
    told.iter().filter_map(|e| if let Event::File { outcome, .. } = e { Some(outcome.clone()) } else { None }).collect()
}

fn failed(why: FileWhy) -> FileOutcome {
    FileOutcome::Failed { why, code: None }
}

fn saved(o: FileOutcome) -> PathBuf {
    if let FileOutcome::Saved { path } = o { path.into() } else { panic!("{o:?}") }
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(path).unwrap().permissions()) & 0o777
}

/// Under its own name, never over a file there, for the user alone.
#[test]
fn a_file_opened_is_saved_in_its_folder() {
    let dir = folder("opened");
    let mut h = sharing(&dir);
    h.fake(|c| c.gets = vec![Got::new(200, &[PLAN], b"%PDF")]);
    for name in ["plan.pdf", "plan (2).pdf"] {
        let at = saved(h.gets(None, false));
        assert_eq!((at.as_path(), std::fs::read(&at).unwrap()), (dir.join(name).as_path(), b"%PDF".to_vec()));
        #[cfg(unix)]
        assert_eq!(mode(&at), 0o600);
    }
    assert_eq!(h.asked_of_files(), vec![format!("GET /v1/contents/{}", file_id("plan")); 2]);
}

/// Hostile: a name that is a path stays in the folder.
#[test]
fn a_name_that_is_a_path_stays_in_the_folder() {
    let dir = folder("path").join("in");
    std::fs::create_dir(&dir).unwrap();
    for (said, name) in [("../../x", "x"), ("..\\\\..\\\\x.exe", "x.exe"), ("/etc/passwd", "passwd")] {
        let mut h = sharing(&dir);
        h.fake(|c| c.gets = vec![Got::new(200, &[("Content-Disposition", &format!("attachment; filename=\"{said}\""))], b"x")]);
        let at = saved(h.gets(None, false));
        assert_eq!(at, dir.join(name));
        #[cfg(unix)]
        assert_eq!(mode(&at), 0o600);
    }
    assert_eq!(within(dir.parent().unwrap()), ["in"]);
}

/// Where the user chose, in the place of what was there; one that fails leaves that as it was.
#[test]
fn a_file_saved_as_replaces_only_once_whole() {
    let dir = folder("saved-as");
    let at = dir.join("mine.pdf");
    std::fs::write(&at, b"before").unwrap();
    let mut h = sharing(&dir);
    h.fake(|c| c.gets = vec![Got::new(200, &[PLAN, ("Content-Length", "10")], b"short"), Got::new(200, &[PLAN], b"after")]);
    assert_eq!(h.gets(Some(&at), false), failed(FileWhy::Offline));
    assert_eq!((std::fs::read(&at).unwrap(), within(&dir)), (b"before".to_vec(), vec!["mine.pdf".to_string()]));
    h.during(60);
    assert_eq!(saved(h.gets(Some(&at), false)), at);
    assert_eq!((std::fs::read(&at).unwrap(), within(&dir)), (b"after".to_vec(), vec!["mine.pdf".to_string()]));
    #[cfg(unix)]
    assert_eq!(mode(&at), 0o600);
    // Not a place at all.
    for to in ["mine.pdf", "/tmp/a\nb", ""] {
        assert_eq!(h.gets(Some(Path::new(to)), false), failed(FileWhy::Refused), "{to:?}");
    }
}

/// A file another program holds for a moment (an antivirus reading it) is replaced once it lets go.
#[cfg(windows)]
#[test]
fn a_file_saved_as_waits_for_the_program_holding_the_one_there() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = folder("held");
    let at = dir.join("mine.pdf");
    std::fs::write(&at, b"before").unwrap();
    let mut h = sharing(&dir);
    h.fake(|c| c.gets = vec![Got::new(200, &[PLAN], b"after")]);
    const SHARE_READ: u32 = 1;
    let held = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&at).unwrap();
    let there = dir.clone();
    let letting_go = std::thread::spawn(move || {
        // From when the new file is beside it: the download is there well before this lets go.
        let begun = std::time::Instant::now();
        while within(&there).len() < 2 && begun.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::thread::sleep(std::time::Duration::from_millis(1500));
        drop(held);
    });
    assert_eq!(saved(h.gets(Some(&at), false)), at);
    letting_go.join().unwrap();
    assert_eq!((std::fs::read(&at).unwrap(), within(&dir)), (b"after".to_vec(), vec!["mine.pdf".to_string()]));
}

/// Hostile: the token goes with no redirect that leaves the files of the API, for another host or for
/// another page of its own.
#[test]
fn a_redirect_elsewhere_carries_no_token() {
    let dir = folder("redirect");
    let ok = || b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec();
    let mut h = sharing(&dir);
    let (elsewhere, seen) = serve(vec![ok()]);
    let there = format!("{}/v1/contents/{}", elsewhere.replace("127.0.0.1", "localhost"), file_id("plan"));
    h.fake(|c| c.gets = vec![Got::new(302, &[("Location", &there)], b"")]);
    assert_eq!(std::fs::read(saved(h.gets(None, false))).unwrap(), b"ok");
    let seen = seen.join().unwrap();
    assert_eq!((seen.len(), credentials_seen(&seen[0])), (1, (false, false)), "{seen:?}");
    // The same host, another port.
    let (elsewhere, seen) = serve(vec![ok()]);
    h.fake(|c| c.gets = vec![Got::new(307, &[("Location", &format!("{elsewhere}/v1/contents/{}", file_id("plan")))], b"")]);
    saved(h.gets(None, false));
    assert_eq!(credentials_seen(&seen.join().unwrap()[0]), (false, false));
    // Another page of the API: without a token, it says no.
    h.fake(|c| c.gets = vec![Got::new(302, &[("Location", "/v1/people/me")], b"")]);
    assert_eq!(h.gets(None, false), FileOutcome::Failed { why: FileWhy::Refused, code: Some("HTTP 401".into()) });
    // Another file of it: with it. And a loop ends.
    let other = format!("/v1/contents/{}", file_id("other"));
    h.fake(|c| c.gets = vec![Got::new(302, &[("Location", &other)], b""), Got::new(200, &[PLAN], b"other")]);
    assert_eq!(std::fs::read(saved(h.gets(None, false))).unwrap(), b"other");
    h.fake(|c| c.gets = vec![Got::new(302, &[("Location", &other)], b"")]);
    assert_eq!(h.gets(None, false), failed(FileWhy::Refused));
}

/// Hostile: an address that isn't a file's of the API is refused, and nothing is asked.
#[test]
fn an_address_elsewhere_is_never_fetched() {
    let (elsewhere, seen) = serve(vec![]);
    for address in [format!("{elsewhere}/v1/contents/{}", file_id("plan")), "{api}/contents/../people/me".into(), "{api}/people/me".into()] {
        let mut h = harness(account(1));
        h.shares("roof", &[&address]);
        h.read_first();
        h.w.d.files_dir = Some(folder("elsewhere"));
        let r = h.w.copy.message(h.w.sync.spaces.get(&space_id("s0")).unwrap(), &message_id("roof")).unwrap();
        let Some(Attachment::Shared { id: attachment, .. }) = r.attachments.first().cloned() else { panic!() };
        let before = h.calls().len();
        h.job(Job::File { chat: space_id("s0"), message: message_id("roof"), attachment, to: None, unscanned: false });
        assert_eq!(outcomes(&h.told()), [failed(FileWhy::Refused)], "{address}");
        assert_eq!(h.calls().len(), before);
    }
    drop(seen);
}

/// Hostile: a body without end, whatever was said of its length, stops at the cap; nothing stays.
#[test]
fn a_file_without_end_leaves_nothing() {
    let dir = folder("endless");
    let mut h = sharing(&dir);
    h.fake(|c| {
        c.file = (200, vec![(PLAN.0.into(), PLAN.1.into()), ("Content-Length".into(), "10".into())]);
        c.gets = vec![Got { zeros: Some(u64::MAX), ..Got::new(200, &[PLAN], b"%PDF") }];
    });
    h.open("s0", true);
    h.settle();
    assert_eq!(h.gets(None, false), failed(FileWhy::TooBig));
    let big = dir.join("plan.pdf").to_str().unwrap().to_string();
    // A byte too many, and as many as there may be.
    for (zeros, outcome) in [(WEBEX_FILE_MAX - 3, failed(FileWhy::TooBig)), (WEBEX_FILE_MAX - 4, FileOutcome::Saved { path: big.clone() })] {
        h.fake(|c| c.gets = vec![Got { zeros: Some(zeros), ..Got::new(200, &[PLAN], b"%PDF") }]);
        assert_eq!(h.gets(None, false), outcome);
    }
    assert_eq!(std::fs::metadata(&big).unwrap().len(), WEBEX_FILE_MAX);
    std::fs::remove_file(&big).unwrap();
    let past = (WEBEX_FILE_MAX + 1).to_string();
    h.fake(|c| c.gets = vec![Got::new(200, &[PLAN, ("Content-Length", &past)], b"%PDF")]);
    assert_eq!(h.gets(None, false), failed(FileWhy::TooBig));
    assert_eq!(within(&dir), [""; 0]);
    // One it says so of, by its name's answer, isn't even asked for.
    let mut h = sharing(&dir);
    h.fake(|c| c.file = (200, vec![(PLAN.0.into(), PLAN.1.into()), ("Content-Length".into(), past.clone())]));
    h.open("s0", true);
    h.settle();
    assert_eq!(h.gets(None, false), failed(FileWhy::TooBig));
    assert_eq!(h.asked_of_files().iter().filter(|c| c.starts_with("GET")).count(), 0);
}

/// The antivirus is at it: asked again as Webex says, and saved.
#[test]
fn a_file_being_checked_is_waited_for() {
    let mut h = sharing(&folder("checked"));
    let checking = || Got::new(423, &[("Retry-After", "15")], b"");
    h.fake(|c| c.gets = vec![checking(), checking(), Got::new(200, &[PLAN], b"%PDF")]);
    let from = h.clock.now();
    saved(h.gets(None, false));
    let took = (h.clock.now() - from).as_secs();
    assert!((30..=32).contains(&took), "{took}");
    // A minute at most.
    h.fake(|c| c.gets = vec![checking()]);
    let from = h.clock.now();
    assert_eq!(h.gets(None, false), failed(FileWhy::Scanning));
    let took = (h.clock.now() - from).as_secs();
    assert!((45..=62).contains(&took), "{took}");
    // Hostile, or just long: said at once.
    for wait in ["3600", "99999999999999999999999", "-1", "soon"] {
        h.fake(|c| c.gets = vec![Got::new(423, &[("Retry-After", wait)], b"")]);
        let from = h.clock.now();
        assert_eq!(h.gets(None, false), failed(FileWhy::Scanning), "{wait}");
        assert!((h.clock.now() - from).as_secs() <= 62, "{wait}");
    }
}

/// What the antivirus refused, and what it couldn't look into, which only the user's word fetches.
#[test]
fn a_file_the_antivirus_refused_isnt_fetched() {
    let dir = folder("refused");
    let mut h = sharing(&dir);
    h.fake(|c| c.gets = vec![Got::new(410, &[], b"bad")]);
    assert_eq!(h.gets(None, false), failed(FileWhy::Infected));
    h.fake(|c| c.gets = vec![Got::new(428, &[], b"?")]);
    assert_eq!(h.gets(None, false), failed(FileWhy::Unscanned));
    assert_eq!(within(&dir), [""; 0]);
    assert!(h.asked_of_files().iter().all(|c| !c.contains("allow")), "never by itself");
    h.fake(|c| c.gets = vec![Got::new(200, &[PLAN], b"%PDF")]);
    saved(h.gets(None, true));
    assert_eq!(h.asked_of_files().pop(), Some(format!("GET /v1/contents/{}?allow=unscannable", file_id("plan"))));
    h.gets(None, false);
    assert!(!h.asked_of_files().pop().unwrap().contains("allow"), "nor the next time");
}

/// A file's own trouble is its own; what Webex says of the pace holds everything.
#[test]
fn what_a_refusal_says_is_told() {
    let mut h = sharing(&folder("told"));
    let refused = |code: &str| FileOutcome::Failed { why: FileWhy::Refused, code: Some(code.into()) };
    for (status, outcome) in [(404, failed(FileWhy::Gone)), (403, refused("HTTP 403")), (500, refused("HTTP 500"))] {
        h.fake(|c| c.gets = vec![Got::new(status, &[], b"words of Webex's")]);
        h.told();
        h.wants(None, false);
        let news = h.hears();
        h.w.hear(news);
        let told = h.told();
        assert_eq!((outcomes(&told), super::status(&told), h.w.blocked()), (vec![outcome], vec![], None), "{status}");
    }
    h.fake(|c| c.gets = vec![Got::new(429, &[("Retry-After", "120")], b"")]);
    assert_eq!(h.gets(None, false), failed(FileWhy::Busy));
    assert_eq!(h.w.blocked(), Some(Duration::from_secs(120)));
    let before = h.calls().len();
    assert_eq!((h.gets(None, false), h.calls().len()), (failed(FileWhy::Busy), before), "nothing is asked before");
}

/// A file cut off on its way, or that the place Webex sends to doesn't give: that file alone wasn't
/// fetched, and everything else goes on being read.
#[test]
fn a_file_cut_off_leaves_the_connection_as_it_is() {
    let dir = folder("cut");
    let mut h = sharing(&dir);
    let cut = Got::new(200, &[PLAN, ("Content-Length", "10")], b"short");
    // Nobody answers there.
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let away = Got::new(302, &[("Location", &format!("http://{nobody}/plan.pdf"))], b"");
    for got in [cut, away] {
        h.fake(|c| c.gets = vec![got]);
        h.told();
        h.wants(None, false);
        let news = h.hears();
        h.w.hear(news);
        let told = h.told();
        assert_eq!((outcomes(&told), super::status(&told), h.w.blocked()), (vec![failed(FileWhy::Offline)], vec![], None));
        assert_eq!(within(&dir), [""; 0]);
    }
}

/// One at a time, the others wait; the same one asked twice is fetched once; past eight, it is said.
#[test]
fn files_are_fetched_one_at_a_time() {
    let dir = folder("one");
    let mut h = sharing(&dir);
    h.fake(|c| c.gets = vec![Got::new(200, &[PLAN], b"%PDF")]);
    h.told();
    h.wants(None, false);
    h.wants(None, false);
    for n in 0..9 {
        h.wants(Some(&dir.join(format!("{n}.pdf"))), false);
    }
    assert_eq!(outcomes(&h.told()), [failed(FileWhy::Busy)], "the ninth that waits");
    let mut said = Vec::new();
    while said.len() < 9 {
        let news = h.hears();
        h.w.hear(news);
        let now = outcomes(&h.told());
        assert_eq!(now.len(), 1);
        said.extend(now);
    }
    assert_eq!((h.asked_of_files().len(), within(&dir).len()), (9, 9));
    assert!(!h.w.files.on_its_way());
}

/// Whoever waits for an answer has one: a file the copy hasn't, working offline, signed out since.
#[test]
fn a_file_that_cant_be_asked_for_is_answered() {
    let mut h = sharing(&folder("cant"));
    for (chat, message, attachment) in [("s0", "roof", "other"), ("s0", "s0-1", "plan"), ("s0", "none", "plan"), ("s9", "roof", "plan")] {
        h.job(Job::File { chat: space_id(chat), message: message_id(message), attachment: file_id(attachment), to: None, unscanned: false });
        assert_eq!(outcomes(&h.told()), [failed(FileWhy::Gone)]);
    }
    let before = h.calls().len();
    let access = h.w.api.access.clone();
    locked(&access).signed_in("s1").unwrap();
    assert_eq!(h.gets(None, false), failed(FileWhy::Offline), "the token is someone else's now");
    h.w.hear(Msg::Offline(true));
    assert_eq!((h.gets(None, false), h.calls().len()), (failed(FileWhy::Offline), before));
}

/// The wait Webex asked for holds a thread that was about to ask, whoever heard it.
#[test]
fn a_paused_line_asks_nothing() {
    let dir = folder("paused");
    let mut h = sharing(&dir);
    let mut line = h.w.api.line(h.clock.clone(), Default::default());
    locked(&h.w.api.access).pause(90, h.clock.unix());
    let address = format!("{}/contents/{}", h.server.base, file_id("plan"));
    let busy = NotFetched::Api(ApiError::Busy { retry_after: Some(90) });
    assert_eq!(line.fetch(&address, false, &Place::In(dir, String::new())), Err(busy));
    assert_eq!(h.asked_of_files(), [""; 0]);
    assert_eq!(h.gets(None, false), failed(FileWhy::Busy));
}
