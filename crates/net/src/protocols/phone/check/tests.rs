// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the whole check against a CUCM of the tests' own: what it says of each answer, that it
//! says nothing private, and that nobody stays registered.

use std::path::PathBuf;
use std::sync::OnceLock;

use super::super::tls::Problem;
use super::*;
use crate::phone::certificate;
use crate::phones::cucm::{self, Cucm, HOST, HangsUp, LINE, Manners, PASSWORD, USER};

const NAME: &str = "quatrelle-phone.studio.example";

/// Quatrelle's certificate of these tests, made once.
fn ours() -> &'static (PathBuf, Kept, Vec<u8>) {
    static OURS: OnceLock<(PathBuf, Kept, Vec<u8>)> = OnceLock::new();
    OURS.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("quatrelle-phone-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let made = certificate::make(NAME, &dir, crate::worker::now()).unwrap();
        let pem = std::fs::read(&made.certificate).unwrap();
        let Trust::Given(der) = Trust::given(&pem).unwrap() else { panic!() };
        let kept = certificate::read(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        (dir, kept, der[0].to_vec())
    })
}

/// Manners that know the telephone's certificate.
fn known() -> Manners {
    Manners { knows: Some(ours().2.clone()), ..Manners::default() }
}

struct Run {
    answer: Result<Answer, String>,
    lines: Vec<String>,
    asked_password: bool,
}

impl Run {
    #[track_caller]
    fn says(&self, part: &str) {
        assert!(self.lines.iter().any(|l| l.contains(part)), "{part:?} isn't in {:#?}", self.lines);
    }
}

struct How<'a> {
    host: &'a str,
    trust: Option<Trust>,
    line: bool,
    password: &'a str,
    names: bool,
    device: bool,
    stop: Arc<AtomicBool>,
}

fn how() -> How<'static> {
    How { host: HOST, trust: None, line: true, password: PASSWORD, names: false, device: false, stop: Arc::default() }
}

fn run_with(server: &Cucm, how: How<'_>) -> Run {
    crate::stream::test_loopback(&[HOST, "other.example", "mail.corp.test"]);
    let trust = how.trust.unwrap_or_else(|| Trust::given(&server.certificate).unwrap());
    let line = how.line.then(|| Line {
        certificate: ours().1.clone(),
        number: LINE.into(),
        user: USER.into(),
        device: how.device.then(|| "02AABBCCDDEE".into()),
    });
    let asked = Asked { server: Server { host: how.host.into(), port: server.port }, trust, line, names: how.names };
    let (mut lines, mut asked_password) = (Vec::new(), false);
    let mut password = || {
        asked_password = true;
        Ok(Secret::from(how.password))
    };
    let mut person = Person { password: &mut password, stop: how.stop, registering: Arc::default() };
    let answer = run(&asked, &mut person, &mut |l| lines.push(l.to_string()));
    let registering = person.registering.load(Ordering::SeqCst);
    assert!(!registering);
    let mut private = vec![PASSWORD, "nonce-", "Authorization", "response="];
    if !how.names {
        private.extend([HOST, "cucm", LINE, USER, "02AABBCCDDEE", NAME, "127.0.0.1", "Zoe", "2002"]);
    }
    for l in &lines {
        assert!(l.is_ascii() && !l.bytes().any(|b| b.is_ascii_control()), "{l:?}");
        // The documentation is Quatrelle's own words; the port, drawn at random, can hold a line's number.
        let l = l.replace(&format!("port {}", server.port), "port");
        for p in &private {
            assert!(!l.contains(p), "{p:?} in {l:?}");
        }
    }
    Run { answer, lines, asked_password }
}

fn go(manners: Manners) -> (Cucm, Run) {
    let server = cucm::serve(manners);
    let r = run_with(&server, how());
    (server, r)
}

#[track_caller]
fn nobody_stays(server: &Cucm) {
    let told = server.told.lock().unwrap();
    assert!(told.registered.is_empty() && told.came == told.left, "{:?}", told.registered);
}

