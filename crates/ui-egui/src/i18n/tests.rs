// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
use std::collections::BTreeSet;

use super::*;
mod delegates;
mod imports;
mod labels;
mod outside;
mod register;

/// The Rust files under `dir`, read from disk: tests and the catalogs' own code left out.
fn rust_sources(dir: &std::path::Path) -> Vec<String> {
    fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut paths: Vec<std::path::PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        for p in paths {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if p.is_dir() {
                // `i18n/` too: the meeting mail's words are there (`mail.rs`).
                if !matches!(name, "tests" | "fakes") {
                    walk(&p, out);
                }
            } else if name.ends_with(".rs") && name != "tests.rs" {
                out.push(std::fs::read_to_string(&p).unwrap_or_default());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out
}

/// The UI crate's own Rust files.
fn ui_sources() -> Vec<String> {
    let out = rust_sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    assert!(out.len() > 20, "the UI's sources weren't found");
    out
}

/// The string literals that are interface text after each of `prefixes` in `sources`:
/// (prefix, which string literals after it on its line, or on the next when it ends there).
fn literals_after(sources: &[String], prefixes: &[(&str, &[usize])]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for src in sources.iter().map(String::as_str) {
        for &(p, which) in prefixes {
            let mut rest = src;
            while let Some(i) = rest.find(p) {
                rest = &rest[i + p.len()..];
                // String literals up to the end of the line (the next line, when rustfmt put the
                // text there).
                let mut line = &rest[..rest.find('\n').unwrap_or(rest.len())];
                if line.trim().is_empty()
                    && let Some(next) = rest.get(line.len() + 1..)
                {
                    line = &next[..next.find('\n').unwrap_or(next.len())];
                }
                let mut lits: Vec<String> = Vec::new();
                let mut chars = line.chars();
                while let Some(c) = chars.next() {
                    if c != '"' {
                        continue;
                    }
                    let mut lit = String::new();
                    while let Some(c) = chars.next() {
                        match c {
                            '\\' => {
                                if let Some(e) = chars.next() {
                                    lit.push(if e == 'n' { '\n' } else { e });
                                }
                            }
                            '"' => break,
                            c => lit.push(c),
                        }
                    }
                    lits.push(lit);
                }
                for &w in which {
                    if let Some(l) = lits.get(w)
                        && l.chars().filter(|c| c.is_alphabetic()).count() >= 2
                        && !l.starts_with("mail.")
                        && !l.starts_with("compose.")
                    {
                        out.insert(l.clone());
                    }
                }
            }
        }
    }
    out
}

/// The source with each call rustfmt spread over several lines written on one: `tile(`, `ui,`,
/// `t,` and `Icon::Storage,` below each other read as `tile(ui, t, Icon::Storage, `. Comments and
/// indentation are left out.
fn calls_on_one_line(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines().map(str::trim_start).filter(|l| !l.starts_with("//")) {
        match out.chars().next_back() {
            None | Some('(') => {}
            Some(',') => out.push(' '),
            Some(_) => out.push('\n'),
        }
        out.push_str(line);
    }
    out
}

/// Whether a template has words of its own, outside its `{name}` placeholders (`{who}: {error}`
/// has none to translate).
fn has_words(template: &str) -> bool {
    let mut inside = false;
    let mut letters = 0;
    for c in template.chars() {
        match c {
            '{' => inside = true,
            '}' => inside = false,
            c if !inside && c.is_alphabetic() => letters += 1,
            _ => {}
        }
    }
    letters >= 2
}

/// An error's wording as the catalogs key it (`i18n::error`): whole, or what comes before the
/// error it ends in, as `…: {error}`. `None` for one with a value anywhere else in it.
fn error_wording(text: &str) -> Option<String> {
    let (head, ends_in_error) = match text.rsplit_once(": {") {
        Some((head, name)) if name.ends_with('}') && !name.trim_end_matches('}').contains(['{', '}']) => (head, true),
        _ => (text, false),
    };
    if head.contains(['{', '}']) || !has_words(head) {
        return None;
    }
    Some(if ends_in_error { format!("{head}: {{error}}") } else { head.to_string() })
}

/// Errors in Quatrelle's own words that reach the status bar often enough to be translated
/// whole (`i18n::error`); the others show in English until they're added here.
const KNOWN_ERRORS: [&str; 2] = [
    "Outlook keeps its own copy of this mailbox's rules, and Exchange won't change them while it's there. Change this rule in Outlook, or let Quatrelle replace Outlook's copy (Outlook's rules that run only on its computer would be lost)",
    "this account isn't allowed to send from that address: Exchange's administrator gives Send As or Send on Behalf on it",
];

/// Why a draft to encrypt isn't saved (`net/src/worker/smime.rs`), said after "the draft
/// couldn't be encrypted, so it isn't saved" (`DRAFT_NOT_ENCRYPTED`) through `i18n::error`.
const SEAL_REFUSALS: [&str; 1] = ["your certificate only signs: import the one that decrypts in File › Info › Security"];

/// Why a key attached to the open message isn't kept (`engine/src/session/security/pgp/people.rs`),
/// said through `i18n::error` in the notice of the command refused.
const ATTACHED_KEY_REFUSALS: [&str; 5] = [
    "the message has no sender to keep a key for",
    "the message comes from one of your own addresses: your own keys are in File › Info › Security",
    "there's no key in it for the sender's address: a key that comes with a message is kept for its sender alone",
    "the key kept for the sender was imported or confirmed by you: one that comes with a message doesn't take its place",
    "this key isn't kept: the one kept for the sender came with newer mail, or there's no room for another",
];

/// What *Archive* says when it has nowhere to put the mail (`engine/src/session/mailboxes/archive.rs`).
const ARCHIVE_REFUSALS: [&str; 2] = [
    "this account has no Archive folder on its server: to archive its mail on this computer, tick “Archive on this computer” in File › Info",
    "this mail is already archived on this computer: drag it to another folder of Archives to move it",
];

/// What every change refused in the online archive says (`engine/src/session/mailboxes/archive/read_only.rs`),
/// shown in a notice.
const ONLINE_ARCHIVE_REFUSALS: [&str; 1] = [quatrelle_engine::ARCHIVE_READ_ONLY];

/// What the network layer says when a policy tag can't be set (`net/src/exchange/ews/changes.rs`),
/// shown in the notice of a change that wasn't kept through `i18n::error`.
const POLICY_REFUSALS: [&str; 2] =
    ["a message is no longer in the mailbox under that name: the server moved it", "that isn't one of the server's policy tags"];

/// Why a message's subject wasn't changed (`net/src/worker/changes/subject.rs`, `jmap/src/replace.rs`,
/// `net/src/exchange/graph/sync.rs`, `engine/src/session/changing/subject.rs`), said through
/// `i18n::error` in the notice of a change that wasn't kept or of a command refused.
const SUBJECT_REFUSALS: [&str; 19] = [
    "the copy with the new subject couldn't be checked on the server, so the message was kept as it was",
    "this message has no Message-ID, so a copy of it couldn't be checked: its subject wasn't changed",
    // `net`'s GMAIL_NO_TRASH and `jmap`'s NOT_NOTED.
    "Gmail's Trash isn't shown in IMAP, so the message couldn't be deleted after its copy: its subject wasn't changed",
    "this message's Message-ID is too long for a copy of it to be found again, so its subject wasn't changed",
    "this server keeps one copy of a message, so its subject can't change",
    "this folder can only be read",
    "the message is no longer on the server",
    // `jmap`'s UNSAID, of any change or download.
    "it didn't say which message this is, so nothing was done with it",
    "the server didn't delete it",
    "the server didn't show whether it was deleted",
    // `net`'s SUBJECT_REFUSED and SUBJECT_UNCHANGEABLE (Microsoft 365).
    "Microsoft 365 needs an administrator's permission before Quatrelle can change a received message's subject; the message is as it was",
    "Microsoft 365 wouldn't change this message's subject; the message is as it was",
    // `net`'s CATEGORIES_UNSAID (Microsoft 365), and the session's of a sender it can't always sort.
    "Microsoft 365 didn't say which categories a message has, so they weren't changed",
    "the sender has no address to go by",
    "a message waiting to be sent is changed where it's written",
    "the message isn't here any more",
    "a draft's subject is changed where it's written",
    "this account's import is running",
    "the message isn't here any more, so its subject can't be put back",
];

/// The reasons the network layer gives for mail that stayed where it was when it was archived or
/// put back (`net/src/worker/changes/archive.rs`); the notice says them through `i18n::error`.
/// "not enough room on the disk, space needed: 101 MB" is read as its head and an amount.
const KEPT_REASONS: [&str; 12] = [
    "only IMAP mail can be archived on this computer",
    "there is no Archives account to archive into",
    "too many at once",
    "not enough room on the disk, space needed: {error}",
    "the message is no longer in its folder",
    "the archived copy didn't read back the same",
    "this Gmail account has no Trash folder here, so its mail can't be deleted for good; it stays on the server and is also in Archives",
    "it isn't in the Archives account",
    "it is no longer in its folder",
    "its source isn't kept in Archives",
    "the server didn't say where it put it and it has no Message-ID to find it by; it is on the server, and the copy stays in Archives",
    "it isn't kept on this computer and the account is offline",
];

/// What the engine says in the status bar (`Session::notice`, `notice_with`) and the wording of
/// the errors that come up to it (`the server refused: {error}`): the interface translates both
/// (`i18n::notice`, `i18n::error`), so every catalog must have them.
fn notice_wordings() -> BTreeSet<String> {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let engine = rust_sources(&crates.join("engine/src"));
    assert!(engine.len() > 20, "the engine's sources weren't found");
    let mut out: BTreeSet<String> =
        literals_after(&engine, &[("notice(", &[0]), ("notice_with(", &[0])]).into_iter().filter(|l| has_words(l)).collect();
    // The network's own notices come up after the account's name (`{who}: {error}`): the ones
    // that end in what went wrong are read as errors are.
    let net = rust_sources(&crates.join("net/src"));
    assert!(net.len() > 20, "the network's sources weren't found");
    out.extend(literals_after(&net, &[("notice(", &[0]), ("message: format!(", &[0])]).iter().filter_map(|l| error_wording(l)));
    // The kinds of error each layer says (`#[error("the server refused: {0}")]`).
    for src in [
        include_str!("../../../net/src/lib.rs"),
        include_str!("../../../jmap/src/lib.rs"),
        include_str!("../../../engine/src/lib.rs"),
        include_str!("../../../keys/src/lib.rs"),
        include_str!("../../../smime/src/lib.rs"),
    ] {
        out.extend(literals_after(&[src.to_string()], &[("#[error(", &[0])]).iter().filter_map(|l| error_wording(&l.replace("{0}", "{error}"))));
    }
    out.extend(KNOWN_ERRORS.map(str::to_string));
    out.extend(KEPT_REASONS.map(str::to_string));
    // What a sync says of an appointment it couldn't store whole, and why.
    use quatrelle_engine::model::pim::notices::warnings;
    out.extend(warnings::Said::ALL.map(|w| w.template().to_string()));
    out.extend(warnings::REASONS.map(str::to_string));
    out.extend(warnings::REASONS_BEFORE.map(|r| format!("{r}: {{error}}")));
    out.extend(ARCHIVE_REFUSALS.map(str::to_string));
    // Why mail doesn't go from one account to another (engine and network alike).
    out.extend(quatrelle_engine::model::job::transfer::TRANSFER_REFUSALS.iter().map(|s| s.to_string()));
    out.extend(ONLINE_ARCHIVE_REFUSALS.map(str::to_string));
    out.extend(POLICY_REFUSALS.map(str::to_string));
    out.extend(SUBJECT_REFUSALS.map(str::to_string));
    out.extend(SEAL_REFUSALS.map(str::to_string));
    // Why a message isn't sent again, or made the start of a new one.
    out.extend(quatrelle_engine::AGAIN_REFUSALS.map(str::to_string));
    // Why a mail merge can't be begun, changed or sent, and what makes one wait.
    out.extend(quatrelle_engine::MERGE_REFUSALS.iter().map(|w| w.to_string()));
    out.extend([quatrelle_engine::model::job::SEND_CUT_SHORT, quatrelle_engine::model::job::MERGE_LOST].map(str::to_string));
    out.extend(
        [quatrelle_engine::model::job::MERGE_NOT_WRITTEN, quatrelle_engine::model::job::MERGE_REFUSED_ALIKE].map(|r| format!("{r}: {{error}}")),
    );
    // Why a contacts file isn't read, or written.
    out.extend(quatrelle_engine::contacts_file_refusals().map(str::to_string));
    out.extend(ATTACHED_KEY_REFUSALS.map(str::to_string));
    // Why the draft of a message to be encrypted isn't saved (upstream GHSA-8cfv-w723-3rmf).
    out.insert(quatrelle_engine::model::job::DRAFT_NO_KEY.to_string());
    out.insert(quatrelle_engine::model::job::DRAFT_KEY_NOT_READY.to_string());
    out.insert(format!("{}: {{error}}", quatrelle_engine::model::job::DRAFT_NOT_ENCRYPTED));
    // Why mail isn't moved between two Microsoft 365 mailboxes (engine and network alike).
    out.insert(quatrelle_engine::model::job::GRAPH_MOVE_BETWEEN_REFUSED.to_string());
    // Why a subject's copy may stay beside its message (IMAP and JMAP alike).
    out.insert(quatrelle_engine::model::job::COPY_STAYS.to_string());
    out.insert(quatrelle_engine::NAMES_NOT_FOUND.to_string());
    // Why the app didn't print.
    out.extend([crate::NO_DEFAULT_PRINTER, crate::COPIES_NOT_SAID, crate::SENDING_BROKE].map(str::to_string));
    out.insert(quatrelle_engine::STILL_COMING.to_string());
    out.insert(quatrelle_engine::NOT_DOWNLOADED.to_string());
    out.insert(quatrelle_engine::STILL_DOWNLOADING.to_string());
    out.insert(quatrelle_engine::TASK_MESSAGE_GONE.to_string());
    // Why a Teams setting kept on this computer only was refused.
    out.extend(quatrelle_engine::TEAMS_LOCAL_REFUSALS.map(str::to_string));
    // Why a Microsoft To Do task's Private and % Complete are greyed.
    out.insert(quatrelle_engine::TODO_DOESNT_KEEP.to_string());
    // Why a task's time, its repeat or a list's tasks can't be changed.
    out.extend(
        [quatrelle_engine::DAYS_ALONE, quatrelle_engine::TODO_COUNTS_FROM_DUE, quatrelle_engine::EXCHANGE_SKIPS, quatrelle_engine::LIST_READ_ONLY]
            .map(str::to_string),
    );
    out.insert(quatrelle_engine::model::organize::ACROSS_ON_SERVER.to_string());
    // The keychain's refusal, as the network layer puts it before what the system said.
    out.insert(format!("{}: {{error}}", quatrelle_engine::model::job::NO_KEYCHAIN));
    out
}

/// Every interface string: literals in the UI code (`tl!`, `tf!` and the helpers that translate
/// their label), the names the model hands up, and whatever a tour of the interface looks up.
pub(crate) fn interface_strings() -> BTreeSet<String> {
    // Every UI source file, wherever it sits (a file split into a folder stays covered); tests
    // and the catalogs' own code left out.
    let sources = ui_sources();
    let prefixes: [(&str, &[usize]); 32] = [
        ("primary_button(ui, ", &[0]),
        ("big_button(ui, Icon::", &[0]),
        ("small_button(ui, Icon::", &[0]),
        ("small_toggle(ui, Icon::", &[0]),
        ("big_toggle(ui, Icon::", &[0]),
        ("big_accent(ui, Icon::", &[0]),
        ("big_more(ui, ", &[0]),
        ("groups.end(ui, &t, ", &[0]),
        ("groups.last(ui, &t, ", &[0]),
        ("tl!(", &[0]),
        ("tf!(", &[0]),
        ("tool_button(ui, Icon::", &[0]),
        ("accent_button(ui, Icon::", &[0]),
        ("pill_button(ui, Icon::", &[0]),
        ("bar_icon_button(ui, ", &[0]),
        ("tiny_icon_button(ui, Icon::", &[0]),
        ("title(ui, t, ", &[0]),
        ("buttons(ui, t, ", &[0]),
        ("row(ui, t, Icon::", &[0]),
        ("section(ui, t, ", &[0]),
        ("empty(ui, &t, ", &[0]),
        ("label(ui, ", &[0]),
        ("field(ui, &t, ", &[0, 1]),
        ("people_row(ui, st, c, ", &[1, 2]),
        ("tile(ui, t, Icon::", &[0, 1, 2]),
        ("rail_item(ui, &t, Icon::", &[0]),
        ("heading(ui, ", &[0]),
        ("group(ui, ", &[0]),
        ("check(ui, s.prefs.", &[0]),
        // Labels in tables of buttons drawn in a loop: `(Icon::Send, "Sent To", "to:")`.
        ("(Icon::", &[0]),
        // The emoji picker's tabs: `(Group::Flags, "Flags")`.
        ("(Group::", &[0]),
        // The editor menu's items: `item(ui, Some(Icon::Cut), "Cut", …)` — the label is the
        // first string literal after the prefix.
        ("item(ui, ", &[0]),
    ];
    let mut out = literals_after(&sources, &prefixes);
    // The helpers' calls written over several lines too: "Make a data file" was in no catalog.
    // (`tl!` is read on its own lines above; a table's `(Icon::` would take in what follows it.)
    let wrapped: Vec<String> = sources.iter().map(|s| calls_on_one_line(s)).collect();
    let helpers: Vec<(&str, &[usize])> = prefixes.iter().copied().filter(|(p, _)| !p.starts_with('(') && !p.contains("!(")).collect();
    out.extend(literals_after(&wrapped, &helpers));
    // The text the desktop app draws itself (its file dialogs' titles and filters), by its own
    // `tl!` and `tf!` over these catalogs.
    let app = rust_sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/quatrelle/src"));
    assert!(app.len() > 10, "the app's sources weren't found");
    out.extend(literals_after(&app, &[("tl!(", &[0]), ("tf!(", &[0])]));
    out.extend(notice_wordings());
    use quatrelle_engine::model::dates::DateGroup;
    use quatrelle_engine::model::organize::SnoozeUntil;
    for g in [
        DateGroup::Today,
        DateGroup::Yesterday,
        DateGroup::ThisWeek(0),
        DateGroup::ThisWeek(1),
        DateGroup::ThisWeek(2),
        DateGroup::ThisWeek(3),
        DateGroup::ThisWeek(4),
        DateGroup::ThisWeek(5),
        DateGroup::ThisWeek(6),
        DateGroup::LastWeek,
        DateGroup::TwoWeeksAgo,
        DateGroup::ThreeWeeksAgo,
        DateGroup::LastMonth,
        DateGroup::Older,
        DateGroup::Future,
    ] {
        out.insert(g.label().to_string());
    }
    use quatrelle_engine::model::FolderRole;
    for r in [FolderRole::Inbox, FolderRole::Drafts, FolderRole::Sent, FolderRole::Archive, FolderRole::Junk, FolderRole::Trash] {
        out.extend(r.label().map(str::to_string));
    }
    for f in quatrelle_engine::ListFilter::EVERY {
        out.insert(f.label().to_string());
    }
    for p in SnoozeUntil::ALL {
        out.insert(p.label().to_string());
    }
    for a in quatrelle_engine::Arrange::EVERY {
        out.insert(a.label().to_string());
    }
    for a in quatrelle_engine::RowAction::ALL {
        out.insert(a.label().to_string());
    }
    // The menus of a conversation and of a message (Talk and Teams), and their lists' filters.
    for a in quatrelle_engine::ChatActionId::ALL {
        out.insert(a.label().to_string());
    }
    for f in quatrelle_engine::model::pim::teams::ChatFilter::ALL {
        out.insert(f.label().to_string());
    }
    for l in quatrelle_engine::model::pim::teams::NotifyLevel::ALL {
        out.insert(l.label().to_string());
    }
    // Why a poll can't be made, voted in or ended, a voice message that didn't go, and what is said
    // of files, scheduled messages, a conversation's settings and one to join (Talk).
    use quatrelle_engine::model::pim::talk::{
        ENTER_SAID, LATER_SAID, MEMBERS_HIDDEN, PARCEL_SAID, POLL_SAID, PollProblem, RULE_SAID, SharedKind, THREAD_SAID, VOICE_KEPT,
    };
    out.extend(POLL_SAID.into_iter().chain(PollProblem::ALL.map(PollProblem::said)).chain([VOICE_KEPT, MEMBERS_HIDDEN]).map(str::to_string));
    out.extend(PARCEL_SAID.into_iter().chain(LATER_SAID).chain(RULE_SAID).chain(ENTER_SAID).chain(THREAD_SAID).map(str::to_string));
    out.extend(SharedKind::ALL.map(|k| k.title().to_string()));
    // What Quatrelle keeps of a Teams conversation on this computer says so in its own words.
    out.extend(crate::panes::conversations::local_texts().into_iter().map(str::to_string));
    // A rule's conditions: `tl!(match …)` isn't seen by the literal scan.
    for t in crate::dialogs::RuleTest::ALL {
        out.insert(t.label().to_string());
    }
    out.extend(crate::dialogs::RuleDo::ALL.map(|a| a.label().to_string()));
    out.extend(labels::RULES.iter().map(|s| s.to_string()));
    out.extend(quatrelle_engine::ARRANGE_HEADINGS.map(str::to_string));
    // Every command's name: Keyboard shortcuts lists what each key does, and the Options pages,
    // an AI agent's question and the screen reader name a command (issue #474).
    out.extend(quatrelle_engine::cmd::registry().all().iter().map(|c| c.label.to_string()));
    // The Tasks list's headings, as the engine says them.
    out.extend(quatrelle_engine::TASK_HEADINGS.map(str::to_string));
    // The message editor's ribbon and dialogs, and other labels chosen at run time
    // (`tests/labels.rs`).
    out.extend(labels::RUNTIME.iter().map(|s| s.to_string()));
    for c in quatrelle_engine::model::organize::default_categories() {
        out.insert(c.name);
    }
    out.extend(labels::WORDS.iter().map(|s| s.to_string()));
    // What Calendar, People and Tasks print with.
    out.extend(quatrelle_engine::PRINT_WORDS.iter().map(|s| s.to_string()));
    // The names the engine hands up: People's views and columns, Quatrelle's saved views.
    out.extend(labels::engine_labels());
    out
}

/// The macOS app names the interface's languages to AppKit (`CFBundleLocalizations`), so its own
/// open and save panels speak them: the list is exactly the languages there are catalogs for.
#[test]
fn the_mac_app_names_every_interface_language() {
    let plist = include_str!("../../../../packaging/macos/Info.plist.in");
    let list = plist.split("<key>CFBundleLocalizations</key>").nth(1).and_then(|s| s.split("</array>").next()).unwrap_or_default();
    let mut named: Vec<String> = list.split("<string>").skip(1).filter_map(|s| s.split("</string>").next()).map(str::to_ascii_lowercase).collect();
    let mut ours: Vec<String> = Lang::all().map(|l| l.code().to_string()).collect();
    named.sort();
    ours.sort();
    assert_eq!(named, ours, "Info.plist.in's CFBundleLocalizations and the catalogs differ");
}

#[test]
fn catalogs_parse_cleanly() {
    for l in LANGUAGES.iter().skip(1) {
        let (entries, errors) = parse(l.source);
        assert!(errors.is_empty(), "{}: {errors:?}", l.code);
        assert!(entries.len() > 100, "{}: only {} entries", l.code, entries.len());
    }
}

/// The word written just before byte `at` of a sentence (spaces and an opening « skipped),
/// lower case.
fn word_before(sentence: &str, at: usize) -> String {
    let head = sentence.get(..at).unwrap_or("").trim_end_matches(|c: char| c.is_whitespace() || c == '«');
    let start = head.rfind(|c: char| !c.is_alphabetic()).map_or(0, |i| i + head.get(i..).and_then(|r| r.chars().next()).map_or(1, char::len_utf8));
    head.get(start..).unwrap_or("").to_lowercase()
}

/// In French « de », « le », « que » and a few more lose their vowel before one (« d’Ana »), so
/// a value filled in when the app runs can't come straight after them: the catalog says
/// « du dossier {folder} », « du compte {account} » instead. Values that are dates begin with the
/// day's name and may follow « le ».
#[test]
fn french_keeps_filled_in_values_away_from_words_that_elide() {
    const ELIDING: [&str; 10] = ["ce", "de", "je", "la", "le", "me", "ne", "que", "se", "te"];
    let Some(fr) = LANGUAGES.iter().find(|l| l.code == "fr") else { panic!("no French catalog") };
    let (entries, _) = parse(fr.source);
    let mut wrong: Vec<String> = Vec::new();
    for (source, french) in &entries {
        for (at, _) in french.match_indices('{') {
            let value: String = french.get(at + 1..).unwrap_or("").chars().take_while(|c| *c != '}').collect();
            let dated = matches!(value.as_str(), "date" | "when");
            if !dated && ELIDING.contains(&word_before(french, at).as_str()) {
                wrong.push(format!("{source} | {french}"));
            }
        }
    }
    assert!(wrong.is_empty(), "a value straight after a word French elides: {wrong:#?}");
    assert_eq!(word_before("Mise à jour de « {x}", 19), "de");
    assert_eq!(word_before("{x}", 0), "");
}

/// French says « nobody » with its « ne »: « Personne n'a été trouvé », « Personne ne
/// correspond ». « Personne trouvé » read as a broken sentence in the address book.
#[test]
fn french_says_nobody_with_its_ne() {
    let Some(fr) = LANGUAGES.iter().find(|l| l.code == "fr") else { panic!("no French catalog") };
    let (entries, _) = parse(fr.source);
    let wrong: Vec<String> = entries
        .iter()
        .filter(|(_, french)| french.starts_with("Personne ") && ![" ne ", " n'", " n\u{2019}"].iter().any(|ne| french.contains(ne)))
        .map(|(source, french)| format!("{source} | {french}"))
        .collect();
    assert!(wrong.is_empty(), "« Personne » without its « ne »: {wrong:#?}");
}

#[test]
fn every_interface_string_is_translated() {
    let strings = interface_strings();
    if let Ok(path) = std::env::var("QUATRELLE_DUMP_STRINGS") {
        let _ = std::fs::write(path, strings.iter().map(|s| s.replace('\n', "\\n")).collect::<Vec<_>>().join("\n"));
    }
    assert!(strings.len() > 200, "{} strings found", strings.len());
    for l in Lang::all().skip(1) {
        let missing: Vec<&String> = strings.iter().filter(|s| l.0.catalog().get(s.as_str()).is_none()).collect();
        assert!(missing.is_empty(), "{}: {} untranslated, e.g. {:?}", l.code(), missing.len(), missing.iter().take(12).collect::<Vec<_>>());
    }
}

#[test]
fn tags_templates_and_dates() {
    assert_eq!(lang_from_tag("pt_BR.UTF-8").map(Lang::code), Some("pt-br"));
    assert_eq!(lang_from_tag("pt-PT"), None);
    assert_eq!(lang_from_tag("zh-Hans-CN").map(Lang::code), Some("zh-hans"));
    assert_eq!(lang_from_tag("zh_TW").map(Lang::code), Some("zh-hant"));
    assert_eq!(lang_from_tag("zh-Hant-HK").map(Lang::code), Some("zh-hant"));
    assert_eq!(lang_from_tag("zh-Hans-HK").map(Lang::code), Some("zh-hans"), "the script wins over the region");
    assert_eq!(lang_from_tag("ko-KR").map(Lang::code), Some("ko"));
    assert_eq!(lang_from_tag("it_IT.UTF-8").map(Lang::code), Some("it"));
    assert_eq!(lang_from_tag("ru").map(Lang::code), Some("ru"));
    assert_eq!(lang_from_tag("de-AT").map(Lang::code), Some("de"));
    assert_eq!(lang_from_tag("C"), Some(Lang::EN));
    assert_eq!(lang_from_tag("xx"), None);
    assert_eq!(fmt("Saved {n} in {folder}", &[("n", "3"), ("folder", "{n}")]), "Saved 3 in {n}", "values aren't templates");
    assert_eq!(fmt("{missing} ok", &[]), "{missing} ok");
    set_current(Lang::from_code("de").unwrap_or(Lang::EN));
    assert_ne!(date("Wed 21:51"), "Wed 21:51");
    assert_eq!(t("Delete"), "Löschen");
    assert_eq!((t("Archive"), tc("folder", "Archive")), ("Archivieren", "Archiv"), "the command, then the folder");
    assert_eq!(tc("folder", "Projects"), "Projects");
    // A contact's home number, address or page isn't the ribbon's Home tab.
    assert_eq!((t("Home"), tc("kind", "Home")), ("Start", "Privat"), "the tab, then what a number is");
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    assert_eq!((t("Home"), tc("kind", "Home")), ("Accueil", "Domicile"));
    assert_eq!(tc("kind", "Business"), t("Business"), "no context: the plain word");
    set_current(Lang::EN);
    assert_eq!(date("Wed 21:51"), "Wed 21:51");
}

/// Values filled into a template where right-to-left and left-to-right text meet are isolated,
/// so each keeps its own order: a server's error in an Arabic sentence was drawn scrambled
/// ("bob@x.example>: … rejected< 5.1.1 550").
#[test]
fn values_in_right_to_left_text_keep_their_order() {
    let error = "550 5.1.1 <bob@x.example>: Recipient address rejected";
    let arabic = fmt("لم تُرسل: {error}", &[("error", error)]);
    assert_eq!(arabic, format!("لم تُرسل: \u{2068}{error}\u{2069}"));
    assert_eq!(fmt("Not sent: {error}", &[("error", error)]), format!("Not sent: {error}"), "left to right only: as it was");
    assert_eq!(fmt("Organizer: {name}", &[("name", "דנה")]), "Organizer: \u{2068}דנה\u{2069}");
    assert_eq!(fmt("לא נשלח: {error}", &[("error", "")]), "לא נשלח: ", "nothing to isolate");
    // As egui draws it: the error reads as written, left to right, beside the Arabic.
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let job = egui::text::LayoutJob::simple(arabic.clone(), egui::FontId::proportional(14.0), egui::Color32::WHITE, f32::INFINITY);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let mut glyphs: Vec<(f32, char)> = g.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|x| (x.pos.x, x.chr))).collect();
        glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let seen: String = glyphs.iter().map(|(_, c)| *c).filter(|c| !matches!(c, '\u{2068}' | '\u{2069}')).collect();
        assert!(seen.contains(error), "{seen}");
    });
    out.textures_delta.clear();
}

