// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the channel check learns besides each channel's first page: whether the listing follows
//! each thread's newest message, which end of a thread a cut expansion keeps, whether a second page
//! is given, which permissions a renewal of the sign-in says again, and a channel's folder. (That
//! the user is among a channel's members is said with the members.)
//!
//! It asks Graph for nine things more at most: the other replies of [`CUT_THREADS`] threads, one
//! second page, the folders of [`FOLDER_CHANNELS`] channels until one is given, one file of that
//! folder and the name of the user's own OneDrive (what the folder's host is measured against); and
//! the sign-in service, once, for a renewal. Each refusal is said on its line, and the check goes on.

use quatrelle_model::addr::trust::url_host;
use quatrelle_model::pim::teams::own_drive;

use super::*;
use crate::oauth::aadsts_code;

/// Threads whose other replies are read, when the expansion cut them.
pub(super) const CUT_THREADS: usize = 3;
/// Channels whose folder is asked for, until one is given: one has none until its files are opened.
const FOLDER_CHANNELS: usize = 3;

/// The six permissions, granted or not, as Microsoft lists them (by name, or by address).
pub(super) fn permissions_said(granted: &str) -> String {
    let granted: Vec<&str> = granted.split_whitespace().collect();
    if granted.is_empty() {
        return "not said by the sign-in".into();
    }
    let said: Vec<String> = TEAMS_CHANNELS_SCOPE
        .split(' ')
        .chain(TEAMS_CHANNELS_WRITE_SCOPE.split(' '))
        .map(|scope| {
            let short = scope.rsplit('/').next().unwrap_or(scope);
            let has = granted.iter().any(|g| g.eq_ignore_ascii_case(scope) || g.eq_ignore_ascii_case(short));
            format!("{short} {}", yes(has))
        })
        .collect();
    said.join(", ")
}

/// When a message was written, or last changed (`key`).
fn time(m: &Value, key: &str) -> Option<i64> {
    m.get(key).and_then(Value::as_str).and_then(ms_of)
}

/// A root's expanded replies.
fn replies_of(root: &Value) -> &[Value] {
    root.get("replies").and_then(Value::as_array).map_or(&[][..], Vec::as_slice)
}

/// The link to the replies the expansion left out, when it cut them.
fn rest_of(root: &Value) -> Option<&str> {
    root.get("replies@odata.nextLink").and_then(Value::as_str)
}

/// How the listing's order compares with each thread's newest message, two threads after two
/// threads, by when the messages were written and by when they last changed.
#[derive(Default)]
pub(super) struct Follows {
    pairs: usize,
    written: usize,
    changed: usize,
    /// Threads whose newest message isn't known: their replies were cut, or a time is missing.
    left_out: usize,
}

impl Follows {
    /// A page of root messages, each with its expanded replies.
    pub(super) fn page(&mut self, roots: &[Value]) {
        let mut before: Option<(i64, i64)> = None;
        for root in roots {
            let newest = |key: &str| std::iter::once(root).chain(replies_of(root)).filter_map(|m| time(m, key)).max();
            let now = newest("createdDateTime").zip(newest("lastModifiedDateTime")).filter(|_| rest_of(root).is_none());
            let Some((written, changed)) = now else {
                self.left_out += 1;
                continue;
            };
            if let Some((w, c)) = before {
                self.pairs += 1;
                self.written += usize::from(written > w);
                self.changed += usize::from(changed > c);
            }
            before = Some((written, changed));
        }
    }

    /// Whether the listing follows the threads' newest message. Settles whether a page already
    /// known and unchanged is where reading a channel stops, or whether every page is read again.
    pub(super) fn line(&self) -> String {
        let of = |out: usize| format!("{} (out of order {out} of {})", yes(out == 0), self.pairs);
        let said = match self.pairs {
            0 => "not known (no channel with two threads to compare)".into(),
            _ => format!("{}, their newest change: {}", of(self.written), of(self.changed)),
        };
        format!("the listing follows the threads' newest message: {said}; threads left out {}", self.left_out)
    }
}

