// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Graph allows with someone of another organisation (`--outside`), with a file another
//! organisation shared (`--outside-file`) and with a chat one made (`--outside-chat`).
//!
//! The last two only read. The first acts, on the person the user named and told: one conversation
//! is created, by their address, then asked for again by the ids Graph gives; a message is sent only
//! when the user wrote one; a small file goes up to OneDrive, is shared with them and deleted,
//! whatever failed in between or if the user stops the check ([`OutsideCheck::stop`], looked at
//! before each step). The last lines say what stays.
//!
//! It says yes, no, statuses with Graph's codes, and counts: never a name, an address, an id, a
//! link, or the file's name but when it couldn't be deleted (it is the check's own).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_model::pim::teams::is_object_id;

use super::files::Made;
use super::*;
use crate::http::Url;
use crate::teams::graph::{Answer, OutsideAddress, OutsideWho, UPLOAD_FOLDER, code_ok};

/// Tries to delete the test file.
const DELETE_TRIES: usize = 3;
const OWN_ORGANISATION: &str = "stopped: this address is of your own organisation; nothing was done";

/// What the check of outside people looks at.
pub struct OutsideCheck {
    /// The signed-in user's organisation (its GUID), to tell another from it.
    pub tenant: Option<String>,
    /// Someone of another organisation: a conversation is created and a file shared with them.
    pub address: Option<OutsideAddress>,
    /// The one message to send them.
    pub message: Option<String>,
    /// A link to a file another organisation shared, only read.
    pub file: Option<String>,
    /// A chat another organisation made (its id), only read.
    pub chat: Option<String>,
    /// How to wait: `std::thread::sleep`, or something shorter in tests.
    pub sleep: fn(Duration),
    /// Set when the user stops the check: no step begins after it but the clean-up.
    pub stop: Arc<AtomicBool>,
}

/// Run the check, saying what it finds one line at a time. Refusals are said and it goes on.
pub fn run_outside_check(client: &TeamsClient, me: &Me, asked: &OutsideCheck, say: &mut dyn FnMut(&str)) {
    let opts = CheckOptions { tenant: asked.tenant.clone(), write_chat: None, files_chat: None, hour: None, sleep: asked.sleep, renew: None };
    let mut ck = Outside { ck: Check { client, me, opts: &opts, say, seen: None, sent: Vec::new() }, stop: &asked.stop };
    if let Some(link) = &asked.file {
        ck.file(link);
    }
    if let Some(chat) = &asked.chat {
        ck.chat(chat);
    }
    if let Some(who) = &asked.address {
        ck.person(who, asked.message.as_deref());
    }
    let s = client.stats();
    ck.say(format!("in all: requests {}, throttled {}", s.requests, s.throttled));
}

struct Outside<'a> {
    ck: Check<'a>,
    stop: &'a AtomicBool,
}

/// Whether something of the check stays.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Stays {
    #[default]
    No,
    Perhaps,
    Yes,
    /// It was there before the check.
    Before,
}

impl Stays {
    fn said(self) -> &'static str {
        match self {
            Stays::No => "no",
            Stays::Perhaps => "perhaps",
            Stays::Yes => "yes",
            Stays::Before => "it was there before",
        }
    }
}

#[derive(Default)]
struct Left {
    chat: Stays,
    /// Asked for again by id, Graph gave another conversation.
    second: bool,
    message: Stays,
    guest: Stays,
}

/// What the organisation's directory says of the address.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Known {
    No,
    Guest,
    Member,
    Unsaid,
}

/// The other member of the conversation made, as Graph gives them.
struct Other {
    id: Option<String>,
    tenant: Option<String>,
}

