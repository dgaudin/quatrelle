// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an appointment deleted while the sync that makes it on the server is on its way
//! is held until the server says where it made it, then deleted there as any other, and never
//! comes back; one deleted before any sync read it never goes. On-premises Exchange (EWS),
//! Exchange Online (Graph) and CalDAV, whose syncs all make what's new, then read the calendar
//! back.

use quatrelle_model::dates::Clock;
use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::{CalendarInfo, DavSync, PIM_DOC, Pim, StoredEvent};

use super::*;

/// The kind of server the account's calendar is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Server {
    Ews,
    Graph,
    CalDav,
}

pub(super) const DAV_CALENDAR: &str = "https://dav.example.org/cal/work/";

impl Server {
    /// The account's main calendar, as its sync names it.
    fn calendar(self) -> &'static str {
        match self {
            Server::Ews => "ews:calendar",
            Server::Graph => "AAMkMain=",
            Server::CalDav => DAV_CALENDAR,
        }
    }

    fn home(self) -> &'static str {
        match self {
            Server::Ews => "ews",
            Server::Graph => "graph",
            Server::CalDav => "https://dav.example.org/cal/",
        }
    }

    /// Where the server makes an appointment sent to it, and the UID it reads it back under:
    /// Exchange gives it one of its own (a single appointment's with its start after a `#`),
    /// CalDAV keeps the one sent.
    fn item(self, e: &CalEvent) -> (String, String) {
        let exchange = "040000008200E00074C5B7101A82E00800000000F1A9D3";
        match self {
            Server::Ews if e.rrule.is_none() => ("AAMkMade=".into(), format!("{exchange}#{}", e.start)),
            Server::Ews => ("AAMkMade=".into(), exchange.into()),
            Server::Graph => ("AAMkMadeEvent=".into(), exchange.into()),
            Server::CalDav => (format!("{DAV_CALENDAR}made.ics"), e.uid.clone()),
        }
    }
}

/// An account on `server`, its calendar read once (empty): where new appointments go.
pub(super) fn session(name: &str, server: Server) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), Clock::new(NOW, 0));
    let add = match server {
        Server::CalDav => json!({"email": "zoe@contoso.example", "password": "pw"}),
        Server::Ews | Server::Graph => {
            json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"})
        }
    };
    let id = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    if server == Server::Graph
        && let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id)
    {
        a.config.ews = None;
        a.config.graph = Some(quatrelle_model::GRAPH_URL.into());
    }
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-1", Vec::new(), Vec::new(), Vec::new())) });
    s.take_jobs();
    (s, id)
}

/// A sync's result: the calendar read (up to `state`) with `read` in it, what the sync made on
/// the server (`made`), and what it deleted there.
pub(super) fn result(server: Server, state: &str, read: Vec<StoredEvent>, made: Vec<StoredEvent>, deleted: Vec<String>) -> DavSync {
    let calendar = server.calendar();
    DavSync {
        caldav_home: Some(server.home().into()),
        calendars: Some(vec![CalendarInfo {
            id: calendar.into(),
            name: "Calendar".into(),
            ctag: state.into(),
            main: server != Server::CalDav,
            ..Default::default()
        }]),
        synced_calendars: vec![calendar.into()],
        events: read,
        pushed_events: made,
        deleted,
        checked: NOW,
        ..Default::default()
    }
}

/// The account's calendars as saved: what a sync that starts now reads.
pub(super) fn as_saved(s: &Session, id: &str) -> Pim {
    s.store.as_ref().unwrap().load_account_doc(id, PIM_DOC).unwrap()
}

/// What a sync that read `saved` does: each appointment never sent made on the server, and read
/// back from the calendar as the server keeps it. (What it made, what it read.)
pub(super) fn made(server: Server, saved: &Pim) -> (Vec<StoredEvent>, Vec<StoredEvent>) {
    let mut made = Vec::new();
    let mut read = Vec::new();
    for e in saved.events.iter().filter(|e| e.dirty && e.href.is_empty() && e.event.recurrence_id.is_none()) {
        let (href, uid) = server.item(&e.event);
        let calendar = server.calendar().to_string();
        made.push(StoredEvent { calendar: calendar.clone(), href: href.clone(), etag: "ck-1".into(), dirty: false, notify: false, ..e.clone() });
        read.push(StoredEvent { calendar, href, etag: "ck-1".into(), event: CalEvent { uid, ..e.event.clone() }, ..Default::default() });
    }
    (made, read)
}

