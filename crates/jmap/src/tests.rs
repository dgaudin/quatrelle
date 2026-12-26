// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
use quatrelle_model::addr::trust::Trust;
use zeroize::Zeroizing;

use super::*;

mod numbers;

/// The trust of an account whose user allowed these sites.
fn allowing(sites: &[&str]) -> Trust {
    Trust::of(&quatrelle_model::AccountConfig { trusted_domains: sites.iter().map(|s| s.to_string()).collect(), ..Default::default() }, &[])
}

#[test]
fn an_empty_numbering_never_overwrites_the_one_on_disk() {
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-state-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut st = State::on_its_own();
    assert_eq!(st.number("A").unwrap(), 1);
    st.save(&store, "a1").unwrap();
    // A state that numbered nothing (a connection refused halfway, a mistake) must not take
    // the numbering with it: the next sync would renumber every folder and delete the cache.
    State::on_its_own().save(&store, "a1").unwrap();
    let mut back = State::load(&store, "a1").unwrap();
    assert_eq!(back.id(1).as_deref(), Some("A"));
    assert_eq!(back.number("A").unwrap(), 1, "and the same number");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The numbering is written again only once it changed: a big mailbox's is tens of megabytes,
/// and it went to disk after every folder read, changed or not. A reader connection's marks
/// come back newer than this one's copy of them, and win.
#[test]
fn the_numbering_is_written_only_when_it_changed() {
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-saved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut st = State::on_its_own();
    st.number("m1").unwrap();
    st.save(&store, "a1").unwrap();
    // Something else on disk: an unchanged state doesn't write over it...
    let mut other = State::on_its_own();
    other.number("x").unwrap();
    other.number("y").unwrap();
    store.save_account_doc("a1", "jmap.json", &other).unwrap();
    st.save(&store, "a1").unwrap();
    assert_eq!(State::load(&store, "a1").unwrap().len(), 2, "unchanged: not written");
    // ...a changed one does.
    st.number("m2").unwrap();
    st.save(&store, "a1").unwrap();
    assert!(State::load(&store, "a1").unwrap().id(st.number("m2").unwrap()).is_some());
    // Marks: the newer of each.
    let mark = |at| FolderMark { stamp: "s".into(), at, ..Default::default() };
    st.marks.insert("INBOX".into(), mark(10));
    st.marks.insert("Sent".into(), mark(30));
    let mut reader = st.reserve(&st.numbering());
    reader.marks.insert("INBOX".into(), mark(20));
    st.absorb(reader);
    assert_eq!((st.marks["INBOX"].at, st.marks["Sent"].at), (20, 30));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn session_urls_dates_and_keywords() {
    assert_eq!(session_url("jmap.example.com"), "https://jmap.example.com/.well-known/jmap");
    assert_eq!(session_url("https://api.example.com/"), "https://api.example.com/.well-known/jmap");
    assert_eq!(session_url("https://api.example.com/jmap/session"), "https://api.example.com/jmap/session");
    assert_eq!(utc_date("1970-01-02T00:00:00Z"), Some(86_400));
    assert_eq!(utc_date("2024-05-01T09:30:00.123Z"), utc_date("2024-05-01T09:30:00Z"));
    assert_eq!(utc_date("2024-05-01T11:30:00+02:00"), utc_date("2024-05-01T09:30:00Z"));
    // A sign in a number is not a date (a negative hour or year was taken).
    for bad in ["", "2024-13-01T00:00:00Z", "yesterday", "2024-05-01", "2024-05-01T-1:30:00Z", "-999-05-01T09:30:00Z", "2024-05-01T09:30:00+-1:00"] {
        assert_eq!(utc_date(bad), None, "{bad}");
    }
    // Written back as asked (`after`), within the years a UTCDate has.
    assert_eq!(utc_date_string(utc_date("2024-02-29T23:59:58Z").unwrap()), "2024-02-29T23:59:58Z");
    assert_eq!((utc_date_string(-5), utc_date_string(i64::MAX)), ("1970-01-01T00:00:00Z".to_string(), "9999-12-31T23:59:59Z".to_string()));
    let two_years = SyncOptions { since_days: 730, ..Default::default() };
    assert_eq!(two_years.since(1_000_000_000), Some(1_000_000_000 - 730 * 86_400));
    assert_eq!(SyncOptions::default().since(1_000_000_000), None, "all of it");
    let f = keywords(Some(&json!({"$seen": true, "$Flagged": true, "$label1": true, "$draft": false, "bad word": true})));
    assert!(f.seen && f.flagged && !f.draft && f.has("$label1"));
    assert_eq!(flag_keyword(Flag::Deleted), None);
    let base = Url::parse("https://h.example/.well-known/jmap").unwrap();
    let here = ["h.example".to_string()];
    assert_eq!(
        template_url(&base, "/download/{accountId}/{blobId}/{name}?type={type}", &here).unwrap(),
        "https://h.example/download/{accountId}/{blobId}/{name}?type={type}"
    );
    assert_eq!(expand("/d/{blobId}/{name}", &[("blobId", "b 1"), ("name", "m.eml")]), "/d/b%201/m.eml");
    assert!(template_url(&base, "http://h.example/upload/{accountId}/", &here).is_err(), "no downgrade");
}

/// The session's URLs are checked by site: another host of a trusted site goes, another site is
/// `Untrusted` with its name, an IPv6 address matches as the trusted list spells it (in
/// brackets), and a host two parsers read differently is no site at all.
#[test]
fn session_urls_must_be_on_a_trusted_site() {
    let base = Url::parse("https://www.fastmail.com/jmap/session").unwrap();
    let trusted = ["fastmail.com".to_string()];
    assert_eq!(template_url(&base, "https://api.fastmail.com/download/{blobId}", &trusted).unwrap(), "https://api.fastmail.com/download/{blobId}");
    match template_url(&base, "https://www.fastmailusercontent.com/jmap/download/{accountId}/{blobId}", &trusted) {
        Err(Error::Untrusted { site }) => assert_eq!(site, "fastmailusercontent.com"),
        other => panic!("{other:?}"),
    }
    assert!(template_url(&base, "https://api.fastmail.com/d/", &["FastMail.com".into()]).is_ok(), "however the list spells it");
    let v6 = Url::parse("https://[::1]:8443/jmap").unwrap();
    assert_eq!(site_of(&v6).unwrap(), "[::1]");
    assert!(template_url(&v6, "/download/{blobId}", &["[::1]".into()]).is_ok());
    assert!(matches!(template_url(&v6, "/download/{blobId}", &["::1".into()]), Err(Error::Untrusted { .. })));
    let odd = Url::parse("https://evil.example\\.fastmail.com/api/").unwrap();
    assert!(matches!(site_of(&odd), Err(Error::Protocol(_))));
    assert_eq!(Error::Untrusted { site: "evil.test".into() }.to_string(), "evil.test isn't allowed for this account");
}

/// Two connections numbering messages at once never give the same number to two of them: they
/// take them where the main one does.
#[test]
fn numbers_reserved_for_connections_of_their_own() {
    let mut main = State::on_its_own();
    main.mailboxes.insert("INBOX".into(), "mb1".into());
    let numbering = main.numbering();
    let mut a = main.reserve(&numbering);
    let mut b = main.reserve(&numbering);
    let na = a.number("id-a").unwrap();
    let nb = b.number("id-b").unwrap();
    assert_ne!(na, nb, "two connections, two numbers");
    assert!(main.known("id-a").is_none() && main.known("id-b").is_none(), "the main one saw neither yet");
    assert_eq!(a.mailbox("INBOX").unwrap(), "mb1", "the folders come with the copy");
    main.absorb(a);
    main.absorb(b);
    assert_eq!(main.id(na).as_deref(), Some("id-a"));
    assert_eq!(main.id(nb).as_deref(), Some("id-b"));
    assert_eq!(main.number("id-a").unwrap(), na, "absorbed ids keep their number");
    // A number it had already: the same one.
    assert_eq!(main.number("id-a").unwrap(), na);
    let mut c = main.reserve(&main.numbering());
    let nc = c.number("id-c").unwrap();
    assert!(nc > na.max(nb), "past the numbers in use");
    assert!(main.number("id-m").unwrap() > nc, "and the main one past it");
    // A reader knows the numbers given before it: a message it finds again keeps its number
    // (a reader that didn't numbered a whole folder anew at every full read).
    assert_eq!(c.number("id-a").unwrap(), na, "an old message, its old number");
    assert_eq!(c.known("id-b"), Some(nb));
    assert_eq!(c.id(na).as_deref(), Some("id-a"));
    // What it gives is told as it goes, for the main one to know before the reader is done.
    let nd = c.number("id-d").unwrap();
    assert_eq!(c.take_given(), vec![("id-c".to_string(), nc), ("id-d".to_string(), nd)], "only the new ones");
    assert!(c.take_given().is_empty(), "told once");
    main.learn(vec![("id-d".to_string(), nd)]);
    assert_eq!(main.id(nd).as_deref(), Some("id-d"));
    assert_eq!(main.number("id-d").unwrap(), nd);
}

#[test]
fn mailbox_paths() {
    let mb = |id: &str, name: &str, parent: Option<&str>, role: FolderRole| Mailbox {
        id: id.into(),
        name: name.into(),
        parent: parent.map(str::to_string),
        role,
        total: 0,
        unread: 0,
    };
    let boxes = vec![
        mb("1", "Inbox", None, FolderRole::Inbox),
        mb("2", "Projects", None, FolderRole::Other),
        mb("3", "Café", Some("2"), FolderRole::Other),
        mb("4", "Lists", Some("1"), FolderRole::Other),
        mb("5", "a/b", None, FolderRole::Other),
        mb("6", "Loop", Some("7"), FolderRole::Other),
        mb("7", "Back", Some("6"), FolderRole::Other),
        mb("8", "Projects", None, FolderRole::Other),
    ];
    let f = folders("a1", &boxes);
    let paths: Vec<&str> = f.iter().map(|(f, _)| f.path.as_str()).collect();
    assert_eq!(paths[..4], ["INBOX", "Projects", "Projects/Caf&AOk-", "INBOX/Lists"]);
    assert_eq!(utf7::decode(paths[4]), "a∕b", "a slash in a name isn't a level");
    assert!(paths[5].ends_with("Loop") && paths[6].ends_with("Back"), "a parent loop ends: {paths:?}");
    assert_eq!(paths[7], "Projects~8", "duplicate names stay apart");
    assert_eq!(f[2].0.display_name(), "Café");
    let mut st = State::on_its_own();
    let (a, b) = (st.number("M1").unwrap(), st.number("M2").unwrap());
    assert_eq!((a, b, st.number("M1").unwrap(), st.id(b).as_deref()), (1, 2, 1, Some("M2")));
    st.prune(&[b].into_iter().collect());
    assert_eq!(st.id(a), None);
    assert_eq!(st.number("M3").unwrap(), 3, "numbers aren't reused");
}

/// A canned server: the session, then whatever the test hands back per API call.
struct Canned(std::cell::RefCell<Vec<Response>>);

impl Http for Canned {
    async fn send(&self, _req: Request) -> Result<Response> {
        let mut q = self.0.borrow_mut();
        if q.is_empty() { Err(Error::Io("no more answers".into())) } else { Ok(q.remove(0)) }
    }
}

/// A sign-in that can't be opened.
struct Unreadable;

impl Credential for Unreadable {
    fn header(&self) -> Option<Zeroizing<String>> {
        None
    }
}

/// A sign-in that can't be read sends nothing, not an empty header the server would refuse.
#[test]
fn an_unreadable_sign_in_sends_no_request() {
    let session = json!({
        "capabilities": {"urn:ietf:params:jmap:core": {}, "urn:ietf:params:jmap:mail": {}},
        "primaryAccounts": {"urn:ietf:params:jmap:mail": "A1"},
        "apiUrl": "/api/", "downloadUrl": "/d/{accountId}/{blobId}", "uploadUrl": "/u/{accountId}/",
    });
    let ok = |v: &Value| Response { status: 200, body: v.to_string().into_bytes(), url: None };
    let answer = ok(&json!({"methodResponses": []}));
    let mut c = block_on(Client::connect(
        Canned(vec![ok(&session), answer.clone(), answer.clone(), answer].into()),
        "h.example.com",
        "me",
        "pw",
        false,
        &Trust::default(),
    ))
    .unwrap();
    c.auth = Box::new(Unreadable);
    assert!(matches!(block_on(c.mailboxes()), Err(Error::Refused(_))));
    assert!(matches!(block_on(c.download("b1")), Err(Error::Refused(_))));
    assert!(matches!(block_on(c.upload(b"x")), Err(Error::Refused(_))));
    assert!(matches!(c.authorization(), Err(Error::Refused(_))));
    assert_eq!(c.http.0.borrow().len(), 3, "no request went out");
}

#[test]
fn connect_checks_the_session() {
    let session = json!({
        "capabilities": {"urn:ietf:params:jmap:core": {"maxObjectsInGet": 50}, "urn:ietf:params:jmap:mail": {}},
        "primaryAccounts": {"urn:ietf:params:jmap:mail": "A1"},
        "apiUrl": "/api/", "downloadUrl": "/d/{accountId}/{blobId}", "uploadUrl": "/u/{accountId}/",
    });
    let ok = |v: &Value| Response { status: 200, body: v.to_string().into_bytes(), url: None };
    let c = block_on(Client::connect(Canned(vec![ok(&session)].into()), "jmap.example.com", "me", "pw", false, &Trust::default())).unwrap();
    assert_eq!(c.api, "https://jmap.example.com/api/");
    assert_eq!(c.authorization().unwrap().as_str(), "Basic bWU6cHc=");
    assert_eq!(c.events_url(), None);
    let refused =
        block_on(Client::connect(Canned(vec![Response { status: 401, ..Default::default() }].into()), "h", "me", "x", false, &Trust::default()));
    assert!(matches!(refused, Err(Error::Auth(_))));
    let no_mail = json!({"capabilities": {}, "apiUrl": "/a"});
    assert!(matches!(block_on(Client::connect(Canned(vec![ok(&no_mail)].into()), "h", "me", "x", true, &Trust::default())), Err(Error::Protocol(_))));
    let downgrade = json!({"capabilities": {"urn:ietf:params:jmap:mail": {}}, "primaryAccounts": {"urn:ietf:params:jmap:mail": "A"}, "apiUrl": "http://h/api", "downloadUrl": "/d", "uploadUrl": "/u"});
    assert!(matches!(block_on(Client::connect(Canned(vec![ok(&downgrade)].into()), "h", "me", "x", true, &Trust::default())), Err(Error::Tls(_))));
}

/// A canned server that keeps what it was asked.
struct Recorded(std::cell::RefCell<Vec<Response>>, std::cell::RefCell<Vec<Request>>);

impl Http for &Recorded {
    async fn send(&self, req: Request) -> Result<Response> {
        self.1.borrow_mut().push(req);
        let mut q = self.0.borrow_mut();
        if q.is_empty() { Err(Error::Io("no more answers".into())) } else { Ok(q.remove(0)) }
    }
}

/// The session GET goes with the account's own hosts, and the session address's; a 401 from
/// another site a redirect led to is `Untrusted` (the credentials stayed behind), not a refused
/// password; the session's relative URLs resolve against where it ended.
#[test]
fn the_session_is_fetched_within_the_accounts_hosts() {
    let session = json!({
        "capabilities": {"urn:ietf:params:jmap:mail": {}},
        "primaryAccounts": {"urn:ietf:params:jmap:mail": "A1"},
        "apiUrl": "/api/", "downloadUrl": "/d/{accountId}/{blobId}", "uploadUrl": "/u/{accountId}/",
    });
    let at = |status: u16, url: &str, body: Vec<u8>| Response { status, body, url: Some(url.into()) };
    let http = Recorded(vec![at(401, "https://jmap.provider.test/session", Vec::new())].into(), Default::default());
    match block_on(Client::connect(&http, "example.com", "me", "pw", false, &allowing(&["example.com"]))) {
        Err(Error::Untrusted { site }) => assert_eq!(site, "provider.test"),
        other => panic!("{:?}", other.err()),
    }
    let asked = http.1.borrow();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].url, "https://example.com/.well-known/jmap");
    assert!(asked[0].trusted.allows("example.com") && !asked[0].trusted.allows("jmap.provider.test"));
    // Trusted, it ends there signed in, and the session's URLs are on its host.
    let body = session.to_string().into_bytes();
    let http = Recorded(vec![at(200, "https://jmap.provider.test/session", body)].into(), Default::default());
    let c = block_on(Client::connect(&http, "example.com", "me", "pw", false, &allowing(&["provider.test"]))).unwrap();
    assert_eq!(c.api, "https://jmap.provider.test/api/");
    assert!(c.trusted.allows("jmap.provider.test") && c.trusted.allows("example.com") && !c.trusted.allows("elsewhere.test"));
    assert!(http.1.borrow()[0].trusted.allows("jmap.provider.test"));
}

