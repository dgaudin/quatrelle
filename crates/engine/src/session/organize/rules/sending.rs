// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a rule run here sends by itself: a message forwarded, redirected, or answered with a
//! template.
//!
//! Two programs that answer each other never stop: nothing is sent for mail a program, a list or
//! the account itself wrote, or that a rule of this account sent on already (RFC 3834, and
//! `mime::ruled`); what goes says a program sent it; one answer goes to a sender in a week, for
//! each rule; and an account's rules send [`HOUR_MAX`] messages an hour, no more. Sent again
//! after a crash would be worse than not sent: what goes is written down first.

use mime::Ruled;
use mime::rich::Styles;

use super::running::Turn;
use super::*;
use crate::session::writing::{Quote, attached};

/// What rules sent lately, kept with the account's cache.
const SENT_DOC: &str = "rules-sent.json";
/// The most messages an account's rules send in an hour.
pub(crate) const HOUR_MAX: usize = 60;
/// How long a sender isn't answered again by the same rule.
const AGAIN: i64 = 7 * 86_400;
/// How long a message a rule sent is remembered, not to be sent again; and the most of them.
const PASSED_AGE: i64 = 30 * 86_400;
const PASSED_MAX: usize = 2_000;
/// How soon mail that answers what a rule sent has to come to look like a program's, not
/// someone's.
const LOOP_AGE: i64 = 600;
/// The most senders remembered as answered; the oldest go first.
const ANSWERED_MAX: usize = 2_000;
/// Mail older than this, arriving after weeks away, isn't answered, nor sent on.
const ANSWER_AGE: i64 = 2 * 86_400;
const FORWARD_AGE: i64 = 7 * 86_400;

/// What an account's rules sent lately.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Sendings {
    /// The senders answered, by rule and address: when.
    answered: BTreeMap<String, i64>,
    /// When each message of the last hour went.
    times: Vec<i64>,
    /// What each rule sent on already, by what it does and the message's own id: when. The same
    /// message under another number (put back in the Inbox) is still the same.
    passed: BTreeMap<String, i64>,
    /// The ids of what rules sent in the last minutes, to know an answer to one.
    #[serde(skip)]
    ids: BTreeMap<String, i64>,
    /// Who answered one so soon that a rule was about to send again, by rule: when.
    #[serde(skip)]
    back: BTreeMap<String, i64>,
    /// Said already that the hour's number is reached, or that the account can't send.
    #[serde(skip)]
    told: bool,
}

impl Sendings {
    /// Whether one more may go at `now`.
    fn room(&mut self, now: i64) -> bool {
        self.times.retain(|t| *t > now.saturating_sub(3600) && *t <= now);
        let room = self.times.len() < HOUR_MAX;
        self.told &= !room;
        room
    }

    /// Whether `m` answers what a rule sent minutes ago.
    fn answers_a_rule(&mut self, m: &Summary, now: i64) -> bool {
        self.ids.retain(|_, at| *at > now.saturating_sub(LOOP_AGE) && *at <= now);
        self.back.retain(|_, at| *at > now.saturating_sub(LOOP_AGE) && *at <= now);
        std::iter::once(&m.in_reply_to).chain(&m.references).any(|id| self.ids.contains_key(id))
    }
}

/// `map` with one more, the oldest gone when there are too many.
fn remember(map: &mut BTreeMap<String, i64>, key: String, now: i64, age: i64, most: usize) {
    map.retain(|_, at| *at > now.saturating_sub(age) && *at <= now);
    while map.len() >= most {
        let Some(oldest) = map.iter().min_by_key(|(_, at)| **at).map(|(k, _)| k.clone()) else { break };
        map.remove(&oldest);
    }
    map.insert(key, now);
}

/// An address nobody reads the answers of, by its name (RFC 3834 §2, RFC 2142).
fn unanswerable(address: &str) -> bool {
    let name = address.split('@').next().unwrap_or_default().to_ascii_lowercase();
    let flat: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    ["noreply", "donotreply", "mailerdaemon", "postmaster", "bounce", "bounces"]
        .iter()
        .any(|n| flat == *n || flat.starts_with(n) || flat.ends_with(n))
        || name.starts_with("owner-")
        || name.ends_with("-request")
}