/// What the session asked of the network since it was last looked at: how many syncs of the
/// account, and the calendars mailed (each one's method).
pub(super) fn asked(s: &mut Session, id: &str) -> (usize, Vec<String>) {
    let jobs = s.take_jobs();
    let syncs = jobs.iter().filter(|j| matches!(j, Job::SyncDav { account } if account == id)).count();
    let mailed = jobs
        .iter()
        .filter_map(|j| match j {
            Job::Send { raw, .. } => {
                // The calendar goes inline with its method quoted (`method="CANCEL"`).
                let text = String::from_utf8_lossy(raw);
                ["REQUEST", "CANCEL"].into_iter().find(|m| text.contains(&format!("method=\"{m}\""))).map(str::to_string)
            }
            _ => None,
        })
        .collect();
    (syncs, mailed)
}

/// A meeting the account's user organizes, with a guest (`repeat`: a series); its UID.
fn meeting(s: &mut Session, id: &str, repeat: Option<&str>) -> String {
    let mut params =
        json!({"summary": "Budget", "start": "2026-10-21T15:00", "end": "2026-10-21T15:30", "attendees": "Ana <ana@contoso.example>", "account": id});
    if let Some(r) = repeat {
        params["repeat"] = json!(r);
    }
    s.run("event.create", &params).unwrap()["uid"].as_str().unwrap().to_string()
}

/// The copies of the meeting the account keeps: by its item on the server, or by its title.
fn kept(s: &Session, id: &str, href: &str) -> usize {
    s.pim[id].events.iter().filter(|e| e.href == href || e.event.summary == "Budget").count()
}

/// A meeting made from half-hours chosen in the calendar, then deleted at once: the sync that
/// made it on the server (inviting its guests) was on its way. It went, came back with that
/// sync's result (the server's copy, read back with the calendar), and went for good only when
/// deleted a second time, which is what deleted it on the server. Held until the server says
/// where it made it, it's deleted there at the next sync as any other, and never comes back;
/// nothing is made twice, and the guests are told once.
fn deleted_while_it_went_up(server: Server, name: &str) {
    let (mut s, id) = session(name, server);
    let uid = meeting(&mut s, &id, None);
    let (syncs, mut mailed) = asked(&mut s, &id);
    assert_eq!(syncs, 1, "{server:?}: the meeting goes to the server");
    // The sync starts: the meeting, as saved, made on the server and read back from it.
    let (made, read) = made(server, &as_saved(&s, &id));
    let href = made.first().map(|e| e.href.clone()).unwrap();
    // Deleted meanwhile.
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert_eq!(kept(&s, &id, &href), 0);
    let (_, m) = asked(&mut s, &id);
    mailed.extend(m);
    // The sync's result comes in.
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-2", read.clone(), made.clone(), Vec::new())) });
    assert_eq!(kept(&s, &id, &href), 0, "{server:?}: the meeting deleted here doesn't come back");
    assert!(s.agenda(NOW, NOW + 30 * 86_400).iter().all(|a| a.summary != "Budget"), "{server:?}: not in the calendar");
    // Nor with the result of another sync that read it before it was deleted (and, given the item
    // made, sent it to that item again).
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-2", read, made, Vec::new())) });
    assert_eq!(kept(&s, &id, &href), 0, "{server:?}: nor with a later result");
    // Deleted on the server by the next sync, as a meeting deleted here is.
    let (syncs, m) = asked(&mut s, &id);
    mailed.extend(m);
    assert_eq!(syncs, 1, "{server:?}: a sync deletes it on the server");
    let saved = as_saved(&s, &id);
    assert_eq!(saved.deleted.iter().map(|t| t.href.as_str()).collect::<Vec<_>>(), [href.as_str()], "{server:?}: its deletion goes");
    assert_eq!(saved.deleted.iter().map(|t| t.notify).collect::<Vec<_>>(), [server != Server::CalDav], "{server:?}: the server tells the guests");
    assert!(saved.events.iter().all(|e| !e.dirty && e.href != href), "{server:?}: nothing made again");
    // That sync's result: deleted there, the calendar read without it.
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-3", Vec::new(), Vec::new(), vec![href.clone()])) });
    assert_eq!(kept(&s, &id, &href), 0, "{server:?}");
    assert!(s.pim[&id].deleted.is_empty(), "{server:?}: deleted once");
    let (syncs, m) = asked(&mut s, &id);
    mailed.extend(m);
    assert_eq!(syncs, 0, "{server:?}: nothing more to send");
    // The guests: invited once and told once that it's off, by the server where it does that
    // (Exchange, as it deletes it), else by mail.
    let expected: &[&str] = if server == Server::CalDav { &["REQUEST", "CANCEL"] } else { &[] };
    assert_eq!(mailed, expected, "{server:?}");
    done(s);
}

