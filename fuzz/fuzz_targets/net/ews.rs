// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Exchange Web Services' answers, read as hostile XML: the folder list (`FindFolder`) and a
//! folder's changes (`SyncFolderItems`), the items a `FindItem` lists with their marks, response
//! codes and refusals, the directory (`ResolveNames`, `FindPeople`, `ExpandDL`, a contact group
//! read whole, its certificates), the Inbox rules (`GetInboxRules`, and the rule written back for
//! it, new or over the server's own, and a refused change of them), the rule watch's delegates, hidden folders and the Inbox's associated items, reminders and
//! archive tags. Never a panic: counts, names and items stay within their caps; a refusal is an
//! `Err`, not a value.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::organize::{Condition, ForeignRule};
use quatrelle_net::ews;

/// The rules a `GetInboxRules` holding `rule` (as written, `<t:Rule>…</t:Rule>`) lists.
fn read_back(rule: &str) -> Vec<ForeignRule> {
    ews::rules_listed(&ews::parse(&format!(
        "<soap:Envelope><soap:Body><m:ResponseMessages><m:GetInboxRulesResponseMessage>\
         <m:ResponseCode>NoError</m:ResponseCode><m:InboxRules>{rule}</m:InboxRules>\
         </m:GetInboxRulesResponseMessage></m:ResponseMessages></soap:Body></soap:Envelope>"
    )))
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let root = ews::parse(&text);
    // Every response message as a refusal, and the marks, reminders, tags and tips of the answer.
    for m in ews::messages(&root) {
        let _ = ews::check_message(m);
        let _ = ews::summary_listed(m);
    }
    let _ = ews::marks_listed(&root);
    let _ = ews::reminders_listed(&root);
    let _ = ews::server_major(&root);
    let _ = ews::tags_listed(&root);
    let _ = ews::mail_tips_read(&root);
    // A refused change of the rules, each operation said by its rule: bounded, on one line.
    if let Err(e) = ews::rule_update_checked(&root, &["Newsletters".to_string(), String::new()]) {
        let e = e.to_string();
        assert!(e.chars().count() <= 4000 && !e.contains('\n'), "{e}");
    }

    // The folder list: ids, shown names, parents and counts within their caps; Exchange's hidden
    // and system folders left out when the mailbox's own top folder is known.
    for top in [None, Some("root"), Some("AAMkFolder1")] {
        let (folders, _last) = ews::mailboxes_listed(&root, top);
        assert!(folders.len() <= 5000, "{} folders", folders.len());
        for f in &folders {
            assert!(!f.id.is_empty());
            assert!(f.name.chars().count() <= 255, "{:?}", f.name);
        }
    }

    // A folder's changes: a creation and an update carry their item, deletions and read marks an
    // id; no sync state is an error.
    if let Ok((changes, next, _last)) = ews::changes_listed(&root) {
        assert!(!next.is_empty());
        assert!(changes.len() <= 65_536, "{} changes", changes.len());
    }

    // The items a listing carries, with their marks, and each item's list entry.
    let _ = ews::items_listed(&root);
    let mut listings = Vec::new();
    root.all("Message", &mut listings);
    for it in listings.iter().take(256) {
        let summary = ews::summary_listed(it);
        assert!(summary.subject.chars().count() <= 64 * 1024);
        // Its files' names, as a search by them reads them: a line each, so many and so long.
        let files = ews::files_named(it);
        assert!(files.chars().count() <= 66 * 1024 && files.lines().count() <= 1_000);
    }

    // The directory: people and members each once, at most their caps, names and addresses cut.
    let (people, _more) = ews::people_listed(&root);
    assert!(people.len() <= 100, "{} people", people.len());
    for p in &people {
        assert!(p.name.chars().count() <= 200, "{:?}", p.name);
        assert!(p.address.len() <= 320, "{:?}", p.address);
        assert!(p.item_id.len() <= 512, "{:?}", p.item_id);
    }
    let (members, _more, total) = ews::members_listed(&root);
    assert!(members.len() <= 500 && total >= members.len(), "{} members of {total}", members.len());
    // A contact group read whole (`GetItem`): its members, as Exchange lists them or as Outlook
    // keeps them in it (one-off entries), each once, at most the cap.
    for m in ews::messages(&root).into_iter().chain([&root]) {
        if let Some((members, _more, total)) = ews::group_listed(m) {
            assert!(members.len() <= 500 && total >= members.len(), "{} members of {total}", members.len());
            assert!(members.iter().all(|a| a.address.len() <= 320 && a.name.chars().count() <= 200));
        }
    }
    // `FindPeople`'s personas, only those holding the query, each once, at most the cap.
    for m in ews::messages(&root).into_iter().chain([&root]) {
        let (people, _more) = ews::personas_listed(m, "an");
        assert!(people.len() <= 100, "{} people", people.len());
        assert!(people.iter().all(|p| p.name.to_lowercase().contains("an") || p.address.to_lowercase().contains("an")));
    }
    for c in ews::certificates_listed(&root, "zoe@studio.example") {
        assert!(!c.is_empty() && c.len() <= 64 << 10);
    }

    // The Inbox rules as the server keeps them, and the XML one goes back as.
    let rules = ews::rules_listed(&root);
    assert!(rules.len() <= 500, "{} rules", rules.len());
    for r in rules.iter().filter_map(|r| r.rule.as_ref()) {
        // One whose tests would be lost isn't written.
        let Ok(xml) = ews::rule_written(r, Some("inbox-id"), 1, r.remote_id.as_deref()) else { continue };
        let again = read_back(&xml);
        assert_eq!(again.len(), 1, "a rule written and read back");
        if let Some(a) = again.first() {
            // XML 1.0 carries no control character: `esc` drops them, and a name is trimmed when
            // it is read, so compare what both keep.
            let clean = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string();
            assert_eq!(clean(&a.name), clean(&r.name));
            assert_eq!(a.enabled, r.enabled);
            assert!(a.rule.is_some());
        }
    }
    // A rule changed here, written over the server's own element for it (issue #214): what wasn't
    // changed is copied from the hostile answer, so the rule must still read back as one rule,
    // and, said whole, with the change in it.
    for el in ews::rule_elements_listed(&root) {
        let Some(mut r) = ews::rule_read(&el).rule else { continue };
        let Ok(xml) = ews::rule_written_over(&el, &r, Some("inbox-id")) else { continue };
        assert_eq!(read_back(&xml).len(), 1, "a rule written over unchanged and read back");
        r.conditions.push(Condition::Subject("quatrelle-fuzz-edit".into()));
        let Ok(xml) = ews::rule_written_over(&el, &r, Some("inbox-id")) else { continue };
        let again = read_back(&xml);
        assert_eq!(again.len(), 1, "a rule written over and read back");
        if let Some(back) = again.first().and_then(|a| a.rule.as_ref()) {
            let said = back.conditions.iter().any(|c| match c {
                Condition::Subject(s) => s.eq_ignore_ascii_case("quatrelle-fuzz-edit"),
                Condition::SubjectAny(v) => v.iter().any(|s| s.eq_ignore_ascii_case("quatrelle-fuzz-edit")),
                _ => false,
            });
            assert!(said, "the change is in the rule: {xml}");
        }
    }

    // The rule watch's readers: `GetDelegate`'s delegates, pages of the hidden folders and of the
    // Inbox's associated items (read into one list, as page after page is): within their caps.
    if let Ok(delegates) = ews::delegates_listed(&root) {
        assert!(delegates.len() <= ews::MAX_DELEGATES, "{} delegates", delegates.len());
        assert!(delegates.iter().all(|d| d.contains('@') && d.len() <= 320 && !d.chars().any(char::is_control)));
    }
    let (mut hidden, mut associated) = (Vec::new(), Vec::new());
    for _ in 0..3 {
        let _ = ews::hidden_listed(&root, &mut hidden);
        let _ = ews::associated_listed(&root, &mut associated);
    }
    assert!(hidden.len() <= ews::MAX_HIDDEN && hidden.iter().all(|n| !n.is_empty() && n.chars().count() <= ews::MAX_NAME));
    assert!(associated.len() <= ews::MAX_ASSOC && associated.iter().all(|a| a.starts_with("IPM.Rule")));

    // Base64 in answers (a message source, a certificate, a picture) never makes more than its
    // text can.
    if let Some(bytes) = ews::unb64(&text) {
        assert!(bytes.len() <= text.len().saturating_mul(3) / 4 + 4);
    }
});
