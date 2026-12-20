// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The single-instance tests.

use super::socket::socket_name;
use super::*;

fn sealed(key: &str) -> Sealed {
    Sealed::new(key.as_bytes())
}

/// Where a test's socket goes, in a folder of its own, its name kept short: a socket's whole
/// path must fit its address (103 bytes on macOS, whose temporary folder alone takes about 50).
fn socket_at(test: &str) -> PathBuf {
    std::env::temp_dir().join(format!("mci-{:x}-{test}", std::process::id())).join(socket_name(Path::new("C:/data"), ""))
}

/// That socket's folder, emptied.
fn socket(test: &str) -> PathBuf {
    let path = socket_at(test);
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    path
}

/// Every socket fits a Unix socket's address (`sun_path`: 104 bytes on macOS, 108 elsewhere,
/// the NUL included). One that doesn't can't be listened at, and every launch opened a window
/// of its own: the tests' did on the macOS CI runner, with a five-digit process id.
#[test]
fn socket_paths_fit_a_socket_address() {
    let app = socket_path(Path::new("/home/zoe/.local/share/quatrelle")).unwrap_or_default();
    for p in [
        app,
        socket_at("together"),
        socket_at("stale"),
        socket_at("silent"),
        socket_at("show"),
        socket_at("keyed"),
        socket_at("handed"),
        socket_at("lost"),
        socket_at("early"),
        socket_at("silent2"),
    ] {
        let len = p.as_os_str().len();
        assert!(len < 104, "{len} bytes: {}", p.display());
    }
}

/// One data folder, one name; another folder (`--data`, `--sample`, a portable copy) or
/// another screen, another name; never a path.
#[test]
fn each_data_folder_and_screen_has_its_own_socket() {
    let a = socket_name(Path::new("/home/zoe/.local/share/quatrelle"), "wayland-0");
    assert_eq!(a, socket_name(Path::new("/home/zoe/.local/share/quatrelle/"), "wayland-0"));
    assert_ne!(a, socket_name(Path::new("/home/zoe/.local/share/quatrelle/sample"), "wayland-0"));
    assert_ne!(a, socket_name(Path::new("/media/usb/QuatrelleData"), "wayland-0"));
    assert_ne!(a, socket_name(Path::new("/home/zoe/.local/share/quatrelle"), "wayland-1"));
    assert_ne!(socket_name(Path::new("/d"), "RDP-Tcp#3"), socket_name(Path::new("/d"), "Console"));
    for odd in ["../../x/y", "RDP-Tcp#3", &"z".repeat(200), ""] {
        let n = socket_name(Path::new("/d"), odd);
        assert!(n.ends_with(".sock") && n.matches('.').count() == 1 && !n.contains(['/', '\\', '#']), "{n}");
        assert!(n.len() <= 16 + 1 + 24 + 5, "{n}");
    }
    #[cfg(windows)]
    assert_eq!(
        socket_name(Path::new(r"C:\Users\Zoe\AppData\Roaming\Quatrelle"), ""),
        socket_name(Path::new(r"c:\users\zoe\appdata\roaming\quatrelle"), "")
    );
}

/// The first launch listens; a second asks it to show its window and exits, and the first
/// sees the ask once; closing removes the socket, and the next launch is the first again.
#[test]
fn a_second_launch_shows_the_first() {
    let path = socket("show");
    let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("the first launch listens") };
    assert!(first.take().is_none());
    assert!(matches!(claim_at(&path, &[]), Claim::Shown));
    assert!(matches!(claim_at(&path, &[]), Claim::Shown));
    assert_eq!(first.take(), Some(Vec::new()), "asked");
    assert!(first.take().is_none(), "once");
    // Woken when the window exists.
    let ctx = egui::Context::default();
    first.connect(&ctx);
    assert!(matches!(claim_at(&path, &[]), Claim::Shown));
    assert!(first.take().is_some());
    first.close();
    assert!(std::fs::symlink_metadata(&path).is_err(), "the socket goes");
    assert!(matches!(claim_at(&path, &[]), Claim::Primary(_)), "no one listens: this one is first");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Found in audit (#242): a launch whose connect failed just before another bound the
/// socket (without the election lock, which is best effort) wrote its key over the other's,
/// then found the socket taken. The running Quatrelle's later launches sent that key and
/// were refused, each opening a window of its own. A key takes its name only once its
/// launch listens.
#[test]
fn a_launch_that_loses_the_socket_leaves_the_key() {
    let path = socket("lost");
    let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("the first launch listens") };
    let key = read_key(&path).unwrap();
    // The other launch's step after its connect failed, while the first listens.
    assert!(matches!(listen(&path), Ok(None)), "the socket is the first's");
    assert_eq!(read_key(&path).unwrap(), key, "the first's key stays");
    assert!(matches!(claim_at(&path, &[]), Claim::Shown), "later launches still reach it");
    assert_eq!(first.take(), Some(Vec::new()));
    // Nothing of the other launch's is left beside the socket: the socket, its lock, its key.
    let dir = path.parent().unwrap();
    let mut left: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    let name = |ext: &str| path.with_extension(ext).file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(left, [name("key"), name("lock"), name("sock")]);
    first.close();
    let _ = std::fs::remove_dir_all(dir);
}