/// A thread whose replies the expansion cut: the link to the others, and when the oldest and the
/// newest of those it kept were written.
struct Cut {
    at: usize,
    root: String,
    rest: String,
    oldest: i64,
    newest: i64,
}

/// A channel with more than a page: the link to the second, and the threads of the first.
struct Second {
    at: usize,
    link: String,
    first: HashSet<String>,
}

/// What the channels' first pages leave to ask for.
#[derive(Default)]
pub(super) struct Leads {
    cut: Vec<Cut>,
    second: Option<Second>,
}

impl Leads {
    /// The first page of the channel `at`: its first [`CUT_THREADS`] threads cut, over all the
    /// channels, and its second page's link, if no channel before it had one.
    pub(super) fn page(&mut self, at: usize, page: &Page) {
        for root in &page.items {
            if self.cut.len() >= CUT_THREADS {
                break;
            }
            let kept = || replies_of(root).iter().filter_map(|r| time(r, "createdDateTime"));
            if let (Some(rest), Some(id), Some(oldest), Some(newest)) = (rest_of(root), id_of(root), kept().min(), kept().max()) {
                self.cut.push(Cut { at, root: id, rest: rest.to_string(), oldest, newest });
            }
        }
        if let (None, Some(link)) = (&self.second, &page.next) {
            self.second = Some(Second { at, link: link.clone(), first: page.items.iter().filter_map(id_of).collect() });
        }
    }
}