/// The pass reading Exchange's completed follow-ups once: the folders a reader of its own did
/// come back with it, the account's pass is done once every folder followed had it, and a state
/// written before it (or a damaged one) starts it rather than failing.
#[test]
fn the_completed_follow_ups_pass_is_kept_per_account() {
    let mut main = State::on_its_own();
    assert!(main.ticks_wanted("INBOX"));
    main.ticks_read("INBOX");
    let mut reader = main.reserve(&main.numbering());
    assert!(!reader.ticks_wanted("INBOX"), "a reader knows what was done");
    reader.ticks_read("Projects");
    main.absorb(reader);
    assert!(!main.ticks_wanted("Projects"), "and gives back what it did");
    let followed = ["INBOX".to_string(), "Projects".to_string(), "Sent Items".to_string()];
    assert!(!main.finish_ticks(&followed), "one folder still to do");
    main.ticks_read("Sent Items");
    assert!(main.finish_ticks(&followed));
    assert!(main.ticks.done && main.ticks.folders.is_empty());
    assert!(!main.ticks_wanted("A folder made later"), "done: nothing more is asked");

    // Written and read back; a state from before has none (the pass to do), and a damaged one
    // is a state to start again, not a failure.
    let v = serde_json::to_value(&main).unwrap();
    assert_eq!(v["ticks"]["done"], true);
    let fresh = serde_json::to_value(State::on_its_own()).unwrap();
    assert!(fresh.get("ticks").is_none(), "nothing written before it's begun");
    let old: State = serde_json::from_value(json!({ "next": 3, "mailboxes": {} })).unwrap();
    assert!(old.ticks_wanted("INBOX"));
    let odd: State = serde_json::from_value(json!({ "ticks": { "folders": ["INBOX", ""] } })).unwrap();
    assert!(!odd.ticks_wanted("INBOX") && odd.ticks_wanted("Projects"));
    let damaged: State = serde_json::from_value(json!({ "next": 7, "ticks": { "done": "yes" }, "mailboxes": { "INBOX": "mb1" } })).unwrap();
    assert!(damaged.ticks_wanted("INBOX") && damaged.mailbox("INBOX").is_ok(), "the pass done again, the rest kept");
    let mut many = State::on_its_own();
    for n in 0..10_001 {
        many.ticks_read(&format!("F{n}"));
    }
    assert!(many.ticks.done && many.ticks.folders.is_empty(), "never grown without end");

    // The pass for replies and forwards is kept alike, on its own: a reader's folders come back,
    // a damaged one is done again, and the other pass's state stays.
    let mut main = State::on_its_own();
    main.ticks_read("INBOX");
    let mut reader = main.reserve(&main.numbering());
    reader.replies_read("Projects");
    main.absorb(reader);
    assert!(!main.replies_wanted("Projects") && main.replies_wanted("INBOX") && !main.ticks_wanted("INBOX"));
    assert!(main.finish_replies(&["Projects".to_string()]) && main.replies.done);
    assert_eq!(serde_json::to_value(&main).unwrap()["replies"]["done"], true);
    let damaged: State = serde_json::from_value(json!({ "ticks": { "done": true }, "replies": [1, 2] })).unwrap();
    assert!(!damaged.ticks_wanted("INBOX") && damaged.replies_wanted("INBOX"));
}