#[test]
fn a_cucm_that_takes_quatrelle() {
    for (tls12, qop) in [(true, false), (false, true)] {
        let server = cucm::serve(Manners { tls12, qop, ..known() });
        let r = run_with(&server, How { device: true, ..how() });
        assert_eq!(r.answer, Ok(Answer::Yes), "{:#?}", r.lines);
        for part in [
            "certificate asked of Quatrelle: yes, and required",
            "server recognised: yes, it is the one given with --trust",
            "secure connection with Quatrelle's certificate: made",
            "password asked for: yes (digest, MD5",
            "registered: yes, for 120 s",
            "unregistered: yes",
            "message waiting light: announced",
            "CUCM accepts Quatrelle as an encrypted phone: yes",
        ] {
            r.says(part);
        }
        nobody_stays(&server);
        let told = server.told.lock().unwrap();
        assert_eq!((told.came, told.connections), (1, 2));
        assert!(told.lines.iter().any(|l| l == "NOTIFY 200"), "{:?}", told.lines);
        let bytes = String::from_utf8_lossy(&told.bytes).to_string();
        assert!(!bytes.contains(PASSWORD) && !bytes.contains("INVITE sip"));
    }
}

#[test]
fn the_server_alone_is_sent_nothing_of_a_phone() {
    let server = cucm::serve(known());
    let r = run_with(&server, How { line: false, ..how() });
    assert_eq!((r.answer.clone(), r.asked_password), (Ok(Answer::NotKnown), false));
    r.says("encryption: TLS 1.2, TLS_ECDHE_RSA_WITH_AES_");
    r.says("server's certificate: RSA 2048, from ");
    r.says("SHA-256 ");
    r.says("issued by: itself (self-signed); names: <server>, the one given");
    r.says("not known yet");
    assert!(server.told.lock().unwrap().bytes.is_empty());
}

#[test]
fn a_server_that_isnt_recognised_gets_neither_password_nor_phone() {
    let server = cucm::serve(known());
    let r = run_with(&server, How { trust: Some(Trust::Usual), ..how() });
    assert_eq!((r.answer.clone(), r.asked_password), (Ok(Answer::NotKnown), false));
    r.says("server recognised: no");
    r.says("give it with --trust");
    let no = r.lines.iter().position(|l| l == "server recognised: no").unwrap();
    assert!(r.lines[no + 1].starts_with("  what it means: "), "said right after what it explains: {:#?}", r.lines);
    r.says("next step: do what is said above after \"what to check\", then run this again");
    r.says("nothing else was sent to this server");
    r.says("certificate asked of Quatrelle: yes");
    assert!(server.told.lock().unwrap().bytes.is_empty());
}

/// Anyone on the way can let a handshake begin, and cut it before the server has said who it is.
#[test]
fn a_server_that_leaves_before_it_is_judged_isnt_recognised() {
    let server = cucm::serve(Manners { hangs_up: Some(HangsUp::Halfway), ..known() });
    for trust in [None, Some(Trust::Usual)] {
        let r = run_with(&server, How { trust, ..how() });
        assert_eq!((r.answer.clone(), r.asked_password), (Ok(Answer::NotKnown), false), "{:#?}", r.lines);
        r.says("certificate asked of Quatrelle: yes");
        r.says("server recognised: not known");
        r.says("connection: closed by the server without a word");
        assert!(!r.lines.iter().any(|l| l.contains("required") || l.contains("ready for the next stage")), "{:#?}", r.lines);
    }
    assert_eq!(server.told.lock().unwrap().connections, 2, "nothing more is tried");
    // It said who it is and leaves, wanting nothing of us: no handshake was ever over.
    let server = cucm::serve(Manners { hangs_up: Some(HangsUp::Unfinished), ..Manners::default() });
    let r = run_with(&server, how());
    assert_eq!((r.answer.clone(), r.asked_password), (Ok(Answer::NotKnown), false), "{:#?}", r.lines);
    r.says("server recognised: not known (the connection ended before it was made)");
}

#[test]
fn another_name_than_the_certificates_is_said_not_refused_when_it_was_given() {
    let server = cucm::serve(known());
    let r = run_with(&server, How { host: "other.example", ..how() });
    assert_eq!(r.answer, Ok(Answer::Yes), "{:#?}", r.lines);
    r.says("it is for another name than the server given: said, not refused");
    nobody_stays(&server);
}

