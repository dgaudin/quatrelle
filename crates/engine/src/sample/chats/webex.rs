// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The studio's Webex, played here: it answers each job as the Webex worker would, from spaces made up in
//! memory (`webex/story.rs`), and keeps what the user does to them until Quatrelle closes. It answers for
//! the sign-in and the meetings too, which are the same sign-in: nothing opens a browser, reaches the
//! keychain, or makes a meeting.
//!
//! The people have their addresses, as Webex gives them, and nothing is made of them: the engine hands
//! nothing over to the Webex application while this one is shown ([`crate::Session::sample_webex`]).

use quatrelle_model::pim::talk::PreviewAnswer;
use quatrelle_model::pim::teams::{
    Attachment, ChatKind, ChatMessage, ChatRow, ChatSetting, FileOutcome, FileWhy, LocalChat, NotCreated, Outgoing, Part, QUOTE_CHARS, Quote,
    Requote, Sender, Status, ThreadMark, one_line, short_line,
};
use quatrelle_model::pim::webex::{AppLink, DirectTo, Event as Said, Job as Asked, Mark, MayWrite, NewText, WebexChatSettings, WebexMe, app_link};
use quatrelle_model::{Event, Job, WebexError};

use super::cast::{self, RILEY, Who};
use super::{SAMPLE_NO_SERVER, art, kept_for_an_app};
use crate::Prefs;

pub(super) mod story;

/// The integration the sample is signed in with, which there is none of: what tells its settings from the
/// user's own.
const CLIENT: &str = "sample";
/// The studio's site (a reserved name, never asked).
const SITE: &str = "webex.studio.example";

const LINE: usize = 160;

/// A space as the studio's Webex would have it.
pub(super) struct Space {
    id: String,
    /// None for a conversation of two, which has the other person's name.
    title: Option<String>,
    people: Vec<&'static Who>,
    /// Oldest first.
    messages: Vec<ChatMessage>,
    /// When the last message read was made (milliseconds since 1970).
    read_to: i64,
}

/// The studio's Webex.
pub(super) struct Webex {
    spaces: Vec<Space>,
    /// The settings of the spaces that Webex doesn't know of, kept beside them.
    kept: Vec<LocalChat>,
    /// The start its answers are of.
    run: u64,
    /// When the last message was made: no two share a number.
    last: i64,
}

/// The settings the sample's sign-in takes the place of, which are the ones saved.
#[derive(Default)]
pub(super) struct Before {
    client_id: String,
    site: String,
    user: String,
    chat: WebexChatSettings,
}

impl Before {
    /// Those of `p`; none when someone is signed in there, or was and has a copy: that is a real sign-in.
    pub(super) fn of(p: &Prefs) -> Option<Before> {
        let real = p.webex_signed_in || p.webex_chat.me.usable();
        (!real).then(|| Before {
            client_id: p.webex_client_id.clone(),
            site: p.webex_site.clone(),
            user: p.webex_user.clone(),
            chat: p.webex_chat.clone(),
        })
    }

    /// `p` as it was, the sample's sign-in gone.
    pub(super) fn put_back(&self, p: &mut Prefs) {
        (p.webex_client_id, p.webex_site, p.webex_user) = (self.client_id.clone(), self.site.clone(), self.user.clone());
        (p.webex_signed_in, p.webex_chat) = (false, self.chat.clone());
    }
}

/// The sample's own sign-in, in `p`.
pub(super) fn sign_in(p: &mut Prefs) {
    (p.webex_client_id, p.webex_site, p.webex_user) = (CLIENT.into(), SITE.into(), RILEY.email.into());
    p.webex_signed_in = true;
    // That the settings of its spaces stay on this computer goes without saying.
    p.webex_chat = WebexChatSettings { on: true, allowed: true, noted: true, waiting: 0, me: me() };
}

pub(super) fn is_ours(p: &Prefs) -> bool {
    p.webex_client_id == CLIENT
}

/// Whether `job` is Webex's: its messages, its sign-in or its meetings.
pub(super) fn is_webex(job: &Job) -> bool {
    matches!(
        job,
        Job::WebexChat { .. }
            | Job::WebexSignIn { .. }
            | Job::WebexSignOut
            | Job::SetWebexSecret { .. }
            | Job::WebexCreate { .. }
            | Job::WebexUpdate { .. }
            | Job::WebexDelete { .. }
    )
}

/// Whether `job` ends the sample's own messaging: asked once more after the sign-out.
pub(super) fn ends_ours(job: &Job) -> bool {
    matches!(job, Job::WebexChat { job: Asked::Stop { me, .. } } if me.id == RILEY.webex)
}

fn me() -> WebexMe {
    WebexMe { id: RILEY.webex.into(), name: RILEY.name.into(), address: RILEY.email.into(), org: RILEY.org.into() }
}

