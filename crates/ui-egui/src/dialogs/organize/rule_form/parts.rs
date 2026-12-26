// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the rule editor offers: the tests, for its conditions and its exceptions alike, and the
//! actions, each as its fields hold it. A part left as it was is saved as it was, to the second
//! or the comma its fields don't show.

use quatrelle_engine::model::{Sensitivity, dates};

use super::*;

/// The tests offered. Rules made elsewhere have no other: one with a test Quatrelle doesn't know
/// isn't opened here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuleTest {
    #[default]
    From,
    To,
    Subject,
    AnyText,
    HasAttachment,
    Bulk,
    /// A mailing list, by its `List-Id` (issue #288).
    ListId,
    /// A list of senders, any of which matches (Exchange's "from these people").
    FromAny,
    /// A list of recipients.
    ToAny,
    /// A list of subjects.
    SubjectAny,
    /// Words of the text.
    Body,
    SubjectOrBody,
    /// Words of a header, or of any.
    Header,
    Importance,
    Sensitivity,
    Category,
    Size,
    Received,
    OnlyToMe,
    ToMe,
    CcMe,
    ToOrCcMe,
    NotToMe,
    MeetingRequest,
}

impl RuleTest {
    /// In the order they're offered: people, words, then the rest.
    pub(crate) const ALL: [RuleTest; 24] = [
        RuleTest::From,
        RuleTest::FromAny,
        RuleTest::To,
        RuleTest::ToAny,
        RuleTest::ToMe,
        RuleTest::CcMe,
        RuleTest::ToOrCcMe,
        RuleTest::OnlyToMe,
        RuleTest::NotToMe,
        RuleTest::Subject,
        RuleTest::SubjectAny,
        RuleTest::Body,
        RuleTest::SubjectOrBody,
        RuleTest::AnyText,
        RuleTest::Header,
        RuleTest::ListId,
        RuleTest::Bulk,
        RuleTest::HasAttachment,
        RuleTest::MeetingRequest,
        RuleTest::Importance,
        RuleTest::Sensitivity,
        RuleTest::Category,
        RuleTest::Size,
        RuleTest::Received,
    ];
    pub(crate) fn label(self) -> &'static str {
        tl!(match self {
            RuleTest::From => "From contains",
            RuleTest::To => "To or Cc contains",
            RuleTest::Subject => "Subject contains",
            RuleTest::AnyText => "Sender, recipients or subject contain",
            RuleTest::HasAttachment => "Has attachments",
            RuleTest::Bulk => "Is a newsletter or list mail",
            RuleTest::ListId => "Mailing list (List-Id) contains",
            RuleTest::FromAny => "From one of these",
            RuleTest::ToAny => "To or Cc one of these",
            RuleTest::SubjectAny => "Subject has one of these (comma-separated)",
            RuleTest::Body => "Text contains",
            RuleTest::SubjectOrBody => "Subject or text contains",
            RuleTest::Header => "A header contains",
            RuleTest::Importance => "Importance is",
            RuleTest::Sensitivity => "Sensitivity is",
            RuleTest::Category => "Has the category",
            RuleTest::Size => "Size is",
            RuleTest::Received => "Received between",
            RuleTest::OnlyToMe => "Sent only to me",
            RuleTest::ToMe => "I'm in To",
            RuleTest::CcMe => "I'm in Cc",
            RuleTest::ToOrCcMe => "I'm in To or Cc",
            RuleTest::NotToMe => "I'm not in To",
            RuleTest::MeetingRequest => "Is a meeting request",
        })
    }
    /// One text, or a list of them.
    pub(crate) fn needs_text(self) -> bool {
        matches!(
            self,
            RuleTest::From
                | RuleTest::To
                | RuleTest::Subject
                | RuleTest::AnyText
                | RuleTest::ListId
                | RuleTest::FromAny
                | RuleTest::ToAny
                | RuleTest::SubjectAny
                | RuleTest::Body
                | RuleTest::SubjectOrBody
                | RuleTest::Header
        )
    }
    /// Whether its text is a list of words, any of which is enough.
    pub(super) fn words(self) -> bool {
        matches!(self, RuleTest::SubjectAny | RuleTest::Body | RuleTest::SubjectOrBody | RuleTest::Header)
    }
}

