// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the rooms its server offers and when people and rooms are busy, for a
//! meeting being written, and its address book: the people it has for a name, and the
//! certificates it keeps, for a message to be encrypted (on the second connection, so they never
//! wait behind a sync); the mailbox's own work time; and a meeting forwarded by Microsoft 365.
//! And which jobs ride that second connection.

use quatrelle_model::pim::work_hours::{WORK_TIME_UNREACHED, WorkHours};

use super::*;

pub(super) mod directory;

impl Worker {
    /// The server's room lists and rooms, answered with [`Event::Rooms`]: Exchange's and
    /// Microsoft 365's room lists, or the rooms and equipment a CalDAV server keeps (no lists).
    pub(super) fn rooms(&mut self) {
        let r = (|| -> Result<(Vec<quatrelle_model::scheduling::RoomList>, Vec<quatrelle_model::scheduling::Room>)> {
            if super::dav::looks_for_calendars(&self.acc) {
                return self.dav_rooms().map(|rooms| (Vec::new(), rooms));
            }
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => crate::ews_pim::scheduling::rooms(c),
                Some(Conn::Graph(c)) => crate::graph_pim::scheduling::rooms(c),
                _ => Err(NetError::No("rooms are offered by Exchange, Microsoft 365 and calendar servers".into())),
            }
        })();
        let (lists, rooms, error) = match r {
            Ok((lists, rooms)) => (lists, rooms, None),
            Err(e) => {
                let said = e.to_string();
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.conn = None;
                }
                (Vec::new(), Vec::new(), Some(said))
            }
        };
        self.sink.emit(Event::Rooms { account: self.id(), lists, rooms, error });
    }

    /// The people the directory has for `query`, answered with [`Event::DirectoryPeople`].
    pub(super) fn search_directory(&mut self, query: &str) {
        let r = (|| -> Result<(Vec<quatrelle_model::Addressee>, bool)> {
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => c.search_directory(query),
                _ => Err(NetError::No("only an Exchange account's directory is searched".into())),
            }
        })();
        let (people, more, error) = match r {
            Ok((people, more)) => (people, more, None),
            Err(e) => {
                let said = e.to_string();
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.conn = None;
                }
                (Vec::new(), false, Some(said))
            }
        };
        self.sink.emit(Event::DirectoryPeople { account: self.id(), query: query.to_string(), people, more, error });
    }

    /// The members of a list (a distribution list by its address, a contact group by its item
    /// id), answered with [`Event::ListExpanded`].
    pub(super) fn expand_list(&mut self, address: String, item_id: Option<String>) {
        let r = (|| -> Result<(Vec<quatrelle_model::Addressee>, bool, usize)> {
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => c.expand_list(&address, item_id.as_deref()),
                _ => Err(NetError::No("only an Exchange account's lists are expanded".into())),
            }
        })();
        let (members, more, total, error) = match r {
            Ok((members, more, total)) => (members, more, total, None),
            Err(e) => {
                let said = e.to_string();
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.conn = None;
                }
                (Vec::new(), false, 0, Some(said))
            }
        };
        log::info!("{}: a list expanded: {} members of {total}{}", self.id(), members.len(), if error.is_some() { ", failed" } else { "" });
        self.sink.emit(Event::ListExpanded { account: self.id(), address, item_id, members, more, total, error });
    }

    /// The certificates the address book keeps for these addresses (at most fifty), answered
    /// with [`Event::DirectoryCertificates`].
    pub(super) fn directory_certificates(&mut self, emails: &[String]) {
        let r = (|| -> Result<Vec<(String, Vec<Vec<u8>>)>> {
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => emails.iter().take(50).map(|e| Ok((e.clone(), c.directory_certificates(e)?))).collect(),
                _ => Err(NetError::No("only an Exchange account's address book keeps certificates".into())),
            }
        })();
        let (found, error) = match r {
            Ok(found) => (found, None),
            Err(e) => {
                let said = e.to_string();
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.conn = None;
                }
                (Vec::new(), Some(said))
            }
        };
        log::info!(
            "{}: certificates in the address book for {} of {} addresses",
            self.id(),
            found.iter().filter(|(_, c)| !c.is_empty()).count(),
            emails.len()
        );
        self.sink.emit(Event::DirectoryCertificates { account: self.id(), found, error });
    }

    /// When these people and rooms are busy between `from` and `to`, answered with
    /// [`Event::Availability`].
    pub(super) fn availability(&mut self, emails: &[String], from: i64, to: i64) {
        let r = (|| -> Result<Vec<quatrelle_model::scheduling::Availability>> {
            if emails.is_empty() {
                return Ok(Vec::new());
            }
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => crate::ews_pim::scheduling::availability(c, emails, from, to),
                Some(Conn::Graph(c)) => crate::graph_pim::scheduling::availability(c, emails, from, to),
                _ => Err(NetError::No("availability comes from Exchange and Microsoft 365 accounts".into())),
            }
        })();
        let (people, error) = match r {
            Ok(people) => (people, None),
            // Refused as a whole: each one asked about hears why, so an answer never names
            // anyone it wasn't asked about (two requests can be out for one window).
            Err(e) => {
                let said = e.to_string();
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.conn = None;
                }
                let people = emails
                    .iter()
                    .map(|email| quatrelle_model::scheduling::Availability {
                        email: email.clone(),
                        slots: Vec::new(),
                        error: Some(said.clone()),
                        ..Default::default()
                    })
                    .collect();
                (people, Some(said))
            }
        };
        self.sink.emit(Event::Availability { account: self.id(), from, to, people, error });
    }

    /// What the server says about these recipients before a message from `from` goes, answered
    /// with [`Event::MailTips`].
    pub(super) fn mail_tips(&mut self, from: &str, recipients: &[String], ask: u64) {
        let r = (|| -> Result<Vec<quatrelle_model::scheduling::MailTip>> {
            if recipients.is_empty() {
                return Ok(Vec::new());
            }
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => crate::ews_pim::mailtips::mail_tips(c, from, recipients),
                Some(Conn::Graph(c)) => crate::graph_pim::mailtips::mail_tips(c, recipients),
                _ => Err(NetError::No("MailTips come from Exchange and Microsoft 365 accounts".into())),
            }
        })();
        // In the log either way (counts only, no address): a server that refuses, or says
        // nothing an Outlook beside it shows, is told apart.
        let (tips, error) = match r {
            Ok(tips) => {
                log::info!("MailTips: {} recipients asked, {} with something to tell", recipients.len(), tips.len());
                (tips, None)
            }
            Err(e) => {
                let said = e.to_string();
                log::warn!("MailTips: the question was refused: {said}");
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.conn = None;
                }
                (Vec::new(), Some(said))
            }
        };
        self.sink.emit(Event::MailTips { account: self.id(), ask, tips, error });
    }

    /// The mailbox's own work time, first written over with `set` when the mailbox's is still as
    /// `seen` (an Exchange mailbox's, through EWS; a Microsoft 365 one's, through Graph; any
    /// other account's calendar server's, asked straight away, with no mail connection),
    /// answered with [`Event::WorkTime`]. A server that refuses it, or keeps one that can't be
    /// read, is said as it is; one not reached, or failing for a while (an answer cut short or
    /// not understood, a server error, one too busy), as [`WORK_TIME_UNREACHED`] (tried again with
    /// the next sync, never said to the user). No address nor content of the mailbox in the log.
    pub(super) fn work_time(&mut self, request: u64, set: Option<WorkHours>, seen: Option<WorkHours>) {
        let r = (|| -> Result<(Option<WorkHours>, bool)> {
            if self.acc.ews.is_none() && self.acc.graph.is_none() && super::dav::looks_for_calendars(&self.acc) {
                return self.dav_work_time(set.as_ref(), seen.as_ref());
            }
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => c.work_time(set.as_ref().map(|s| (s, seen.as_ref()))),
                Some(Conn::Graph(c)) => c.work_time(set.as_ref().map(|s| (s, seen.as_ref()))),
                _ => Err(NetError::No(crate::dav::KEEPS_NONE.into())),
            }
        })();
        let (work, written, error) = match r {
            Ok((work, written)) => {
                log::info!("work time: read{}", if written { " and written" } else { "" });
                (work, written, None)
            }
            Err(e) => {
                // An answer understood, or one far longer than a work time: a refusal. One that
                // wasn't understood (`Protocol`: cut short, a proxy's page, a status with no
                // answer) may pass, as a server error does.
                let refused =
                    matches!(e, NetError::No(_) | NetError::Bad(_) | NetError::Refused(_) | NetError::Gone(_)) || crate::http::is_too_big(&e);
                let said = if refused { e.to_string() } else { format!("{WORK_TIME_UNREACHED}: {e}") };
                log::warn!("work time: {said}");
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.conn = None;
                }
                (None, false, Some(said))
            }
        };
        self.sink.emit(Event::WorkTime { account: self.id(), request, work, error, written });
    }

    /// The meeting `item` forwarded to `to` by Microsoft 365 ([`Job::ForwardEvent`]), answered
    /// with [`Event::Sent`] or [`Event::SendFailed`] for `id`, as a message sent is. Only Graph
    /// takes it: on every other server the engine mails the invitation itself.
    pub(super) fn forward_event(&mut self, id: u64, item: &str, to: &[quatrelle_model::EmailAddress]) {
        let r = (|| -> Result<()> {
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Graph(c)) => crate::graph_pim::scheduling::forward(c, item, to),
                _ => Err(NetError::No("only Microsoft 365 forwards a meeting itself".into())),
            }
        })();
        match r {
            Ok(()) => {
                log::info!("a meeting forwarded to {} people", to.len());
                self.sink.emit(Event::Sent { account: self.id(), id });
            }
            Err(e) => {
                let unconfirmed = matches!(e, NetError::Unconfirmed(_));
                let error = e.to_string();
                log::warn!("forwarding a meeting: {error}");
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.conn = None;
                }
                self.sink.emit(Event::SendFailed { account: self.id(), id, error, unconfirmed });
            }
        }
    }
}

