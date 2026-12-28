// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: calendars and address books over CalDAV and CardDAV, and the sites they ask about.

use quatrelle_model::pim::{DavSync, Pim, StoredCard, StoredEvent, StoredNote, StoredTask};

use super::*;

/// The most appointments (and as many contacts, notes, tasks) an account's syncs made that are
/// remembered (the oldest go first).
const STORED_MAX: usize = 500;

/// What an account's syncs put on the server, each with its item there, until the calendars,
/// contacts, notes and tasks as saved show it. The window takes a sync's result in a moment
/// after it's sent, and the next sync may start before, from what was saved: an appointment
/// made by the sync before, then moved, was still new there, and was made a second time
/// (02/11: Outlook showed it on Monday and on Tuesday). So with a new contact, note or task, with
/// a changed note, which Exchange takes as a new item each time (the old one deleted), and with a
/// contact moved, which Exchange gives an item of its own: the next sync deleted nothing and made
/// it again, or no longer found it. Its item is put back on it instead, so the change goes to the
/// item made.
#[derive(Default)]
pub(super) struct Stored {
    events: VecDeque<StoredEvent>,
    cards: VecDeque<StoredCard>,
    notes: VecDeque<StoredNote>,
    tasks: VecDeque<StoredTask>,
}

/// Something a sync puts on the server and [`Stored`] remembers.
trait Pushed: Clone {
    /// The same appointment, contact, note or task.
    fn same(&self, other: &Self) -> bool;
    fn href(&self) -> &str;
    /// As saved, still to send through another item than the one `made`: none yet, or (notes,
    /// made again at each change, and contacts moved) the one the sync before replaced.
    fn behind(&self, made: &Self) -> bool {
        self.href().is_empty() || (self.dirty() && self.made_again() && self.href() != made.href())
    }
    fn dirty(&self) -> bool;
    /// Sent as a new item at each change (a note), or when moved (a contact).
    fn made_again(&self) -> bool {
        false
    }
    /// Given the item made, and where it went.
    fn take_item(&mut self, made: &Self);
    /// How the log names it (no one's name or text).
    fn id(&self) -> &str;
}

impl Pushed for StoredEvent {
    fn same(&self, other: &Self) -> bool {
        self.event.uid == other.event.uid && self.event.recurrence_id == other.event.recurrence_id
    }
    fn href(&self) -> &str {
        &self.href
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn take_item(&mut self, made: &Self) {
        self.href.clone_from(&made.href);
        self.etag.clone_from(&made.etag);
        self.calendar.clone_from(&made.calendar);
    }
    fn id(&self) -> &str {
        &self.event.uid
    }
}

impl Pushed for StoredCard {
    /// Its uid in its address book: another book can have a contact of the same one. An Exchange
    /// contact's is its item's own, whichever book it's in.
    fn same(&self, other: &Self) -> bool {
        self.card.uid == other.card.uid && (self.book == other.book || self.made_again() || other.made_again())
    }
    fn href(&self) -> &str {
        &self.href
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn made_again(&self) -> bool {
        self.href.starts_with("contact:")
    }
    fn take_item(&mut self, made: &Self) {
        self.href.clone_from(&made.href);
        self.etag.clone_from(&made.etag);
        self.book.clone_from(&made.book);
    }
    fn id(&self) -> &str {
        &self.card.uid
    }
}

impl Pushed for StoredNote {
    fn same(&self, other: &Self) -> bool {
        self.note.uid == other.note.uid
    }
    fn href(&self) -> &str {
        &self.href
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn made_again(&self) -> bool {
        self.href.starts_with("note:")
    }
    fn take_item(&mut self, made: &Self) {
        self.href.clone_from(&made.href);
        self.etag.clone_from(&made.etag);
    }
    fn id(&self) -> &str {
        &self.note.uid
    }
}

impl Pushed for StoredTask {
    fn same(&self, other: &Self) -> bool {
        self.task.uid == other.task.uid
    }
    fn href(&self) -> &str {
        &self.href
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn take_item(&mut self, made: &Self) {
        self.href.clone_from(&made.href);
        self.etag.clone_from(&made.etag);
    }
    fn id(&self) -> &str {
        &self.task.uid
    }
}

/// What a sync put on the server, each in place of what an earlier sync put there.
fn record<T: Pushed>(list: &mut VecDeque<T>, pushed: &[T]) {
    for x in pushed.iter().filter(|x| !x.href().is_empty()) {
        list.retain(|e| !e.same(x));
        list.push_back(x.clone());
    }
    while list.len() > STORED_MAX {
        list.pop_front();
    }
}

/// What was saved, each thing made since and still behind there given its item; one saved with
/// its item is no longer remembered.
fn carry<T: Pushed>(list: &mut VecDeque<T>, saved: &mut [T]) {
    list.retain(|x| {
        if saved.iter().any(|e| e.same(x) && e.href() == x.href()) {
            return false;
        }
        for e in saved.iter_mut().filter(|e| e.same(x) && e.behind(x)) {
            log::info!("{}: made on the server by the sync before, not taken in yet: changed there, not made again", e.id());
            e.take_item(x);
        }
        true
    });
}

impl Stored {
    /// What a sync put on the server, each in place of what an earlier sync put there.
    fn record(&mut self, sync: &DavSync) {
        record(&mut self.events, &sync.pushed_events);
        record(&mut self.cards, &sync.pushed_cards);
        record(&mut self.notes, &sync.pushed_notes);
        record(&mut self.tasks, &sync.pushed_tasks);
    }

