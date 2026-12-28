// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An in-memory Microsoft Graph mail API on localhost, for tests: mail folders (well-known
//! names, children, paging), messages (list, get, patch, move, delete, `$value`, made from
//! MIME), `sendMail`, mailbox settings and JSON batches, with a bearer token.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::Stop;

use serde_json::{Value, json};

pub const TOKEN: &str = "test-token";
const ROOT: &str = "root";

#[derive(Clone, Debug)]
pub struct Fo {
    pub id: String,
    pub name: String,
    pub parent: String,
    /// The well-known name (`inbox`, `sentitems`…).
    pub known: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Msg {
    pub id: String,
    pub folder: String,
    pub raw: Vec<u8>,
    pub read: bool,
    pub flagged: bool,
    /// Its follow-up marked complete (`flagStatus` "complete"), and when (`completedDateTime`'s
    /// `dateTime`, in UTC; empty: not said).
    pub complete: Option<String>,
    /// Its follow-up's start and due dates (`flag.startDateTime`, `flag.dueDateTime`), in UTC.
    /// Graph has no reminder on a flag.
    pub start: Option<String>,
    pub due: Option<String>,
    /// The last thing done with it, as Exchange keeps it: `PidTagLastVerbExecuted` (`Integer
    /// 0x1081`), `PidTagLastVerbExecutionTime` (`SystemTime 0x1082`), `PidTagIconIndex`
    /// (`Integer 0x1080`); given only when asked for (`$expand`).
    pub verb: Option<String>,
    pub verb_time: Option<String>,
    pub icon: Option<String>,
    /// `PidTagMessageClass` (`String 0x001A`), given with the icon when asked for.
    pub class: Option<String>,
    pub draft: bool,
    pub received: String,
    /// The voting buttons (`PidLidVerbStream`), when it has some.
    pub voting: Vec<u8>,
    /// The choice a vote carries (`PidLidVerbResponse`).
    pub vote: String,
    /// Its categories by name (`categories`), and whether it's in Other
    /// (`inferenceClassification`): given only when asked for (`$select`).
    pub categories: Vec<String>,
    pub other: bool,
}

#[derive(Default)]
pub struct Data {
    pub folders: Vec<Fo>,
    pub messages: Vec<Msg>,
    /// Mail deleted (`DELETE`): in Recoverable Items (`recoverableitemsdeletions`), until moved
    /// back or purged (`permanentDelete`).
    pub recoverable: Vec<Msg>,
    /// MIME sources handed to `sendMail`.
    pub sent: Vec<Vec<u8>>,
    /// The next messages handed to `sendMail` are sent, then the connection closed before the
    /// answer, this many times.
    pub sends_cut: usize,
    /// The next messages made in a folder from their fields (`POST …/mailFolders/{id}/messages`)
    /// or copied into one (`POST …/messages/{id}/copy`)
    /// are made, then the connection closed before the answer, this many times.
    pub files_cut: usize,
    /// The next messages made in a folder from their fields are lost on the way, this many: none
    /// is made, the connection closes, and the server is [`Data::down`] from there on.
    pub files_lost: usize,
    /// A message made in a folder from its fields is kept without its last file, and said made.
    pub files_dropped: bool,
    /// The files put in messages after they were made, one request or one session each, and what
    /// a test scripts on them (`filing.rs`).
    pub filing: filing::Filing,
    /// Every request is closed on, unanswered and not done (the network gone), until put back.
    pub down: bool,
    /// That many of them are answered before those that are cut.
    pub cut_skips: usize,
    /// Once this many more messages are made in a folder from their fields, the others are
    /// refused (HTTP 507).
    pub quota_after: Option<usize>,
    /// The next To Do tasks made (`POST /me/todo/lists/{id}/tasks`) are made, then the connection
    /// closed before the answer, this many times.
    pub tasks_post_cut: usize,
    /// The next meeting answers (`accept`, `tentativelyAccept`, `decline`) are taken, then the
    /// connection closed before the answer, this many times.
    pub answers_cut: usize,
    /// To Do tasks are made with an id past the bound (600 bytes).
    pub huge_task_id: bool,
    /// Votes sent: (subject, choice).
    pub votes: Vec<(String, String)>,
    pub replies: Value,
    /// The mailbox's own `workingHours` as Graph keeps them; Graph's first ones while null
    /// ([`Data::own_working_hours`]).
    pub working_hours: Value,
    /// Calendars (id, name), events (with a `calendar` field) and contacts, as Graph has them.
    pub calendars: Vec<(String, String)>,
    /// Calendars of `calendars` someone else owns, shared with the account: (id, owner's address).
    /// The others are the account's (`me@contoso.example`).
    pub calendar_owners: Vec<(String, String)>,
    /// How the mailbox sorts its mail: its categories, Focused and Other (`sorting.rs`).
    pub sorting: sorting::Sorting,
    /// `/me/calendarGroups` fails (HTTP 500).
    pub groups_refused: bool,
    pub events: Vec<Value>,
    /// The body of each `PATCH` of one of this mailbox's own events, with the event's id.
    pub event_patches: Vec<(String, Value)>,
    pub contacts: Vec<Value>,
    /// Contacts that carry a picture (their id), as Outlook's do.
    pub contact_photos: Vec<String>,
    /// Microsoft To Do task lists (id, name) and their tasks (each with a `list` field).
    pub task_lists: Vec<(String, String)>,
    /// The lists of `task_lists` the account doesn't own (shared with it: `isOwner: false`).
    pub not_owned: Vec<String>,
    /// The lists To Do makes itself, by their `wellknownListName` (`defaultList`,
    /// `flaggedEmails`): (list id, that name). Any other is `none`.
    pub well_known_lists: Vec<(String, String)>,
    pub tasks: Vec<Value>,
    /// Microsoft refuses the To Do endpoints because the token lacks `Tasks.ReadWrite`.
    pub tasks_forbidden: bool,
    /// Calendar discovery fails before To Do writes can be acknowledged.
    pub calendars_forbidden: bool,
    /// Every request, as `METHOD path`.
    pub calls: Vec<String>,
    /// The signed-in Microsoft account has no mailbox.
    pub no_mailbox: bool,
    /// Requests refused with a 403 (access denied): those whose `METHOD path` contains one of these.
    pub forbid: Vec<String>,
    /// File a sent message's copy in Sent Items a moment after `sendMail`, as Graph does.
    pub file_late: bool,
    /// Each listing of a folder's messages (`GET …/messages…`, delta queries included) takes
    /// this long, as on a big mailbox.
    pub mail_slow: Option<std::time::Duration>,
    /// Other people whose calendars are shared with this account: (address, may edit). Their
    /// events have `calendar` = `user:<address>`.
    pub others: Vec<(String, bool)>,
    /// Other mailboxes this account may open (shared, or as a delegate), reached under
    /// `/users/<address>`; their folders hang under `root-<address>`.
    pub shared: Vec<String>,
    /// Other mailboxes refused under `/users/<address>/…` with this status: 404 as Graph answers
    /// an address no one has (`ErrorInvalidUser`), any other as a request it won't take.
    pub users_refused: Vec<(String, u16)>,
    /// Whose mailbox the request being answered is about (`None`: `/me`).
    ctx: Option<String>,
    /// The user's calendar groups: (id, name, the calendars in it).
    pub groups: Vec<(String, String, Vec<String>)>,
    /// Calendars shared with the user and kept only in a group: (id, name, owner, may edit).
    pub group_calendars: Vec<(String, String, String, bool)>,
    /// Messages whose source can't be had (the server fails on it).
    pub unreadable: Vec<String>,
    /// A received message's subject isn't changed, answered with this status: 403 without a
    /// permission an administrator grants (from 31 December 2026), 400 as Microsoft's reference
    /// has it (updatable only on a draft).
    pub subject_refused: Option<u16>,
    /// So many changes to messages are answered 412, as when each is being changed there too.
    pub patch_conflicts: u32,
    /// A message's text first (`$expand=attachments`) is refused with this status.
    pub text_status: Option<u16>,
    /// Messages that are meeting invitations: Graph types them `eventMessage`, unasked.
    pub invitations: Vec<String>,
    /// Those that came to a delegate (`isDelegated`).
    pub delegated: Vec<String>,
    /// Per-batch concurrency cap: entries past this index get a 429 with Retry-After.
    pub at_once: Option<usize>,
    /// Number of upcoming top-level requests to refuse with 429.
    pub throttle: u32,
    /// What asking for these messages answers: this status, or nothing at all when it's 0 (a
    /// `$batch` answer that leaves one out).
    pub unsaid: Vec<(String, u16)>,
    /// Room lists (name, address) and rooms (name, address, the list's address), as the
    /// directory has them; `places_refused`: the Places API is refused (no `Place.Read.All`),
    /// so only the older `findRoomLists`/`findRooms` answer.
    pub room_lists: Vec<(String, String)>,
    pub rooms: Vec<(String, String, String)>,
    pub places_refused: bool,
    /// Busy stretches besides the calendars' events: (address, start, end, status, subject).
    pub busy: Vec<(String, String, String, String, String)>,
    /// Mailboxes whose free/busy this account may not read.
    pub no_freebusy: Vec<String>,
    /// The Inbox's rules (`messageRules`), as Graph keeps them, each with its `id`; and how many
    /// were made, which names the next one.
    pub message_rules: Vec<Value>,
    /// Whom its calendars are shared with (`sharing`).
    pub sharing: sharing::Sharing,
    pub message_rules_made: usize,
    /// The rule of this name is refused, made or changed, as one with a value Graph won't take.
    pub message_rule_refused: Option<String>,
    /// The `getSchedule` bodies seen.
    pub schedule_asked: Vec<Value>,
    /// A colleague's `workingHours`, as `getSchedule` gives it beside their free/busy time, by address.
    pub schedule_hours: Vec<(String, Value)>,
    /// What Graph says about recipients (`getMailTips`), by address.
    pub mail_tips: Vec<quatrelle_model::scheduling::MailTip>,
    /// The `getMailTips` bodies seen.
    pub mail_tips_asked: Vec<Value>,
    /// The one bearer token taken, when not [`TOKEN`] (a test renews it as tokens expire).
    pub token: Option<String>,
    /// How long a request for a message's source (`$value`) waits before its token is checked:
    /// what a sync saves before it asks for the sources is seen while the sync goes on.
    pub source_delay: std::time::Duration,
    /// The first request whose first line holds a text, held unanswered until the test lets it
    /// go, its token looked at after ([`crate::fake::Hold::on`]).
    #[cfg(test)]
    pub hold_on: Option<crate::fake::Hold>,
    /// Set per request from its `Prefer` header; without `IdType="ImmutableId"` message ids
    /// are returned in the other (prefixed) form.
    asked_immutable: bool,
    /// Set per request: its `$expand` names the last verb (`0x1081`).
    pub(super) asked_verbs: bool,
    /// Set per request: its `$expand` names the message class (`0x001A`).
    pub(super) asked_kinds: bool,
    /// The request asks what choice a vote carries.
    pub(super) asked_votes: bool,
    /// A request whose `$expand` names the message class is refused (HTTP 400), as a server that
    /// takes no filter so long would.
    pub refuse_kinds: bool,
    /// A request whose `$expand` names the choice of a vote is refused so, the shorter ones taken.
    pub refuse_votes: bool,
    /// A folder's messages listed at most this many a page (`None`: all of `$top` at once), the
    /// rest through `@odata.nextLink`.
    pub page_messages: Option<usize>,
    /// The files of the messages aren't listed (`$expand=attachments`) with a search: a 400.
    pub no_files_with_a_search: bool,
    /// Teams (chats, their messages, shared files); `None`: the fake answers no Teams route.
    pub(crate) teams: Option<FakeTeams>,
    /// A series' occurrences, as `/me/events/{id}/instances` lists them: (series id, its
    /// occurrences' `{id, start}`, and `originalStart` when given). One of `"type": "exception"
    /// (changed on its own) is among its master's `exceptionOccurrences` too.
    pub instances: Vec<(String, Vec<Value>)>,
    /// A series' occurrences it has lost (deleted), as its master names them when asked for it
    /// by its id (`cancelledOccurrences`): (series id, `OID.<series>.<day>`).
    pub cancelled: Vec<(String, String)>,
    /// A series' master asked for with its changed occurrences (`$expand=exceptionOccurrences`)
    /// is answered with this status, as a server failing on it (HTTP 500, 503).
    pub series_refused: Option<u16>,
    /// Meetings answered on the server (`accept`, `tentativelyAccept` or `decline`, the event's
    /// or occurrence's id, the request's body).
    pub answered: Vec<(String, String, Value)>,
    /// Meetings forwarded by the server (`forward`): the event's or occurrence's id, the
    /// request's body.
    pub forwards: Vec<(String, Value)>,
    /// Reminders answered (issue #40): (`dismissReminder` or `snoozeReminder`, the event's or
    /// occurrence's id, the request's body).
    pub reminders: Vec<(String, String, Value)>,
    late: Vec<(std::time::Instant, Vec<u8>)>,
    /// Delta queries ([`delta`]): what each round saw, by its token; the pages of rounds being
    /// read. The next delta link asked is answered 410 Gone (Graph forgot it), once; every delta
    /// query is refused (a server without them).
    delta_seen: Vec<delta::Seen>,
    delta_pages: Vec<(Vec<Value>, String)>,
    pub delta_gone: bool,
    /// The status that forgotten link is answered with, when not 410 (another 40X, as
    /// Microsoft's documentation allows).
    pub delta_gone_status: Option<u16>,
    pub delta_refused: bool,
    /// The pages of delta rounds this far into them (in messages) are answered 500.
    pub delta_stops_at: Option<usize>,
    /// Run once, when a sync has both listed the folder and begun a delta round, before the
    /// request being answered sees the data: what a test changes between the listing and the
    /// round (whichever comes second).
    pub on_second_phase: Option<Box<dyn FnOnce(&mut Data) + Send>>,
    saw_listing: bool,
    saw_delta: bool,
    /// This many extra messages said gone (`@removed`) in each delta round: a round bigger than
    /// the client's bound.
    pub delta_flood: usize,
    /// The `Prefer` header of the request being answered (a delta round's page size).
    cur_prefer: String,
    /// Messages sent for later (Delay Delivery), held in the Outbox until their time, and what
    /// a test scripts on them (`deferred.rs`).
    pub deferred: deferred::Deferred,
    /// What drafts were given before they were sent (`options.rs`).
    pub options: options::Options,
    next: u32,
}

impl Data {
    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    /// A folder of another mailbox (`parent` `None`: at its top).
    pub fn shared_folder(&mut self, owner: &str, name: &str, parent: Option<&str>, known: Option<&str>) -> String {
        let top = format!("root-{owner}");
        self.folder(name, Some(parent.unwrap_or(&top)), known)
    }

