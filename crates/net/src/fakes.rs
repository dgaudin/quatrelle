// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Servers of the tests' own, in memory: IMAP, CalDAV/CardDAV, EWS, Graph, JMAP, Nextcloud and
//! Webex; a telephone exchange (`phones`); a proxy that pools its connections to one (`pooling`); and the log as the tests read it
//! (`logs`).
//!
//! The fake Graph, EWS and Webex servers are also built for other crates' tests with the `fakes`
//! feature (a dev-dependency only, never in a build that ships): [`teams_sample`] starts the
//! first with a Teams account, [`ews_sample`] the second with an on-premises Exchange mailbox;
//! [`webex_sample`] a Webex account with spaces; [`cucm_sample`] a telephone exchange.

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
pub(crate) mod fake_dav;
pub(crate) mod fake_ews;
pub(crate) mod fake_graph;
#[cfg(test)]
pub(crate) mod fake_jmap;
#[cfg(test)]
pub(crate) mod fake_llm;
#[cfg(test)]
pub(crate) mod fake_nextcloud;
pub(crate) mod fake_oidc;
pub(crate) mod fake_webex;
#[cfg(test)]
pub(crate) mod french_mail;
#[cfg(test)]
pub(crate) mod logs;
pub(crate) mod phones {
    //! What telephones register with.
    pub(crate) mod cucm;
}
#[cfg(test)]
pub(crate) mod pooling;
#[cfg(test)]
mod real_layout;
#[cfg(test)]
mod real_pgp;
#[cfg(test)]
mod real_servers;
#[cfg(test)]
mod real_vacation;

/// How long a wait lasts before it is taken for one that never ends. It tells what is stuck from what
/// goes on, not what is fast from what is slow: on a loaded computer, whose disk others keep busy, an
/// account alone took more than twenty seconds to come online. A wait that ends takes none of it.
#[cfg(test)]
pub(crate) const STUCK: Duration = Duration::from_secs(180);

/// Makes a fake server's listening thread end when the server is dropped, so a test process
/// doesn't keep a thread (and a socket) for every server it ever started. The loop looks at
/// [`Stop::flag`] after each `accept` and leaves when it is raised; connections already open
/// finish on their own threads.
pub(crate) struct Stop {
    done: Arc<AtomicBool>,
    at: SocketAddr,
}

impl Stop {
    /// A stop for the loop listening on `l`.
    pub(crate) fn new(l: &TcpListener) -> Stop {
        // Without an address nothing is woken: the thread then ends at the next connection.
        let at = l.local_addr().unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], 0)));
        Stop { done: Arc::new(AtomicBool::new(false)), at }
    }

    /// The flag the listening loop reads after each `accept`.
    pub(crate) fn flag(&self) -> Arc<AtomicBool> {
        self.done.clone()
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        // One connection wakes `accept`, which then sees the flag.
        let _ = TcpStream::connect_timeout(&self.at, Duration::from_millis(500));
    }
}

#[cfg_attr(test, allow(unused_imports))]
pub use fake_graph::outside::{OutsideSample, outside_sample};
use fake_graph::{Data, FakeChannel, FakeChat, FakeMember, FakeMessage, FakeTeam, FakeTeams, FakeThread, FakeUser, rfc3339};
#[cfg_attr(test, allow(unused_imports))]
pub use fake_webex::sample::{WebexSample, webex_sample};
#[cfg_attr(test, allow(unused_imports))]
pub use phones::cucm::{CucmSample, cucm_sample};

/// A fake Graph server holding a Teams account, for other crates' tests.
// Used by tests on main; on this base none does yet, and a test build calls nothing `pub` dead.
#[cfg_attr(test, allow(dead_code))]
pub struct TeamsSample {
    /// The API address (`…/v1.0`).
    pub base: String,
    /// The one bearer token it takes.
    pub token: &'static str,
    /// The chat to write in (its id).
    pub chat: &'static str,
    /// Its names, addresses, topics, texts and ids: what nothing said about it may carry.
    pub private: Vec<&'static str>,
    data: Arc<Mutex<Data>>,
    _stop: Stop,
}

impl TeamsSample {
    /// A server holding `teams`.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn of(teams: FakeTeams, chat: &'static str, private: Vec<&'static str>) -> TeamsSample {
        let mut data = Data::default();
        data.teams = Some(teams);
        let server = fake_graph::serve(data);
        TeamsSample { base: server.base, token: fake_graph::TOKEN, chat, private, data: server.data, _stop: server._stop }
    }

    /// The Teams requests it was sent other than reads (`GET`), whatever their answer.
    // Asked by other crates' tests only (the CLI's), which build this with `fakes`.
    #[cfg_attr(not(feature = "fakes"), allow(dead_code))]
    pub fn writes_asked(&self) -> u32 {
        let data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        data.teams.as_ref().map_or(0, |t| t.methods.iter().filter(|(m, _)| *m != "GET").map(|(_, n)| *n).sum())
    }
}