#[test]
fn a_tour_in_the_pseudo_language_only_draws_known_strings() {
    let known = interface_strings();
    pseudo::set(true);
    crate::tests::tour();
    pseudo::set(false);
    let unknown: Vec<String> = pseudo::seen().into_iter().filter(|s| !known.contains(s)).collect();
    // Dynamic text (names, subjects, notices with values) also goes through `t`; only fixed
    // interface wording must be known. Anything here that is wording needs adding to the scan.
    let wording: Vec<&String> = unknown
        .iter()
        .filter(|s| {
            s.len() < 120
                && !s.contains('@')
                && s.chars().next().is_some_and(char::is_uppercase)
                && s.split(' ').count() > 2
                && !s.contains("Storyboard")
        })
        .collect();
    assert!(wording.len() < 40, "{wording:?}");
    // Short labels too (the filter above passes "To:" and "Sent To", looked up by a variable):
    // what was drawn and is written as a literal in the interface's code is wording, and must
    // be in the catalogs.
    let sources = ui_sources().concat();
    let catalog = Lang::from_code("de").unwrap_or(Lang::EN).0.catalog();
    let literal: Vec<&String> =
        unknown.iter().filter(|s| !s.is_empty() && !catalog.contains_key(*s) && sources.contains(&format!("\"{s}\""))).collect();
    assert!(literal.is_empty(), "drawn, written in the code, but not in the catalogs: {literal:?}");
}