#[test]
fn a_certificate_the_cucm_doesnt_know_is_explained() {
    for tls12 in [true, false] {
        let other = quatrelle_smime::made::self_signed("x.example", 30, crate::worker::now(), &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
        let (server, r) = go(Manners { tls12, knows: Some(other.certificate().to_vec()), ..Manners::default() });
        assert_eq!(r.answer, Ok(Answer::No), "{:#?}", r.lines);
        r.says("connection: refused by the server (TLS alert: UnknownCA)");
        r.says("doesn't recognise Quatrelle's certificate");
        assert!(server.told.lock().unwrap().bytes.is_empty(), "nothing of the phone was sent");
    }
}

#[test]
fn a_wrong_password_is_told_from_a_stale_nonce() {
    let server = cucm::serve(known());
    let r = run_with(&server, How { password: "wrong", ..how() });
    assert_eq!(r.answer, Ok(Answer::No));
    r.says("the password was refused: 401 Unauthorized");
    nobody_stays(&server);
    let (server, r) = go(Manners { stale: true, ..known() });
    assert_eq!(r.answer, Ok(Answer::Yes), "{:#?}", r.lines);
    nobody_stays(&server);
}

#[test]
fn refusals_are_explained_with_who_says_so() {
    for (status, reason, warning, means, source) in [
        (404, "Not Found", "Unable to find device/user in database", "no phone goes with this digest user", "seen on forums"),
        (503, "Service Unavailable", "device type mismatch", "another kind of phone", "Cisco, System Error Messages"),
        (500, "Server Internal Error", "DB Config error", "isn't configured", "Cisco, System Error Messages"),
        (403, "Forbidden", "zq", "doesn't allow it", "Cisco, SIP Line Messaging Guide"),
        (488, "Not Acceptable Here", "something new", "not known to this check", "our reading"),
    ] {
        let (server, r) = go(Manners { refuses: Some((status, reason, warning)), ..known() });
        assert_eq!(r.answer, Ok(Answer::No));
        r.says(&format!("registered: no, refused: {status} {reason}; warning 399: {warning}"));
        r.says(means);
        r.says(source);
        nobody_stays(&server);
    }
}

/// What the server repeats of a number, a person or a computer, ours or not.
#[test]
fn a_refusals_own_words_are_said_without_whom_they_name() {
    let warning = "no 0033123452001 for quatrelle-tester@studio.example on pub-voip02, ask +33 1 23 45 67 89";
    let (_, r) = go(Manners { refuses: Some((488, "Not for 5550", warning)), ..known() });
    r.says("registered: no, refused: 488 Not for <number>; warning 399: no <line> for <user> on <name>, ask <number>");
    assert_eq!((seconds(120), seconds(331_234_567)), ("120 s".into(), "more than a day".into()));
    assert_eq!((kind("RSA 2048"), kind("1.3.33123452001")), ("RSA 2048", "a key of another kind"));
}

/// Whoever reads these lines administers telephones in use: what is the whole cluster's is to be read,
/// and what interrupts them comes with when to do it.
#[test]
fn nothing_is_advised_that_could_stop_the_telephones_in_use() {
    use rustls::AlertDescription as Alert;
    let mut said = String::new();
    let mut advise = |look: &str| {
        for (what, unless) in [
            ("restarted", "outside working hours"),
            ("TLS Ciphers", "to read only"),
            ("service parameters", "to read only"),
            ("renew the", "never"),
            ("renewing", "the CUCM's own maintenance"),
            ("delete", "test phone"),
            ("SIP Phone Secure Port is", "never"),
        ] {
            assert!(!look.contains(what) || look.contains(unless), "{what:?} without {unless:?}: {look}");
        }
        said.push_str(look);
    };
    for p in [Problem::Unknown, Problem::Name, Problem::Expired, Problem::NotYet, Problem::Distrusted, Problem::Unusable] {
        advise(&said::certificate(p, true).1);
        advise(&said::certificate(p, false).1);
    }
    for l in [Lost::Alert(Alert::UnknownCA), Lost::Alert(Alert::HandshakeFailure), Lost::Closed, Lost::NotTls, Lost::Late, Lost::Refused, Lost::Other]
    {
        advise(&said::lost(&l, true, true).1);
        advise(&said::lost(&l, false, false).1);
    }
    assumed::WARNINGS.iter().for_each(|k| advise(k.look));
    (400..600).filter_map(assumed::status).for_each(|k| advise(k.look));
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let asked = Asked { server: Server { host: "127.0.0.1".into(), port }, trust: Trust::Usual, line: None, names: false };
    let mut person = Person { password: &mut || Err("never asked".into()), stop: Arc::default(), registering: Arc::default() };
    run(&asked, &mut person, &mut |l| advise(l)).unwrap();
    assert!(said.contains("outside working hours") && said.contains("to read only") && said.contains("--server"));
}

#[test]
fn a_longer_registration_is_asked_for_when_wanted() {
    let (server, r) = go(Manners { least: 600, ..known() });
    assert_eq!(r.answer, Ok(Answer::Yes), "{:#?}", r.lines);
    r.says("wants 600 s at least");
    r.says("registered: yes, for 600 s");
    nobody_stays(&server);
}

#[test]
fn a_call_is_never_answered() {
    let sends = vec![("INVITE", "Supported: timer"), ("OPTIONS", "Accept: application/sdp"), ("REFER", "Refer-To: <sip:evil.example>")];
    let (server, r) = go(Manners { sends, ..known() });
    assert_eq!(r.answer, Ok(Answer::Yes));
    r.says("a call came during the check: answered busy; if the line has other phones, they should go on ringing (our reading)");
    r.says("message waiting light: not announced");
    let told = server.told.lock().unwrap();
    for line in ["INVITE 486", "OPTIONS 200", "REFER 603"] {
        assert!(told.lines.iter().any(|l| l == line), "{line}: {:?}", told.lines);
    }
}

/// The beginning of what it says comes while the check still looks at whether it refuses.
#[test]
fn a_server_that_speaks_first_is_heard_from_the_beginning() {
    for tls12 in [true, false] {
        let (server, r) = go(Manners { tls12, speaks_first: true, ..known() });
        assert_eq!(r.answer, Ok(Answer::Yes), "{:#?}", r.lines);
        r.says("the server asked whether the phone is there (OPTIONS): answered yes");
        assert!(server.told.lock().unwrap().lines.iter().any(|l| l == "OPTIONS 200"));
        nobody_stays(&server);
    }
}

/// The fingerprint of a certificate an authority signed finds its name in public records.
#[test]
fn a_fingerprint_that_could_tell_a_name_is_shown_only_when_asked() {
    use crate::stream::trust::test_certs;
    let server = cucm::serve_as(Manners::default(), vec![test_certs::server()], test_certs::server_key());
    let print = quatrelle_smime::cert::info(&server.certificate).unwrap().fingerprint;
    for (trust, names) in [(Trust::Given(vec![test_certs::internal_ca()]), false), (Trust::Usual, false), (Trust::Usual, true)] {
        let r = run_with(&server, How { host: "mail.corp.test", trust: Some(trust), line: false, names, ..how() });
        assert_eq!(r.lines.iter().any(|l| l.contains(&print)), names, "{:#?}", r.lines);
        if !names {
            r.says("  SHA-256 <fingerprint> (");
        }
    }
}

#[test]
fn a_connection_cut_is_taken_back_over_another() {
    let (server, r) = go(Manners { hangs_up: Some(HangsUp::Registered), ..known() });
    assert_eq!(r.answer, Ok(Answer::Yes), "{:#?}", r.lines);
    r.says("the server then closed the connection");
    r.says("taking it back on another connection");
    r.says("unregistered: yes");
    nobody_stays(&server);
    assert_eq!(server.told.lock().unwrap().connections, 3);
    let (_, r) = go(Manners { hangs_up: Some(HangsUp::AtFirst), ..known() });
    assert_eq!(r.answer, Ok(Answer::NotKnown));
    r.says("connection: closed by the server without a word");
}

#[test]
fn what_isnt_sip_is_said_and_ends_there() {
    for raw in [&b"HTTP/1.1 400 Bad Request\r\n\r\n"[..], b"SIP/2.0 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n"] {
        let (_, r) = go(Manners { raw: Some(raw.to_vec()), ..known() });
        assert_eq!(r.answer, Ok(Answer::NotKnown), "{:#?}", r.lines);
        r.says("the answer can't be read");
    }
}

#[test]
fn stopping_takes_the_registration_back() {
    let server = cucm::serve(known());
    let stop = Arc::new(AtomicBool::new(false));
    let (raise, told) = (stop.clone(), server.told.clone());
    let watching = std::thread::spawn(move || {
        while told.lock().unwrap().came == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        raise.store(true, Ordering::SeqCst);
        Instant::now()
    });
    let r = run_with(&server, How { stop, ..how() });
    let stopped = watching.join().unwrap();
    assert!(stopped.elapsed() < assumed::LISTEN, "it doesn't listen on");
    assert_eq!(r.answer, Ok(Answer::Yes));
    r.says("unregistered: yes");
    nobody_stays(&server);
}

#[test]
fn names_are_shown_when_asked_and_the_password_never() {
    let server = cucm::serve(known());
    let r = run_with(&server, How { names: true, ..how() });
    r.says(HOST);
    r.says(NAME);
}

#[test]
fn a_closed_port_looks_at_the_clear_one_without_a_byte() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let asked = Asked { server: Server { host: "127.0.0.1".into(), port }, trust: Trust::Usual, line: None, names: false };
    let mut lines = Vec::new();
    let mut person = Person { password: &mut || Err("never asked".into()), stop: Arc::default(), registering: Arc::default() };
    assert_eq!(run(&asked, &mut person, &mut |l| lines.push(l.to_string())), Ok(Answer::NotKnown));
    let r = Run { answer: Ok(Answer::NotKnown), lines, asked_password: false };
    r.says("closed (refused at once");
    r.says("port 5060, in clear: ");
    let asked = Asked { server: Server { host: "nowhere.invalid".into(), port }, ..asked };
    let mut lines = Vec::new();
    assert_eq!(run(&asked, &mut person, &mut |l| lines.push(l.to_string())), Ok(Answer::NotKnown));
    assert!(lines.iter().any(|l| l == "server's name: not found") && !lines.iter().any(|l| l.contains("nowhere")));
}

