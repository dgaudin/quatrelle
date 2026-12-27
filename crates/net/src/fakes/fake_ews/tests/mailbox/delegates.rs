// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mailbox's delegates read, added, changed and taken off, on a server that answers as
//! Exchange's pages show and on one that answers as gromox does: what each keeps, refuses, or
//! lets go without a word, person by person.

use quatrelle_model::job::{
    DELEGATES_CHANGED, Delegate, DelegateDoing, DelegateFolder, DelegateGap, DelegateLevel, Delegates, DelegatesAnswer, DelegatesWrite, Level,
    MeetingDelivery, delegate_gaps,
};

use super::*;
use crate::ews::Client;

const ANNE: &str = "Anne@contoso.example";
const BO: &str = "bo@contoso.example";

fn at(address: &str, calendar: DelegateLevel) -> Delegate {
    let mut d = Delegate { address: address.into(), ..Default::default() };
    d.levels.calendar = calendar;
    d
}

fn served(gromox: bool, people: Vec<Delegate>, delivery: Option<MeetingDelivery>) -> (Server, Client) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.grommunio.delegates = gromox;
    d.delegation.list = Delegates { people, delivery, ..Default::default() };
    let server = serve(d);
    let c = Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    (server, c)
}

/// `wanted` written in place of what the server lists now, and what's to be said of it.
fn save(c: &Client, wanted: impl FnOnce(&mut Delegates)) -> (DelegatesAnswer, Vec<DelegateGap>) {
    let seen = c.delegates().unwrap();
    let mut want = seen.clone();
    wanted(&mut want);
    want.settle(&seen);
    let (answer, error) = c.save_delegates(&DelegatesWrite { wanted: want.clone(), seen: seen.clone() });
    assert!(error.is_none(), "{error:?}");
    let gaps = answer.read.as_ref().map(|got| delegate_gaps(&want, &seen, got)).unwrap_or_default();
    (answer, gaps)
}

fn writes(server: &Server) -> Vec<String> {
    std::mem::take(&mut server.data.lock().unwrap().delegation.written)
}

/// Who has a right on one of the mailbox's folders, as the server applies it.
fn in_folder(c: &Client, folder: DelegateFolder, address: &str) -> Option<Level> {
    let t = crate::ews_sharing::Target { element: format!("<t:DistinguishedFolderId Id=\"{}\"/>", folder.id()), kind: "Folder", calendar: false };
    let set = c.folder_permissions(&t).unwrap();
    set.entries.iter().find(|p| p.who.address().is_some_and(|a| a.eq_ignore_ascii_case(address))).map(|p| p.level(set.calendar))
}

#[test]
fn a_delegate_is_added_changed_and_taken_off_on_exchange() {
    let (server, c) = served(false, vec![at(BO, DelegateLevel::Reviewer)], Some(MeetingDelivery::DelegatesOnly));
    // Added as Outlook proposes it; Bo, untouched, isn't sent.
    let (a, gaps) = save(&c, |w| w.people.push(Delegate::new(ANNE)));
    assert!(a.wrote && a.refused.is_empty() && gaps.is_empty(), "{a:?} {gaps:?}");
    let sent = writes(&server);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("AddDelegate") && !sent[0].contains(BO) && sent[0].contains(">DelegatesOnly<"), "{sent:?}");
    // Each level there and back, in each folder, and both boxes.
    for level in DelegateLevel::GIVEN {
        for folder in DelegateFolder::ALL {
            let (_, gaps) = save(&c, |w| {
                let anne = w.people.iter_mut().find(|d| d.address == ANNE).unwrap();
                anne.set_level(folder, level);
                anne.private = !anne.private;
            });
            assert!(gaps.is_empty(), "{level:?} {folder:?}: {gaps:?}");
            assert_eq!(c.delegates().unwrap().people[1].levels.get(folder), level);
        }
    }
    // Where the requests go, alone: no delegate is sent with it.
    save(&c, |w| w.people[1].copies = true);
    writes(&server);
    let (_, gaps) = save(&c, |w| w.delivery = Some(MeetingDelivery::DelegatesAndMe));
    let sent = writes(&server);
    assert!(gaps.is_empty() && sent.len() == 1 && !sent[0].contains("DelegateUser"), "{sent:?}");
    // Taken off: gone from the list, and from the folders.
    assert_eq!(in_folder(&c, DelegateFolder::Calendar, ANNE), Some(Level::Editor));
    let (a, gaps) = save(&c, |w| w.people.retain(|d| d.address != ANNE));
    assert!(a.wrote && a.still.is_empty() && !a.unchecked && gaps.is_empty(), "{a:?} {gaps:?}");
    assert_eq!(in_folder(&c, DelegateFolder::Calendar, ANNE), None);
    assert_eq!(c.delegates().unwrap().people.len(), 1);
}

