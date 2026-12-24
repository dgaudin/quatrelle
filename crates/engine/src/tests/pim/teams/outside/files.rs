// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: A file sent to someone outside the organisation: who couldn't be given it, its page on
//! OneDrive, and the mail instead; files kept inside; and a file on another organisation's OneDrive.

use std::path::{Path, PathBuf};

use quatrelle_model::pim::teams::{Attachment, ChatMessage, ChatRow, Member, OutPart, OutState, Outgoing, Unsent};

use super::*;
use crate::TeamsPage;

const CHAT: &str = "19:chat1@thread.v2";
const OTHER: &str = "19:chat2@thread.v2";
const HOME: &str = "00000000-0000-4000-8000-00000000c0c0";
const AWAY: &str = "00000000-0000-4000-8000-00000000fafa";
const ANA: &str = "ana@client.example";
const PAUL: &str = "paul@client.example";
const DRIVE: &str = "contoso-my.sharepoint.com";
const PAGE: &str = "https://contoso-my.sharepoint.com/personal/me/Microsoft%20Teams%20Chat%20Files/offer.pdf?web=1";

/// A session with a mail account and a conversation with Ana, a client, and Zoe, a colleague, open; and a
/// folder of the test's own, of its files.
fn with_client(name: &str) -> (Session, PathBuf) {
    let mut s = crate::tests::sample_session(name);
    let t = &mut s.prefs.teams;
    (t.on, t.signed_in) = (true, true);
    (t.object_id, t.tenant_id, t.drive_host) = ("u-me".into(), HOME.into(), Some(DRIVE.into()));
    let external = |i, at| ChatRow { external: true, ..row(i, at) };
    s.apply(teams_event(teams::Event::Chats { rows: vec![external(1, 10), external(2, 20)] }));
    s.module = Module::Conversations;
    open(&mut s, CHAT);
    let member = |id: &str, address: &str, tenant: &str| Member {
        user_id: id.into(),
        name: id.into(),
        address: address.into(),
        kind: "aadUserConversationMember".into(),
        tenant_id: Some(tenant.into()),
        roles: Vec::new(),
    };
    let members = vec![member("u-me", "me@contoso.example", HOME), member("u-zoe", "zoe@contoso.example", HOME), member("u-ana", ANA, AWAY)];
    s.apply(teams_event(teams::Event::Members { chat: CHAT.into(), members, web_url: None, first: true }));
    s.take_jobs();
    let folder = std::env::temp_dir().join(format!("quatrelle-teams-instead-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    (s, folder)
}

fn over(s: Session, folder: &Path) {
    let _ = std::fs::remove_dir_all(folder);
    crate::tests::done(s);
}

fn file(folder: &Path, name: &str, bytes: &[u8]) -> String {
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path.to_string_lossy().into_owned()
}

/// "Our offer" sent to the open conversation with these files: its local id.
fn send(s: &mut Session, files: &[&str]) -> String {
    let v = s.run("teams.send", &json!({"chat": CHAT, "text": "Our offer", "files": files})).unwrap();
    v["local"].as_str().unwrap().to_string()
}

/// The worker's word on that message: numbered `seq`, not sent, refused to `who`.
fn refused_to(seq: u64, local: &str, who: &[&str], page: Option<&str>) -> Outgoing {
    Outgoing {
        seq,
        local: local.into(),
        chat: CHAT.into(),
        body: crate::mime::teams_compose("Our offer", &[], &[]),
        parts: vec![OutPart { name: "offer.pdf".into(), size: 5, picture: false, sent: 5 }],
        state: OutState::NotSent { reason: Unsent::OutsideNotShared, code: Some("HTTP 400 invalidRequest".into()) },
        refused: who.iter().map(|a| a.to_string()).collect(),
        page: page.map(str::to_string),
        ..Outgoing::default()
    }
}

fn said(s: &mut Session, items: Vec<Outgoing>, took: Option<&str>) {
    s.apply(teams_event(teams::Event::Outbox { chat: CHAT.into(), items, took: took.map(str::to_string) }));
}

fn attached(s: &Session) -> Vec<(String, Vec<u8>)> {
    s.compose.as_ref().unwrap().attachments.iter().map(|a| (a.name.clone(), a.data.clone())).collect()
}

/// The way out by OneDrive's page: only the user's own, of a message refused to someone outside; the window
/// opens it, and nothing is sent again by itself.
#[test]
fn the_page_to_share_a_file_on_is_the_users_own_onedrive() {
    let (mut s, folder) = with_client("share-page");
    let local = send(&mut s, &[&file(&folder, "offer.pdf", b"offer")]);
    s.take_jobs();
    said(&mut s, vec![refused_to(7, &local, &[ANA], Some(PAGE))], Some(&local));
    assert_eq!(s.run("teams.shareInOneDrive", &json!({"seq": 7})).unwrap(), json!({"url": PAGE}));
    assert_eq!(s.take_teams_page(), Some(TeamsPage::File(PAGE.into())));
    assert!(teams_jobs(&mut s).is_empty(), "nothing goes by itself");
    let elsewhere = [
        None,
        Some("https://contoso-my.sharepoint.com.evil.example/offer.pdf"),
        Some("https://client-my.sharepoint.com/offer.pdf"),
        Some("http://contoso-my.sharepoint.com/offer.pdf"),
        Some("https://contoso-my.sharepoint.com@evil.example/offer.pdf"),
    ];
    for page in elsewhere {
        said(&mut s, vec![refused_to(7, &local, &[ANA], page)], None);
        assert_eq!(s.teams.outgoing[0].page, None, "{page:?}");
        assert!(matches!(s.run("teams.shareInOneDrive", &json!({"seq": 7})), Err(CmdError::Disabled(_))), "{page:?}");
    }
    // Waiting again, refused for another reason, or not going out at all.
    let waiting = Outgoing { state: OutState::Waiting, ..refused_to(7, &local, &[ANA], Some(PAGE)) };
    let full = Outgoing { state: OutState::NotSent { reason: Unsent::Refused, code: None }, ..refused_to(7, &local, &[], Some(PAGE)) };
    for o in [waiting, full] {
        said(&mut s, vec![o], None);
        assert!(matches!(s.run("teams.shareInOneDrive", &json!({"seq": 7})), Err(CmdError::Disabled(_))));
    }
    assert!(matches!(s.run("teams.shareInOneDrive", &json!({"seq": 8})), Err(CmdError::Params(_))));
    assert_eq!(s.take_teams_page(), None);
    over(s, &folder);
}

/// Whom it was refused to are whole addresses, twenty at most: what else the worker would say is let go.
#[test]
fn only_whole_addresses_are_said_refused() {
    let (mut s, folder) = with_client("refused-who");
    let many: Vec<String> = (0..30).map(|i| format!("client{i}@client.example")).collect();
    let mut who: Vec<&str> =
        vec!["ana@client", "Ana <ana@client.example>", "ana@client.example, paul@client.example", "", "ana\u{202E}@client.example"];
    who.extend(many.iter().map(String::as_str));
    said(&mut s, vec![refused_to(7, "1-1", &who, None)], None);
    assert_eq!(s.teams.outgoing[0].refused, many[..teams::REFUSED_MAX]);
    over(s, &folder);
}

/// The mail instead: to those it was refused to, with the words and the files given here, in their order; a
/// draft in front of the user, and nothing sent.
#[test]
fn the_mail_instead_holds_the_words_and_the_files_given_here() {
    let (mut s, folder) = with_client("mail-instead");
    s.run("view.newMailWindow", &json!({"on": false})).unwrap();
    let (offer, plan) = (file(&folder, "offer.pdf", b"offer"), file(&folder, "plan.txt", b"plan"));
    let local = send(&mut s, &[&offer, &plan]);
    s.take_jobs();
    said(&mut s, vec![refused_to(7, &local, &[ANA, PAUL], Some(PAGE))], Some(&local));
    let v = s.run("teams.mailInstead", &json!({"seq": 7})).unwrap();
    let c = s.compose.as_ref().unwrap();
    assert_eq!(v, json!({"compose": c.id, "attached": ["offer.pdf", "plan.txt"], "notAttached": []}));
    assert_eq!((c.to.as_str(), c.body.starts_with("Our offer\n")), ("ana@client.example, paul@client.example", true), "{:?}", c.body);
    assert_eq!(quatrelle_model::addr::parse_list(&c.to).unwrap().len(), 2);
    assert_eq!(attached(&s), [("offer.pdf".to_string(), b"offer".to_vec()), ("plan.txt".to_string(), b"plan".to_vec())]);
    assert!(s.module == Module::Mail && !s.compose.as_ref().unwrap().sending, "in front of the user");
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::Teams { .. } | Job::Send { .. })), "nothing goes");
    assert!(matches!(s.teams.outgoing[0].state, OutState::NotSent { .. }), "the message stays as it is");
    over(s, &folder);
}