    /// What was saved, with what the syncs made since and the window hasn't taken in yet.
    fn carry(&mut self, pim: &mut Pim) {
        carry(&mut self.events, &mut pim.events);
        carry(&mut self.cards, &mut pim.cards);
        carry(&mut self.notes, &mut pim.notes);
        carry(&mut self.tasks, &mut pim.tasks);
    }
}

impl Sink {
    /// A sync's result on its way to the window: what it put on the server is remembered.
    pub(super) fn note_stored(&self, e: &Event) {
        if let Event::DavSynced { account, sync } = e
            && !(sync.pushed_events.is_empty() && sync.pushed_cards.is_empty() && sync.pushed_notes.is_empty() && sync.pushed_tasks.is_empty())
            && let Ok(mut stored) = self.stored.lock()
        {
            stored.entry(account.clone()).or_default().record(sync);
        }
    }

    /// An account's calendars as saved, with what its syncs put on the server since.
    fn carry_stored(&self, account: &str, pim: &mut Pim) {
        if let Ok(mut stored) = self.stored.lock()
            && let Some(s) = stored.get_mut(account)
        {
            s.carry(pim);
        }
    }
}

impl Worker {
    /// The account's calendars and address books as the window last kept them, reading what it
    /// last asked for ([`quatrelle_model::pim::PIM_READING_DOC`]), with other people's
    /// appointments it set aside while the calendar isn't shown (a calendar read by its changes
    /// goes on from what's kept of it; one kept in both isn't doubled) and the appointments made
    /// on the server since that it hasn't taken in yet ([`Stored`]).
    pub(super) fn load_pim(&self) -> quatrelle_model::pim::Pim {
        use quatrelle_model::pim::{PARKED_DOC, PIM_DOC, PIM_READING_DOC, PimReading};
        let mut pim: Pim = self.store.load_account_doc(&self.acc.id, PIM_DOC).unwrap_or_default();
        pim.read_as(self.store.load_account_doc::<Option<PimReading>>(&self.acc.id, PIM_READING_DOC).unwrap_or_default());
        // A calendar is kept in one or the other: one the calendar's document has isn't taken from
        // the set-aside one (a copy left there).
        let aside: Vec<StoredEvent> = self.store.load_account_doc(&self.acc.id, PARKED_DOC).unwrap_or_default();
        if !aside.is_empty() {
            let here: std::collections::HashSet<String> = pim.events.iter().map(|e| e.calendar.clone()).collect();
            pim.events.extend(aside.into_iter().filter(|e| !here.contains(&e.calendar)));
        }
        self.sink.carry_stored(&self.acc.id, &mut pim);
        pim
    }