fn is_me(sender: &Sender) -> bool {
    matches!(sender, Sender::User { id, .. } if id == RILEY.webex)
}

impl Space {
    /// The space `id` of `people` (the user among them) with nothing said in it.
    fn new(id: &str, title: Option<&str>, people: &[&'static Who]) -> Space {
        Space { id: id.into(), title: title.map(Into::into), people: people.to_vec(), messages: Vec::new(), read_to: 0 }
    }

    fn others(&self) -> impl Iterator<Item = &'static Who> {
        self.people.iter().copied().filter(|w| w.id != RILEY.id)
    }

    /// Whether it is the conversation of two with `who`.
    fn is_with(&self, who: &Who) -> bool {
        self.title.is_none() && self.others().any(|w| w.id == who.id)
    }

    fn at(&mut self, id: &str) -> Option<&mut ChatMessage> {
        self.messages.iter_mut().find(|m| m.id == id)
    }

    /// The person who wrote `m`.
    fn writer(&self, m: &ChatMessage) -> Option<&'static Who> {
        self.people.iter().copied().find(|w| matches!(&m.sender, Sender::User { id, .. } if id == w.webex))
    }

    /// Its row, with what is unread counted. In a group, the last line says who wrote it.
    fn row(&self) -> ChatRow {
        let other = self.others().next().filter(|_| self.title.is_none());
        let last = self.messages.iter().rfind(|m| m.deleted.is_none());
        let writer = last.and_then(|m| self.writer(m));
        let line = last.map(|m| short_line(&m.plain_or_files(), LINE)).unwrap_or_default();
        let first = writer.filter(|w| self.title.is_some() && w.id != RILEY.id).and_then(|w| w.name.split(' ').next());
        let unread = self.messages.iter().filter(|m| m.created > self.read_to && m.deleted.is_none() && !is_me(&m.sender)).count();
        ChatRow {
            id: self.id.clone(),
            name: self.title.clone().or_else(|| other.map(|w| w.name.into())).unwrap_or_default(),
            kind: if self.title.is_some() { ChatKind::Group } else { ChatKind::OneOnOne },
            last_line: first.map_or_else(|| line.clone(), |first| one_line(&format!("{first}: {line}"))),
            last_external: writer.is_some_and(|w| w.org != RILEY.org),
            at: last.or(self.messages.last()).map(|m| m.created),
            unread: u32::try_from(unread).unwrap_or(0),
            hidden: false,
            left: false,
            unreadable: false,
            external: self.others().any(|w| w.org != RILEY.org),
            members: u32::try_from(self.people.len()).unwrap_or(0),
            person: other.map(|w| w.webex.into()),
            call: false,
            unchecked: false,
            federated: false,
            source: None,
            favorite: false,
            archived: false,
            muted: false,
            link: other.and_then(|w| app_link(AppLink::Im, w.email)),
            foreign: false,
            join_url: None,
            stranger: false,
            members_said: false,
            people: Vec::new(),
        }
    }

    fn rows(&self) -> Said {
        Said::Chats { rows: vec![self.row()], whole: false }
    }

    fn shown(&self) -> Said {
        Said::Messages { chat: self.id.clone(), messages: self.messages.clone(), fresh: true, older: false }
    }

    /// Said by `who` at `created`, as an answer to `parent` when it is given.
    fn say(&mut self, who: &Who, created: i64, text: NewText, parent: Option<&str>) -> Option<&mut ChatMessage> {
        let quote = |m: &ChatMessage| Quote {
            id: m.id.clone(),
            sender: m.sender.clone(),
            line: if m.deleted.is_some() { String::new() } else { short_line(&m.plain_or_files(), QUOTE_CHARS) },
            deleted: m.deleted.is_some(),
            ..Quote::default()
        };
        let quoted = parent.and_then(|p| self.messages.iter().find(|m| m.id == p)).map(quote);
        self.messages.push(ChatMessage {
            id: format!("sample-{created}"),
            chat: self.id.clone(),
            sender: who.in_webex(),
            created,
            modified: created,
            body: text.body,
            mentions: text.mentions,
            thread: quoted.as_ref().map(|q| ThreadMark { root: q.id.clone(), title: None, replies: None }),
            quoted,
            replyable: true,
            ..ChatMessage::default()
        });
        self.messages.last_mut()
    }

    /// `how` done to message `id`, and the quotes of it brought up to date.
    fn change(&mut self, id: &str, how: impl FnOnce(&mut ChatMessage)) {
        let Some(m) = self.at(id) else { return };
        how(m);
        let now = m.clone();
        let requote = Requote::of([&now]);
        self.messages.iter_mut().for_each(|m| {
            requote.apply(m);
        });
    }

    /// Read as far as `mark` says.
    fn read(&mut self, mark: &Mark) {
        let made = |m: &ChatMessage| m.created;
        match mark {
            Mark::All => self.read_to = self.messages.last().map_or(self.read_to, made),
            Mark::UpTo(id) => self.read_to = self.messages.iter().find(|m| m.id == *id).map_or(0, made).max(self.read_to),
            Mark::Unread => {
                let theirs = self.messages.iter().rfind(|m| m.deleted.is_none() && !is_me(&m.sender));
                self.read_to = theirs.map_or(self.read_to, |m| self.read_to.min(m.created.saturating_sub(1)));
            }
        }
    }

    /// What is told once what the user wrote as `local` is done: it was going out, it is there, and nothing
    /// is going out any more.
    fn done(&self, local: String) -> Vec<Said> {
        let went = Outgoing { seq: 1, local, chat: self.id.clone(), ..Outgoing::default() };
        vec![Said::Outbox { outgoing: vec![went], firsts: Vec::new() }, self.shown(), self.rows(), nothing_going()]
    }
}