/// Numbers come again, and the copy may say anything: the files are those given under the message's own
/// local id, in its own conversation, or none; then it is said that they are to be attached again.
#[test]
fn a_mail_never_takes_files_from_what_the_copy_says() {
    let (mut s, folder) = with_client("mail-copy");
    let local = send(&mut s, &[&file(&folder, "offer.pdf", b"offer")]);
    said(&mut s, vec![refused_to(7, &local, &[ANA], Some(PAGE))], Some(&local));
    // Another message under the same number, as after a restart; and one read back without its number, whose
    // part is named as a file there is.
    let secret = file(&folder, "secret.txt", b"secret");
    let named =
        |seq| Outgoing { parts: vec![OutPart { name: secret.clone(), size: 6, picture: false, sent: 0 }], ..refused_to(seq, "0-1", &[ANA], None) };
    for (o, asked) in [(named(7), json!({"seq": 7})), (named(0), json!({"seq": 0, "local": "0-1"}))] {
        // The one sent here is there still, its files known.
        said(&mut s, vec![refused_to(8, &local, &[ANA], Some(PAGE)), o], None);
        let before = s.notices.len();
        let v = s.run("teams.mailInstead", &asked).unwrap();
        assert_eq!((v["attached"].clone(), v["notAttached"].as_array().map(Vec::len)), (json!([]), Some(1)), "{asked}");
        assert!(attached(&s).is_empty(), "{asked}");
        assert_eq!(s.compose.as_ref().unwrap().to, ANA);
        assert!(s.notices[before..].iter().any(|n| n.error && n.text.starts_with("Not attached, to be attached again: ")), "{:?}", s.notices);
    }
    // The same local id in another conversation isn't that message either.
    open(&mut s, OTHER);
    let elsewhere = Outgoing { chat: OTHER.into(), ..refused_to(7, &local, &[ANA], None) };
    s.apply(teams_event(teams::Event::Outbox { chat: OTHER.into(), items: vec![elsewhere], took: None }));
    s.run("teams.mailInstead", &json!({"seq": 7})).unwrap();
    assert!(attached(&s).is_empty());
    over(s, &folder);
}