    /// Whose mailbox a folder is in (`None`: this account's).
    /// The answer refusing another mailbox (`who`, in lower case) asked for under
    /// `/users/<address>/…`: one scripted ([`Data::users_refused`]), or one not shared with this
    /// account (403); `None` when it may be opened.
    fn refused_user(&self, who: &str) -> Option<(u16, Vec<u8>, &'static str)> {
        let (status, code, message) = match self.users_refused.iter().find(|(a, _)| a.eq_ignore_ascii_case(who)) {
            Some((_, 404)) => (404, "ErrorInvalidUser", format!("The requested user '{who}' is invalid.")),
            Some((_, status)) => (*status, "ErrorInvalidRequest", "The request can't be served.".to_string()),
            None if !self.shared.iter().any(|s| s == who) => (403, "ErrorAccessDenied", "Access is denied.".to_string()),
            None => return None,
        };
        Some((status, json!({"error": {"code": code, "message": message}}).to_string().into_bytes(), "application/json"))
    }

    fn owner_of(&self, folder: &str) -> Option<String> {
        let mut at = folder.to_string();
        for _ in 0..32 {
            if let Some(o) = at.strip_prefix("root-") {
                return Some(o.to_string());
            }
            at = self.folders.iter().find(|f| f.id == at)?.parent.clone();
        }
        None
    }