/// Whether a job goes on the account's second connection: sending (not over JMAP, whose filing
/// needs the main connection's mailbox ids, and a meeting forwarded by Microsoft 365), automatic
/// replies, what a meeting being written
/// waits on (rooms, free/busy) and the work time, which must not sit behind a long sync; and a
/// colleague's calendar just ticked (on-premises Exchange), which waited behind the sync of
/// everything as the app started and the calendar's own read of every calendar (15 s, 29/10).
pub(super) fn quick_job(j: &Job, acc: &AccountConfig) -> bool {
    match j {
        Job::Send { .. } => acc.pop.is_none() && acc.jmap.is_none(),
        Job::GetVacation { .. } | Job::SetVacation { .. } => acc.pop.is_none(),
        // A calendar server's rooms need no mail connection at all.
        Job::GetRooms { .. } => acc.ews.is_some() || acc.graph.is_some() || dav::looks_for_calendars(acc),
        Job::GetAvailability { .. } | Job::GetMailTips { .. } => acc.ews.is_some() || acc.graph.is_some(),
        // A calendar server's work time needs no mail connection either.
        Job::WorkTime { .. } => acc.ews.is_some() || acc.graph.is_some() || dav::looks_for_calendars(acc),
        Job::ListRecoverable { .. } | Job::RestoreRecoverable { .. } => acc.ews.is_some() || acc.graph.is_some(),
        // A mail folder's needs the folders' ids, which only the main connection keeps.
        Job::FolderPermissions { folder, .. } => {
            (acc.ews.is_some() || acc.graph.is_some() || dav::looks_for_calendars(acc))
                && !matches!(folder, quatrelle_model::job::PermissionFolder::Mail { .. })
        }
        Job::FindSharees { .. } | Job::ShareInvitations { .. } => dav::looks_for_calendars(acc),
        Job::ServerFolderSizes { .. }
        | Job::Delegates { .. }
        | Job::FindCertificates { .. }
        | Job::SearchDirectory { .. }
        | Job::ExpandList { .. } => acc.ews.is_some(),
        Job::Directory { .. } => acc.ews.is_some() || acc.graph.is_some(),
        Job::SyncCalendars { calendars, .. } => acc.ews.is_some() && !calendars.is_empty(),
        // A meeting forwarded is sent as a message is, never behind a long sync.
        Job::ForwardEvent { .. } => acc.graph.is_some(),
        _ => false,
    }
}