/// The actions offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuleDo {
    #[default]
    MoveTo,
    CopyTo,
    Archive,
    Delete,
    DeleteForGood,
    Categorize,
    MarkRead,
    Flag,
    Pin,
    Importance,
    Forward,
    ForwardAsAttachment,
    Redirect,
    Reply,
    Notify,
}

impl RuleDo {
    pub(crate) const ALL: [RuleDo; 15] = [
        RuleDo::MoveTo,
        RuleDo::CopyTo,
        RuleDo::Archive,
        RuleDo::Delete,
        RuleDo::DeleteForGood,
        RuleDo::Categorize,
        RuleDo::MarkRead,
        RuleDo::Flag,
        RuleDo::Pin,
        RuleDo::Importance,
        RuleDo::Forward,
        RuleDo::ForwardAsAttachment,
        RuleDo::Redirect,
        RuleDo::Reply,
        RuleDo::Notify,
    ];
    pub(crate) fn label(self) -> &'static str {
        tl!(match self {
            RuleDo::MoveTo => "Move to folder",
            RuleDo::CopyTo => "Copy to folder",
            RuleDo::Archive => "Archive",
            RuleDo::Delete => "Delete",
            RuleDo::DeleteForGood => "Delete for good",
            RuleDo::Categorize => "Categorize",
            RuleDo::MarkRead => "Mark as read",
            RuleDo::Flag => "Flag",
            RuleDo::Pin => "Pin",
            RuleDo::Importance => "Set the importance",
            RuleDo::Forward => "Forward to",
            RuleDo::ForwardAsAttachment => "Forward as an attachment to",
            RuleDo::Redirect => "Redirect to",
            RuleDo::Reply => "Reply with a template",
            RuleDo::Notify => "Show a notification",
        })
    }
    /// Whether it sends the message on to addresses.
    pub(crate) fn sends_on(self) -> bool {
        matches!(self, RuleDo::Forward | RuleDo::ForwardAsAttachment | RuleDo::Redirect)
    }
    /// Whether a rule for the mail one sends can do it.
    pub(crate) fn for_sent(self) -> bool {
        !self.sends_on() && !matches!(self, RuleDo::Reply | RuleDo::DeleteForGood | RuleDo::Importance)
    }
}

/// One end of "Received between": whether it counts, its moment, and the day and hour typed for
/// it (written from the moment when first drawn).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct When {
    pub on: bool,
    pub at: Option<i64>,
    /// The day and the hour as typed; an hour left empty is the start of the day, or its end.
    pub typed: Option<(String, String)>,
}

impl When {
    fn of(at: Option<i64>) -> When {
        When { on: at.is_some(), at, typed: None }
    }

    /// The day and the hour to edit; `end`: this is the end of the time looked at.
    pub(super) fn fields(&mut self, end: bool, clock: &dates::Clock) -> &mut (String, String) {
        let at = self.at;
        self.typed.get_or_insert_with(|| {
            let Some(at) = at else { return Default::default() };
            let c = dates::civil(at, clock);
            let edge = clock.local(at).rem_euclid(86_400) == if end { 86_399 } else { 0 };
            let hour = if edge { String::new() } else { format!("{:02}:{:02}", c.hour, c.minute) };
            (format!("{:04}-{:02}-{:02}", c.year, c.month, c.day), hour)
        })
    }

    /// What was typed is taken: its moment, or none when it isn't one.
    pub(super) fn take(&mut self, end: bool, clock: &dates::Clock) {
        let Some((day, hour)) = &self.typed else { return };
        let whole = hour.trim().is_empty();
        let hour = if !whole {
            hour.as_str()
        } else if end {
            "23:59"
        } else {
            "00:00"
        };
        let extra = if whole && end { 59 } else { 0 };
        self.at = crate::reading::parse_local(day, hour).map(|(d, m)| clock.utc(d.saturating_mul(86_400).saturating_add(m * 60 + extra)));
        self.on = true;
    }

    fn moment(&self) -> Result<Option<i64>, String> {
        match (self.on, self.at) {
            (false, _) => Ok(None),
            (true, Some(at)) => Ok(Some(at)),
            (true, None) => Err(tl!("Type the day as YYYY-MM-DD").into()),
        }
    }
}