    /// Sync calendars, address books and tasks with the account's CalDAV / CardDAV server
    /// (password accounts: OAuth tokens are for mail only).
    pub(super) fn sync_dav(&mut self) {
        let _at_work = self.at_work();
        self.pim_synced();
        // Exchange Online: its calendars, contacts and tasks through Graph.
        if let Some(Conn::Graph(c)) = &self.conn {
            let pim = self.load_pim();
            // Signed in without To Do's permission (a refresh fell back): To Do's refusals keep
            // their changes waiting for the next sign-in.
            let without_tasks = self.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner).without_tasks;
            match crate::graph_pim::sync_as(c, &pim, now(), without_tasks) {
                Ok(sync) => self.sink.emit(Event::DavSynced { account: self.id(), sync: Box::new(sync) }),
                Err(e) => log::info!("{}: calendars, contacts and tasks: {e}", self.acc.id),
            }
            // The categories the mailbox offers, with their colours.
            match crate::graph::master_categories(c) {
                Ok(categories) if !categories.is_empty() => self.sink.emit(Event::Categories { account: self.id(), categories }),
                Ok(_) => {}
                Err(e) => log::info!("{}: the category list: {e}", self.acc.id),
            }
            return;
        }
        // On-premises Exchange: its calendar and contacts through EWS.
        if let Some(Conn::Ews(c)) = &self.conn {
            let pim = self.load_pim();
            match crate::ews_pim::sync(c, &pim, now()) {
                Ok(sync) => self.sink.emit(Event::DavSynced { account: self.id(), sync: Box::new(sync) }),
                Err(e) => log::info!("{}: calendars, contacts and tasks: {e}", self.acc.id),
            }
            // The categories Outlook offers, with its colours.
            match crate::ews_pim::master_categories(c) {
                Ok(categories) if !categories.is_empty() => self.sink.emit(Event::Categories { account: self.id(), categories }),
                Ok(_) => {}
                Err(e) => log::info!("{}: the category list: {e}", self.acc.id),
            }
            return;
        }
        // A site to allow first: nothing until the next start.
        if !looks_for_calendars(&self.acc) || self.dav_waits {
            return;
        }
        // The homes saved in the account's PIM doc are trusted: the password has gone there.
        let pim = self.load_pim();
        for home in [&pim.caldav_home, &pim.carddav_home].into_iter().flatten() {
            crate::stream::seen::watch_url(&self.acc.id, quatrelle_model::job::ServerRole::Dav, home);
        }
        let user = if self.acc.username.is_empty() { self.acc.email.clone() } else { self.acc.username.clone() };
        let dav = match dav_session(&self.auth, &user, &self.acc, &pim) {
            Ok(dav) => dav,
            Err(e) => return self.dav_done(Err(e)),
        };
        let host = self.acc.pop.as_ref().map_or(self.acc.imap.host.as_str(), |p| p.host.as_str());
        let me = crate::dav::Me { email: &self.acc.email, username: &self.acc.username };
        let done = crate::dav::sync_as(&dav, me, host, &pim, now(), system_zone());
        self.dav_done(done);
    }

    /// A session with the account's calendar and contacts server, signed in as a sync is.
    pub(super) fn dav_signed_in(&self, pim: &Pim) -> Result<crate::dav::Dav> {
        let user = if self.acc.username.is_empty() { &self.acc.email } else { &self.acc.username };
        dav_session(&self.auth, user, &self.acc, pim)
    }

    /// The rooms and equipment the account's CalDAV server lists, from the calendars' home
    /// found before (none where none was), signed in as a sync is.
    pub(super) fn dav_rooms(&self) -> Result<Vec<quatrelle_model::scheduling::Room>> {
        let pim: Pim = self.store.load_account_doc(&self.acc.id, quatrelle_model::pim::PIM_DOC).unwrap_or_default();
        let Some(home) = pim.caldav_home.clone().filter(|h| !h.is_empty()) else { return Ok(Vec::new()) };
        let user = if self.acc.username.is_empty() { self.acc.email.clone() } else { self.acc.username.clone() };
        dav_session(&self.auth, &user, &self.acc, &pim)?.rooms(&home)
    }

    /// The work time the account's CalDAV server keeps on the user's inbox (RFC 7953), first set
    /// to `set` when given and the server's is still as `seen` ([`crate::dav::Dav::keep_work_time`]),
    /// signed in as a sync is. An inbox or a principal the server names elsewhere has nothing
    /// sent to it, and is said; a server that refused to keep one isn't asked to again.
    pub(super) fn dav_work_time(
        &mut self,
        set: Option<&quatrelle_model::pim::work_hours::WorkHours>,
        seen: Option<&quatrelle_model::pim::work_hours::WorkHours>,
    ) -> Result<(Option<quatrelle_model::pim::work_hours::WorkHours>, bool)> {
        let pim: Pim = self.store.load_account_doc(&self.acc.id, quatrelle_model::pim::PIM_DOC).unwrap_or_default();
        let Some(home) = pim.caldav_home.clone().filter(|h| !h.is_empty()) else { return Err(NetError::No(crate::dav::KEEPS_NONE.into())) };
        let user = if self.acc.username.is_empty() { self.acc.email.clone() } else { self.acc.username.clone() };
        let dav = dav_session(&self.auth, &user, &self.acc, &pim)?;
        dav.keep_work_time(&home, set, seen, &mut self.dav_work_refused, now()).map_err(|e| match e {
            NetError::Untrusted { .. } => NetError::No(WORK_TIME_ELSEWHERE.into()),
            e => e,
        })
    }