/// The Reminders window's hint names its Snooze button as each language has it (upstream issue
/// #239: in six, it named another word, German "Erneut erinnern" beside a "Zurückstellen"
/// button, French "Répéter" beside "Répéter plus tard").
#[test]
fn the_snooze_hint_names_the_snooze_button() {
    for lang in Lang::all() {
        set_current(lang);
        assert!(t("Click Snooze to be reminded again in:").contains(t("Snooze")), "{}", lang.code());
    }
    set_current(Lang::EN);
}

#[test]
fn sizes_and_counts_are_written_as_the_language_writes_them() {
    use crate::widgets::{count_text, size_text};
    set_current(Lang::EN);
    assert_eq!(
        (size_text(512), size_text(41 << 30), size_text(830 << 20), size_text(96 << 20)),
        ("512 B".into(), "41.0 GB".into(), "830 MB".into(), "96.0 MB".into())
    );
    assert_eq!((count_text(18_412), count_text(999), count_text(0)), ("18,412".into(), "999".into(), "0".into()));
    set_current(Lang::from_code("fr").unwrap());
    assert_eq!(size_text((28 << 30) / 10), "2,8 Go");
    assert_eq!(count_text(1_234_567), "1\u{202F}234\u{202F}567");
    set_current(Lang::from_code("de").unwrap());
    assert_eq!(count_text(18_412), "18.412");
    set_current(Lang::EN);
}

