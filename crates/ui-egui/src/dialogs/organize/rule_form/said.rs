// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A rule said in a line, in the interface's language: one kept here, one a server keeps.

use quatrelle_engine::model::dates;

use super::*;

/// One line describing a rule.
pub(crate) fn describe(s: &Session, r: &Rule) -> String {
    if r.aside.is_some() {
        return tl!("Made by a later version of Quatrelle: kept as it is, it doesn't run here").to_string();
    }
    let clock = &s.clock;
    let either = |v: &[Condition], word: &str| v.iter().map(|c| say_condition(c, Some(clock))).collect::<Vec<_>>().join(&format!(" {word} "));
    let cond = either(&r.conditions, if r.match_all { tl!("and") } else { tl!("or") });
    let but = either(&r.exceptions, tl!("or"));
    let act = r.actions.iter().map(|a| say_action(s, a)).collect::<Vec<_>>().join(", ");
    let line = if r.exceptions.is_empty() {
        tf!("If it {condition}: {action}", condition = cond, action = act)
    } else if r.conditions.is_empty() {
        tf!("Unless it {exception}: {action}", exception = but, action = act)
    } else {
        tf!("If it {condition}, unless it {exception}: {action}", condition = cond, exception = but, action = act)
    };
    if r.sent { tf!("Mail I send: {rule}", rule = line) } else { line }
}

/// A moment as a condition says it (`clock`: none, in universal time, as a server's rule is said
/// away from a window).
fn moment(t: i64, clock: Option<&dates::Clock>) -> String {
    let utc = dates::Clock::new(t, 0);
    crate::i18n::date(&dates::full_time(t, clock.unwrap_or(&utc))).to_string()
}

/// What a condition looks at.
pub(crate) fn say_condition(c: &Condition, clock: Option<&dates::Clock>) -> String {
    match c {
        Condition::From(t) => tf!("from “{text}”", text = t),
        Condition::To(t) => tf!("to “{text}”", text = t),
        Condition::Subject(t) => tf!("subject has “{text}”", text = t),
        Condition::AnyText(t) => tf!("mentions “{text}”", text = t),
        Condition::HasAttachment => tl!("has attachments").to_string(),
        Condition::Bulk => tl!("is list mail").to_string(),
        Condition::ListId(t) => tf!("is from the list “{text}”", text = t),
        Condition::FromAny(v) => tf!("from “{text}”", text = v.join(", ")),
        Condition::ToAny(v) => tf!("to “{text}”", text = v.join(", ")),
        Condition::SubjectAny(v) => tf!("subject has “{text}”", text = v.join(", ")),
        Condition::Body(v) => tf!("text has “{text}”", text = v.join(", ")),
        Condition::SubjectOrBody(v) => tf!("subject or text has “{text}”", text = v.join(", ")),
        Condition::Header { name, any } if name.is_empty() => tf!("a header has “{text}”", text = any.join(", ")),
        Condition::Header { name, any } => tf!("header {name} has “{text}”", name = name, text = any.join(", ")),
        Condition::Importance(n) => match n {
            1.. => tl!("is of high importance"),
            0 => tl!("is of normal importance"),
            _ => tl!("is of low importance"),
        }
        .to_string(),
        Condition::Sensitivity(x) => tf!("is marked {sensitivity}", sensitivity = crate::dialogs::sensitivity_name(*x)),
        Condition::Category(c) => tf!("is in the category “{name}”", name = crate::i18n::category(c)),
        Condition::Size { min: Some(a), max: Some(b) } => tf!("is from {min} to {max} KB", min = a, max = b),
        Condition::Size { min: None, max: Some(b) } => tf!("is at most {n} KB", n = b),
        Condition::Size { min, max: None } => tf!("is at least {n} KB", n = min.unwrap_or(0)),
        Condition::Received { after: Some(a), before: Some(b) } => {
            tf!("came between {after} and {before}", after = moment(*a, clock), before = moment(*b, clock))
        }
        Condition::Received { after: None, before: Some(b) } => tf!("came before {when}", when = moment(*b, clock)),
        Condition::Received { after, before: None } => tf!("came after {when}", when = moment(after.unwrap_or(0), clock)),
        Condition::OnlyToMe => tl!("is sent only to me").to_string(),
        Condition::ToMe => tl!("has me in To").to_string(),
        Condition::CcMe => tl!("has me in Cc").to_string(),
        Condition::ToOrCcMe => tl!("has me in To or Cc").to_string(),
        Condition::NotToMe => tl!("doesn't have me in To").to_string(),
        Condition::MeetingRequest => tl!("is a meeting request").to_string(),
    }
}

/// What an action does, a folder named as the folder pane names it.
fn say_action(s: &Session, a: &RuleAction) -> String {
    match a {
        RuleAction::MoveTo(f) => tf!("move to {folder}", folder = folder_path_label(s, f)),
        RuleAction::MoveToAccount { account, folder } => {
            // As a damaged file may have it, cut to a line's length.
            let email = s.account(account).map_or(account.as_str(), |a| a.config.email.as_str());
            let said: String = format!("{} ({email})", folder_path_label(s, folder)).chars().take(200).collect();
            tf!("move to {folder}", folder = said)
        }
        RuleAction::CopyTo(f) => tf!("copy to {folder}", folder = folder_path_label(s, f)),
        other => say_deed(other),
    }
}