#[test]
fn a_meeting_deleted_while_exchange_made_it_stays_deleted_and_goes_from_the_server() {
    deleted_while_it_went_up(Server::Ews, "deleting-flight-ews");
}

#[test]
fn a_meeting_deleted_while_microsoft_365_made_it_stays_deleted_and_goes_from_the_server() {
    deleted_while_it_went_up(Server::Graph, "deleting-flight-graph");
}

#[test]
fn a_meeting_deleted_while_caldav_made_it_stays_deleted_and_goes_from_the_server() {
    deleted_while_it_went_up(Server::CalDav, "deleting-flight-caldav");
}

/// A meeting already on the server, deleted while a sync that read the calendar before was on its
/// way: that sync's result doesn't bring it back, and the next one deletes it there.
fn deleted_while_a_sync_read_it(server: Server, name: &str) {
    let (mut s, id) = session(name, server);
    meeting(&mut s, &id, None);
    let (made, read) = made(server, &as_saved(&s, &id));
    let href = made.first().map(|e| e.href.clone()).unwrap();
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-2", read.clone(), made, Vec::new())) });
    let uid = s.pim[&id].events.iter().find(|e| e.href == href).map(|e| e.event.uid.clone()).unwrap();
    asked(&mut s, &id);
    // A sync starts and reads the calendar (the meeting changed there: a guest answered); deleted
    // meanwhile.
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    assert_eq!(asked(&mut s, &id).0, 1, "{server:?}: its deletion goes");
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-3", read, Vec::new(), Vec::new())) });
    assert_eq!(kept(&s, &id, &href), 0, "{server:?}: not brought back by what the sync read before");
    assert_eq!(as_saved(&s, &id).deleted.iter().map(|t| t.href.as_str()).collect::<Vec<_>>(), [href.as_str()], "{server:?}: still to delete");
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-4", Vec::new(), Vec::new(), vec![href.clone()])) });
    assert!(kept(&s, &id, &href) == 0 && s.pim[&id].deleted.is_empty(), "{server:?}");
    done(s);
}

#[test]
fn a_meeting_exchange_has_deleted_while_a_sync_read_it_stays_deleted() {
    deleted_while_a_sync_read_it(Server::Ews, "deleting-read-ews");
}

#[test]
fn a_meeting_microsoft_365_has_deleted_while_a_sync_read_it_stays_deleted() {
    deleted_while_a_sync_read_it(Server::Graph, "deleting-read-graph");
}

#[test]
fn a_meeting_caldav_has_deleted_while_a_sync_read_it_stays_deleted() {
    deleted_while_a_sync_read_it(Server::CalDav, "deleting-read-caldav");
}