fn nothing_going() -> Said {
    Said::Outbox { outgoing: Vec::new(), firsts: Vec::new() }
}

/// A file as a message has it: `id` empty for one of the user's, which goes by its name alone (there is
/// nowhere to put it).
fn shared(id: &str, name: &str, size: Option<u64>) -> Attachment {
    Attachment::Shared {
        id: id.into(),
        name: name.into(),
        path: (!id.is_empty()).then(|| format!("https://{SITE}/contents/{id}")),
        link: None,
        size,
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    }
}

impl Webex {
    pub(super) fn new(now: i64) -> Webex {
        let (spaces, kept) = story::spaces(now);
        Webex { spaces, kept, run: 0, last: 0 }
    }

    /// When what is made at `now` (milliseconds since 1970) is said to be made.
    fn stamp(&mut self, now: i64) -> i64 {
        self.last = now.max(self.last.saturating_add(1));
        self.last
    }

    fn kept(&self) -> Said {
        Said::Kept { chats: self.kept.clone() }
    }

    /// What Webex or its worker would report for `job` at `now` (seconds since 1970).
    pub(super) fn answer(&mut self, job: Job, now: i64) -> Vec<Event> {
        let error = Some(WebexError::Failed(SAMPLE_NO_SERVER.into()));
        match job {
            Job::WebexChat { job } => {
                let told = self.chat(job, now.saturating_mul(1000));
                let run = self.run;
                told.into_iter().map(|event| Event::WebexChat { run, event }).collect()
            }
            // Signed in already: there is no other sign-in to go through.
            Job::WebexSignIn { .. } => vec![Event::WebexSignedIn { user: Some(RILEY.email.into()), me: Some(me()), error: None }],
            Job::WebexCreate { ask, .. } => vec![Event::WebexCreated { ask, meeting: None, error }],
            Job::WebexUpdate { id, .. } => vec![Event::WebexUpdated { id, meeting: None, error }],
            Job::WebexDelete { id, .. } => vec![Event::WebexDeleted { id, error }],
            // Signed out; and no secret of anyone's is kept for the sample.
            _ => Vec::new(),
        }
    }