/// A file gone since, or past what a mail carries, is left out and said by its name; the others go in.
#[test]
fn a_file_a_mail_cant_take_is_said() {
    let (mut s, folder) = with_client("mail-left-out");
    let (gone, big, last) = (file(&folder, "gone.pdf", b"x"), file(&folder, "big.bin", b"x"), file(&folder, "last.txt", b"last"));
    std::fs::OpenOptions::new().write(true).open(&big).unwrap().set_len(crate::ATTACH_MAX as u64 + 1).unwrap();
    let local = send(&mut s, &[&gone, &big, &last]);
    said(&mut s, vec![refused_to(7, &local, &[ANA], None)], Some(&local));
    std::fs::remove_file(&gone).unwrap();
    let v = s.run("teams.mailInstead", &json!({"seq": 7})).unwrap();
    assert_eq!((&v["attached"], &v["notAttached"]), (&json!(["last.txt"]), &json!(["gone.pdf", "big.bin"])));
    assert_eq!(attached(&s), [("last.txt".to_string(), b"last".to_vec())]);
    let texts: Vec<&str> = s.notices.iter().map(|n| n.text.as_str()).collect();
    assert!(texts.contains(&"Not attached, to be attached again: gone.pdf"), "{texts:?}");
    assert!(texts.contains(&"big.bin wasn't attached: a message carries at most 25 MB"), "{texts:?}");
    over(s, &folder);
}