/// Deleted before any sync read it: it never goes, nothing comes back from the syncs that began
/// before or after, and nothing is deleted on the server. Made again here under the same UID
/// (an invitation's file opened again), it's made on the server, and kept, as any other.
fn deleted_before_it_went(server: Server, name: &str) {
    let (mut s, id) = session(name, server);
    let uid = meeting(&mut s, &id, None);
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    let (syncs, _) = asked(&mut s, &id);
    assert_eq!(syncs, 1, "{server:?}: the sync asked for by the meeting, still to start");
    let saved = as_saved(&s, &id);
    assert!(saved.events.iter().all(|e| e.event.uid != uid) && saved.deleted.is_empty(), "{server:?}: nothing for that sync to make or delete");
    // The results of a sync that began before the meeting was made, and of the one it asked for.
    for state in ["state-2", "state-3"] {
        s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, state, Vec::new(), Vec::new(), Vec::new())) });
        assert!(s.find_event(&uid).is_none() && s.pim[&id].deleted.is_empty(), "{server:?}");
        assert_eq!(asked(&mut s, &id).0, 0, "{server:?}: nothing to send");
    }
    // Made again under the same UID: made there, and kept.
    let again = CalEvent { uid: uid.clone(), summary: "Budget".into(), start: NOW + 86_400, end: NOW + 88_200, ..Default::default() };
    s.create_event(Some(&id), None, again).unwrap();
    let (made, read) = made(server, &as_saved(&s, &id));
    let href = made.first().map(|e| e.href.clone()).unwrap();
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-4", read, made, Vec::new())) });
    assert_eq!(kept(&s, &id, &href), 1, "{server:?}: the one made again stays");
    assert!(s.pim[&id].events.iter().any(|e| e.href == href && !e.dirty), "{server:?}: made on the server");
    assert!(s.pim[&id].deleted.is_empty(), "{server:?}: and not deleted there");
    done(s);
}

#[test]
fn an_appointment_deleted_before_exchange_read_it_never_goes() {
    deleted_before_it_went(Server::Ews, "deleting-before-ews");
}

#[test]
fn an_appointment_deleted_before_microsoft_365_read_it_never_goes() {
    deleted_before_it_went(Server::Graph, "deleting-before-graph");
}

#[test]
fn an_appointment_deleted_before_caldav_read_it_never_goes() {
    deleted_before_it_went(Server::CalDav, "deleting-before-caldav");
}

/// One occurrence of a new weekly meeting deleted while the sync made the series: the series
/// takes its item on the server, keeps the occurrence out, and the change goes to the server's
/// series; the guests are told of that occurrence once.
fn occurrence_deleted_while_it_went_up(server: Server, name: &str) {
    let (mut s, id) = session(name, server);
    let uid = meeting(&mut s, &id, Some("weekly"));
    let first = s.find_event(&uid).unwrap().1.event.start;
    let (_, mut mailed) = asked(&mut s, &id);
    let (made, read) = made(server, &as_saved(&s, &id));
    let href = made.first().map(|e| e.href.clone()).unwrap();
    s.run("event.delete", &json!({"uid": uid, "occurrence": first + 7 * 86_400})).unwrap();
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-2", read, made, Vec::new())) });
    let starts: Vec<i64> = s.agenda(first - 1, first + 21 * 86_400).into_iter().filter(|a| a.summary == "Budget").map(|a| a.start).collect();
    assert_eq!(starts, [first, first + 14 * 86_400], "{server:?}: the occurrence stays out");
    let (_, master) = s.find_event(&uid).unwrap();
    assert!(master.href == href && master.dirty && master.event.exdates == [first + 7 * 86_400], "{server:?}: {master:?}");
    let (syncs, m) = asked(&mut s, &id);
    mailed.extend(m);
    assert!(syncs >= 1, "{server:?}: the change goes to the server's series");
    // Exchange cancels that occurrence itself as it deletes it: Graph its instance, EWS (gap 12)
    // the occurrence's item, asked to with the series' change. Mailed from here, the
    // cancellation reached grommunio's guests as a message with a file.
    let expected: &[&str] = match server {
        Server::CalDav => &["REQUEST", "CANCEL"],
        Server::Ews | Server::Graph => &[],
    };
    assert_eq!(mailed, expected, "{server:?}");
    let told = |s: &Session| as_saved(s, &id).cancel_occurrences;
    let by_server = if server == Server::CalDav { Vec::new() } else { vec![(uid.clone(), first + 7 * 86_400)] };
    assert_eq!(told(&s), by_server, "{server:?}: the server to cancel it with the series' change");
    // The series' change on the server: done, let go.
    let master = StoredEvent { dirty: false, notify: false, ..s.find_event(&uid).unwrap().1.clone() };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-3", Vec::new(), vec![master], Vec::new())) });
    assert!(told(&s).is_empty(), "{server:?}");
    done(s);
}

#[test]
fn an_occurrence_deleted_while_exchange_made_its_series_stays_out() {
    occurrence_deleted_while_it_went_up(Server::Ews, "deleting-occurrence-ews");
}