    /// What the server told of in the account's own calendar or contacts (on-premises Exchange):
    /// those two read by their changes alone, a few requests on the connection new mail comes on,
    /// not the whole sync (a real calendar's few hundred appointments, 3 to 6 s, at each change, 06/11). The
    /// tasks told of meanwhile wait for their own read.
    pub(super) fn sync_pim_changes(&mut self) {
        let _at_work = self.at_work();
        self.pim_changes_synced();
        let Some(Conn::Ews(c)) = &self.conn else { return self.sync_dav() };
        let pim = self.load_pim();
        match crate::ews_pim::sync_changes(c, &pim, now()) {
            Ok(sync) => self.sink.emit(Event::DavSynced { account: self.id(), sync: Box::new(sync) }),
            Err(e) => log::info!("{}: the calendar's and contacts' changes: {e}", self.acc.id),
        }
    }

    /// The calendars' and contacts' pass after a full sync, unless the worker was told to stop
    /// meanwhile: it would run under the settings it started with, a site just removed among them.
    pub(super) fn pim_pass(&mut self, rx: &Receiver<Job>) {
        self.drain(rx);
        if !self.closed {
            self.sync_dav();
        }
    }

    /// A CalDAV / CardDAV sync's result: merged, and a site it stopped at asked about (once).
    pub(super) fn dav_done(&mut self, done: Result<quatrelle_model::pim::DavSync>) {
        match done {
            Ok(sync) => {
                let untrusted = sync.untrusted.clone();
                self.sink.emit(Event::DavSynced { account: self.id(), sync: Box::new(sync) });
                if let Some(site) = untrusted {
                    log::info!("{}: a calendar or address book waits for {site} to be allowed", self.acc.id);
                    self.ask_trust(site);
                }
            }
            Err(NetError::Untrusted { site }) => {
                log::info!("{}: calendars and contacts wait for {site} to be allowed", self.acc.id);
                self.dav_waits = true;
                self.ask_trust(site);
            }
            Err(e) => {
                log::info!("{}: calendars, contacts and tasks: {e}", self.acc.id);
                if e.is_refused_sign_in() {
                    self.notice(format!("calendars, contacts and tasks: {e}"));
                }
            }
        }
    }

    fn ask_trust(&mut self, site: String) {
        if self.dav_asked.insert(site.clone()) {
            self.sink.emit(Event::TrustAsked { account: self.id(), site });
        }
    }

    /// One of an appointment's files left on the server, fetched as it's opened (R25): from
    /// Exchange by its attachment id, from Microsoft 365 by its attachment's path.
    pub(super) fn fetch_event_file(&mut self, reference: &str, ask: u64) {
        let r = (|| -> Result<Vec<u8>> {
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => crate::ews_pim::attachment(c, reference),
                Some(Conn::Graph(c)) => crate::graph_pim::attachment(c, reference),
                _ => Err(NetError::No("this server keeps no appointments' files".into())),
            }
        })();
        let (data, error) = match r {
            Ok(data) => (data, None),
            Err(e) => {
                let said = e.to_string();
                // The connection lost or the sign-in refused is the account's, as for a picture.
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.failed(e);
                }
                (Vec::new(), Some(said))
            }
        };
        match &error {
            Some(e) => log::info!("{}: an appointment's file not fetched ({e})", self.acc.id),
            None => log::info!("{}: an appointment's file fetched, {} bytes", self.acc.id, data.len()),
        }
        self.sink.emit(Event::EventFile { ask, data, error });
    }
}

/// Said of a calendar server that named another server (or a site the account doesn't trust)
/// for the work time.
const WORK_TIME_ELSEWHERE: &str = "the calendar server named another server for the work time: nothing was sent there";

/// Whether an account's calendars are looked for over CalDAV and CardDAV: OAuth tokens are for
/// mail only, Exchange has its own way, and Google's take no password.
pub(super) fn looks_for_calendars(acc: &AccountConfig) -> bool {
    acc.oauth.is_none() && acc.ews.is_none() && !quatrelle_model::google_mailbox(&acc.imap.host, &acc.smtp.host)
}

/// A CalDAV and CardDAV session for the account, which keeps the password sealed: the password is
/// in clear only while the session is made, not while it is used. An error if it can't be read.
fn dav_session(auth: &Mutex<Auth>, user: &str, acc: &AccountConfig, pim: &Pim) -> Result<crate::dav::Dav> {
    let password = auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner).secret_copy()?;
    #[cfg(test)]
    super::CLEAR_BLOCKS.lock().unwrap().push((acc.id.clone(), password.as_ptr() as usize, password.len()));
    Ok(crate::dav::Dav::for_account(user, &password, acc, pim))
}