    /// The top of the mailbox being answered for.
    fn top(&self) -> String {
        self.ctx.as_ref().map_or_else(|| ROOT.to_string(), |o| format!("root-{o}"))
    }

    pub fn folder(&mut self, name: &str, parent: Option<&str>, known: Option<&str>) -> String {
        let id = self.id("F");
        self.folders.push(Fo { id: id.clone(), name: name.into(), parent: parent.unwrap_or(ROOT).into(), known: known.map(str::to_string) });
        id
    }

    pub fn deliver(&mut self, folder: &str, raw: &[u8], read: bool, received: &str) -> String {
        let id = self.id("M");
        self.messages.push(Msg {
            id: id.clone(),
            folder: folder.into(),
            raw: raw.to_vec(),
            read,
            flagged: false,
            complete: None,
            start: None,
            due: None,
            verb: None,
            verb_time: None,
            icon: None,
            class: None,
            draft: false,
            received: received.into(),
            voting: Vec::new(),
            vote: String::new(),
            categories: Vec::new(),
            other: false,
        });
        id
    }

    pub fn message(&self, id: &str) -> Option<&Msg> {
        let id = plain_id(id);
        self.messages.iter().find(|m| m.id == id)
    }

    pub fn by_name(&self, name: &str) -> Option<&Fo> {
        self.folders.iter().find(|f| f.name == name)
    }