/// Who is in the conversation isn't known, or whom it was refused to no longer is: the mail is for those of
/// the conversation from outside, or for nobody yet; its files are there all the same.
#[test]
fn a_mail_for_people_who_arent_known_is_left_to_address() {
    let (mut s, folder) = with_client("mail-nobody");
    let local = send(&mut s, &[&file(&folder, "offer.pdf", b"offer")]);
    let unknown = Outgoing { state: OutState::NotSent { reason: Unsent::MembersUnknown, code: None }, ..refused_to(0, &local, &[], None) };
    said(&mut s, vec![unknown], Some(&local));
    s.run("teams.mailInstead", &json!({"seq": 0, "local": local})).unwrap();
    assert_eq!((s.compose.as_ref().unwrap().to.as_str(), attached(&s).len()), (ANA, 1), "Ana, not Zoe nor the user");
    s.apply(teams_event(teams::Event::Members { chat: CHAT.into(), members: Vec::new(), web_url: None, first: true }));
    s.run("teams.mailInstead", &json!({"seq": 0, "local": local})).unwrap();
    assert_eq!((s.compose.as_ref().unwrap().to.as_str(), attached(&s).len()), ("", 1));
    // Without a mail account there is no other way.
    let mut none = signed_in(vec![row(1, 10)]);
    open(&mut none, CHAT);
    said(&mut none, vec![refused_to(7, "1-1", &[ANA], None)], None);
    assert!(matches!(none.run("teams.mailInstead", &json!({"seq": 7})), Err(CmdError::Disabled(_))));
    // Nor for what is still going.
    said(&mut none, vec![Outgoing { state: OutState::Sending, ..refused_to(7, "1-1", &[], None) }], None);
    assert!(matches!(none.run("teams.mailInstead", &json!({"seq": 7})), Err(CmdError::Disabled(_))));
    over(s, &folder);
}

/// The paths are let go with their message: once it went, or was deleted, a mail finds none of them; one not
/// answered for yet keeps them, and so does one refused, its conversation left and opened again.
#[test]
fn the_paths_go_with_their_message() {
    let (mut s, folder) = with_client("paths");
    let offer = file(&folder, "offer.pdf", b"offer");
    let given = |s: &Session, local: &str| s.teams.paths_kept(CHAT, local);
    let (first, second, third) = (send(&mut s, &[&offer]), send(&mut s, &[&offer]), send(&mut s, &[&offer]));
    said(&mut s, vec![refused_to(1, &first, &[ANA], None)], Some(&first));
    assert_eq!([given(&s, &first), given(&s, &second), given(&s, &third)], [1, 1, 1]);
    // The second refused as it was taken: said once, then kept here.
    let refused = Outgoing { state: OutState::NotSent { reason: Unsent::MembersUnknown, code: None }, ..refused_to(0, &second, &[], None) };
    said(&mut s, vec![refused_to(1, &first, &[ANA], None), refused], Some(&second));
    open(&mut s, OTHER);
    said(&mut s, vec![refused_to(1, &first, &[ANA], None), Outgoing { state: OutState::Waiting, ..refused_to(3, &third, &[], None) }], Some(&third));
    open(&mut s, CHAT);
    assert_eq!([given(&s, &first), given(&s, &second), given(&s, &third)], [1, 1, 1]);
    // The first and the third went.
    said(&mut s, Vec::new(), None);
    assert_eq!([given(&s, &first), given(&s, &second), given(&s, &third)], [0, 1, 0]);
    s.run("teams.discard", &json!({"seq": 0, "local": second})).unwrap();
    assert_eq!(given(&s, &second), 0);
    over(s, &folder);
}