#[test]
fn a_panic_on_what_a_server_sent_ends_there() {
    assert_eq!(guarded(|| 1), Some(1));
    assert_eq!(guarded(|| Vec::<u8>::new().iter().map(|_| 1).chain([0]).map(|d| 1 / d).sum::<i32>()), None);
}

#[test]
fn what_is_typed_is_checked() {
    let s = |host: &str, port| Some(Server { host: host.into(), port });
    assert_eq!(server_asked("cucm.example"), s("cucm.example", 5061));
    assert_eq!(server_asked("cucm.example:5071"), s("cucm.example", 5071));
    assert_eq!(server_asked("192.0.2.1:5061"), s("192.0.2.1", 5061));
    assert_eq!(server_asked("[2001:db8::1]:5071"), s("2001:db8::1", 5071));
    assert_eq!(server_asked("2001:db8::1"), s("2001:db8::1", 5061));
    for bad in ["", "a b", "cucm.example:", "cucm.example:0", "cucm.example:99999", "[cucm]:1", "sip:cucm.example", "a/b", "a\r\nb", "[2001:db8::1]x"]
    {
        assert_eq!(server_asked(bad), None, "{bad:?}");
    }
    assert_eq!((line_asked("+3312345"), line_asked("2001")), (Some("+3312345".into()), Some("2001".into())));
    assert!(["", "+", "20 01", "2001@x", "a", "2001;x"].iter().all(|b| line_asked(b).is_none()));
    assert_eq!(device_asked("sep02:aa:BB:cc-dd.ee"), Some("02AABBCCDDEE".into()));
    assert!(["", "SEP", "02AABBCCDD", "02AABBCCDDEG", "é2AABBCCDDEE"].iter().all(|b| device_asked(b).is_none()));
    assert!(
        user_asked("--").is_none() && user_asked("a:b").is_none() && user_asked("a\nb").is_none() && user_asked(" riley ") == Some("riley".into())
    );
}