/// One test of a rule being written.
#[derive(Clone, Debug, Default)]
pub struct RuleCond {
    pub test: RuleTest,
    /// The words or addresses looked for, or a category's name.
    pub text: String,
    /// The header looked in (`A header contains`); empty: any of them.
    pub header: String,
    /// The importance looked for: 1 high, 0 normal, -1 low.
    pub level: i8,
    pub sensitivity: Sensitivity,
    /// The size's two ends as typed, in KB.
    pub least: String,
    pub most: String,
    pub after: When,
    pub before: When,
    /// The test this was opened from: it's saved as it was while the fields are.
    pub was: Option<Condition>,
}

/// One action of a rule being written.
#[derive(Clone, Debug, Default)]
pub struct RuleAct {
    pub action: RuleDo,
    /// A folder path (`Move to folder`), a category name (`Categorize`), addresses, a template's
    /// title or a notification's words.
    pub target: String,
    /// The account the folder of `Move to folder` is in (`None`: the rule's own, or for a rule
    /// for every account, each message's own).
    pub account: Option<String>,
    /// The importance to give: 1 high, 0 normal, -1 low.
    pub level: i8,
    /// The action this was opened from: it's saved as it was while the fields are.
    pub was: Option<RuleAction>,
}

/// A list of words as typed: separated by commas or semicolons, one that holds either between
/// quotes (a quote of its own doubled).
pub(crate) fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        // Quoted: up to its closing quote, when nothing but a separator follows.
        if let Some(inside) = rest.strip_prefix('"')
            && let Some((word, after)) = quoted(inside)
        {
            if !word.trim().is_empty() {
                out.push(word);
            }
            let Some(next) = after.trim_start().strip_prefix([',', ';']) else { return out };
            rest = next;
            continue;
        }
        let (word, next) = rest.split_once([',', ';']).map_or((rest, None), |(w, n)| (w, Some(n)));
        if !word.trim().is_empty() {
            out.push(word.trim().to_string());
        }
        let Some(next) = next else { return out };
        rest = next;
    }
}

/// The word `text` starts with, up to its closing quote, and what follows; `None` when it has no
/// closing quote before a separator or the end.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut word = String::new();
    let mut rest = text;
    loop {
        let (before, after) = rest.split_once('"')?;
        word.push_str(before);
        if let Some(more) = after.strip_prefix('"') {
            word.push('"');
            rest = more;
            continue;
        }
        let ends = after.trim_start();
        return (ends.is_empty() || ends.starts_with([',', ';'])).then_some((word, after));
    }
}

/// The reverse of [`words`].
pub(crate) fn words_text(v: &[String]) -> String {
    let one = |w: &String| {
        if w.contains([',', ';']) || w.starts_with('"') || w.trim() != w { format!("\"{}\"", w.replace('"', "\"\"")) } else { w.clone() }
    };
    v.iter().map(one).collect::<Vec<_>>().join("; ")
}

/// A size as typed, in KB: empty is none.
fn kilobytes(text: &str) -> Result<Option<u32>, String> {
    match text.trim() {
        "" => Ok(None),
        t => t.parse().map(Some).map_err(|_| tl!("Type the size as a whole number of KB").to_string()),
    }
}