/// What an action does, a folder named by its path.
fn say_deed(a: &RuleAction) -> String {
    match a {
        RuleAction::MoveTo(f) | RuleAction::MoveToAccount { folder: f, .. } => tf!("move to {folder}", folder = f),
        RuleAction::CopyTo(f) => tf!("copy to {folder}", folder = f),
        RuleAction::MoveToRole(role) => tf!("move to {folder}", folder = crate::i18n::tc("folder", role.label().unwrap_or("folder"))),
        RuleAction::MarkRead => tl!("mark read").to_string(),
        RuleAction::Flag => tl!("flag").to_string(),
        RuleAction::Pin => tl!("pin").to_string(),
        RuleAction::Categorize(c) => tf!("categorize {category}", category = c),
        RuleAction::Delete => tl!("delete").to_string(),
        RuleAction::DeleteForGood => tl!("delete for good").to_string(),
        RuleAction::Forward(to) => tf!("forward to {who}", who = to.join(", ")),
        RuleAction::ForwardAsAttachment(to) => tf!("forward as an attachment to {who}", who = to.join(", ")),
        RuleAction::Redirect(to) => tf!("redirect to {who}", who = to.join(", ")),
        RuleAction::Reply(t) => tf!("reply with the template “{name}”", name = t),
        RuleAction::SetImportance(n) => match n {
            1.. => tl!("set high importance"),
            0 => tl!("set normal importance"),
            _ => tl!("set low importance"),
        }
        .to_string(),
        RuleAction::Notify(t) if t.is_empty() => tl!("show a notification").to_string(),
        RuleAction::Notify(t) => tf!("notify “{text}”", text = t),
    }
}

/// One part of a foreign rule's summary, said in the interface's language. The script's own
/// words (a subject, a folder's name, a header's name, a command of an extension) are values,
/// shown as they were cleaned — they aren't labels.
pub(crate) fn say_part(p: &RulePart) -> String {
    let values = |v: &[String], list: bool| {
        let q: Vec<String> = v.iter().map(|s| format!("“{s}”")).collect();
        if list { format!("[{}]", q.join(", ")) } else { q.join(", ") }
    };
    match p {
        RulePart::EveryMessage => tl!("every message").to_string(),
        RulePart::Otherwise => tl!("otherwise").to_string(),
        RulePart::Not(inner) => tf!("not {part}", part = say_part(inner)),
        RulePart::All(v) => v.iter().map(say_part).collect::<Vec<_>>().join(&format!(" {} ", tl!("and"))),
        RulePart::Any(v) => v.iter().map(say_part).collect::<Vec<_>>().join(&format!(" {} ", tl!("or"))),
        RulePart::Field { field, values: v, list } => {
            let text = values(v, *list);
            match field {
                HeaderField::From => tf!("from “{text}”", text = text),
                HeaderField::To => tf!("to “{text}”", text = text),
                HeaderField::Subject => tf!("subject has “{text}”", text = text),
                HeaderField::AnyText => tf!("mentions “{text}”", text = text),
            }
        }
        RulePart::Header { fields, values: v, list } => tf!("header {fields} {values}", fields = values(fields, true), values = values(v, *list)),
        RulePart::Word(w) if w.is_empty() => tl!("a Sieve script").to_string(),
        RulePart::Word(w) => w.clone(),
        RulePart::FileInto(n) => tf!("file into “{name}”", name = n),
        RulePart::FileIntoTagged(n) => tf!("file into “{name}” with a tag Quatrelle can't do", name = n),
        RulePart::MarkRead => tl!("mark read").to_string(),
        RulePart::Flag => tl!("flag").to_string(),
        RulePart::Pin => tl!("pin").to_string(),
        RulePart::Categorise(n) => tf!("categorize {category}", category = n),
        RulePart::AddFlag(f) => tf!("addflag “{flag}”", flag = f),
        RulePart::Delete => tl!("delete").to_string(),
        RulePart::HasAttachment => tl!("has attachments").to_string(),
        RulePart::Test(c) => say_condition(c, None),
        RulePart::Does(a) => say_deed(a),
        RulePart::Except(v) => tf!("except if it {part}", part = v.iter().map(say_part).collect::<Vec<_>>().join(&format!(" {} ", tl!("or")))),
        RulePart::Unsaid => tl!("a rule Microsoft 365 runs").to_string(),
    }
}

/// What a foreign rule does, in a line in the interface's language.
pub(crate) fn say_summary(f: &ForeignRule) -> String {
    let when = say_part(&f.summary.when);
    let then =
        if f.summary.then.is_empty() { tl!("nothing").to_string() } else { f.summary.then.iter().map(say_part).collect::<Vec<_>>().join(", ") };
    let mut out = tf!("{when} → {then}", when = when, then = then);
    if f.summary.stop {
        out.push_str(&format!(", {}", tl!("then stops")));
    }
    out
}