/// Files kept inside the organisation: none goes to a conversation with someone outside, by command either;
/// words and pictures do, and files to colleagues.
#[test]
fn files_kept_inside_go_to_no_conversation_with_someone_outside() {
    let (mut s, folder) = with_client("kept-inside");
    let colleagues = ChatRow { external: false, ..row(3, 5) };
    let inside = colleagues.id.clone();
    s.apply(teams_event(teams::Event::Chats { rows: vec![colleagues] }));
    s.run("teams.settings", &json!({"filesOutside": false})).unwrap();
    s.run("teams.settings", &json!({"filesOutside": false, "notify": true})).unwrap();
    let told = teams_jobs(&mut s);
    assert!(matches!(&told[..], [teams::Job::Start { settings }] if !settings.files_outside), "the worker is told, once: {told:?}");
    let offer = file(&folder, "offer.pdf", b"offer");
    let v = json!({"chat": CHAT, "text": "Our offer", "files": [offer]});
    assert!(matches!(s.run("teams.send", &v), Err(CmdError::Disabled(why)) if why.contains("outside your organization")));
    assert!(s.teams.outgoing.is_empty() && teams_jobs(&mut s).is_empty());
    s.run("teams.send", &json!({"chat": CHAT, "text": "", "pictures": [offer]})).unwrap();
    s.run("teams.send", &json!({"chat": inside, "text": "Our offer", "files": [offer]})).unwrap();
    assert_eq!(teams_jobs(&mut s).len(), 2);
    over(s, &folder);
}

/// A file on another organisation's OneDrive isn't asked for: Graph would refuse it. One of the user's own, a
/// colleague's, or on a site that only looks like OneDrive, is asked for as before.
#[test]
fn a_file_on_another_organisations_onedrive_isnt_asked_for() {
    let (mut s, folder) = with_client("foreign-file");
    let cases = [
        ("https://client-my.sharepoint.com/:x:/g/personal/ana/Eoffer", false),
        ("https://client.sharepoint.com/sites/offer/offer.pdf", false),
        ("https://CLIENT-my.SharePoint.com/offer.pdf", false),
        ("https://contoso-my.sharepoint.com/personal/zoe/offer.pdf", true),
        ("https://contoso.sharepoint.com/sites/offer/offer.pdf", true),
        ("https://client-my.sharepoint.com.evil.example/offer.pdf", true),
    ];
    for (i, (url, asked)) in cases.into_iter().enumerate() {
        let id = format!("{}", i + 1);
        let file = Attachment::File { id: "f1".into(), name: "offer.pdf".into(), url: url.into(), size: None };
        let m = ChatMessage { id: id.clone(), chat: CHAT.into(), created: 1 + i as i64, attachments: vec![file], ..ChatMessage::default() };
        s.apply(teams_event(teams::Event::Messages { chat: CHAT.into(), messages: vec![m], fresh: true, older: false }));
        s.take_jobs();
        let answer = s.run("teams.openFile", &json!({"chat": CHAT, "message": id, "attachment": "f1"}));
        assert_eq!((answer.is_ok(), teams_jobs(&mut s).len()), (asked, usize::from(asked)), "{url}: {answer:?}");
    }
    over(s, &folder);
}