/// The pass reading what mail kept before is goes as the others: a reader's folders come back,
/// it's done once every folder followed had it, a state without it or with a value it can't read
/// starts it, and it's written when it moved on. A folder it failed in waits for the next start
/// (readers know it, and give theirs back), which isn't written.
#[test]
fn the_kinds_pass_is_kept_per_account_and_a_failure_waits_for_the_next_start() {
    let mut main = State::on_its_own();
    assert!(main.kinds_wanted("INBOX") && main.kinds_due("INBOX"));
    main.kinds_read("INBOX");
    main.kinds_failed("Archive");
    let mut reader = main.reserve(&main.numbering());
    assert!(!reader.kinds_wanted("INBOX"), "a reader knows what was done");
    assert!(reader.kinds_wanted("Archive") && !reader.kinds_due("Archive"), "and what failed in this run");
    reader.kinds_read("Projects");
    reader.kinds_failed("Public");
    main.absorb(reader);
    assert!(!main.kinds_wanted("Projects") && main.kinds_wanted("Public") && !main.kinds_due("Public"), "and gives back both");
    let followed = ["INBOX", "Projects", "Archive"].map(str::to_string);
    assert!(!main.finish_kinds(&followed), "a folder it failed in isn't done");

    // Written and read back, as Quatrelle starts again: the failures are forgotten.
    let v = serde_json::to_value(&main).unwrap();
    assert_eq!(v["kinds"]["folders"], json!(["INBOX", "Projects"]), "{v}");
    let mut again: State = serde_json::from_value(v).unwrap();
    assert!(again.kinds_due("Archive") && again.kinds_due("Public") && !again.kinds_due("INBOX"));
    again.kinds_read("Archive");
    assert!(again.finish_kinds(&followed) && again.kinds.done && again.kinds.folders.is_empty());
    assert!(!again.kinds_due("A folder made later"), "done: nothing more is asked");
    // Written when it moved on, whatever else changed.
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-kinds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut st = State::on_its_own();
    st.number("m1").unwrap();
    st.save(&store, "a1").unwrap();
    st.kinds_read("INBOX");
    st.save(&store, "a1").unwrap();
    assert!(!State::load(&store, "a1").unwrap().kinds_wanted("INBOX"), "written");
    let _ = std::fs::remove_dir_all(&dir);

    // A state from before has none; one it can't read starts it, the other passes kept.
    assert!(serde_json::to_value(State::on_its_own()).unwrap().get("kinds").is_none(), "nothing written before it's begun");
    let old: State = serde_json::from_value(json!({ "next": 3, "mailboxes": {} })).unwrap();
    assert!(old.kinds_wanted("INBOX"));
    let damaged: State = serde_json::from_value(json!({ "ticks": { "done": true }, "kinds": 3, "mailboxes": { "INBOX": "mb1" } })).unwrap();
    assert!(damaged.kinds_wanted("INBOX") && !damaged.ticks_wanted("INBOX") && damaged.mailbox("INBOX").is_ok());
}