/// Start a fake Graph server with a Teams account: Quixote Morgan, two chats (one with a
/// topic), messages with reactions in both forms and a shared file; and a team of two channels,
/// with threads, replies, mentions, a picture and a guest. It runs until the test process ends.
#[cfg_attr(test, allow(dead_code))]
pub fn teams_sample() -> TeamsSample {
    const T0: i64 = 1_790_812_800_000;
    const CHAT: &str = "19:quixote-group@thread.v2";
    let me = FakeUser::new("u-quixote-oid", "Quixote Morgan");
    let ana = FakeUser::new("u-banana-oid", "Banana Lima");
    let bruno = FakeUser::new("u-pudding-oid", "Pudding Rossi");
    let mut group = FakeChat::new(CHAT, "group", Some("Secret marmalade plan"), vec![me.clone(), ana.clone(), bruno.clone()]);
    let mut one = FakeChat::new("19:quixote-one@unq.gbl.spaces", "oneOnOne", None, vec![me.clone(), ana.clone()]);
    for i in 0..4_i64 {
        let at = T0 + i * 60_000;
        let from = if i % 2 == 0 { &ana.id } else { &me.id };
        group.messages.push(FakeMessage::new(&at.to_string(), Some(from), &rfc3339(at + 60_000), &format!("<p>Marmalade secret {i}</p>")));
        one.messages.push(FakeMessage::new(&at.to_string(), Some(from), &rfc3339(at), "<p>Marmalade aside</p>"));
    }
    const SHARED: &str = "https://contoso.sharepoint.com/sites/marmalade/plan.docx";
    if let Some(m) = group.messages.get_mut(1) {
        m.reactions = vec![("like".into(), ana.id.clone()), ("\u{1f600}".into(), bruno.id.clone())];
        m.attachments = vec![("reference".into(), SHARED.into())];
    }
    let mut teams = FakeTeams {
        chats: vec![group, one],
        teams: vec![sample_team(&me, &ana, &bruno)],
        drive: Some("https://contoso-my.sharepoint.com/personal/quixote_contoso_example/Documents".into()),
        ..FakeTeams::new(me, "tenant-quixote")
    };
    teams.shares.insert(SHARED.into(), b"marmalade".to_vec());
    let mut data = Data::default();
    data.teams = Some(teams);
    let server = fake_graph::serve(data);
    TeamsSample {
        data: server.data,
        _stop: server._stop,
        base: server.base,
        token: fake_graph::TOKEN,
        chat: CHAT,
        private: vec![
            "Quixote",
            "quixote",
            "Banana",
            "banana",
            "Pudding",
            "pudding",
            "contoso",
            "marmalade",
            "Marmalade",
            "oid",
            "19:",
            "19%3A",
            "tenant-quixote",
            "sharepoint",
            "Guild",
            "guild",
            "Jam",
            "jam",
            "Crumble",
        ],
    }
}

/// The sample's team: two channels (the second private), a thread of two replies with a picture
/// and mentions of a person and of the channel, a thread without replies, and a guest.
fn sample_team(me: &FakeUser, ana: &FakeUser, bruno: &FakeUser) -> FakeTeam {
    const T0: i64 = 1_790_812_800_000;
    const GENERAL: &str = "19:quixote-guild-jam@thread.tacv2";
    let members = || vec![FakeMember::new(me.clone()), FakeMember::new(ana.clone()), FakeMember { guest: true, ..FakeMember::new(bruno.clone()) }];
    let at = |minutes: i64| rfc3339(T0 + minutes * 60_000);
    let picture = format!(
        "<p>Jam secret <img src=\"https://graph.microsoft.com/v1.0/teams/t-quixote-guild/channels/{}/messages/{}/hostedContents/aG9zdGVk/$value\"></p>",
        "19%3Aquixote-guild-jam%40thread.tacv2", T0
    );
    let mut root = FakeMessage::new(&T0.to_string(), Some(&ana.id), &at(0), &picture);
    root.mentions = vec![me.id.clone()];
    let replies = (1..3_i64)
        .map(|i| FakeMessage::new(&(T0 + i * 60_000).to_string(), Some(if i == 1 { &me.id } else { &bruno.id }), &at(i), "<p>Jam reply</p>"))
        .collect();
    let mut thread = FakeThread::new(root, replies);
    thread.subject = Some("Crumble plans".into());
    thread.other_mentions = vec![serde_json::json!({"conversation": {"id": GENERAL, "displayName": "Jam", "conversationIdentityType": "channel"}})];
    let mut general = FakeChannel::new(GENERAL, "Jam", members());
    general.threads =
        vec![thread, FakeThread::new(FakeMessage::new(&(T0 + 600_000).to_string(), Some(&me.id), &at(10), "<p>Jam aside</p>"), Vec::new())];
    let private = FakeChannel { membership: "private", ..FakeChannel::new("19:quixote-guild-crumble@thread.tacv2", "Crumble", members()) };
    FakeTeam::new("t-quixote-guild", "Marmalade Guild", vec![general, private])
}