impl Run<'_> {
    /// The six permissions as a renewal of the sign-in says them. Settles whether each renewal can
    /// be read for a permission taken back, or only the refusals say it.
    pub(super) fn renewal(&mut self) {
        let said = match &self.opts.renew {
            None => "not tried (the sign-in gave nothing to renew it with)".into(),
            Some(renew) => match renew() {
                Ok(granted) => permissions_said(&granted),
                // Its words can name the account: Microsoft's code alone, or the kind of failure.
                Err(NetError::Auth(text)) if aadsts_code(&text).is_some() => format!("no renewal ({})", aadsts_code(&text).unwrap_or_default()),
                Err(e) => format!("no renewal ({})", why(&e)),
            },
        };
        self.say(format!("after a renewal, permissions granted: {said}"));
    }

    /// The replies a cut expansion left out, by their link, for [`CUT_THREADS`] threads: older than
    /// all it kept (it keeps the newest), newer (the oldest), or neither. Settles whether a cut
    /// thread still shows its newest replies.
    pub(super) fn cut_replies(&mut self, picked: &[Picked], leads: &Leads) {
        if leads.cut.is_empty() {
            let said = if self.stopped.is_some() { "not asked" } else { "not tried (no thread whose replies were cut)" };
            self.say(format!("cut replies: {said}"));
            return;
        }
        let ([mut newest, mut oldest, mut neither], mut read, mut refused) = ([0usize; 3], 0usize, 0usize);
        let mut why_not = ByName::default();
        for cut in &leads.cut {
            let Some(p) = picked.get(cut.at) else { continue };
            if self.stopped.is_some() {
                break;
            }
            match self.ask(Some(cut.at), |c| c.replies(&p.team, &p.channel, &cut.root, Some(&cut.rest))) {
                Ok(page) => {
                    read += 1;
                    let left = || page.items.iter().filter_map(|m| time(m, "createdDateTime"));
                    match (left().min(), left().max()) {
                        (_, Some(last)) if last < cut.oldest => newest += 1,
                        (Some(first), _) if first > cut.newest => oldest += 1,
                        _ => neither += 1,
                    }
                }
                Err(e) => {
                    refused += 1;
                    why_not.add(why_id(&e));
                }
            }
        }
        let why = if refused > 0 { format!("; why: {}", why_not.said()) } else { String::new() };
        self.say(format!(
            "cut replies: the newest kept {newest}, the oldest kept {oldest}, neither {neither} (threads read {read}, refused {refused}{why})"
        ));
    }

    /// The second page of the first channel that has one: its threads, those the first page had
    /// already, and the replies that came with them. Settles whether a channel's history can be read
    /// from page to page.
    pub(super) fn second_page(&mut self, picked: &[Picked], leads: &Leads) {
        let second = leads.second.as_ref().and_then(|s| Some((s, picked.get(s.at)?)));
        let said = match second {
            _ if self.stopped.is_some() => "not asked".into(),
            None => "not tried (no channel with more than a page)".into(),
            Some((s, p)) => match self.ask(Some(s.at), |c| c.channel_messages(&p.team, &p.channel, TOP, true, Some(&s.link))) {
                Ok(page) => {
                    let again = page.items.iter().filter_map(id_of).filter(|id| s.first.contains(id)).count();
                    let replies: usize = page.items.iter().map(|r| replies_of(r).len()).sum();
                    format!("yes (threads {}, on the first page too {again}, replies expanded {replies})", page.items.len())
                }
                Err(e) => format!("no ({})", why_id(&e)),
            },
        };
        self.say(format!("a second page of messages: {said}"));
    }

    /// A channel's folder (a standard channel's rather than another's, which has a site of its own
    /// or another organisation's), whether it is on the organisation's SharePoint (never its name),
    /// and whether what it holds is given. Settles the Files button of a channel.
    pub(super) fn folder(&mut self, picked: &[Picked]) {
        let mut order: Vec<usize> = (0..picked.len()).collect();
        order.sort_by_key(|i| picked.get(*i).is_none_or(|p| !p.standard));
        let (mut refused, mut why_not) = (0usize, ByName::default());
        for i in order.into_iter().take(FOLDER_CHANNELS) {
            let Some(p) = picked.get(i) else { continue };
            if self.stopped.is_some() {
                break;
            }
            match self.ask(Some(i), |c| c.channel_folder(&p.team, &p.channel)) {
                Ok(folder) => {
                    let (host, files) = (self.on_our_sharepoint(&folder), self.folder_files(i, &folder));
                    let before = if refused > 0 { format!("; channels refused before it {refused}, why: {}", why_not.said()) } else { String::new() };
                    self.say(format!("a channel's folder: yes (host: this organisation's SharePoint {host}; its files listed: {files}{before})"));
                    return;
                }
                Err(e) => {
                    refused += 1;
                    why_not.add(why_id(&e));
                }
            }
        }
        let said = match () {
            _ if refused > 0 => format!("no (channels asked {refused}; why: {})", why_not.said()),
            _ if self.stopped.is_some() => "not asked".into(),
            _ => "not tried (no channel)".into(),
        };
        self.say(format!("a channel's folder: {said}"));
    }

    /// Whether a folder's page is on the SharePoint of the user's organisation, by the name of their
    /// own OneDrive; `not known` without one, or when the folder's address can't be read for sure.
    fn on_our_sharepoint(&mut self, folder: &Value) -> &'static str {
        let host = text_of(folder, "webUrl").filter(|u| u.starts_with("https://")).and_then(|u| url_host(&u));
        let Some(host) = host else { return "not known" };
        match self.ask(None, TeamsClient::drive_host) {
            Ok(Some(mine)) => yes(own_drive(&host, &mine)),
            _ => "not known",
        }
    }

    /// Whether the folder of the channel `at` says what it holds: one file asked for, none said.
    fn folder_files(&mut self, at: usize, folder: &Value) -> String {
        let drive = folder.pointer("/parentReference/driveId").and_then(Value::as_str);
        let (Some(drive), Some(item)) = (drive, id_of(folder)) else { return "not tried (no id)".into() };
        if self.stopped.is_some() {
            return "not asked".into();
        }
        match self.ask(Some(at), |c| c.folder_items(drive, &item, 1, None)) {
            Ok(_) => "yes".into(),
            Err(e) => format!("no ({})", why_id(&e)),
        }
    }
}