/// A numbering that can't be read, or is damaged, is an error that leaves the file where it is:
/// taken for an empty one, every message of the account was numbered again and downloaded again.
#[test]
fn load_says_when_it_cant_read() {
    let store = Store::failing();
    assert!(State::load(&store, "a1").unwrap().is_empty(), "none there: nothing numbered yet");
    let mut st = State::on_its_own();
    st.number("m1").unwrap();
    st.save(&store, "a1").unwrap();
    store.fail(Some("jmap.json"), None);
    let read = State::load(&store, "a1");
    store.fail(None, None);
    assert!(matches!(&read, Err(Error::Store(StoreError::Io { .. }))), "{read:?}");
    let damaged = b"{\"next\":3,\"ids\":[".to_vec();
    store.write_account_files("a1", &[("jmap.json".to_string(), damaged.clone())]).unwrap();
    let read = State::load(&store, "a1");
    assert!(matches!(&read, Err(Error::Store(StoreError::Damaged { path })) if path.ends_with("jmap.json")), "{read:?}");
    assert_eq!(store.account_file("a1", "jmap.json").unwrap(), Some(damaged), "left as it is");
    assert_eq!(store.account_file("a1", "jmap.json.bad").unwrap(), None, "not set aside");
}

fn report_source() -> Vec<u8> {
    "From: postmaster@y.example\r\nTo: a@x.example\r\nContent-Type: multipart/report; report-type=delivery-status; boundary=b\r\n\r\n\
     --b\r\nContent-Type: text/plain\r\n\r\nNot delivered.\r\n\
     --b\r\nContent-Type: message/delivery-status\r\n\r\nReporting-MTA: dns; mx.example\r\n\r\nFinal-Recipient: rfc822; a@x.example\r\nAction: failed\r\nStatus: 5.0.0\r\n\r\n--b--\r\n"
        .as_bytes()
        .to_vec()
}