impl RuleCond {
    pub(crate) fn of(c: &Condition) -> RuleCond {
        let mut f = RuleCond { was: Some(c.clone()), ..Default::default() };
        (f.test, f.text) = match c {
            // As the field writes them: a text with a comma in quotes, so it reads back whole.
            Condition::From(t) => (RuleTest::From, matched_text(std::slice::from_ref(t))),
            Condition::To(t) => (RuleTest::To, matched_text(std::slice::from_ref(t))),
            Condition::Subject(t) => (RuleTest::Subject, t.clone()),
            Condition::AnyText(t) => (RuleTest::AnyText, t.clone()),
            Condition::HasAttachment => (RuleTest::HasAttachment, String::new()),
            Condition::Bulk => (RuleTest::Bulk, String::new()),
            Condition::ListId(t) => (RuleTest::ListId, t.clone()),
            Condition::FromAny(v) => (RuleTest::FromAny, matched_text(v)),
            Condition::ToAny(v) => (RuleTest::ToAny, matched_text(v)),
            Condition::SubjectAny(v) => (RuleTest::SubjectAny, words_text(v)),
            Condition::Body(v) => (RuleTest::Body, words_text(v)),
            Condition::SubjectOrBody(v) => (RuleTest::SubjectOrBody, words_text(v)),
            Condition::Header { name, any } => {
                f.header = name.clone();
                (RuleTest::Header, words_text(any))
            }
            Condition::Importance(n) => {
                f.level = *n;
                (RuleTest::Importance, String::new())
            }
            Condition::Sensitivity(x) => {
                f.sensitivity = *x;
                (RuleTest::Sensitivity, String::new())
            }
            Condition::Category(c) => (RuleTest::Category, c.clone()),
            Condition::Size { min, max } => {
                let said = |n: &Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                (f.least, f.most) = (said(min), said(max));
                (RuleTest::Size, String::new())
            }
            Condition::Received { after, before } => {
                (f.after, f.before) = (When::of(*after), When::of(*before));
                (RuleTest::Received, String::new())
            }
            Condition::OnlyToMe => (RuleTest::OnlyToMe, String::new()),
            Condition::ToMe => (RuleTest::ToMe, String::new()),
            Condition::CcMe => (RuleTest::CcMe, String::new()),
            Condition::ToOrCcMe => (RuleTest::ToOrCcMe, String::new()),
            Condition::NotToMe => (RuleTest::NotToMe, String::new()),
            Condition::MeetingRequest => (RuleTest::MeetingRequest, String::new()),
        };
        f
    }

    /// Whether the fields say what `o`'s do.
    fn says(&self, o: &RuleCond) -> bool {
        let when = |a: &When, b: &When| a.on == b.on && a.at == b.at;
        (self.test, &self.text, &self.header, self.level, self.sensitivity, &self.least, &self.most)
            == (o.test, &o.text, &o.header, o.level, o.sensitivity, &o.least, &o.most)
            && when(&self.after, &o.after)
            && when(&self.before, &o.before)
    }

    /// The test the fields say, or what they lack.
    pub(crate) fn condition(&self) -> Result<Condition, String> {
        if let Some(was) = self.was.as_ref().filter(|w| self.says(&RuleCond::of(w))) {
            return Ok(was.clone());
        }
        let t = self.text.trim().to_string();
        // The addresses alone, names as typed (`Doe, John <j@x.fr>` is `j@x.fr`): a text of
        // separators only says nothing either.
        let entries = matched(&self.text);
        let several = words(&self.text);
        let address_test = rule_field(0, self.test).is_some();
        if self.test.needs_text() && (t.is_empty() || (address_test && entries.is_empty()) || (self.test.words() && several.is_empty())) {
            return Err(tl!("Say what to look for").into());
        }
        Ok(match self.test {
            RuleTest::From => Condition::From(entries.into_iter().next().unwrap_or_default()),
            RuleTest::To => Condition::To(entries.into_iter().next().unwrap_or_default()),
            RuleTest::Subject => Condition::Subject(t),
            RuleTest::AnyText => Condition::AnyText(t),
            RuleTest::HasAttachment => Condition::HasAttachment,
            RuleTest::Bulk => Condition::Bulk,
            RuleTest::ListId => Condition::ListId(t),
            RuleTest::FromAny => Condition::FromAny(entries),
            RuleTest::ToAny => Condition::ToAny(entries),
            RuleTest::SubjectAny => Condition::SubjectAny(several),
            RuleTest::Body => Condition::Body(several),
            RuleTest::SubjectOrBody => Condition::SubjectOrBody(several),
            RuleTest::Header => {
                let name = self.header.trim().trim_end_matches(':').trim_end().to_string();
                if !name.is_empty() && !quatrelle_engine::model::organize::is_header_name(&name) {
                    return Err(tl!("A header's name has no space or accent").into());
                }
                Condition::Header { name, any: several }
            }
            RuleTest::Importance => Condition::Importance(self.level),
            RuleTest::Sensitivity => Condition::Sensitivity(self.sensitivity),
            RuleTest::Category if t.is_empty() => return Err(tl!("Pick a category").into()),
            RuleTest::Category => Condition::Category(t),
            RuleTest::Size => {
                let (min, max) = (kilobytes(&self.least)?, kilobytes(&self.most)?);
                match (min, max) {
                    (None, None) => return Err(tl!("Type the size as a whole number of KB").into()),
                    (Some(a), Some(b)) if a > b => return Err(tl!("The first size is over the second").into()),
                    _ => Condition::Size { min, max },
                }
            }
            RuleTest::Received => {
                let (after, before) = (self.after.moment()?, self.before.moment()?);
                match (after, before) {
                    (None, None) => return Err(tl!("Type the day as YYYY-MM-DD").into()),
                    (Some(a), Some(b)) if a > b => return Err(tl!("The first day is after the second").into()),
                    _ => Condition::Received { after, before },
                }
            }
            RuleTest::OnlyToMe => Condition::OnlyToMe,
            RuleTest::ToMe => Condition::ToMe,
            RuleTest::CcMe => Condition::CcMe,
            RuleTest::ToOrCcMe => Condition::ToOrCcMe,
            RuleTest::NotToMe => Condition::NotToMe,
            RuleTest::MeetingRequest => Condition::MeetingRequest,
        })
    }
}