/// A fake on-premises Exchange server (EWS), for other crates' tests.
#[cfg_attr(test, allow(dead_code))]
pub struct EwsSample {
    /// Its EWS address (`http://127.0.0.1:…/EWS/Exchange.asmx`).
    pub url: String,
    /// The sign-in it takes (`DOMAIN\user`) and its password.
    pub username: String,
    pub password: &'static str,
    /// The mailbox's address.
    pub email: &'static str,
    data: Arc<Mutex<fake_ews::Data>>,
    /// The Inbox's id.
    inbox: String,
    _stop: Stop,
}

#[cfg_attr(test, allow(dead_code))]
impl EwsSample {
    /// The folder permission sets written to it, as their XML came.
    pub fn permissions_written(&self) -> Vec<String> {
        self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).acl.written.clone()
    }

    /// A message put in the Inbox, unread, as if the server got it at `received` (seconds since
    /// 1970).
    pub fn deliver(&self, raw: &[u8], received: i64) {
        let at = crate::ews_pim::utc(received);
        self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).deliver(&self.inbox, raw, false, &at);
    }

    /// The Inbox rules it keeps: each one's id, name and conditions (as written to it).
    pub fn rules(&self) -> Vec<(String, String, String)> {
        let d = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        d.rules
            .iter()
            .map(|(id, name)| {
                let conditions = d.rule_conditions.iter().find(|(r, _)| r == id).map(|(_, c)| c.clone()).unwrap_or_default();
                (id.clone(), name.clone(), conditions)
            })
            .collect()
    }

    /// An Inbox rule deleted, as another program (Outlook, the web) would.
    pub fn delete_rule(&self, id: &str) {
        let mut d = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        d.rules.retain(|(r, _)| r != id);
        d.rule_conditions.retain(|(r, _)| r != id);
    }

    /// The mailbox's own work time, as Outlook keeps it (its `WorkHours` document's XML).
    pub fn set_work_hours(&self, doc: &str) {
        self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).work_time.set_own(doc);
    }

    /// An appointment in `owner`'s calendar, another mailbox of the server's that lets this one
    /// read it, from `start` to `end` (seconds since 1970).
    pub fn put_in_calendar_of(&self, owner: &str, subject: &str, start: i64, end: i64) {
        let item = format!(
            "<t:CalendarItem><t:Subject>{}</t:Subject><t:Start>{}</t:Start><t:End>{}</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent>\
             <t:UID>{}-{start}</t:UID></t:CalendarItem>",
            crate::ews::esc(subject),
            crate::ews_pim::utc(start),
            crate::ews_pim::utc(end),
            crate::ews::esc(owner)
        );
        let item = crate::ews::parse(&item).kids.into_iter().next().unwrap_or_default();
        let mut d = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = format!("S{}", d.pim.len() + 1);
        d.pim.push((id, format!("mailbox:{owner}"), item));
    }
}

/// Start a fake on-premises Exchange server with Riley's mailbox: an Inbox with a message, Sent
/// Items, Deleted Items, a Calendar, Contacts and Tasks. It runs until the test process ends.
#[cfg_attr(test, allow(dead_code))]
pub fn ews_sample() -> EwsSample {
    let mut d = fake_ews::Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.folder("Tasks", None, Some("tasks"), "IPF.Task");
    let hello =
        b"From: Ana <ana@contoso.example>\r\nTo: riley@contoso.example\r\nSubject: Hello\r\nMessage-ID: <hello@contoso.example>\r\n\r\nHi.\r\n";
    d.deliver(&inbox, hello, false, "2026-11-02T09:00:00Z");
    let server = fake_ews::serve(d);
    EwsSample {
        url: server.url,
        username: format!("{}\\{}", fake_ews::DOMAIN, fake_ews::USER),
        password: fake_ews::PASSWORD,
        email: "riley@contoso.example",
        data: server.data,
        _stop: server._stop,
        inbox,
    }
}

#[cfg(test)]
mod stop_tests {
    use super::*;

    /// The address a connection is wanted at, and whether one is accepted.
    fn listens(at: &str) -> bool {
        let Ok(addr) = at.parse::<SocketAddr>() else { return false };
        TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
    }

    /// Dropped, a fake server ends its listening thread and frees its socket.
    #[test]
    fn a_dropped_fake_server_stops_listening() {
        let ews = fake_ews::serve(fake_ews::Data::default());
        let graph = fake_graph::serve(fake_graph::Data::default());
        let ews_at = ews.url.trim_start_matches("http://").split('/').next().unwrap_or_default().to_string();
        let graph_at = graph.base.trim_start_matches("http://").split('/').next().unwrap_or_default().to_string();
        assert!(listens(&ews_at) && listens(&graph_at), "listening while alive");
        drop((ews, graph));
        for at in [ews_at, graph_at] {
            let mut gone = false;
            for _ in 0..30 {
                if !listens(&at) {
                    gone = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(gone, "{at} still accepts after its server was dropped");
        }
    }
}