fn ordinary_source() -> Vec<u8> {
    b"From: a@x.example\r\nTo: b@y.example\r\n\r\nHello\r\n".to_vec()
}

fn opaque_signed_source() -> Vec<u8> {
    b"From: a@x.example\r\nTo: b@y.example\r\nContent-Type: application/pkcs7-mime; smime-type=signed-data; name=smime.p7m\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n".to_vec()
}

#[test]
fn a_source_settles_what_a_message_is() {
    use quatrelle_model::Smime;
    // IMAP, header only: not settled yet.
    let mut m = Summary::default();
    fill_from_source(&mut m, &report_source());
    assert_eq!(m.kind, MessageKind::NotDelivered);
    // Seen at the header as an automatic reply: the source says more.
    let mut m = Summary { kind: MessageKind::AutoReply, ..Default::default() };
    fill_from_source(&mut m, &report_source());
    assert_eq!(m.kind, MessageKind::NotDelivered);
    // Said by Exchange: stays.
    let mut m = Summary { kind: MessageKind::MeetingRequest, ..Default::default() };
    fill_from_source(&mut m, &ordinary_source());
    assert_eq!(m.kind, MessageKind::MeetingRequest);
    let mut m = Summary::default();
    fill_from_source(&mut m, &ordinary_source());
    assert_eq!(m.kind, MessageKind::Plain, "settled: never looked at again");
    // Exchange says encrypted for an ambiguous class; the source says opaque signed: it decides.
    let mut m = Summary { smime: Smime::Encrypted, ..Default::default() };
    fill_from_source(&mut m, &opaque_signed_source());
    assert_eq!(m.smime, Smime::Signed);
    let mut m = Summary { smime: Smime::Encrypted, ..Default::default() };
    fill_from_source(&mut m, &ordinary_source());
    assert_eq!(m.smime, Smime::Encrypted);
}