#[test]
fn an_occurrence_deleted_while_microsoft_365_made_its_series_stays_out() {
    occurrence_deleted_while_it_went_up(Server::Graph, "deleting-occurrence-graph");
}

#[test]
fn an_occurrence_deleted_while_caldav_made_its_series_stays_out() {
    occurrence_deleted_while_it_went_up(Server::CalDav, "deleting-occurrence-caldav");
}

/// A meeting the user organizes, on Exchange (on premises or Microsoft 365), deleted once on the
/// server: the server tells its guests as it deletes it, under the meeting's own UID; nothing is
/// mailed from here. Mailed from here, the cancellation carried this computer's UID, or
/// Exchange's with the meeting's start after it, which the guests' calendars don't know: the
/// meeting stayed with them. CalDAV has no server to do it: mailed, as before.
fn deleted_on_the_server_its_guests_are_told_by_it(server: Server, name: &str) {
    let (mut s, id) = session(name, server);
    meeting(&mut s, &id, None);
    asked(&mut s, &id);
    let (made, read) = made(server, &as_saved(&s, &id));
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-2", read, made.clone(), Vec::new())) });
    asked(&mut s, &id);
    let href = made.first().map(|e| e.href.clone()).unwrap();
    let uid = s.pim[&id].events.iter().find(|e| e.href == href).map(|e| e.event.uid.clone()).unwrap();
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    let (syncs, mailed) = asked(&mut s, &id);
    assert_eq!(syncs, 1, "{server:?}: a sync deletes it on the server");
    let by_server = server != Server::CalDav;
    let expected: &[&str] = if by_server { &[] } else { &["CANCEL"] };
    assert_eq!(mailed, expected, "{server:?}");
    let deleted: Vec<(String, bool)> = as_saved(&s, &id).deleted.iter().map(|t| (t.href.clone(), t.notify)).collect();
    assert_eq!(deleted, [(href, by_server)], "{server:?}: the server to tell the guests");
    done(s);
}

/// "Delete without sending" a meeting the user organizes on Exchange: the server is asked to
/// tell no one, as it's asked to tell them otherwise (it told them all the same before).
#[test]
fn a_meeting_deleted_on_exchange_without_sending_tells_no_one() {
    for server in [Server::Ews, Server::Graph] {
        let (mut s, id) = session(&format!("cancel-quiet-{server:?}"), server);
        meeting(&mut s, &id, None);
        let (made, read) = made(server, &as_saved(&s, &id));
        s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-2", read, made.clone(), Vec::new())) });
        asked(&mut s, &id);
        let href = made.first().map(|e| e.href.clone()).unwrap();
        let uid = s.pim[&id].events.iter().find(|e| e.href == href).map(|e| e.event.uid.clone()).unwrap();
        s.run("event.delete", &json!({"uid": uid, "notify": false})).unwrap();
        let (_, mailed) = asked(&mut s, &id);
        assert!(mailed.is_empty(), "{server:?}");
        let deleted: Vec<(String, bool)> = as_saved(&s, &id).deleted.iter().map(|t| (t.href.clone(), t.notify)).collect();
        assert_eq!(deleted, [(href, false)], "{server:?}: the server to tell no one");
        done(s);
    }
}

#[test]
fn a_meeting_deleted_on_exchange_is_cancelled_by_the_server() {
    deleted_on_the_server_its_guests_are_told_by_it(Server::Ews, "cancel-ews");
}

#[test]
fn a_meeting_deleted_on_microsoft_365_is_cancelled_by_the_server() {
    deleted_on_the_server_its_guests_are_told_by_it(Server::Graph, "cancel-graph");
}

#[test]
fn a_meeting_deleted_on_caldav_is_cancelled_by_mail() {
    deleted_on_the_server_its_guests_are_told_by_it(Server::CalDav, "cancel-caldav");
}