impl Outside<'_> {
    fn say(&mut self, line: String) {
        self.ck.say(line);
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn pace(&self) {
        self.ck.pace();
    }

    fn mine(&self, tenant: &str) -> Option<bool> {
        self.ck.opts.tenant.as_deref().map(|t| t.eq_ignore_ascii_case(tenant))
    }

    /// `--outside-file`: the file's description and its bytes, by its link.
    fn file(&mut self, link: &str) {
        let own = match (self.ck.client.drive_host(), Url::parse(link)) {
            (Ok(Some(mine)), Ok(u)) => yes(u.host.eq_ignore_ascii_case(&mine)),
            _ => "not known",
        };
        self.say(format!("outside file, on your own OneDrive: {own}"));
        let read = self.ck.client.outside_shared(link);
        self.say(format!("outside file, its description: {}", outcome(&read)));
        let got = match self.ck.client.download_shared(link, MAX_DOWNLOAD) {
            Ok(_) => "yes".into(),
            Err(e) if why(&e).starts_with("over ") => "yes (a large one: stopped on the way)".into(),
            Err(e) => format!("no ({})", refused(&e)),
        };
        self.say(format!("outside file, its content: {got}"));
    }

    /// `--outside-chat`: the chat, its meeting, and its members read both ways.
    fn chat(&mut self, chat: &str) {
        let read = self.ck.client.outside_chat_read(chat, false);
        let line = match &read {
            Ok(a) if a.ok() => {
                let foreign = a.text("tenantId").and_then(|t| self.mine(t)).map_or("not known", |mine| yes(!mine));
                let meeting = a.body.get("onlineMeetingInfo").filter(|m| !m.is_null());
                let join = meeting.is_some_and(|m| text_of(m, "joinWebUrl").is_some());
                format!(
                    "yes (kind {}, made in another organisation {foreign}, onlineMeetingInfo {}, its joinWebUrl {})",
                    kind_name(a.text("chatType")),
                    yes(meeting.is_some()),
                    yes(join)
                )
            }
            other => outcome(other),
        };
        self.say(format!("outside chat: {line}"));
        let listed = self.ck.client.outside_members(chat);
        let said = self.members(&listed, "value");
        self.say(format!("outside chat, members by /members: {said}"));
        let expanded = self.ck.client.outside_chat_read(chat, true);
        let said = self.members(&expanded, "members");
        self.say(format!("outside chat, members by $expand: {said}"));
    }

    /// The members an answer lists under `key`, counted.
    fn members(&self, answer: &Result<Answer>, key: &str) -> String {
        let Ok(a) = answer else { return outcome(answer) };
        if !a.ok() {
            return outcome(answer);
        }
        let Some(list) = a.body.get(key).and_then(Value::as_array) else { return "no (not in the answer)".into() };
        let with = |k: &str| list.iter().filter(|m| text_of(m, k).is_some()).count();
        let others = match self.ck.opts.tenant {
            Some(_) => list.iter().filter(|m| text_of(m, "tenantId").and_then(|t| self.mine(&t)) == Some(false)).count().to_string(),
            None => "not known".into(),
        };
        // A list of the user alone is how Graph may say that it keeps the others to itself.
        let you = list.iter().any(|m| text_of(m, "userId").is_some_and(|i| i.eq_ignore_ascii_case(&self.ck.me.id)));
        format!(
            "yes ({}: with an id {}, an address {}, an organisation {}; of another organisation {others}; you among them {})",
            list.len(),
            with("userId"),
            with("email"),
            with("tenantId"),
            yes(you)
        )
    }

    /// `--outside`: the directory first, then the conversation, the file, and what stays.
    fn person(&mut self, who: &OutsideAddress, message: Option<&str>) {
        let me = self.ck.me;
        if [&me.mail, &me.upn].iter().any(|a| a.eq_ignore_ascii_case(who.as_str())) {
            self.say("stopped: this address is your own; nothing was done".into());
            return;
        }
        // Their own domain is their organisation's, whether or not the directory finds the address.
        if [&me.mail, &me.upn].iter().any(|a| a.rsplit_once('@').is_some_and(|(_, d)| d.eq_ignore_ascii_case(who.domain()))) {
            self.say(OWN_ORGANISATION.into());
            return;
        }
        let before = self.directory("directory, this address before:", who);
        if before == Known::Member {
            self.say(OWN_ORGANISATION.into());
            return;
        }
        let mut left = Left { guest: if before == Known::Guest { Stays::Before } else { Stays::No }, ..Left::default() };
        if !self.stopped() {
            self.conversation(who, message, &mut left);
        }
        let mut made = Made::default();
        let name = match self.ck.client.server_time() {
            Some(t) => format!("Quatrelle check {t}.txt"),
            None => "Quatrelle check outside.txt".into(),
        };
        if !self.stopped() {
            self.share(who, &name, &mut made, &mut left);
        }
        let file = self.delete(&name, &made);
        if self.stopped() {
            self.say("stopped by you: what isn't said above was not tried".into());
        }
        self.say(format!("left behind, the conversation: {}", left.chat.said()));
        if left.second {
            self.say("left behind, a second conversation: perhaps".into());
        }
        self.say(format!("left behind, a message: {}", left.message.said()));
        self.say(match file {
            Stays::No => "left behind, the test file: no".into(),
            s => format!("left behind, the test file: {} (delete \"{name}\" in the OneDrive folder \"{UPLOAD_FOLDER}\")", s.said()),
        });
        self.say(format!("left behind, a guest account in your directory: {}", left.guest.said()));
    }

    /// Whether the directory has the address, and as what.
    fn directory(&mut self, said: &str, who: &OutsideAddress) -> Known {
        let (known, line) = match self.ck.client.users_search(who.as_str()) {
            Err(e) => (Known::Unsaid, format!("not known ({})", refused(&e))),
            Ok(people) => match people.iter().find(|p| p.address.eq_ignore_ascii_case(who.as_str())) {
                None => (Known::No, "no".into()),
                Some(p) if p.guest => (Known::Guest, "yes (a guest)".into()),
                Some(_) => (Known::Member, "yes (a member)".into()),
            },
        };
        self.say(format!("{said} {line}"));
        known
    }

    /// The conversation created by address, read, asked for again by ids; the person's presence and
    /// photo; the user's message.
    fn conversation(&mut self, who: &OutsideAddress, message: Option<&str>, left: &mut Left) {
        let since = self.ck.client.server_time().and_then(|s| s.checked_mul(1000));
        let me = self.ck.me.id.clone();
        let mut asked = self.ck.client.outside_chat(&me, OutsideWho::Address(who), who.domain());
        self.say(format!("conversation, by address and domain: {}", outcome(&asked)));
        // A 400 made nothing, and may be about how the address was written, not about the person.
        if asked.as_ref().is_ok_and(|a| a.status == 400) && !self.stopped() {
            self.pace();
            asked = self.ck.client.outside_chat(&me, OutsideWho::PlainAt(who), who.domain());
            self.say(format!("conversation, by address with its at sign unencoded: {}", outcome(&asked)));
        }
        let made = match &asked {
            Ok(a) if a.ok() => a,
            _ => {
                left.chat = perhaps(&asked);
                return;
            }
        };
        let Some(chat) = id_of(&made.body) else {
            left.chat = Stays::Yes;
            self.say("conversation, its id: no".into());
            return;
        };
        let born = made.text("createdDateTime").and_then(ms_of);
        let old = born.zip(since).map(|(b, s)| b < s.saturating_sub(SWEEP_SLACK));
        left.chat = if old == Some(true) { Stays::Before } else { Stays::Yes };
        self.say(format!("conversation, already there before: {}", old.map_or("not known", yes)));
        self.pace();
        let other = self.other(&chat, who);
        if let Some(Other { id: Some(id), tenant }) = other {
            self.again(&chat, &id, tenant.as_deref(), left);
            self.seen_from_here(&id);
        }
        if let Some(text) = message
            && !self.stopped()
        {
            self.pace();
            let sent = self.ck.client.send_text(&chat, text);
            left.message = match &sent {
                Ok(_) => Stays::Yes,
                Err(e) if uncertain(e) => Stays::Perhaps,
                Err(_) => Stays::No,
            };
            self.say(format!("message sent: {}", sent.map_or_else(|e| format!("no ({})", refused(&e)), |_| "yes".into())));
        }
    }

    /// The other member, read back from the conversation, asked for twice when it isn't there yet.
    fn other(&mut self, chat: &str, who: &OutsideAddress) -> Option<Other> {
        let mut read = self.ck.client.outside_members(chat);
        if read.as_ref().is_ok_and(|a| a.status == 404) {
            self.pace();
            read = self.ck.client.outside_members(chat);
        }
        let said = self.members(&read, "value");
        self.say(format!("conversation, members read back: {said}"));
        let list = read.ok().filter(Answer::ok)?;
        let me = self.ck.me.id.as_str();
        let other = list.body.get("value")?.as_array()?.iter().find(|m| !text_of(m, "userId").is_some_and(|i| i.eq_ignore_ascii_case(me)))?;
        // Another one, and elsewhere: what a member shows isn't proven to be their organisation's.
        let same = match text_of(other, "email") {
            None => "not known".to_string(),
            Some(a) if a.eq_ignore_ascii_case(who.as_str()) => "yes".into(),
            Some(a) => {
                let near = a.rsplit_once('@').is_some_and(|(_, d)| d.eq_ignore_ascii_case(who.domain()));
                format!("no (at the same domain: {})", yes(near))
            }
        };
        self.say(format!("conversation, their address is the one typed: {same}"));
        let guid = |k: &str| text_of(other, k).filter(|i| is_object_id(i));
        let (id, tenant) = (guid("userId"), guid("tenantId"));
        let foreign = tenant.as_deref().and_then(|t| self.mine(t)).map_or("not known", |mine| yes(!mine));
        self.say(format!("conversation, they are of another organisation: {foreign}"));
        Some(Other { id, tenant })
    }

    /// The same conversation asked for by the person's id and their organisation's.
    fn again(&mut self, chat: &str, id: &str, tenant: Option<&str>, left: &mut Left) {
        const SAID: &str = "conversation, by id and organisation:";
        let Some(tenant) = tenant.filter(|_| !self.stopped()) else {
            self.say(format!("{SAID} not tried"));
            return;
        };
        self.pace();
        let again = self.ck.client.outside_chat(&self.ck.me.id, OutsideWho::Id(id), tenant);
        let line = match &again {
            Ok(a) if a.ok() => {
                let same = id_of(&a.body).as_deref() == Some(chat);
                left.second = !same;
                format!("yes (the same one: {})", yes(same))
            }
            other => {
                left.second = perhaps(other) != Stays::No;
                outcome(other)
            }
        };
        self.say(format!("{SAID} {line}"));
    }

    /// Their presence, alone and with the user's own (does one unknown fail them all?), and photo.
    fn seen_from_here(&mut self, id: &str) {
        let me = self.ck.me.id.clone();
        let answered = |a: &Answer| a.body.get("value").and_then(Value::as_array).cloned().unwrap_or_default();
        let alone = self.ck.client.outside_presence(&[id]);
        let line = match &alone {
            Ok(a) if a.ok() => {
                let known = answered(a).iter().any(|p| {
                    text_of(p, "id").is_some_and(|i| i.eq_ignore_ascii_case(id)) && text_of(p, "availability").is_some_and(|s| s != "PresenceUnknown")
                });
                format!("yes (known: {})", yes(known))
            }
            other => outcome(other),
        };
        self.say(format!("presence, theirs alone: {line}"));
        let both = self.ck.client.outside_presence(&[me.as_str(), id]);
        let line = match &both {
            Ok(a) if a.ok() => format!("yes ({} of 2)", answered(a).len()),
            other => outcome(other),
        };
        self.say(format!("presence, with yours: {line}"));
        let photo = self.ck.client.outside_photo(id);
        self.say(format!("photo: {}", outcome(&photo)));
    }

    /// The test file sent up and shared with the person, both ways.
    fn share(&mut self, who: &OutsideAddress, name: &str, made: &mut Made, left: &mut Left) {
        const SHARED: &str = "file, shared by /invite:";
        const LINKED: &str = "file, a link for them by createLink:";
        self.ck.send_up(name, made);
        let Some(item) = made.item.clone() else {
            self.ck.not_tried(&[SHARED, LINKED]);
            return;
        };
        let mut guest = Stays::No;
        for (said, link) in [(SHARED, false), (LINKED, true)] {
            if self.stopped() {
                self.ck.not_tried(&[said]);
                continue;
            }
            self.pace();
            let client = self.ck.client;
            let shared = if link { client.outside_link(&item, who) } else { client.outside_invite(&item, who) };
            self.say(format!("{said} {}", outcome(&shared)));
            if shared.as_ref().is_ok_and(Answer::ok) || perhaps(&shared) != Stays::No {
                guest = Stays::Perhaps;
            }
        }
        if left.guest == Stays::Before {
            return;
        }
        self.pace();
        // The directory can be late: not seen after a share that worked is no proof.
        left.guest = if self.directory("directory, this address after:", who) == Known::Guest { Stays::Yes } else { guest };
    }

    /// The test file deleted, looked for by its name when the upload's answer was lost: whether it
    /// stays.
    fn delete(&mut self, name: &str, made: &Made) -> Stays {
        let id = match (&made.item, made.lost_file) {
            (Some(id), _) => id.clone(),
            (None, false) => return Stays::No,
            (None, true) => match self.ck.client.outside_own_file(name) {
                Ok(a) if a.status == 404 => return Stays::No,
                Ok(a) if a.ok() => match id_of(&a.body) {
                    Some(id) => id,
                    None => return Stays::Perhaps,
                },
                _ => return Stays::Perhaps,
            },
        };
        let mut last = String::new();
        for i in 0..DELETE_TRIES {
            if i > 0 {
                self.pace();
            }
            match self.ck.client.delete_item(&id) {
                Ok(()) => {
                    self.say("file, deleted: yes".into());
                    return Stays::No;
                }
                // Deleted by a try whose answer was lost.
                Err(e) if i > 0 && why(&e).starts_with("404") => {
                    self.say("file, deleted: yes".into());
                    return Stays::No;
                }
                Err(e) => last = refused(&e),
            }
        }
        self.say(format!("file, deleted: no ({last})"));
        Stays::Yes
    }
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// `yes`, or `no` with the status and codes, or the kind of failure.
fn outcome(r: &Result<Answer>) -> String {
    match r {
        Ok(a) if a.ok() => "yes".into(),
        Ok(a) => format!("no ({})", a.said()),
        Err(e) => format!("no ({})", refused(e)),
    }
}

/// Whether a request that failed may have been carried out.
fn perhaps(r: &Result<Answer>) -> Stays {
    let maybe = match r {
        Ok(a) => a.status >= 500,
        Err(e) => uncertain(e),
    };
    if maybe { Stays::Perhaps } else { Stays::No }
}

/// An error's status and code, the code only when it looks like one ([`code_ok`]).
fn refused(e: &NetError) -> String {
    let w = why(e);
    match w.split_once(' ') {
        Some((status, code)) if status.bytes().all(|b| b.is_ascii_digit()) => {
            if code_ok(code) {
                format!("HTTP {status} {code}")
            } else {
                format!("HTTP {status}")
            }
        }
        None if w.bytes().all(|b| b.is_ascii_digit()) => format!("HTTP {w}"),
        _ => w,
    }
}