#[test]
fn a_huge_source_is_not_read_for_its_kind() {
    let mut raw = report_source();
    raw.resize(MAX_KIND_SOURCE + 1, b' ');
    let mut m = Summary::default();
    fill_from_source(&mut m, &raw);
    assert_eq!(m.kind, MessageKind::Plain, "too big to look at: settled as ordinary");
    let mut m = Summary { kind: MessageKind::MeetingRequest, ..Default::default() };
    fill_from_source(&mut m, &raw);
    assert_eq!(m.kind, MessageKind::MeetingRequest);
}

/// The kinds pass failed at a start is counted with what it did, written and read back, once a
/// run (a reader's failure taken back counts once): at the third start it failed at, it's given up
/// there, taken as had. A success forgets the count.
#[test]
fn a_kinds_pass_failed_at_three_starts_is_given_up() {
    // Quatrelle started again: the state written and read back.
    let start = |st: &State| -> State { serde_json::from_value(serde_json::to_value(st).unwrap()).unwrap() };
    let mut st = State::on_its_own();
    let mut reader = st.reserve(&st.numbering());
    assert!(!reader.kinds_failed("Public"), "a first start it failed at");
    st.absorb(reader);
    assert!(!st.kinds_due("Public") && !st.kinds_failed("Public"), "counted once a run, a reader's too");
    let mut st = start(&st);
    assert!(st.kinds_due("Public") && !st.kinds_failed("Public"), "a second");
    let mut st = start(&st);
    assert!(st.kinds_failed("Public"), "given up at the third start");
    assert!(!st.kinds_wanted("Public") && st.kinds.failed.is_empty());
    assert!(!st.kinds_failed("Archive"));
    let mut st = start(&st);
    st.kinds_read("Archive");
    assert!(st.kinds.failed.is_empty() && !st.kinds_wanted("Archive"), "a success forgets the count");
}