/// A series and one of its occurrences moved, as the server keeps them (adapted from upstream
/// 2c4e820a): deleting that occurrence deletes its own item there; deleting the series deletes
/// an item the two share once.
#[test]
fn a_moved_occurrence_and_its_series_are_deleted_on_the_server_once_each() {
    let series = |href_master: &str, href_moved: &str| {
        let master = CalEvent {
            uid: "S1".into(),
            summary: "Stand-up".into(),
            start: NOW + 3600,
            end: NOW + 5400,
            rrule: Some("FREQ=DAILY".into()),
            dtstamp: NOW,
            ..Default::default()
        };
        let at = NOW + 3600 + 86_400;
        let moved = CalEvent {
            uid: "S1".into(),
            summary: "Stand-up".into(),
            start: at + 1800,
            end: at + 3600,
            recurrence_id: Some(at),
            dtstamp: NOW,
            ..Default::default()
        };
        (
            vec![
                StoredEvent {
                    calendar: Server::Ews.calendar().into(),
                    href: href_master.into(),
                    etag: "e1".into(),
                    event: master,
                    ..Default::default()
                },
                StoredEvent {
                    calendar: Server::Ews.calendar().into(),
                    href: href_moved.into(),
                    etag: "e2".into(),
                    event: moved,
                    ..Default::default()
                },
            ],
            at,
        )
    };
    // Its own item: deleted there.
    let (mut s, id) = session("deleting-moved-own-item", Server::Ews);
    let (events, at) = series("AAMkSeries=", "AAMkMoved=");
    s.pim_mut(&id).events = events;
    s.delete_event("S1", Some(at), true).unwrap();
    let hrefs: Vec<String> = s.pim[&id].deleted.iter().map(|t| t.href.clone()).collect();
    assert_eq!(hrefs, ["AAMkMoved="], "the moved occurrence's own item goes");
    // One item for both (as CalDAV keeps a series): deleted once with the series.
    let (mut s, id) = session("deleting-series-one-item", Server::Ews);
    let (events, _) = series("AAMkSeries=", "AAMkSeries=");
    s.pim_mut(&id).events = events;
    s.delete_event("S1", None, true).unwrap();
    let hrefs: Vec<String> = s.pim[&id].deleted.iter().map(|t| t.href.clone()).collect();
    assert_eq!(hrefs, ["AAMkSeries="], "once");
    done(s);
}

/// A meeting already on the server, moved here and then deleted while the sync storing the move
/// is on its way: the deletion goes with the version that sync just stored (the one before would
/// be refused, 412 on CalDAV), and what that sync read isn't taken back in.
fn moved_then_deleted_while_it_went_up(server: Server, name: &str) {
    let (mut s, id) = session(name, server);
    meeting(&mut s, &id, None);
    let (made, read) = made(server, &as_saved(&s, &id));
    let href = made.first().map(|e| e.href.clone()).unwrap();
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-2", read, made, Vec::new())) });
    let uid = s.pim[&id].events.iter().find(|e| e.href == href).map(|e| e.event.uid.clone()).unwrap();
    s.run("event.move", &json!({"uid": uid, "start": "2026-10-21T15:30"})).unwrap();
    // The sync storing the move starts; the meeting is deleted meanwhile.
    let mut stored = as_saved(&s, &id).events.into_iter().find(|e| e.href == href).unwrap();
    s.run("event.delete", &json!({"uid": uid})).unwrap();
    stored.etag = "ck-2".into();
    stored.dirty = false;
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-3", vec![stored.clone()], vec![stored], Vec::new())) });
    assert_eq!(kept(&s, &id, &href), 0, "{server:?}: not brought back by what the sync read");
    let waiting: Vec<(&str, &str)> = s.pim[&id].deleted.iter().map(|t| (t.href.as_str(), t.etag.as_str())).collect();
    assert_eq!(waiting, [(href.as_str(), "ck-2")], "{server:?}: deleted with the version just stored");
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-4", Vec::new(), Vec::new(), vec![href.clone()])) });
    assert!(kept(&s, &id, &href) == 0 && s.pim[&id].deleted.is_empty(), "{server:?}");
    done(s);
}

#[test]
fn a_meeting_moved_then_deleted_while_exchange_stored_it_is_deleted_with_the_new_version() {
    moved_then_deleted_while_it_went_up(Server::Ews, "deleting-moved-ews");
}

#[test]
fn a_meeting_moved_then_deleted_while_caldav_stored_it_is_deleted_with_the_new_version() {
    moved_then_deleted_while_it_went_up(Server::CalDav, "deleting-moved-caldav");
}