/// The errors translated whole are still word for word what the network says (a literal carried
/// over lines, `\` at a line's end, read as one), or their translation would stop showing.
#[test]
fn the_errors_translated_whole_are_what_the_network_says() {
    // Checked out on Windows, the lines end in CR LF.
    let ews = [include_str!("../../../net/src/exchange/ews.rs"), include_str!("../../../net/src/exchange/ews/requests/refusals.rs")]
        .concat()
        .replace("\r\n", "\n");
    let joined: String = ews.split("\\\n").enumerate().map(|(i, part)| if i == 0 { part } else { part.trim_start() }).collect();
    for e in KNOWN_ERRORS {
        assert!(joined.contains(&format!("\"{e}\"")), "not in ews.rs or its refusals any more: {e}");
    }
    let smime = include_str!("../../../net/src/worker/smime.rs").replace("\r\n", "\n");
    for e in SEAL_REFUSALS {
        assert!(smime.contains(&format!("\"{e}\"")), "not in the network layer's smime.rs any more: {e}");
    }
    let archive = include_str!("../../../engine/src/session/mailboxes/archive.rs").replace("\r\n", "\n");
    let changes = include_str!("../../../net/src/exchange/ews/changes.rs").replace("\r\n", "\n");
    for e in POLICY_REFUSALS {
        assert!(changes.contains(&format!("\"{e}\"")), "not in the network layer's changes.rs any more: {e}");
    }
    for e in ARCHIVE_REFUSALS {
        assert!(archive.contains(&format!("\"{e}\"")), "not in the engine's archive.rs any more: {e}");
    }
    let people = include_str!("../../../engine/src/session/security/pgp/people.rs").replace("\r\n", "\n");
    for e in ATTACHED_KEY_REFUSALS {
        assert!(people.contains(&format!("\"{e}\"")), "not in the engine's people.rs any more: {e}");
    }
    assert_eq!(error_wording("the draft couldn't be saved: {k}").as_deref(), Some("the draft couldn't be saved: {error}"));
    assert_eq!(error_wording("the disk is almost full ({left} GB left): mail waits"), None);
    assert_eq!(error_wording("{path}: {source}"), None);
    assert!(!has_words("{who}: {error}") && has_words("Not sent: {error}"));
}