/// A launch that reaches the running Quatrelle before its key is in place (it listens first;
/// the election lock, when it can't be had, doesn't keep the launch out) asks again once it
/// is: with no key beside the socket, or the key of the run before, it was refused and opened
/// a window of its own.
#[test]
fn a_launch_before_the_key_is_in_place_asks_again() {
    let path = socket("early");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let open = vec!["mailto:ana@x.example".to_string()];
    for before in [None, Some("the-key-of-the-run-before")] {
        // Listening, its key not yet under its name.
        let listener = UnixListener::bind(&path).unwrap();
        let Claim::Primary(first) = serve(listener, &path, sealed("this-runs-key")) else { panic!("it answers") };
        let _ = std::fs::remove_file(path.with_extension("key"));
        if let Some(old) = before {
            write_key(&path.with_extension("key"), old).unwrap();
        }
        let mut asked = 0;
        let stream = UnixStream::connect(&path).unwrap();
        let handed = hand_over(stream, &path, &open, || {
            asked += 1;
            // The key takes its name after the launch's second ask.
            if asked == 2 {
                write_key(&path.with_extension("key"), "this-runs-key").unwrap();
            }
        });
        assert!(handed.is_ok(), "{before:?}: {handed:?}");
        assert_eq!((asked, first.take()), (2, Some(open.clone())), "{before:?}");
        // A key that never comes: given up on after a few asks, for a window of its own.
        let _ = std::fs::remove_file(path.with_extension("key"));
        let mut asked = 0;
        let stream = UnixStream::connect(&path).unwrap();
        assert!(hand_over(stream, &path, &open, || asked += 1).is_err());
        assert_eq!((asked, first.take()), (KEY_TRIES - 1, None));
        first.close();
    }
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// A connection that says nothing (a launch that stopped, or not Quatrelle) holds up no other:
/// the launch after it is answered at once. Before, the running Quatrelle answered one
/// connection after the other, each waited for up to [`TIMEOUT`]; the launch behind a silent
/// one waited as long, gave up and opened a window of its own (seen on Windows, where a
/// launch's connection dropped before it was taken wasn't always seen closed).
#[test]
fn a_launch_that_says_nothing_holds_up_no_other() {
    let path = socket("silent2");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    let Claim::Primary(first) = serve(listener, &path, sealed("this-runs-key")) else { panic!("it answers") };
    write_key(&path.with_extension("key"), "this-runs-key").unwrap();
    let silent = UnixStream::connect(&path).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let open = vec!["mailto:ana@x.example".to_string()];
    let started = std::time::Instant::now();
    let handed = hand_over(UnixStream::connect(&path).unwrap(), &path, &open, || {});
    assert!(handed.is_ok(), "{handed:?}");
    assert!(started.elapsed() < TIMEOUT / 2, "answered after {:?}", started.elapsed());
    assert_eq!(first.take(), Some(open));
    drop(silent);
    first.close();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Several launches at once (a double click and then some): one window.
#[test]
fn launches_started_together_open_one_window() {
    let path = socket("together");
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let launches: Vec<_> = (0..8)
        .map(|_| {
            let (path, barrier) = (path.clone(), Arc::clone(&barrier));
            std::thread::spawn(move || {
                barrier.wait();
                claim_at(&path, &[])
            })
        })
        .collect();
    let claims: Vec<Claim> = launches.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(claims.iter().filter(|c| matches!(c, Claim::Primary(_))).count(), 1, "one window");
    assert_eq!(claims.iter().filter(|c| matches!(c, Claim::Shown)).count(), 7, "the rest show it");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// A socket left by a Quatrelle that didn't exit cleanly is replaced; something that isn't
/// Quatrelle at the other end, or junk sent to it, opens a window of its own.
#[test]
fn a_stale_socket_is_replaced_and_junk_is_refused() {
    let path = socket("stale");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    drop(UnixListener::bind(&path).unwrap());
    assert!(std::fs::symlink_metadata(&path).is_ok(), "left behind");
    let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("replaced") };
    {
        use std::io::{Read, Write};
        let mut s = UnixStream::connect(&path).unwrap();
        // Bounded, as a launch's own read is: a close Windows loses can't hang the test.
        s.set_read_timeout(Some(TIMEOUT * 2)).unwrap();
        s.write_all(b"open C:/x\n").unwrap();
        let mut reply = Vec::new();
        let _ = s.read_to_end(&mut reply);
        assert!(reply.is_empty(), "no ok for junk");
    }
    assert!(first.take().is_none());
    first.close();

    // A listener that never answers: a window of its own after the wait.
    let silent = socket("silent");
    std::fs::create_dir_all(silent.parent().unwrap()).unwrap();
    let _listener = UnixListener::bind(&silent).unwrap();
    assert!(matches!(claim_at(&silent, &[]), Claim::Alone));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    let _ = std::fs::remove_dir_all(silent.parent().unwrap());
}

/// `p` (`/u/a.pdf`) as an absolute path on this system: on Windows, on drive C.
fn abs(p: &str) -> String {
    if cfg!(windows) { format!("C:{p}") } else { p.to_string() }
}

/// What a launch hands over reaches the running window, in order, once; the request carries
/// the run's key, which is in a file beside the socket and new each run.
#[test]
fn a_launch_hands_over_its_links_and_files() {
    let path = socket("handed");
    let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("the first launch listens") };
    let key = read_key(&path).unwrap();
    assert_eq!(key, first.key_text());
    assert!(key.len() >= 40, "the key is too short");
    let open = vec!["mailto:ana@x.example?subject=Hi".to_string(), abs("/Users/zoe/Downloads/Invite.ics")];
    assert!(matches!(claim_at(&path, &open), Claim::Shown));
    assert!(matches!(claim_at(&path, &[abs("/home/zoe/x.eml")]), Claim::Shown));
    let mut all = open.clone();
    all.push(abs("/home/zoe/x.eml"));
    assert_eq!(first.take(), Some(all));
    assert!(first.take().is_none());
    first.close();
    assert!(std::fs::symlink_metadata(path.with_extension("key")).is_err(), "the key goes with the socket");
    let Claim::Primary(second) = claim_at(&path, &[]) else { panic!("first again") };
    assert_ne!(second.key_text(), key, "a new key each run");
    second.close();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Another program on the computer can't open anything through the socket: a request without
/// the key, with another key, or in the old form gets no `ok` and hands nothing over.
#[test]
fn requests_without_the_key_are_refused() {
    use std::io::{Read, Write};
    let path = socket("keyed");
    let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("the first launch listens") };
    let guesses = [
        "show\n".to_string(),
        "{\"open\":[\"mailto:a@x.example\"]}\n".into(),
        request("", &["mailto:a@x.example".into()]).to_string(),
        request("not-the-key", &["mailto:a@x.example".into()]).to_string(),
        request(&format!("{}x", *first.key_text()), &["mailto:a@x.example".into()]).to_string(),
        request(first.key_text().get(1..).unwrap(), &["mailto:a@x.example".into()]).to_string(),
        format!("{{\"key\":\"{}\",\"open\":\"mailto:a@x.example\"}}\n", *first.key_text()),
        format!("{{\"key\":\"{}\",\"open\":[1]}}\n", *first.key_text()),
    ];
    for g in &guesses {
        let mut s = UnixStream::connect(&path).unwrap();
        s.set_read_timeout(Some(TIMEOUT * 2)).unwrap();
        s.write_all(g.as_bytes()).unwrap();
        let mut reply = Vec::new();
        let _ = s.read_to_end(&mut reply);
        assert!(reply.is_empty(), "no ok for {g:?}");
    }
    assert!(first.take().is_none(), "nothing handed over");
    // The right key: accepted.
    let mut s = UnixStream::connect(&path).unwrap();
    s.set_read_timeout(Some(TIMEOUT * 2)).unwrap();
    s.write_all(request(&first.key_text(), &["mailto:a@x.example".into()]).as_bytes()).unwrap();
    let mut reply = String::new();
    let _ = s.read_to_string(&mut reply);
    assert_eq!(reply, OK);
    assert_eq!(first.take(), Some(vec!["mailto:a@x.example".to_string()]));
    first.close();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// The request's parser: the key exactly, a list of strings, empties and extras left out.
#[test]
fn requests_are_read_strictly() {
    let open: Vec<String> = (0..100).map(|i| abs(&format!("/m/{i}.eml"))).collect();
    let line = request("k3y", &open);
    assert!(line.ends_with('\n') && !line.trim_end().contains('\n'), "one line");
    assert_eq!(parse_request(&line, &sealed("k3y")).map(|v| v.len()), Some(MAX_OPEN));
    assert_eq!(parse_request(&line, &sealed("k3Y")), None);
    assert_eq!(parse_request(&line, &sealed("")), None, "no key, no requests");
    assert_eq!(parse_request(&request("", &[]), &sealed("")), None);
    assert_eq!(
        parse_request("{\"key\":\"k\",\"open\":[\"\",\" \",\"mailto:a@x.example\"]}", &sealed("k")),
        Some(vec!["mailto:a@x.example".to_string()])
    );
    // A path that isn't absolute (a launch makes them so) would be opened from this
    // Quatrelle's folder: left out.
    let relative = request("k", &["x.eml".to_string(), abs("/m/y.eml")]);
    assert_eq!(parse_request(&relative, &sealed("k")), Some(vec![abs("/m/y.eml")]));
    for junk in ["", "{}", "[]", "null", "{\"key\":\"k\"}", "{\"key\":5,\"open\":[]}", "\u{0}\u{ff}"] {
        assert_eq!(parse_request(junk, &sealed("k")), None, "{junk:?}");
    }
    assert!(keys_match(b"abc", b"abc") && !keys_match(b"abc", b"abd") && !keys_match(b"abc", b"ab"));
}