/// The system's time zone, for calendar times written without one (`UTC` when it can't say).
fn system_zone() -> quatrelle_model::zone::Zone {
    crate::system_zone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The session keeps the password sealed and lets the clear copy go as soon as it is made: the
    /// block that held it is wiped when the session is handed back, for the whole of the sync.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_dav_session_leaves_no_clear_password_behind() {
        use std::os::unix::fs::FileExt;

        use quatrelle_shield::Sealed;

        const ID: &str = "z211";
        const MARKER: &str = "Qm4rXs8LpA2vNc6TgYb9HdKj3WeZf7UoRi1VtEyBnMxCaPlOhDsGqFkJwI";
        let auth = Auth::held(MARKER, None);
        let acc = AccountConfig { id: ID.into(), email: "me@studio.example".into(), ..Default::default() };
        let dav = dav_session(&auth, "me", &acc, &Pim::default()).unwrap();
        let (_, addr, len) = super::super::CLEAR_BLOCKS.lock().unwrap().iter().find(|(id, ..)| id == ID).cloned().unwrap();
        let mut block = vec![0u8; len];
        std::fs::File::open("/proc/self/mem").unwrap().read_at(&mut block, addr as u64).unwrap();
        assert!(!String::from_utf8_lossy(&block).contains(&MARKER[16..48]), "the password is still in clear after the session was made");
        drop(dav);
        // One that can't be read makes no session.
        let damaged = Arc::new(Mutex::new(Auth { secret: Sealed::damaged(12), access: None, discovery: None, without_tasks: false, account: None }));
        assert!(matches!(dav_session(&damaged, "me", &acc, &Pim::default()), Err(NetError::No(_))));
    }

    #[test]
    fn calendars_are_looked_for_only_where_a_password_can_find_them() {
        let at = |host: &str| {
            let mut a = AccountConfig::default();
            a.imap.host = host.into();
            a
        };
        assert!(looks_for_calendars(&at("imap.fastmail.com")));
        assert!(!looks_for_calendars(&at("imap.gmail.com")));
        assert!(!looks_for_calendars(&AccountConfig { oauth: Some("microsoft".into()), ..at("imap.fastmail.com") }));
        assert!(!looks_for_calendars(&AccountConfig { ews: Some("https://mail.example/EWS/Exchange.asmx".into()), ..at("mail.example") }));
    }

    /// A contact made by the sync before, not taken in by the window yet, gives its item to that
    /// contact alone: not to one of the same uid still to be made in another book, which would then
    /// be written over it. On Exchange, whose uid is the item's own, a contact moved meanwhile is
    /// still the same.
    #[test]
    fn a_contact_made_gives_its_item_to_no_other() {
        use quatrelle_model::vcard::Card;
        let card = |book: &str, href: &str| StoredCard {
            book: book.into(),
            href: href.into(),
            card: Card { uid: "ana-1".into(), ..Default::default() },
            dirty: true,
            ..Default::default()
        };
        let hrefs = |saved: &[StoredCard]| saved.iter().map(|c| c.href.clone()).collect::<Vec<_>>();
        let mut list = VecDeque::new();
        record(&mut list, &[card("/a/", "/a/ana-1.vcf")]);
        let mut saved = [card("/b/", ""), card("/a/", "")];
        carry(&mut list, &mut saved);
        assert_eq!(hrefs(&saved), ["", "/a/ana-1.vcf"]);
        let mut list = VecDeque::new();
        record(&mut list, &[card("ews:book:F1", "contact:C9")]);
        let mut saved = [card("ews:contacts", "contact:C1")];
        carry(&mut list, &mut saved);
        assert_eq!(hrefs(&saved), ["contact:C9"]);
    }
}