/// The reasons for archived mail that stayed are still word for word what the network says, and
/// the notice says them in the interface's language (the amount of room kept as it is).
#[test]
fn the_reasons_archived_mail_stayed_are_said_in_the_interfaces_language() {
    let net = [include_str!("../../../net/src/worker/changes/archive.rs"), include_str!("../../../net/src/worker/changes/archive/copy.rs")]
        .join("\n")
        .replace("\r\n", "\n");
    let joined: String = net.split("\\\n").enumerate().map(|(i, part)| if i == 0 { part } else { part.trim_start() }).collect();
    for r in KEPT_REASONS.iter().filter(|r| !r.contains('{')) {
        assert!(joined.contains(&format!("\"{r}\"")), "not in archive.rs any more: {r}");
    }
    assert!(joined.contains("not enough room on the disk, space needed: {mb} MB"));
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    for r in KEPT_REASONS.iter().filter(|r| !r.contains('{')) {
        assert_ne!(error(r), *r, "untranslated: {r}");
    }
    let said = error("not enough room on the disk, space needed: 101 MB");
    assert!(said.contains("101 MB") && !said.contains("not enough"), "{said}");
    assert!(error("the server refused: x").contains("refusé"), "the server's refusals are said whole too");
    set_current(Lang::EN);
}