impl RuleAct {
    /// An action of a rule for `rule_account`'s mail, as the form shows it.
    pub(super) fn of(a: &RuleAction, rule_account: Option<&str>) -> RuleAct {
        let account = match a {
            RuleAction::MoveToAccount { account, .. } => Some(account.clone()),
            RuleAction::MoveTo(_) | RuleAction::CopyTo(_) => rule_account.map(str::to_string),
            _ => None,
        };
        let (action, target) = match a {
            RuleAction::MoveTo(f) | RuleAction::MoveToAccount { folder: f, .. } => (RuleDo::MoveTo, f.clone()),
            RuleAction::MoveToRole(FolderRole::Trash) | RuleAction::Delete => (RuleDo::Delete, String::new()),
            RuleAction::MoveToRole(_) => (RuleDo::Archive, String::new()),
            RuleAction::Categorize(c) => (RuleDo::Categorize, c.clone()),
            RuleAction::MarkRead => (RuleDo::MarkRead, String::new()),
            RuleAction::Flag => (RuleDo::Flag, String::new()),
            RuleAction::Pin => (RuleDo::Pin, String::new()),
            RuleAction::Forward(to) => (RuleDo::Forward, matched_text(to)),
            RuleAction::ForwardAsAttachment(to) => (RuleDo::ForwardAsAttachment, matched_text(to)),
            RuleAction::Redirect(to) => (RuleDo::Redirect, matched_text(to)),
            RuleAction::Reply(t) => (RuleDo::Reply, t.clone()),
            RuleAction::DeleteForGood => (RuleDo::DeleteForGood, String::new()),
            RuleAction::CopyTo(f) => (RuleDo::CopyTo, f.clone()),
            RuleAction::SetImportance(_) => (RuleDo::Importance, String::new()),
            RuleAction::Notify(t) => (RuleDo::Notify, t.clone()),
        };
        let level = if let RuleAction::SetImportance(n) = a { *n } else { 0 };
        RuleAct { action, target, account, level, was: Some(a.clone()) }
    }