/// The state as the version before the count wrote and read it (1.5.0's is the same without
/// `kinds`, an unknown field it leaves aside, as this copy does): strict here where it was lenient,
/// so that what it couldn't read fails rather than goes.
#[derive(Debug, Deserialize)]
struct Before {
    #[serde(default)]
    next: u32,
    #[serde(default)]
    ids: Value,
    #[serde(default)]
    mailboxes: BTreeMap<String, String>,
    #[serde(default)]
    ticks: BeforeTicks,
    #[serde(default)]
    replies: BeforeTicks,
    #[serde(default)]
    kinds: BeforeTicks,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
struct BeforeTicks {
    #[serde(default)]
    done: bool,
    #[serde(default)]
    folders: std::collections::BTreeSet<String>,
}

/// A state written before the count reads, the pass due where it was; one whose count can't be
/// read keeps the rest. What this version writes, the version before reads without loss.
#[test]
fn the_kinds_count_reads_before_and_is_read_before() {
    let before: State = serde_json::from_value(json!({ "next": 2, "mailboxes": { "INBOX": "mb1" }, "kinds": { "folders": ["INBOX"] } })).unwrap();
    assert!(before.kinds_due("Public") && !before.kinds_wanted("INBOX") && before.kinds.failed.is_empty());
    let damaged = json!({ "kinds": { "folders": ["INBOX"], "failed": { "Public": "two", "Big": -1, "Huge": 900, "Archive": 2 } } });
    let damaged: State = serde_json::from_value(damaged).unwrap();
    assert!(!damaged.kinds_wanted("INBOX"), "a count it can't read keeps the rest");
    assert_eq!(damaged.kinds.failed, BTreeMap::from([("Archive".to_string(), 2)]));
    let damaged: State = serde_json::from_value(json!({ "kinds": { "folders": ["INBOX"], "failed": [1, 2] } })).unwrap();
    assert!(!damaged.kinds_wanted("INBOX") && damaged.kinds.failed.is_empty());

    let mut now = State::on_its_own();
    now.number("m1").unwrap();
    now.mailboxes.insert("INBOX".into(), "mb1".into());
    now.ticks_read("INBOX");
    now.replies_read("INBOX");
    now.kinds_read("INBOX");
    now.kinds_failed("Public");
    let written = serde_json::to_value(&now).unwrap();
    assert_eq!(written["kinds"]["failed"], json!({ "Public": 1 }), "{written}");
    let read: Before = serde_json::from_value(written.clone()).unwrap();
    assert_eq!((read.next, &read.ids, &read.mailboxes), (now.next, &written["ids"], &now.mailboxes));
    let inbox = BeforeTicks { done: false, folders: ["INBOX".to_string()].into() };
    assert_eq!((read.ticks, read.replies, read.kinds), (inbox.clone(), inbox.clone(), inbox));
}

/// A change met with a lost connection, a secure connection that failed, a sign-in asked or a
/// site not allowed is tried again once connected (a subject's copy may be on the server, and is
/// found then); one refused, or that can't be made, isn't (tried again it would fail the same
/// way, and hold up the changes after it).
#[test]
fn only_a_change_not_answered_is_tried_again() {
    for e in [Error::Io("cut".into()), Error::Closed("bye".into()), Error::Tls("x".into()), Error::Auth("x".into())] {
        assert!(e.is_retried(), "{e}");
    }
    assert!(Error::Untrusted { site: "x.example".into() }.is_retried());
    for e in
        [Error::No("notFound".into()), Error::Bad("x".into()), Error::Protocol("x".into()), Error::Send("x".into()), Error::Unconfirmed("x".into())]
    {
        assert!(!e.is_retried(), "{e}");
    }
}

/// A subject change's try noted beside others filling the document nearly to its cap (it's read
/// as the hostile file it may be): the oldest make room, and the one noted is found after,
/// rather than the document going past its cap and none read back.
#[test]
fn a_try_noted_by_tries_near_the_cap_is_found_after() {
    let padded = |n: usize| {
        let key = MessageKey { account: "x".repeat(n), folder: "INBOX".into(), validity: 1, uid: 1 };
        serde_json::to_vec(&vec![SubjectTry { key, subject: "Old".into(), message_id: "old@studio.example".into(), since: 2, before: Vec::new() }])
            .unwrap()
    };
    // Ten bytes short of the cap.
    let bytes = padded((1 << 20) - 10 - (padded(0).len()));
    assert_eq!(bytes.len(), (1 << 20) - 10, "read as it is");
    let store = Store::memory_from(vec![(format!("a1/{SUBJECT_TRIES}"), bytes)]);
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    let noted = SubjectTry { key: key.clone(), subject: "Paid".into(), message_id: "m@studio.example".into(), since: 3, before: Vec::new() };
    note_subject_try(&store, noted.clone());
    assert_eq!(subject_try(&store, &key, "Paid"), Some(noted));
}

/// A reader connection starts from the delta links (Graph), and what it did with those of the
/// folders it read comes back: a link kept, a link let go; a link this connection set meanwhile
/// for a folder the reader didn't read stays; a refusal stands for the whole account.
#[test]
fn a_reader_takes_the_delta_links_and_gives_back_those_it_changed() {
    let mut main = State::on_its_own();
    main.keep_delta("inbox", "L-inbox".into(), 0, None);
    main.keep_delta("old", "L-old".into(), 0, None);
    main.keep_delta("other", "L-other".into(), 0, None);
    let numbering = main.numbering();
    let mut reader = main.reserve(&numbering);
    assert_eq!(reader.deltas, main.deltas, "the reader asks what changed, as this connection would");
    reader.keep_delta("inbox", "L-inbox-2".into(), 30, None);
    reader.drop_delta("old");
    main.keep_delta("other", "L-other-2".into(), 0, None);
    main.absorb(reader);
    assert_eq!(main.deltas.get("inbox").map(String::as_str), Some("L-inbox-2"));
    assert_eq!(main.delta_since.get("inbox"), Some(&30));
    assert!(!main.deltas.contains_key("old") && !main.delta_since.contains_key("old"), "let go");
    assert_eq!(main.deltas.get("other").map(String::as_str), Some("L-other-2"), "not the reader's to change");
    // A refusal met by a reader: every folder is listed whole, here too.
    let mut reader = main.reserve(&numbering);
    reader.refuse_deltas();
    main.absorb(reader);
    assert!(main.delta_refused && main.deltas.is_empty() && main.delta_since.is_empty());
    // And a refusal met here goes to the readers.
    assert!(main.reserve(&numbering).delta_refused);
}

/// A whole folder's round a reader stopped on the way is gone on with on this connection, and one
/// it finished isn't; what a link says the changes of comes back with it.
#[test]
fn a_reader_gives_back_the_rounds_it_stopped_on() {
    let round = |next: &str| Round { next: next.into(), ..Default::default() };
    let mut main = State::on_its_own();
    main.keep_round("inbox", round("page 2"));
    main.keep_round("sent", round("page 5"));
    let mut reader = main.reserve(&main.numbering());
    assert_eq!(reader.take_round("inbox").map(|r| r.next).as_deref(), Some("page 2"));
    reader.keep_delta("inbox", "L".into(), 0, Some(LinkOf::Whole));
    reader.keep_round("new", round("page 7"));
    main.absorb(reader);
    assert!(main.take_round("inbox").is_none(), "finished");
    assert_eq!(main.delta_of.get("inbox"), Some(&LinkOf::Whole));
    assert_eq!(main.take_round("new").map(|r| r.next).as_deref(), Some("page 7"));
    assert_eq!(main.take_round("sent").map(|r| r.next).as_deref(), Some("page 5"), "not the reader's");
}

/// GHSA-fqq8, a JMAP session's addresses: at a shared host, a neighbour of the session's host
/// on its site (`vps123456.hoster.example` beside `ssl0.hoster.example`) gets no password. The
/// API, downloads and uploads named there refuse the session; push named there is left unused.
#[test]
fn a_sessions_addresses_on_a_neighbour_get_no_password() {
    let neighbour = "https://vps123456.hoster.example";
    let session = |api: String, download: String, upload: String, events: String| {
        json!({
            "capabilities": {"urn:ietf:params:jmap:mail": {}},
            "primaryAccounts": {"urn:ietf:params:jmap:mail": "A1"},
            "apiUrl": api, "downloadUrl": download, "uploadUrl": upload, "eventSourceUrl": events,
        })
    };
    let ok = |v: &Value| Response { status: 200, body: v.to_string().into_bytes(), url: None };
    // The account's mail server is on the same site, so the site is trusted.
    let account = quatrelle_model::AccountConfig {
        email: "me@studio.example".into(),
        imap: quatrelle_model::ServerConfig { host: "ssl0.hoster.example".into(), ..Default::default() },
        ..Default::default()
    };
    let hosted = Trust::of(&account, &[]);
    let connect =
        |v: Value| block_on(Client::connect(Canned(vec![ok(&v)].into()), "https://ssl0.hoster.example/jmap/session", "me", "pw", false, &hosted));
    let (api, download, upload, events) =
        ("/api/".to_string(), "/d/{accountId}/{blobId}".to_string(), "/u/{accountId}/".to_string(), "/e/".to_string());
    let refused = [
        session(format!("{neighbour}/api/"), download.clone(), upload.clone(), events.clone()),
        session(api.clone(), format!("{neighbour}/d/{{accountId}}/{{blobId}}"), upload.clone(), events.clone()),
        session(api.clone(), download.clone(), format!("{neighbour}/u/{{accountId}}/"), events.clone()),
    ]
    .into_iter()
    .map(|v| matches!(connect(v), Err(Error::Refused(_))))
    .collect::<Vec<_>>();
    let push_unused = connect(session(api.clone(), download.clone(), upload.clone(), format!("{neighbour}/e/"))).map(|c| c.events_url().is_none());
    assert_eq!((refused, push_unused.ok()), (vec![true, true, true], Some(true)), "API, download, upload refused; push left unused");
    // A redirect that led to the neighbour: the session it answered there, whatever it says, is
    // no session of the account's.
    let there = |v: Value| Response { url: Some(format!("{neighbour}/jmap/session")), ..ok(&v) };
    let led = session("/api/".into(), "/d/{accountId}/{blobId}".into(), "/u/{accountId}/".into(), "/e/".into());
    let led = block_on(Client::connect(Canned(vec![there(led)].into()), "https://ssl0.hoster.example/jmap/session", "me", "pw", false, &hosted));
    assert!(matches!(&led, Err(Error::Refused(m)) if m.contains("vps123456.hoster.example")), "{:?}", led.map(drop));
    // The session's own host keeps all of it.
    let c = connect(session(api, download, upload, events)).unwrap();
    assert_eq!(c.api, "https://ssl0.hoster.example/api/");
    assert!(c.events_url().is_some());
}

/// A message is listed with its header: what its server's junk filter wrote there is known before
/// its source is read.
#[test]
fn a_message_listed_says_whether_its_server_marked_it_as_junk() {
    let listed = |value: &str| {
        let e = serde_json::json!({"id": "A", "headers": [{"name": "Subject", "value": " Offer"}, {"name": "X-Spam-Flag", "value": value}]});
        crate::state::email_summary(&e, quatrelle_model::MessageKey::default())
    };
    assert!(listed(" YES").marked_junk && !listed(" NO").marked_junk);
    assert_eq!(listed(" YES").subject, "Offer");
}