/// The engine's notices are said in the interface's language: the wording, the error's wording
/// in it as far as it is Quatrelle's (a server's own words stay as they came), and a date's
/// names. Notices with values in them showed in English (« the server's rules weren't changed:
/// the server refused: Outlook keeps its own copy… »).
#[test]
fn a_notice_is_said_in_the_interfaces_language() {
    use quatrelle_engine::Session;
    let mut s = Session::open(None, quatrelle_engine::model::dates::Clock::default());
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let refused = format!("the server refused: {}", KNOWN_ERRORS[0]);
    s.notice_with("the server's rules weren't changed: {error}", &[("error", &refused)], true);
    let said = s.notices.last().map(notice).unwrap_or_default();
    assert!(said.starts_with("Les règles du serveur") && said.contains("le serveur a refusé") && said.contains("Outlook garde"), "{said}");
    assert_eq!(error("the server refused: Mailbox is full"), "le serveur a refusé : Mailbox is full", "the server's words stay");
    assert_eq!(error("a1: the server refused: x"), "a1: the server refused: x", "not Quatrelle's wording first: as it came");
    assert_eq!(error(&"the server refused: ".repeat(40)), error(&"the server refused: ".repeat(40)), "a server repeating itself");
    s.notice("Every message is already on this computer", false);
    assert_ne!(s.notices.last().map(notice).as_deref(), Some("Every message is already on this computer"), "a fixed wording");
    s.notice_with("It will be sent {when}", &[("when", "Wed 29 Oct 14:30")], false);
    let said = s.notices.last().map(notice).unwrap_or_default();
    assert!(!said.contains("Wed") && !said.contains("It will"), "{said}");
    s.notice_with("It waits in Quatrelle and will be sent {when} (Quatrelle has to be running then)", &[("when", "Wed 29 Oct 14:30")], false);
    let said = s.notices.last().map(notice).unwrap_or_default();
    assert!(said.starts_with("Il attend dans Quatrelle") && !said.contains("Wed"), "{said}");
    // OpenPGP's keychain locked (GNOME's keyring): Quatrelle's words translated, the system's
    // as they came.
    let locked = format!("{}: the collection is locked", quatrelle_engine::model::job::NO_KEYCHAIN);
    s.notice_with("The OpenPGP key couldn't be kept: {error}", &[("error", &locked)], true);
    let said = s.notices.last().map(notice).unwrap_or_default();
    assert_eq!(said, "La clé OpenPGP n’a pas pu être conservée : le trousseau du système n’est pas disponible : the collection is locked");
    // What needs the open message's source, given whole as the command's error (`Message
    // headers` on mail read on the server showed in English).
    s.notice(quatrelle_engine::CmdError::Failed(quatrelle_engine::NOT_DOWNLOADED.into()).to_string(), true);
    assert_eq!(s.notices.last().map(notice).as_deref(), Some("le message n’est pas téléchargé"));
    s.notice(quatrelle_engine::CmdError::Disabled(quatrelle_engine::STILL_DOWNLOADING.into()).to_string(), true);
    assert_eq!(s.notices.last().map(notice).as_deref(), Some("indisponible : le message est encore en cours de téléchargement"));
    s.notice_with("{name}: {messages} messages imported", &[("name", "Didier"), ("messages", "12")], false);
    assert!(s.notices.last().map(notice).is_some_and(|n| n.contains("Didier") && n.contains("12") && !n.contains("imported")));
    set_current(Lang::EN);
    assert_eq!(s.notices.last().map(notice).as_deref(), Some("Didier: 12 messages imported"), "English as the engine wrote it");
}