impl Session {
    fn sendings(&mut self, account: &str) -> &mut Sendings {
        if !self.rules_work.sendings.contains_key(account) {
            let kept = self.store.as_ref().map(|s| s.load_account_doc::<Sendings>(account, SENT_DOC));
            let kept = kept.and_then(|r| r.map_err(|e| log::warn!("{account}: what its rules sent couldn't be read: {e}")).ok());
            self.rules_work.sendings.insert(account.to_string(), kept.unwrap_or_default());
        }
        self.rules_work.sendings.entry(account.to_string()).or_default()
    }

    /// Whether the account's rules may send one more message now; the hour's number reached is
    /// said, once.
    fn rules_may_send(&mut self, account: &str) -> bool {
        let now = self.clock.now;
        let sent = self.sendings(account);
        if sent.room(now) {
            return true;
        }
        if !std::mem::replace(&mut sent.told, true) {
            self.notice_with("Your rules have sent {n} messages in an hour: the others stay here, not sent", &[("n", &HOUR_MAX.to_string())], true);
        }
        false
    }

    /// Written down before it goes. False when it can't be: it doesn't go then.
    fn note_sending(&mut self, account: &str, answered: Option<String>, passed: Option<String>, id: String) -> bool {
        let now = self.clock.now;
        let sent = self.sendings(account);
        sent.times.push(now);
        if let Some(who) = answered {
            remember(&mut sent.answered, who, now, AGAIN, ANSWERED_MAX);
        }
        if let Some(what) = passed {
            remember(&mut sent.passed, what, now, PASSED_AGE, PASSED_MAX);
        }
        if !id.is_empty() {
            remember(&mut sent.ids, id, now, LOOP_AGE, PASSED_MAX);
        }
        let Some(store) = self.store.clone() else { return true };
        let Some(sent) = self.rules_work.sendings.get(account) else { return true };
        match store.save_account_doc(account, SENT_DOC, sent) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("{account}: a rule sent nothing, as it couldn't be written down: {e}");
                false
            }
        }
    }

    /// Do one sending of rule `r` for `m`. Whether it went.
    pub(super) fn rule_mail(&mut self, m: &Summary, r: &Rule, act: &RuleAction, turn: Turn, read: Option<(&[u8], &Ruled)>) -> bool {
        match self.rule_mail_checked(m, r, act, turn, read) {
            Ok(()) => true,
            Err(why) => {
                log::info!("rules: {}: \"{}\" sent nothing: {why}", m.key.account, r.name);
                false
            }
        }
    }

    fn rule_mail_checked(&mut self, m: &Summary, r: &Rule, act: &RuleAction, turn: Turn, read: Option<(&[u8], &Ruled)>) -> Result<(), String> {
        let (raw, ruled) = read.ok_or("its source couldn't be read")?;
        let account = m.key.account.clone();
        let answer = matches!(act, RuleAction::Reply(_));
        let mine = self.my_addresses();
        let me = |a: &str| mine.iter().any(|x| x.eq_ignore_ascii_case(a.trim()));
        if ruled.automatic {
            return Err("it was written by a program, or sent in bulk".into());
        }
        if m.from.email.trim().is_empty() || me(&m.from.email) {
            return Err("it has no sender, or comes from you".into());
        }
        if ruled.passed_by.iter().any(|a| me(a)) {
            return Err("a rule of yours sent it already".into());
        }
        if turn == Turn::Arrived {
            let age = self.clock.now.saturating_sub(m.received_at());
            if age > if answer { ANSWER_AGE } else { FORWARD_AGE } {
                return Err("it came too long ago".into());
            }
            if if answer { m.flags.answered } else { m.flags.forwarded } {
                return Err("it was already".into());
            }
        }
        if !act.within_bounds() {
            return Err("it names too many addresses".into());
        }
        let passed = (turn == Turn::Arrived && !m.message_id.is_empty()).then(|| {
            let does = serde_json::to_string(act).unwrap_or_default();
            agreed::print(&[&does, &m.message_id, &m.from.email.trim().to_lowercase()])
        });
        if passed.as_ref().is_some_and(|p| self.sendings(&account).passed.contains_key(p)) {
            return Err("it sent this message already".into());
        }
        // From here on it's the rule that should have sent: what stops it is said.
        if self.send_block(&account).is_some() {
            if !std::mem::replace(&mut self.sendings(&account).told, true) {
                self.notice_with("{subject}: not sent, this account can't send mail", &[("subject", &r.name)], true);
            }
            return Err("the account can't send".into());
        }
        let mut to: Vec<String> = Vec::new();
        for a in act.recipients() {
            let a = asked::address(a).ok_or("an address of it isn't one")?;
            // Not back to whoever wrote it either: a program there may send it here again.
            if !me(&a)
                && !a.eq_ignore_ascii_case(m.from.email.trim())
                && !ruled.passed_by.iter().any(|p| p.trim().eq_ignore_ascii_case(&a))
                && !to.contains(&a)
            {
                to.push(a);
            }
        }
        let mut answered = None;
        if answer {
            let own = self.addresses_of(&account);
            let named = m.to.iter().chain(&m.cc).any(|a| own.iter().any(|o| o.eq_ignore_ascii_case(a.email.trim())));
            let back = ruled.return_path.clone().unwrap_or_else(|| m.from.email.trim().to_string());
            let back = asked::address(&back).ok_or("there is nowhere to answer")?;
            if !named || ruled.no_answer || unanswerable(&m.from.email) || unanswerable(&back) || me(&back) {
                return Err("its sender isn't to be answered by a program".into());
            }
            let who = format!("{}\n{}", r.name, back.to_ascii_lowercase());
            let week = self.clock.now.saturating_sub(AGAIN);
            if self.sendings(&account).answered.get(&who).is_some_and(|at| *at > week) {
                return Err("its sender had an answer this week".into());
            }
            answered = Some(who);
            to = vec![back];
        }
        if to.is_empty() {
            return Err("it would go to nobody else".into());
        }
        if turn == Turn::Arrived && self.goes_round(m, r) {
            return Err("it answers what a rule of yours sent: they'd go on for ever".into());
        }
        if !self.rules_may_send(&account) {
            return Err("the hour's number is reached".into());
        }
        let (email, exchange) =
            self.account(&account).map(|a| (a.config.email.clone(), a.config.ews.is_some() || a.config.graph.is_some())).unwrap_or_default();
        let raw = match act {
            RuleAction::Redirect(_) if exchange => return Err("its server redirects by itself, or not at all".into()),
            RuleAction::Redirect(_) => {
                let mid = mime::new_message_id(&email, self.clock.now, self.random());
                mime::redirected(raw.to_vec(), &email, &to, self.clock.now, &mid)
            }
            _ => {
                let c = self.rule_compose(m, act, raw, ruled, &to)?;
                let mut ids = self.mention_ids();
                let d = self.compose_draft(&c, &mut ids).map_err(|e| e.to_string())?;
                let (built, _) = self.compose_bytes(&c, &d).map_err(|e| e.to_string())?;
                mime::sent_by_rule(&built, &email, answer)
            }
        };
        if !self.note_sending(&account, answered, passed, mime::written_message_id(&raw)) {
            return Err("it couldn't be written down".into());
        }
        self.rule_mail_goes(m, r, act, raw, email, to)
    }

    /// Whether `m`, that rule `r` is about to send something for, answers what a rule sent minutes
    /// ago for the second time from the same sender: something there answers by itself without
    /// saying so. The rule is off then, and that's said.
    fn goes_round(&mut self, m: &Summary, r: &Rule) -> bool {
        let now = self.clock.now;
        let who = format!("{}\n{}", r.name, m.from.email.trim().to_lowercase());
        let sent = self.sendings(&m.key.account);
        if !sent.answers_a_rule(m, now) || sent.back.insert(who, now).is_none() {
            return false;
        }
        let mut off = false;
        for k in self.rules.iter_mut().filter(|k| k.enabled && *k == r) {
            (k.enabled, off) = (false, true);
            k.agreed.clear();
        }
        if off {
            self.save_rules();
            self.notice_with(
                "The rule \"{rule}\" is off: {sender} answers by itself what it sends, and they'd go on for ever",
                &[("rule", &r.name), ("sender", m.from.email.trim())],
                true,
            );
        }
        true
    }

    /// The message a rule writes: a forward as one made by hand, without a signature; an answer
    /// as its template has it.
    fn rule_compose(&mut self, m: &Summary, act: &RuleAction, raw: &[u8], ruled: &Ruled, to: &[String]) -> Result<Compose, String> {
        let account = m.key.account.clone();
        let mut parsed = ruled.parsed.clone().ok_or("its source couldn't be read")?;
        let me = self.me(&account);
        let id = self.fresh_id();
        let mode = if matches!(act, RuleAction::Reply(_)) { ReplyMode::Reply } else { ReplyMode::Forward };
        let mut c = Compose { id, account, to: to.join(", "), mode: Some(mode), html: self.prefs.compose_html, ..Default::default() };
        match act {
            RuleAction::Reply(title) => {
                let t = self.template(title).ok_or("its template is gone")?;
                let (d, _) = mime::reply_doc(&parsed, mode, &me, &self.clock, "", &self.quote_words);
                (c.subject, c.in_reply_to, c.references) = (d.subject, d.in_reply_to, d.references);
                (c.body, c.styles) = t.parts();
            }
            // Sealed, what there is to quote isn't what it says: it goes whole.
            RuleAction::Forward(_) if !ruled.sealed => {
                let shown = Arc::new(parsed.clone());
                let (inline, quoted, given) = mime::quoted_pictures_given(&mut parsed, raw);
                let html = mime::html_body(raw).filter(|_| parsed.had_html).unwrap_or_default();
                let quote = Quote::of(m.key.clone(), shown, &parsed, &given, &html).map(Arc::new);
                let (d, styles) = match quote {
                    Some(_) => mime::reply_head_doc(&parsed, mode, &me, &self.clock, "", &self.quote_words),
                    None => mime::reply_doc(&parsed, mode, &me, &self.clock, "", &self.quote_words),
                };
                for a in parsed.attachments.iter().filter(|a| !quoted.contains(&a.index)) {
                    if let Some(out) = mime::attachment_out(raw, a.index) {
                        c.attachments.push(OutAttachment { name: a.name.clone(), ..out });
                    }
                }
                (c.subject, c.references, c.body, c.styles) = (d.subject, d.references, d.body, styles);
                (c.inline, c.quote) = (inline, quote);
            }
            _ => {
                let (d, _) = mime::reply_doc(&parsed, mode, &me, &self.clock, "", &self.quote_words);
                (c.subject, c.references, c.styles) = (d.subject, d.references, Styles::default());
                c.attachments = vec![attached(&parsed.subject, raw.to_vec())];
            }
        }
        // Where the photos were taken stays here, as in what's sent by hand.
        if !self.prefs.keep_photo_location {
            for a in &mut c.attachments {
                if let Some(clean) = mime::without_location(&a.data) {
                    a.data = clean;
                }
            }
        }
        Ok(c)
    }

    /// On its way: from the account, with a copy in Sent but for a message sent on as it came.
    fn rule_mail_goes(&mut self, m: &Summary, r: &Rule, act: &RuleAction, raw: Vec<u8>, from: String, to: Vec<String>) -> Result<(), String> {
        let account = m.key.account.clone();
        let sent_folder = match act {
            RuleAction::Redirect(_) => None,
            _ => self.account(&account).and_then(|a| a.folder(FolderRole::Sent)).map(|f| f.path.clone()),
        };
        log::info!("rules: {account}: \"{}\" sends {} to {} addresses", r.name, m.key.uid, to.len());
        if self.account(&account).is_some_and(AccountState::is_local) {
            if let Some(folder) = &sent_folder {
                self.file_locally(&account, folder, &raw, true).map_err(|e| e.to_string())?;
            }
            self.rule_sent(&r.name);
        } else {
            let id = self.fresh_id();
            if self.rules_work.out.len() < 1000 {
                self.rules_work.out.insert(id, r.name.clone());
            }
            self.jobs.push(Job::Send { account, id, raw, from, recipients: to, sent_folder, options: Default::default() });
        }
        // Marked now, before anything moves it: seen again, it isn't sent again.
        let flag = if matches!(act, RuleAction::Reply(_)) { Flag::Answered } else { Flag::Forwarded };
        self.mark_original(m.key.clone(), flag, false);
        Ok(())
    }

    fn rule_sent(&mut self, rule: &str) {
        self.notice_with("The rule \"{rule}\" sent a message", &[("rule", rule)], false);
    }

    /// The server took message `id`: whether a rule sent it (said by its name then).
    pub(in crate::session) fn rule_mail_sent(&mut self, id: u64) -> bool {
        let Some(rule) = self.rules_work.out.remove(&id) else { return false };
        self.rule_sent(&rule);
        true
    }

    /// Message `id` didn't go: whether a rule sent it (said by its name then).
    pub(in crate::session) fn rule_mail_failed(&mut self, id: u64, error: &str) -> bool {
        let Some(rule) = self.rules_work.out.remove(&id) else { return false };
        self.notice_with("The rule \"{rule}\" couldn't send a message: {error}", &[("rule", &rule), ("error", error)], true);
        true
    }
}