    /// The action the fields say for a rule for `rule_account`'s mail, or what they lack.
    pub(super) fn done(&self, rule_account: Option<&str>) -> Result<RuleAction, String> {
        // Opened from this one and left as it was; where a move goes depends on the rule's
        // account too.
        if let Some(was) = self.was.as_ref().filter(|_| !matches!(self.action, RuleDo::MoveTo | RuleDo::CopyTo)) {
            let o = RuleAct::of(was, rule_account);
            if (self.action, &self.target, self.level) == (o.action, &o.target, o.level) {
                return Ok(was.clone());
            }
        }
        Ok(match self.action {
            RuleDo::MoveTo | RuleDo::CopyTo if self.target.is_empty() => return Err(tl!("Pick a folder").into()),
            RuleDo::MoveTo => move_action(rule_account, self.account.as_deref(), &self.target),
            // A copy stays in the message's own account.
            RuleDo::CopyTo if self.account.as_deref().is_some_and(|a| rule_account != Some(a)) => {
                return Err(tl!("A copy goes in a folder of the rule's own account").into());
            }
            RuleDo::CopyTo => RuleAction::CopyTo(self.target.clone()),
            RuleDo::Archive => RuleAction::MoveToRole(FolderRole::Archive),
            RuleDo::Delete => RuleAction::Delete,
            RuleDo::DeleteForGood => RuleAction::DeleteForGood,
            RuleDo::Categorize if self.target.is_empty() => return Err(tl!("Pick a category").into()),
            RuleDo::Categorize => RuleAction::Categorize(self.target.clone()),
            RuleDo::MarkRead => RuleAction::MarkRead,
            RuleDo::Flag => RuleAction::Flag,
            RuleDo::Pin => RuleAction::Pin,
            RuleDo::Importance => RuleAction::SetImportance(self.level),
            RuleDo::Forward => RuleAction::Forward(self.addresses()?),
            RuleDo::ForwardAsAttachment => RuleAction::ForwardAsAttachment(self.addresses()?),
            RuleDo::Redirect => RuleAction::Redirect(self.addresses()?),
            RuleDo::Reply if self.target.is_empty() => return Err(tl!("Pick a template").into()),
            RuleDo::Reply => RuleAction::Reply(self.target.clone()),
            RuleDo::Notify => RuleAction::Notify(self.target.trim().to_string()),
        })
    }

    /// The addresses typed, bare. One the server alone knows (a name without its address) stays
    /// when it was there; any other has to be an address in full.
    fn addresses(&self) -> Result<Vec<String>, String> {
        let known = self.was.as_ref().map(RuleAction::recipients).unwrap_or_default();
        let mut out: Vec<String> = Vec::new();
        for a in matched(&self.target) {
            let full = a.rsplit_once('@').is_some_and(|(n, d)| !n.is_empty() && !d.is_empty()) && !a.contains(char::is_whitespace);
            if !full && !known.contains(&a) {
                return Err(tf!("Not an email address: {who}", who = a.chars().take(100).collect::<String>()));
            }
            if !out.contains(&a) {
                out.push(a);
            }
        }
        if out.is_empty() { Err(tl!("Say whom it goes to").into()) } else { Ok(out) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list of words reads back as it was written, whatever the words hold: a word cut in two
    /// would make the rule hold for more mail than it did.
    #[test]
    fn a_list_of_words_reads_back_whole() {
        for list in
            [vec!["invoice"], vec!["Dear Sir, dear Madam", "a;b", "c"], vec!["\"quoted\"", "5\" screen", " spaced ", "\"", ",", "say \"yes\", or no"]]
        {
            let list: Vec<String> = list.into_iter().map(String::from).collect();
            assert_eq!(words(&words_text(&list)), list, "{}", words_text(&list));
        }
        assert_eq!(words("invoice, order ; ,receipt"), ["invoice", "order", "receipt"]);
        assert_eq!(words("\"open, never closed"), ["\"open", "never closed"], "as typed");
        assert!(words(" , ;\"\"; ").is_empty());
    }

    /// A day's two ends: an hour left out is the start of the day for the first, its last second
    /// for the second; a moment opened and left alone keeps its seconds.
    #[test]
    fn a_time_typed_is_the_moment_meant() {
        let clock = dates::Clock::new(1_790_000_000, 7200);
        let day = dates::days_from_civil(2026, 11, 3) * 86_400 - 7200;
        for (end, hour, at) in [(false, "", day), (true, "", day + 86_399), (true, "08:30", day + 8 * 3600 + 1800)] {
            let mut w = When { typed: Some(("2026-11-03".into(), hour.into())), ..Default::default() };
            w.take(end, &clock);
            assert_eq!((w.on, w.at), (true, Some(at)));
            let mut again = When::of(w.at);
            assert_eq!(again.fields(end, &clock), &("2026-11-03".to_string(), hour.to_string()));
        }
        let mut w = When::of(Some(day + 61));
        assert_eq!(w.fields(false, &clock).1, "00:01");
        assert_eq!(w.moment(), Ok(Some(day + 61)));
        w.typed = Some(("soon".into(), String::new()));
        w.take(false, &clock);
        assert!(w.moment().is_err());
    }
}