/// A string in every catalog's language, for text written in whichever the interface had then:
/// the English first, then each translation once.
#[test]
fn a_string_is_found_in_every_language() {
    let all = in_every_language("Join the Webex meeting:");
    assert_eq!(all.first().map(String::as_str), Some("Join the Webex meeting:"));
    for said in ["Rejoindre la réunion Webex :", "Webex 会議に参加:", "加入 Webex 会议:", "加入 Webex 會議:"] {
        assert!(all.iter().any(|s| s == said), "{said}: {all:?}");
    }
    assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len(), "each once: {all:?}");
    assert_eq!(in_every_language("No catalog has this"), vec!["No catalog has this"]);
}

/// A translation read from a catalog's source, its catalog left unbuilt, is the one the built
/// catalog holds: escapes read, a row in a context or skipped not taken, the first of two rows.
#[test]
fn a_translation_read_from_the_source_is_the_catalogs() {
    let source = "# a comment\nfolder\tArchive\tArchives\n\tArchive\tArchiver\n\tLine\\none\tLigne\\nun\n\
                  \tSaved {path}\tEnregistré\n\tSaved {path}\tEnregistré {path}\n\tTwice\tUne\n\tTwice\tDeux\n\tBroken\n";
    let built: HashMap<String, String> = parse(source).0.into_iter().collect();
    for key in ["Archive", "Line\none", "Saved {path}", "Twice", "Broken", "Missing", "folder"] {
        assert_eq!(find_in(source, key), built.get(key).cloned(), "{key:?}");
    }
    for lang in Lang::all() {
        for key in ["Join the Webex meeting:", "Archive", "Meeting number: {number}"] {
            assert_eq!(find_in(lang.0.source, key).as_ref(), lang.0.catalog().get(key), "{}: {key:?}", lang.code());
        }
    }
}