    /// What the worker would report for `job` at `now` (milliseconds since 1970).
    fn chat(&mut self, job: Asked, now: i64) -> Vec<Said> {
        match job {
            Asked::Start { run, .. } => {
                self.run = run;
                vec![
                    Said::Chats { rows: self.spaces.iter().map(Space::row).collect(), whole: true },
                    self.kept(),
                    nothing_going(),
                    Said::Status { status: Status::UpToDate, again: None },
                ]
            }
            // Everyone's members are known; what was written went.
            Asked::Stop { .. } | Asked::Shown { .. } | Asked::Open { chat: None, .. } => Vec::new(),
            Asked::Retry { .. } | Asked::Discard { .. } => vec![nothing_going()],
            Asked::People { ask, query } => {
                let people = cast::found(&query).map(Who::in_directory).collect();
                vec![Said::People { ask, people, failed: false }]
            }
            Asked::StartDirect { local, to, text } => self.start_with(local, &to, text, now),
            Asked::File { chat, message, attachment, to, .. } => {
                let there = match attachment.as_str() {
                    story::ROOMS_FILE => Some(kept_for_an_app(story::ROOMS_NAME, to.as_deref(), story::ROOMS.as_bytes())),
                    story::ROOF_FILE => Some(kept_for_an_app(story::ROOF_NAME, to.as_deref(), &art::rooftop_png())),
                    _ => None,
                };
                let outcome = match there {
                    Some(Ok(path)) => FileOutcome::Saved { path },
                    Some(Err(_)) => FileOutcome::Failed { why: FileWhy::NoRoom, code: None },
                    None => FileOutcome::Failed { why: FileWhy::Gone, code: None },
                };
                vec![Said::File { chat, message, attachment, outcome }]
            }
            Asked::Preview { chat, attachment, .. } => {
                let shown = attachment == story::ROOF_FILE;
                let answer = if shown { PreviewAnswer::Bytes { bytes: art::rooftop_png() } } else { PreviewAnswer::Refused };
                vec![Said::Preview { chat, attachment, answer }]
            }
            Asked::Open { chat: Some(chat), .. } => self.of_space(&chat, |s| {
                let members = s.people.iter().map(|w| w.in_space()).collect();
                vec![Said::Opened { chat: s.id.clone(), members, may_write: MayWrite::Yes }, s.shown()]
            }),
            Asked::Older { chat, .. } => vec![Said::Messages { chat, messages: Vec::new(), fresh: false, older: false }],
            Asked::Mark { chat, mark } => self.of_space(&chat, |s| {
                s.read(&mark);
                vec![s.rows()]
            }),
            Asked::Keep { chat, setting } => {
                self.keep(&chat, &setting);
                let kept = self.kept();
                self.of_space(&chat, |s| vec![s.rows(), kept])
            }
            Asked::Send { chat, local, text, reply_to, file } => {
                let at = self.stamp(now);
                self.of_space(&chat, |s| {
                    if let Some(m) = s.say(&RILEY, at, text, reply_to.as_deref()) {
                        m.attachments = file.iter().map(|f| shared("", &name_of(f), None)).collect();
                    }
                    s.read_to = at;
                    s.done(local)
                })
            }
            Asked::Edit { chat, local, message, text, .. } => {
                let at = self.stamp(now);
                self.of_space(&chat, |s| {
                    s.change(&message, |m| (m.body, m.mentions, m.edited, m.modified) = (text.body, text.mentions, Some(at), at));
                    s.done(local)
                })
            }
            Asked::Delete { chat, local, message, .. } => {
                let at = self.stamp(now);
                self.of_space(&chat, |s| {
                    // It says when, and nothing else.
                    s.change(&message, |m| {
                        let was = std::mem::take(m);
                        let ChatMessage { id, chat, sender, created, .. } = was;
                        *m = ChatMessage { id, chat, sender, created, modified: at, deleted: Some(at), ..ChatMessage::default() };
                    });
                    s.done(local)
                })
            }
        }
    }

    /// What `what` tells of the space `chat`; one that isn't there is gone.
    fn of_space(&mut self, chat: &str, what: impl FnOnce(&mut Space) -> Vec<Said>) -> Vec<Said> {
        match self.spaces.iter_mut().find(|s| s.id == chat) {
            Some(s) => what(s),
            None => vec![Said::Gone { chat: chat.into() }],
        }
    }

    /// The first message `local` to someone the studio knows, in the conversation there is with them or in
    /// one made with it.
    fn start_with(&mut self, local: String, to: &DirectTo, text: NewText, now: i64) -> Vec<Said> {
        let named = |w: &&Who| match to {
            DirectTo::Person(id) => w.webex == id,
            DirectTo::Address(address) => w.email.eq_ignore_ascii_case(address),
        };
        let Some(who) = cast::ALL.iter().filter(|w| w.id != RILEY.id).find(named) else {
            return vec![Said::Started { local, result: Err(NotCreated::Refused) }];
        };
        let at = self.stamp(now);
        let id = match self.spaces.iter().find(|s| s.is_with(who)) {
            Some(s) => s.id.clone(),
            None => {
                let made = Space::new(&format!("sample-space-{at}"), None, &[&RILEY, who]);
                let id = made.id.clone();
                self.spaces.push(made);
                id
            }
        };
        self.of_space(&id.clone(), |s| {
            s.say(&RILEY, at, text, None);
            s.read_to = at;
            vec![s.rows(), Said::Started { local, result: Ok(id) }]
        })
    }

    /// A setting of `chat` kept on this computer, as the worker keeps it beside its copy.
    fn keep(&mut self, chat: &str, setting: &ChatSetting) {
        if !self.kept.iter().any(|l| l.chat == chat) {
            self.kept.push(LocalChat { chat: chat.into(), ..LocalChat::default() });
        }
        let Some(l) = self.kept.iter_mut().find(|l| l.chat == chat) else { return };
        match setting {
            ChatSetting::Favorite(on) => l.favorite = *on,
            ChatSetting::Notify(level) => l.level = *level,
            ChatSetting::MuteUntil(at) => l.muted_until = (*at).max(0),
            // The others aren't Webex's here.
            _ => {}
        }
        self.kept.retain(|l| !l.is_plain());
    }
}

/// The name of the file or picture attached.
fn name_of(part: &Part) -> String {
    let (Part::File { path } | Part::Picture { path }) = part;
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}