/// gromox takes the copies and where the requests go without a word and keeps neither: said. Its
/// addresses are told apart by their case, so they go back as it lists them; and someone it takes
/// off its list keeps their rights in the folders, unless those go first.
#[test]
fn what_gromox_lets_go_is_said_and_someone_taken_off_has_no_right_left() {
    let (server, c) = served(true, vec![], None);
    let (a, gaps) = save(&c, |w| w.people.push(Delegate { private: true, ..Delegate::new(ANNE) }));
    assert!(a.wrote && a.refused.is_empty());
    assert!(
        matches!(
            gaps.as_slice(),
            [DelegateGap::Copies { asked: true, .. }, DelegateGap::Delivery { asked: MeetingDelivery::DelegatesAndInform, got: None }]
        ),
        "{gaps:?}"
    );
    // The same person changed with their address typed otherwise: sent as the server has it.
    let (a, gaps) = save(&c, |w| w.people[0].levels.inbox = DelegateLevel::Reviewer);
    assert!(a.refused.is_empty() && gaps.is_empty(), "{a:?} {gaps:?}");
    assert_eq!(in_folder(&c, DelegateFolder::Inbox, ANNE), Some(Level::Reviewer));
    writes(&server);
    let (a, gaps) = save(&c, |w| w.people.clear());
    assert!(a.wrote && a.still.is_empty() && gaps.is_empty(), "{a:?} {gaps:?}");
    let sent = writes(&server);
    assert!(sent.len() == 2 && sent[0].contains("UpdateDelegate") && sent[1].contains("RemoveDelegate"), "their rights first: {sent:?}");
    for folder in DelegateFolder::ALL {
        assert_eq!(in_folder(&c, folder, ANNE), None, "{folder:?}");
    }
}

/// Rights a server leaves to someone taken off are said, folder by folder; as is not knowing.
#[test]
fn rights_left_to_someone_taken_off_are_said() {
    use quatrelle_model::job::{Permission, Who};
    let (server, c) = served(false, vec![at(ANNE, DelegateLevel::None)], None);
    let anne = Who::User { address: "anne@contoso.example".into(), name: String::new(), sid: String::new() };
    server.data.lock().unwrap().acl.sticky = vec![Permission { who: anne, rights: Level::Reviewer.rights().unwrap(), said: None, unreadable: false }];
    let (a, _) = save(&c, |w| w.people.clear());
    assert_eq!(writes(&server).len(), 1, "nothing to take away first");
    assert!(a.still.len() == 6 && a.still.iter().all(|s| s.level == Level::Reviewer && s.who.address == ANNE), "{:?}", a.still);
    // The folders can't be read: said, never taken for « no right left ».
    server.data.lock().unwrap().delegation.list.people = vec![at(ANNE, DelegateLevel::None)];
    server.data.lock().unwrap().refuse_ops = vec!["GetFolder".into()];
    let (a, _) = save(&c, |w| w.people.clear());
    assert!(a.still.is_empty() && a.unchecked, "{a:?}");
}

#[test]
fn a_refusal_is_said_for_the_person_its_about_and_the_others_are_done() {
    for gromox in [false, true] {
        let (_server, c) = served(gromox, vec![at(BO, DelegateLevel::Reviewer)], None);
        let (a, gaps) = save(&c, |w| {
            w.people.push(Delegate { copies: false, ..Delegate::new("ghost@nobody.example") });
            w.people.push(Delegate { copies: false, ..Delegate::new(ANNE) });
            w.people[0].private = true;
        });
        assert!(a.wrote, "gromox: {gromox}");
        let [r] = a.refused.as_slice() else { panic!("{:?}", a.refused) };
        assert_eq!((r.doing, r.who.as_ref().map(|d| d.address.as_str())), (DelegateDoing::Add, Some("ghost@nobody.example")));
        assert!(!r.why.is_empty() && !r.why.contains("ErrorDelegate"), "in words: {}", r.why);
        assert!(matches!(gaps.as_slice(), [DelegateGap::Missing { who }] if who.address.starts_with("ghost")), "{gaps:?}");
        let read = a.read.unwrap();
        assert!(read.people.iter().any(|d| d.address == ANNE) && read.people[0].private);
    }
    // Every write refused outright: each said, nothing taken for done.
    let (server, c) = served(false, vec![at(BO, DelegateLevel::Reviewer)], None);
    server.data.lock().unwrap().refuse_ops = vec!["AddDelegate".into(), "RemoveDelegate".into(), "UpdateDelegate".into()];
    let (a, _) = save(&c, |w| w.people = vec![Delegate { copies: false, ..Delegate::new(ANNE) }]);
    assert!(!a.wrote && a.refused.len() == 2, "{a:?}");
}