/// The Language list: English first, the languages in Latin letters by their own names with
/// accents set aside, then the other scripts; every language once.
#[test]
fn the_language_list_reads_in_order() {
    let names: Vec<&str> = Lang::for_picker().iter().map(|l| l.name()).collect();
    assert_eq!(names.len(), LANGUAGES.len());
    let latin = ["English", "Deutsch", "Español", "Français", "Italiano", "Nederlands", "Português (Brasil)"];
    assert_eq!(names.get(..latin.len()), Some(&latin[..]), "{names:?}");
    assert!(names.iter().skip(latin.len()).all(|n| !n.is_ascii()), "{names:?}");
}

/// The online archive's refusal is word for word the engine's, and the notice and the name of a
/// nameless archive read in French from the catalog.
#[test]
fn the_online_archive_says_its_words_in_the_interfaces_language() {
    let source = include_str!("../../../engine/src/session/mailboxes/archive/read_only.rs").replace("\r\n", "\n");
    for e in ONLINE_ARCHIVE_REFUSALS {
        assert!(source.contains(&format!("\"{e}\"")), "not in the engine's read_only.rs any more: {e}");
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(quatrelle_engine::ARCHIVE_READ_ONLY);
    assert!(said.contains("lecture seule") && !said.contains("read-only"), "{said}");
    assert_eq!(tc("folder", quatrelle_engine::model::ONLINE_ARCHIVE), "Archive en ligne");
    assert_eq!(tc("folder", "Online Archive - Riley"), "Online Archive - Riley", "a name the server gave stays as it is");
    set_current(Lang::EN);
}

/// A small month's weekday letters tell the days apart in every language: in Arabic they were all
/// ا (every day's name starts with the article, الاثنين), in Chinese all 周 or 週 (upstream
/// df675266f).
#[test]
fn a_small_months_letters_tell_the_days_apart() {
    let letters = || crate::calendar::DAYS.iter().map(|d| crate::calendar::weekday_letter(d)).collect::<Vec<_>>();
    for lang in Lang::all() {
        set_current(lang);
        let distinct: BTreeSet<String> = letters().into_iter().collect();
        assert!(distinct.len() >= 4, "{}: {distinct:?}", lang.code());
    }
    set_current(Lang::from_code("ar").unwrap_or(Lang::EN));
    assert_eq!(letters().concat(), "نثرخجسح", "Monday to Sunday");
    set_current(Lang::from_code("zh-hant").unwrap_or(Lang::EN));
    assert_eq!(letters().concat(), "一二三四五六日");
    set_current(Lang::EN);
    assert_eq!(letters().concat(), "MTWTFSS");
}

/// `s` as `date` writes it in the language `code`, the language put back after.
fn dated(code: &str, s: &str) -> String {
    set_current(Lang::from_code(code).unwrap_or(Lang::EN));
    let out = date(s);
    set_current(Lang::EN);
    out
}

/// A day written the way each language writes it, one pattern at a time; English keeps ISO.
#[test]
fn a_day_is_written_in_the_languages_usual_order() {
    let iso = "2025-10-03";
    for (codes, want) in [
        (&["fr", "es", "it", "pt-br", "ar"][..], "03/10/2025"),
        (&["de", "ru", "he"][..], "03.10.2025"),
        (&["nl"][..], "03-10-2025"),
        (&["ja", "zh-hans", "zh-hant"][..], "2025/10/03"),
        (&["ko"][..], "2025. 10. 03."),
        (&["en"][..], "2025-10-03"),
    ] {
        for code in codes {
            assert_eq!(dated(code, iso), want, "{code}");
        }
    }
    assert_eq!(dated("fr", "lun. 2025-03-17 09:41"), "lun. 17/03/2025 09:41");
    assert_eq!(dated("fr", "Mon 2025-03-17 09:41"), "lun. 17/03/2025 09:41");
    assert_eq!(dated("de", "Fri 2026-10-16"), format!("{} 16.10.2026", dated("de", "Fri")));
    assert_eq!(dated("ko", "Wed 2026-10-14 14:05"), format!("{} 2026. 10. 14. 14:05", dated("ko", "Wed")));
    assert_eq!(dated("en", "Wed 2026-10-14 14:05"), "Wed 2026-10-14 14:05");
    assert_eq!(dated("fr", "du 2025-10-03 au 2025-10-04."), "du 03/10/2025 au 04/10/2025.");
}

/// `<Mon> <day>` puts the day first where the language says so; the time is never touched.
#[test]
fn a_month_and_day_put_the_day_first_where_the_language_does() {
    let (fr_nov, de_oct, ja_feb) =
        (tr(Lang::from_code("fr").unwrap(), "Nov"), tr(Lang::from_code("de").unwrap(), "Oct"), tr(Lang::from_code("ja").unwrap(), "Feb"));
    assert_eq!(dated("fr", "Nov 3"), format!("3 {fr_nov}"));
    assert_eq!(dated("de", "Oct 3"), format!("3. {de_oct}"));
    assert_eq!(dated("ja", "Feb 20"), format!("{ja_feb} 20"));
    assert_eq!(dated("ko", "Feb 20"), format!("{} 20", tr(Lang::from_code("ko").unwrap(), "Feb")));
    assert_eq!(dated("en", "Oct 3"), "Oct 3");
    assert_eq!(dated("fr", "Nov 3 14:05"), format!("3 {fr_nov} 14:05"));
    assert_eq!(dated("fr", "Nov"), fr_nov, "no day after the month: only translated");
    assert_eq!(dated("fr", "Nov 2025"), format!("{fr_nov} 2025"), "a year isn't a day");
}

/// Text with no date, a token that isn't a day, and digits run into it stay as they are.
#[test]
fn text_that_is_not_a_date_is_left_alone() {
    for text in ["14:05", "Hello, world", "2025-13-40", "2025-00-10", "2025-10-32", "12025-10-03", "2025-10-031", "20251003", "é2025-1é-03é", ""] {
        assert_eq!(dated("fr", text), text);
    }
    assert_eq!(dated("fr", "é 2025-10-03 é"), "é 03/10/2025 é");
}