    /// A folder by id or well-known name, in the mailbox being answered for.
    fn resolve(&self, id: &str) -> Option<String> {
        self.folders.iter().find(|f| (f.id == id || f.known.as_deref() == Some(id)) && self.owner_of(&f.id) == self.ctx).map(|f| f.id.clone())
    }

    fn folder_json(&self, f: &Fo) -> Value {
        let inside: Vec<&Msg> = self.messages.iter().filter(|m| m.folder == f.id).collect();
        json!({
            "id": f.id, "displayName": f.name, "parentFolderId": f.parent,
            "childFolderCount": self.folders.iter().filter(|c| c.parent == f.id).count(),
            "totalItemCount": inside.len(), "unreadItemCount": inside.iter().filter(|m| !m.read).count(),
        })
    }

    fn message_json(&self, m: &Msg) -> Value {
        let p = quatrelle_mime::parse(&m.raw);
        let addr = |a: &quatrelle_model::EmailAddress| json!({"emailAddress": {"name": a.name, "address": a.email}});
        let mut flag = match (&m.complete, m.flagged) {
            (_, true) => json!({"flagStatus": "flagged"}),
            (Some(t), false) if !t.is_empty() => json!({"flagStatus": "complete", "completedDateTime": {"dateTime": t, "timeZone": "UTC"}}),
            (Some(_), false) => json!({"flagStatus": "complete"}),
            (None, false) => json!({"flagStatus": "notFlagged"}),
        };
        // Its dates, when it has them; null is what Graph says for none.
        let time = |t: &Option<String>| match t {
            Some(t) if !t.is_empty() => json!({"dateTime": t, "timeZone": "UTC"}),
            _ => Value::Null,
        };
        flag["startDateTime"] = time(&m.start);
        flag["dueDateTime"] = time(&m.due);
        let mut v = json!({
            "id": if self.asked_immutable { m.id.clone() } else { format!("{REGULAR}{}", m.id) }, "parentFolderId": m.folder, "isRead": m.read, "isDraft": m.draft,
            "flag": flag,
            "subject": p.as_ref().map(|p| p.subject.clone()),
            "from": p.as_ref().map(|p| addr(&p.from)),
            "toRecipients": p.as_ref().map(|p| p.to.iter().map(addr).collect::<Vec<_>>()),
            "ccRecipients": [],
            "receivedDateTime": m.received,
            "bodyPreview": p.as_ref().map(|p| p.text.chars().take(60).collect::<String>()),
            "hasAttachments": p.as_ref().is_some_and(|p| !p.attachments.is_empty()),
            "internetMessageId": p.as_ref().map(|p| format!("<{}>", p.message_id)),
        });
        if let Some(p) = p.as_ref().filter(|p| p.date > 0) {
            v["sentDateTime"] = json!(crate::graph::utc(p.date));
        }
        if self.invitations.contains(&m.id) {
            v["@odata.type"] = json!("#microsoft.graph.eventMessage");
            v["isDelegated"] = json!(self.delegated.contains(&m.id));
        }
        self.sorting_json(m, &mut v);
        let mut props = Vec::new();
        if !m.voting.is_empty() {
            props.push(json!({"id": "Binary {00062008-0000-0000-c000-000000000046} Id 0x8520", "value": crate::imap::base64(&m.voting)}));
        }
        if self.asked_votes && !m.vote.is_empty() {
            props.push(json!({"id": "String {00062008-0000-0000-c000-000000000046} Id 0x8524", "value": m.vote}));
        }
        if self.asked_verbs {
            for (id, value) in [("Integer 0x1081", &m.verb), ("SystemTime 0x1082", &m.verb_time)] {
                if let Some(value) = value {
                    props.push(json!({"id": id, "value": value}));
                }
            }
        }
        if self.asked_kinds {
            for (id, value) in [("String 0x001A", &m.class), ("Integer 0x1080", &m.icon)] {
                if let Some(value) = value {
                    props.push(json!({"id": id, "value": value}));
                }
            }
        }
        props.extend(self.deferred_property(&m.id));
        props.extend(self.options_properties(m));
        if !props.is_empty() {
            v["singleValueExtendedProperties"] = json!(props);
        }
        v
    }
}

/// A message's header lines, as Graph's `internetMessageHeaders` gives them.
fn header_lines(raw: &[u8]) -> Value {
    let text = String::from_utf8_lossy(raw);
    let head = text.split("\r\n\r\n").next().unwrap_or_default().replace("\r\n ", " ").replace("\r\n\t", " ");
    let lines: Vec<Value> =
        head.split("\r\n").filter_map(|l| l.split_once(':')).map(|(name, value)| json!({"name": name.trim(), "value": value.trim()})).collect();
    json!(lines)
}

/// A `$filter` condition `receivedDateTime ge <ISO 8601 UTC time>`: the time in Unix seconds
/// (`Some(None)`: that condition, with a time Graph wouldn't take; `None`: another condition).
fn received_since(cond: &str) -> Option<Option<i64>> {
    match cond.split_whitespace().collect::<Vec<_>>().as_slice() {
        [name, op, at] if name.eq_ignore_ascii_case("receivedDateTime") && op.eq_ignore_ascii_case("ge") => {
            Some(at.strip_suffix('Z').filter(|t| t.len() >= 19).and_then(|_| quatrelle_jmap::utc_date(at)))
        }
        _ => None,
    }
}

/// Whether a message meets a KQL (Graph's `$search`) or AQS (EWS's `QueryString`) query, as
/// far as Quatrelle writes them: words and `"phrases"`, `from:` `to:` `subject:` `body:`, `NOT`;
/// a word as a part of what's searched, case aside. `attachment:` as Exchange's index has it:
/// in the names of the files and in what they hold.
pub(crate) fn words_match(query: &str, raw: &[u8]) -> bool {
    let p = quatrelle_mime::parse(raw);
    let field = |f: &str| -> String {
        let Some(p) = &p else { return String::new() };
        let addr = |a: &quatrelle_model::EmailAddress| format!("{} {}", a.name, a.email);
        match f {
            "from" => addr(&p.from),
            "to" => p.to.iter().map(addr).collect::<Vec<_>>().join(" "),
            "subject" => p.subject.clone(),
            "body" => p.text.clone(),
            "attachment" => {
                let held = |a: &quatrelle_mime::AttachmentInfo| quatrelle_mime::attachment_data(raw, a.index).unwrap_or_default();
                p.attachments.iter().map(|a| format!("{} {} ", a.name, String::from_utf8_lossy(&held(a)))).collect()
            }
            _ => format!("{} {} {}", addr(&p.from), p.subject, p.text),
        }
        .to_lowercase()
    };
    // Tokens, a quoted part kept whole.
    let mut tokens: Vec<String> = Vec::new();
    let (mut cur, mut quoted) = (String::new(), false);
    for c in query.chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let mut not = false;
    for t in tokens {
        if t == "NOT" {
            not = true;
            continue;
        }
        let (f, w) = match t.split_once(':') {
            Some((f, w)) if ["from", "to", "subject", "body", "attachment"].contains(&f) => (f, w),
            _ => ("", t.as_str()),
        };
        if field(f).contains(&w.to_lowercase()) == not {
            return false;
        }
        not = false;
    }
    true
}

fn unbase64(body: &[u8]) -> Vec<u8> {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in body {
        let Some(v) = A.iter().position(|a| a == c) else { continue };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

pub struct Server {
    /// The API address (`…/v1.0`).
    pub base: String,
    pub data: Arc<Mutex<Data>>,
    /// Ends the listening thread when the server is dropped.
    pub(crate) _stop: Stop,
}

/// A message's files as `$expand=attachments` lists them: names, types and sizes, no bytes.
fn files_json(raw: &[u8]) -> Value {
    let file = |a: &quatrelle_mime::AttachmentInfo| {
        let kind = if a.mime == "message/rfc822" { "itemAttachment" } else { "fileAttachment" };
        json!({"@odata.type": format!("#microsoft.graph.{kind}"), "name": a.name, "contentType": a.mime, "size": a.size, "isInline": a.inline})
    };
    json!(quatrelle_mime::parse(raw).map(|p| p.attachments.iter().map(file).collect::<Vec<_>>()).unwrap_or_default())
}

/// Prefix that turns a stored id into its non-immutable spelling.
const REGULAR: &str = "AAMk-";

/// Strip [`REGULAR`] if present.
fn plain_id(id: &str) -> &str {
    id.strip_prefix(REGULAR).unwrap_or(id)
}

/// Unix seconds as an HTTP date: `Thu, 29 Oct 2026 11:30:24 GMT`.
pub(crate) fn http_date(t: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = t.div_euclid(86_400);
    let (y, m, d) = quatrelle_model::dates::civil_from_days(days);
    let s = t.rem_euclid(86_400);
    let day = DAYS[days.rem_euclid(7) as usize];
    let month = MONTHS[(m as usize).saturating_sub(1).min(11)];
    format!("{day}, {d:02} {month} {y:04} {:02}:{:02}:{:02} GMT", s / 3600, s / 60 % 60, s % 60)
}

/// An answer: a 429 says `Retry-After: 1` unless `retry_after` says otherwise.
fn respond(s: &mut impl Write, status: u16, body: &[u8], kind: &str, location: Option<&str>, date: Option<i64>, retry_after: Option<u64>) {
    let mut head = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n", body.len());
    if let Some(t) = date {
        head.push_str(&format!("Date: {}\r\n", http_date(t)));
    }
    match retry_after {
        Some(secs) => head.push_str(&format!("Retry-After: {secs}\r\n")),
        None if status == 429 => head.push_str("Retry-After: 1\r\n"),
        None => {}
    }
    if let Some(to) = location {
        head.push_str(&format!("Location: {to}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
}

/// An answer whose body stops after `r.stall` bytes: its head says the whole length, then nothing
/// more comes for a minute, the connection left open (a server stalled mid-body).
fn stalled(s: &mut impl Write, r: &teams::Reply) {
    let head = format!("HTTP/1.1 {} X\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", r.status, r.kind, r.body.len());
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(r.body.get(..r.stall.unwrap_or(0).min(r.body.len())).unwrap_or_default());
    let _ = s.flush();
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// An answer that trickles: its head says a body of a megabyte (within what a client takes), then
/// a byte comes every `every`, without end, until the client goes (a server that holds a request
/// without ever failing it: at 20 bytes a second, the megabyte would take half a day).
fn trickled(s: &mut impl Write, r: &teams::Reply, every: std::time::Duration) {
    let head = format!("HTTP/1.1 {} X\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", r.status, r.kind, 1u64 << 20);
    let _ = s.write_all(head.as_bytes());
    while s.write_all(b" ").and_then(|()| s.flush()).is_ok() {
        std::thread::sleep(every);
    }
}

/// Start the server; it runs until the test process ends.
pub fn serve(data: Data) -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}/v1.0", l.local_addr().unwrap().port());
    let data = Arc::new(Mutex::new(data));
    let (shared, b) = (data.clone(), base.clone());
    let stop = Stop::new(&l);
    let done = stop.flag();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            if done.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut s) = conn else { continue };
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            if reader.read_line(&mut first).unwrap_or(0) == 0 {
                continue;
            }
            let (mut len, mut authorized, mut immutable) = (0usize, false, false);
            let mut headers = Vec::new();
            if first.contains("/$value") {
                let wait = shared.lock().unwrap().source_delay;
                std::thread::sleep(wait);
            }
            #[cfg(test)]
            {
                let held = shared.lock().unwrap().hold_on.take_if(|h| h.holds(&first));
                if let Some(held) = held {
                    held.wait();
                }
            }
            let bearer = format!("Bearer {}", shared.lock().unwrap().token.clone().unwrap_or_else(|| TOKEN.into()));
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                authorized |= line.split_once(':').is_some_and(|(k, v)| k.eq_ignore_ascii_case("authorization") && v.trim() == bearer);
                immutable |= line.starts_with("Prefer: IdType=\"ImmutableId\"");
                if let Some((k, v)) = line.split_once(':') {
                    headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                }
            }
            let mut body = vec![0u8; len];
            let _ = reader.read_exact(&mut body);
            let mut words = first.split(' ');
            let (method, target) = (words.next().unwrap_or("GET").to_string(), words.next().unwrap_or("/").to_string());
            let target = target.strip_prefix("/v1.0").unwrap_or(&target).to_string();
            // Teams first: its client asks for no immutable ids, and a download carries no token.
            let teams = shared.lock().unwrap().teams_request(&method, &target, &headers, authorized, &body, &b);
            if let Some(r) = teams {
                // An answer held back goes from a thread of its own: the others aren't kept waiting.
                let hold = shared.lock().unwrap().teams.as_mut().and_then(|t| t.holding.take());
                match hold {
                    // No answer: the connection closes as `s` goes.
                    _ if r.cut => {}
                    _ if r.stall.is_some() => drop(std::thread::spawn(move || stalled(&mut s, &r))),
                    _ if r.trickle.is_some() => {
                        let every = std::time::Duration::from_millis(u64::from(r.trickle.unwrap_or_default()));
                        drop(std::thread::spawn(move || trickled(&mut s, &r, every)))
                    }
                    Some(wait) => drop(std::thread::spawn(move || {
                        std::thread::sleep(wait);
                        respond(&mut s, r.status, &r.body, r.kind, r.location.as_deref(), r.date, r.retry_after);
                    })),
                    None => respond(&mut s, r.status, &r.body, r.kind, r.location.as_deref(), r.date, r.retry_after),
                }
                continue;
            }
            if let Some(secs) = shared.lock().unwrap().paced(&method, len) {
                respond(&mut s, 429, br#"{"error": {"code": "ApplicationThrottled"}}"#, "application/json", None, None, Some(secs));
                continue;
            }
            if method == "PUT" && target.starts_with("/upload/") {
                let takes = shared.lock().unwrap().filing.range_takes;
                std::thread::sleep(takes);
            }
            // An upload session's address takes no token either.
            let uploaded = shared.lock().unwrap().upload_request(&method, &target, &headers, &body);
            if let Some(r) = uploaded {
                if let Some((status, body)) = r {
                    let at = (status == 201).then_some("https://outlook.office.com/api/gv1.0/attachment");
                    respond(&mut s, status, &body, "application/json", at, None, None);
                }
                continue;
            }
            if !authorized {
                respond(&mut s, 401, br#"{"error": {"code": "InvalidAuthenticationToken"}}"#, "application/json", None, None, None);
                continue;
            }
            // To Do's calls take no `Prefer` (Microsoft rejects the mail preferences there), so
            // they ask for no immutable ids either.
            assert!(immutable || target.contains("/todo/"), "ids are asked for in their immutable form");
            let (status, out, kind, cut, slow) = {
                let mut d = shared.lock().unwrap();
                if d.files_lost > 0 && method == "POST" && target.contains("/mailFolders/") && target.ends_with("/messages") {
                    d.files_lost -= 1;
                    d.down = true;
                }
                if let Some(done) = d.filing.gone_at_move.take_if(|_| target.ends_with("/move")) {
                    if done {
                        d.route(&method, &target, &body, &b);
                    }
                    d.down = true;
                }
                if d.down {
                    (0, Vec::new(), "application/json", true, None)
                } else if d.throttle > 0 {
                    d.throttle -= 1;
                    (429, br#"{"error": {"code": "TooManyRequests"}}"#.to_vec(), "application/json", false, None)
                } else {
                    d.asked_immutable = true;
                    d.cur_prefer = headers.iter().find(|(k, _)| k == "prefer").map(|(_, v)| v.clone()).unwrap_or_default();
                    let slow = d.mail_slow;
                    if target.contains("/messages/delta") {
                        d.saw_delta = true;
                    } else if target.contains("/messages?") {
                        d.saw_listing = true;
                    }
                    if d.saw_listing
                        && d.saw_delta
                        && let Some(on) = d.on_second_phase.take()
                    {
                        on(&mut d);
                    }
                    let (status, out, kind) = d.route(&method, &target, &body, &b);
                    // Sent (or made in a folder), and the connection closed before the answer.
                    let sending = target == "/me/sendMail" || (target.starts_with("/me/messages/") && target.ends_with("/send"));
                    let sent = method == "POST" && sending && status == 202 && d.sends_cut > 0;
                    let filed = method == "POST"
                        && ((target.contains("/mailFolders/") && target.ends_with("/messages") && status == 200)
                            || (target.contains("/messages/") && target.ends_with("/copy") && status == 201))
                        && d.files_cut > 0;
                    let skipped = filed && d.cut_skips > 0;
                    if skipped {
                        d.cut_skips -= 1;
                    }
                    let filed = filed && !skipped;
                    let moved = method == "POST" && target.ends_with("/move") && status == 200 && d.filing.moves_cut > 0;
                    if moved {
                        d.filing.moves_cut -= 1;
                    }
                    let attached = method == "POST" && target.ends_with("/attachments") && status == 201 && d.filing.posts_cut > 0;
                    if attached {
                        d.filing.posts_cut -= 1;
                    }
                    let task_made =
                        method == "POST" && target.contains("/todo/lists/") && target.ends_with("/tasks") && status == 201 && d.tasks_post_cut > 0;
                    if sent {
                        d.sends_cut -= 1;
                    }
                    if filed {
                        d.files_cut -= 1;
                    }
                    if task_made {
                        d.tasks_post_cut -= 1;
                    }
                    let answering = ["/accept", "/tentativelyAccept", "/decline"].iter().any(|a| target.ends_with(a));
                    let answered = method == "POST" && target.contains("/events/") && answering && status == 202 && d.answers_cut > 0;
                    if answered {
                        d.answers_cut -= 1;
                    }
                    let cut = sent || filed || moved || attached || task_made || answered || std::mem::take(&mut d.sharing.cut);
                    (status, out, kind, cut, slow)
                }
            };
            // A big mailbox's listings come slowly, without holding the server's data.
            if let Some(wait) = slow.filter(|_| method == "GET" && target.contains("/messages")) {
                std::thread::sleep(wait);
            }
            if !cut {
                respond(&mut s, status, &out, kind, None, None, None);
            }
        }
    });
    Server { base, data, _stop: stop }
}

impl Data {
    /// A `PATCH` of a message's subject refused: [`Data::subject_refused`], or one longer than
    /// Exchange keeps (255 characters). The answer, as Graph gives it.
    fn subject_refusal(&self, input: &Value) -> Option<(u16, Vec<u8>, &'static str)> {
        let subject = input.get("subject").and_then(Value::as_str)?;
        let (status, code, message) = match self.subject_refused {
            Some(403) => (403, "ErrorAccessDenied", "Access is denied. Check credentials and try again."),
            Some(status) => (status, "ErrorInvalidPropertyUpdateSentMessage", "Update operation is invalid for property of a sent message."),
            None if subject.chars().count() > 255 => (400, "ErrorPropertyValidation", "The subject is too long."),
            None => return None,
        };
        Some((status, json!({"error": {"code": code, "message": message}}).to_string().into_bytes(), "application/json"))
    }
}

mod deferred;
mod delta;
mod filing;
mod options;
mod route;
mod rules;
mod series;
pub mod sharing;
mod sorting;
mod teams;
mod work_hours;

#[cfg(test)]
pub(crate) use filing::{Pace, Post, Put, Written};
#[cfg(test)]
pub(crate) use teams::ChannelRules;
#[cfg(test)]
pub(crate) use teams::membership_id;
pub(crate) use teams::outside;
pub(crate) use teams::{FakeChannel, FakeChat, FakeMember, FakeMessage, FakeTeam, FakeTeams, FakeThread, FakeUser, rfc3339};
#[cfg(test)]
mod tests;