/// Read again just before writing: anything changed since the summary, and nothing is written.
#[test]
fn a_list_changed_meanwhile_isnt_written_over() {
    let (server, c) = served(false, vec![at(BO, DelegateLevel::Reviewer)], None);
    let seen = c.delegates().unwrap();
    server.data.lock().unwrap().delegation.elsewhere = Some((1, at("eve@contoso.example", DelegateLevel::Editor)));
    let wanted = Delegates { people: vec![], ..Default::default() };
    let (a, error) = c.save_delegates(&DelegatesWrite { wanted, seen });
    assert!(error.is_some_and(|e| e.to_string() == DELEGATES_CHANGED));
    assert!(!a.wrote && a.read.is_some_and(|r| r.people.len() == 2), "what it has now comes back");
    assert!(writes(&server).is_empty());
}

/// A server that answers yes and does nothing: said, never taken for done.
#[test]
fn a_write_the_server_drops_is_said() {
    let (server, c) = served(false, vec![at(BO, DelegateLevel::Reviewer)], None);
    server.data.lock().unwrap().delegation.drops_writes = true;
    let (_, gaps) = save(&c, |w| w.people = vec![Delegate::new(ANNE)]);
    assert!(gaps.iter().any(|g| matches!(g, DelegateGap::Missing { .. })) && gaps.iter().any(|g| matches!(g, DelegateGap::Kept { .. })), "{gaps:?}");
}

/// The connection cut after the server did it: whether it's asked again or not, what the server
/// lists is what's said, and no refusal stands for what's done.
#[test]
fn an_addition_done_on_a_connection_that_went_down_isnt_said_refused() {
    let (server, c) = served(false, vec![], None);
    server.data.lock().unwrap().delegation.cut_after = Some(1);
    let seen = c.delegates().unwrap();
    let wanted = Delegates { people: vec![Delegate { copies: false, ..Delegate::new(ANNE) }], ..Default::default() };
    let (a, _) = c.save_delegates(&DelegatesWrite { wanted, seen });
    assert!(a.refused.is_empty(), "{a:?}");
    assert_eq!(server.data.lock().unwrap().delegation.list.people.len(), 1, "once");
    assert!(a.read.is_none_or(|r| r.people.len() == 1));
}

/// A mailbox whose delegate settings aren't there yet lists nobody, says so, and takes the first.
#[test]
fn a_mailbox_that_never_had_a_delegate_takes_its_first() {
    let (server, c) = served(false, vec![], None);
    server.data.lock().unwrap().delegation.unset = true;
    let seen = c.delegates().unwrap();
    assert!(seen.unset && seen.people.is_empty());
    let (a, gaps) = save(&c, |w| w.people.push(Delegate::new(ANNE)));
    assert!(a.wrote && gaps.is_empty() && a.read.is_some_and(|r| !r.unset && r.people.len() == 1), "{gaps:?}");
}

/// The account's worker reads and changes them, and says so with the number asked; an account that
/// isn't connected is answered too.
#[test]
fn the_worker_answers_for_the_mailboxs_delegates() {
    let (server, _c) = served(false, vec![at(BO, DelegateLevel::Reviewer)], None);
    let store = crate::fake::tests_store("ews-delegates");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let answered = |pool: &crate::worker::Pool, n: u64| {
        let seen = until(pool, "the delegates", |e| matches!(e, Event::Delegates { ask, .. } if *ask == n));
        let Some(Event::Delegates { answer, .. }) = seen.last().cloned() else { panic!("{seen:?}") };
        *answer
    };
    pool.submit(Job::Delegates { account: "a1".into(), ask: 1, write: None });
    let off = answered(&pool, 1);
    assert!(off.read.is_none() && off.error.is_some(), "{off:?}");
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::Delegates { account: "a1".into(), ask: 2, write: None });
    let seen = answered(&pool, 2).read.expect("read");
    let mut wanted = seen.clone();
    wanted.people.push(Delegate { copies: false, ..Delegate::new(ANNE) });
    pool.submit(Job::Delegates { account: "a1".into(), ask: 3, write: Some(Box::new(DelegatesWrite { wanted, seen: seen.clone() })) });
    let a = answered(&pool, 3);
    assert!(a.wrote && a.error.is_none() && a.read.is_some_and(|r| r.people.len() == 2));
    // The same again on the list as it was: changed since, nothing written.
    writes(&server);
    pool.submit(Job::Delegates { account: "a1".into(), ask: 4, write: Some(Box::new(DelegatesWrite { wanted: seen.clone(), seen })) });
    let a = answered(&pool, 4);
    assert!(!a.wrote && a.error.as_deref() == Some(DELEGATES_CHANGED), "word for word, for the window to know it: {:?}", a.error);
    assert!(writes(&server).is_empty());
}
