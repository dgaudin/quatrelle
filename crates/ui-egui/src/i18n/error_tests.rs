// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The errors of the layers below that come up to the screen word for word, said in the
//! interface's language through `i18n::error`: their wording in the code, and a line for it in
//! every catalog.

use super::*;

/// What a file Quatrelle keeps says when it is damaged (`store/src/lib.rs`).
const DAMAGED: &str = "a file Quatrelle keeps is damaged: {error}";
/// What an account says when its numbering of messages can't be read (`jmap/src/state.rs`).
const NUMBERING: &str = "this account's message numbering couldn't be read, so its mail isn't synchronized for now: {error}";
/// What the session says when the list of accounts couldn't be read and isn't saved
/// (`engine/src/session/accounts/unread.rs`).
const ACCOUNTS: &str = "the list of accounts couldn't be read, so it isn't saved: {error}";

/// The wording is still the code's, and every catalog has a line for it.
#[test]
fn the_numbering_notice_has_a_line_in_every_catalog() {
    let store = include_str!("../../../store/src/lib.rs");
    assert!(store.contains("#[error(\"a file Quatrelle keeps is damaged: {path}\")]"), "not in the store any more");
    let jmap = include_str!("../../../jmap/src/state.rs");
    let head = NUMBERING.trim_end_matches(": {error}");
    assert!(jmap.contains(&format!("pub const NUMBERING_UNREAD: &str = \"{head}\";")), "not in the JMAP crate any more");
    assert!(!head.contains(": "), "the head must be free of ': ': `i18n::error` cuts at the first");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in [NUMBERING, DAMAGED] {
            let line = lang.catalog().get(key).unwrap_or_else(|| panic!("{}: no line for {key}", lang.code));
            assert!(line.ends_with("{error}"), "{}: the value goes at the end: {line}", lang.code);
        }
    }
}

/// An account's numbering that can't be read is said in the interface's language, and the file
/// it names (and what the system said) stay as they came.
#[test]
fn the_numbering_notice_is_translated() {
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let file = "/home/studio/.local/share/quatrelle/a1/jmap.json";
    let said = error(&format!("{}: a file Quatrelle keeps is damaged: {file}", NUMBERING.trim_end_matches(": {error}")));
    set_current(Lang::EN);
    assert!(said.contains("numérotation") && said.contains("abîmé"), "{said}");
    assert!(said.contains(file), "the path was changed: {said}");
    assert!(!said.contains("numbering") && !said.contains("damaged"), "left in English: {said}");
    // Read as it came when the system's own words follow (the disk failing).
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(&format!("{}: {file}: Permission denied (os error 13)", NUMBERING.trim_end_matches(": {error}")));
    set_current(Lang::EN);
    assert!(said.contains("numérotation"), "{said}");
    assert!(said.ends_with(&format!("{file}: Permission denied (os error 13)")), "the system's words changed: {said}");
}

/// The list of accounts that couldn't be read: its wording is the engine's, and every catalog has
/// a line for it.
#[test]
fn the_accounts_notice_has_a_line_in_every_catalog() {
    let engine = include_str!("../../../engine/src/session/accounts/unread.rs");
    let head = ACCOUNTS.trim_end_matches(": {error}");
    assert!(engine.contains(&format!("pub const ACCOUNTS_UNREAD: &str = \"{head}\";")), "not in the engine any more");
    assert!(!head.contains(": "), "the head must be free of ': ': `i18n::error` cuts at the first");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        let line = lang.catalog().get(ACCOUNTS).unwrap_or_else(|| panic!("{}: no line for {ACCOUNTS}", lang.code));
        assert!(line.ends_with("{error}"), "{}: the value goes at the end: {line}", lang.code);
    }
}

/// The command's error is said in the interface's language, and the file it names stays as it came.
#[test]
fn the_accounts_notice_is_translated() {
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let file = "/home/studio/.local/share/quatrelle/accounts.json";
    let head = ACCOUNTS.trim_end_matches(": {error}");
    let said = error(&format!("{head}: a file Quatrelle keeps is damaged: {file}"));
    set_current(Lang::EN);
    assert!(said.contains("liste des comptes") && said.contains("abîmé"), "{said}");
    assert!(said.contains(file), "the path was changed: {said}");
    assert!(!said.contains("list of accounts") && !said.contains("damaged"), "left in English: {said}");
}

/// What an account whose folder list is damaged says as Quatrelle opens: its server's listing makes
/// it again; with no server, what goes wrong follows (`engine/src/session/opening/docs.rs`).
const FOLDERS: &str = "this account's list of folders is damaged and is read again from the server";
const FOLDERS_HERE: &str = "this account's list of folders is damaged, so nothing is filed in it for now: {error}";

/// The damaged folder list's two notices: their wording is the engine's, and every catalog has a
/// line for each.
#[test]
fn the_damaged_folder_list_notices_have_a_line_in_every_catalog() {
    let engine = include_str!("../../../engine/src/session/opening/docs.rs");
    let head = FOLDERS_HERE.trim_end_matches(": {error}");
    assert!(engine.contains(&format!("pub(crate) const FOLDERS_DAMAGED: &str = \"{FOLDERS}\";")), "not in the engine any more");
    assert!(engine.contains(&format!("pub(crate) const FOLDERS_DAMAGED_HERE: &str = \"{head}\";")), "not in the engine any more");
    assert!(!head.contains(": "), "the head must be free of ': ': `i18n::error` cuts at the first");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        assert!(lang.catalog().get(FOLDERS).is_some(), "{}: no line for {FOLDERS}", lang.code);
        let line = lang.catalog().get(FOLDERS_HERE).unwrap_or_else(|| panic!("{}: no line for {FOLDERS_HERE}", lang.code));
        assert!(line.ends_with("{error}"), "{}: the value goes at the end: {line}", lang.code);
    }
}

/// Both are said in the interface's language, after the account's address, and the file named
/// stays as it came.
#[test]
fn the_damaged_folder_list_notices_are_translated() {
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let file = "/home/studio/.local/share/quatrelle/a1/folders.json";
    let server = error(FOLDERS);
    let here = error(&format!("{}: a file Quatrelle keeps is damaged: {file}", FOLDERS_HERE.trim_end_matches(": {error}")));
    set_current(Lang::EN);
    assert!(server.contains("liste des dossiers") && server.contains("relue"), "{server}");
    assert!(here.contains("liste des dossiers") && here.contains("rangé") && here.contains("abîmé"), "{here}");
    assert!(here.ends_with(file), "the path was changed: {here}");
    assert!(
        !server.contains("list of folders") && !here.contains("list of folders") && !here.contains("damaged"),
        "left in English: {server} / {here}"
    );
}

/// What a message the server never said it took says (`net/src/lib.rs`, `NetError::Unconfirmed`).
const UNCONFIRMED: &str = "the server didn't say whether it took the message, which may have gone: {error}";

/// A message that may have gone is said in the interface's language, what the connection said
/// staying as it came; the wording is the network crate's, and every catalog has a line for it.
#[test]
fn the_wording_of_an_unconfirmed_send_is_translated() {
    let net = include_str!("../../../net/src/lib.rs");
    let head = UNCONFIRMED.trim_end_matches(": {error}");
    assert!(net.contains(&format!("#[error(\"{head}: {{0}}\")]")), "not in the network crate any more");
    assert!(!head.contains(": "), "the head must be free of ': ': `i18n::error` cuts at the first");
    let cut = "network error: Connection reset by peer (os error 104)";
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(&format!("{head}: {cut}"));
    set_current(Lang::EN);
    assert!(said.contains("peut-être parti"), "{said}");
    assert!(said.ends_with(cut), "what the connection said changed: {said}");
    assert!(!said.contains("didn't say"), "left in English: {said}");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        let line = lang.catalog().get(UNCONFIRMED).unwrap_or_else(|| panic!("{}: no line for {UNCONFIRMED}", lang.code));
        assert!(line.ends_with("{error}"), "{}: the value goes at the end: {line}", lang.code);
    }
}

/// What the Outbox says when a message can't be taken out of it: deleted
/// (`engine/src/session/outbox.rs`), taken back to be changed (same), sent
/// (`net/src/worker/send/outbox.rs`).
const NOT_DELETED: &str = "a message couldn't be taken out of the Outbox; it's still there, and may still be sent: {error}";
const NOT_TAKEN_BACK: &str = "the message couldn't be taken out of the Outbox to be changed: {error}";
const SENT_NOT_TAKEN_OUT: &str = "a message was sent but couldn't be taken out of the Outbox; while Quatrelle is open it isn't sent again, and it's taken out as soon as it can be: {error}";
/// What the Outbox's commands say whole (`engine/src/session/outbox.rs`).
const OUTBOX_WHOLE: [&str; 4] = ["the message is gone", "the message can't be read", "no mail cache", "not an Outbox message"];

/// A message the Outbox couldn't be told of is said in the interface's language, what the disk
/// said staying as it came; the wording is the engine's and the worker's, and every catalog has a
/// line for it, as for the Outbox commands' other words.
#[test]
fn what_the_outbox_couldnt_do_is_translated() {
    let engine = include_str!("../../../engine/src/session/outbox.rs");
    let worker = include_str!("../../../net/src/worker/send/outbox.rs");
    let head = |t: &str| t.trim_end_matches(": {error}").to_string();
    assert!(engine.contains(&format!("const NOT_DELETED: &str = \"{}\";", head(NOT_DELETED))), "not in the engine any more");
    assert!(engine.contains(&format!("const NOT_TAKEN_BACK: &str = \"{}\";", head(NOT_TAKEN_BACK))), "not in the engine any more");
    assert!(
        worker.contains("const SENT_NOT_TAKEN_OUT: &str =") && worker.contains(&format!("\"{}\";", head(SENT_NOT_TAKEN_OUT))),
        "not in the worker any more"
    );
    for whole in OUTBOX_WHOLE {
        assert!(engine.contains(&format!("\"{whole}\"")), "not in the engine any more: {whole}");
    }
    let wordings = [NOT_DELETED, NOT_TAKEN_BACK, SENT_NOT_TAKEN_OUT];
    for t in wordings {
        assert!(!head(t).contains(": "), "the head must be free of ': ': `i18n::error` cuts at the first: {t}");
    }
    let disk = "/home/studio/.local/share/quatrelle/a1/outbox/7.json: Permission denied (os error 13)";
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said: Vec<String> = wordings.iter().map(|t| error(&format!("{}: {disk}", head(t)))).collect();
    let gone = error(OUTBOX_WHOLE[0]);
    set_current(Lang::EN);
    for s in &said {
        assert!(s.contains("boîte d’envoi"), "{s}");
        assert!(s.ends_with(disk), "what the disk said changed: {s}");
        assert!(!s.contains("Outbox") && !s.contains("couldn't"), "left in English: {s}");
    }
    assert_eq!(gone, "le message n’est plus là");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in wordings {
            let line = lang.catalog().get(key).unwrap_or_else(|| panic!("{}: no line for {key}", lang.code));
            assert!(line.ends_with("{error}"), "{}: the value goes at the end: {line}", lang.code);
        }
        for key in OUTBOX_WHOLE {
            assert!(lang.catalog().get(key).is_some(), "{}: no line for {key}", lang.code);
        }
    }
}

/// A message an Exchange server was given to send at its time and didn't, said whole
/// (`net/src/worker/send/delayed.rs`).
#[test]
fn a_message_the_server_did_not_send_is_told_in_every_language() {
    const STILL_THERE: &str = "a message the server was to send is still in its Outbox after its time; open the Outbox to check it";
    let worker = include_str!("../../../net/src/worker/send/delayed.rs");
    assert!(worker.contains(&format!("const STILL_THERE: &str = \"{STILL_THERE}\";")), "not in the worker any more");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        assert!(lang.catalog().get(STILL_THERE).is_some(), "{}: no line for it", lang.code);
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(STILL_THERE);
    set_current(Lang::EN);
    assert!(said.contains("boîte d’envoi"), "{said}");
}

/// What's said when the user's last word on a message handed to its server can't be done there
/// (`net/src/worker/send/held.rs`), said whole: each wording is the worker's, with a line in every
/// catalog.
#[test]
fn a_last_word_the_server_did_not_hear_is_told_in_every_language() {
    let worker = include_str!("../../../net/src/worker/send/held.rs");
    let said: Vec<&str> =
        worker.lines().filter_map(|l| l.strip_prefix("pub(crate) const ")?.split_once(": &str = \"")?.1.strip_suffix("\";")).collect();
    assert!(said.len() >= 5, "{said:?}");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in &said {
            assert!(lang.catalog().get(*key).is_some(), "{}: no line for {key}", lang.code);
        }
        for word in ["Accept", "Decline"] {
            assert!(lang.catalog().contains_key(&format!("share{}{word}", super::CTX)), "{}: {word} a calendar", lang.code);
        }
    }
}

/// What a folder copy refuses, or stops on, said whole (`engine/src/session/mailboxes/folder_edits/copy.rs`,
/// `net/src/worker/changes/copy_folder.rs`): its wording is the code's, and every catalog has a
/// line for it. They were said in English in the Copy dialog and in the notice of a copy stopped.
const COPY_REFUSALS: [&str; 11] = [
    "only the account's own folders are copied, not another mailbox's",
    "this server has no subfolders",
    "there is already a folder of that name there",
    "it holds more folders than one copy takes (200)",
    "its folders go deeper than one copy takes (12 levels)",
    "it holds more messages than one copy takes (50000)",
    "this server doesn't copy folders from Quatrelle",
    "the copy's folder is gone from the server",
    "the folder copied was numbered anew by its server",
    "whether the last batch was copied can't be told: the folder or its copy changed meanwhile; delete the copy and copy the folder again",
    "the folders couldn't be listed to see whether the copy was made",
];

#[test]
fn what_a_folder_copy_refuses_is_translated() {
    let engine = include_str!("../../../engine/src/session/mailboxes/folder_edits/copy.rs");
    let worker = include_str!("../../../net/src/worker/changes/copy_folder.rs");
    // The bounds as the code writes them.
    let bounded = |t: &str| {
        t.replace("(200)", "({COPY_MAX_FOLDERS})").replace("(12 levels)", "({COPY_MAX_DEPTH} levels)").replace("(50000)", "({COPY_MAX_MESSAGES})")
    };
    for t in COPY_REFUSALS {
        let written = engine.contains(&format!("\"{t}\"")) || worker.contains(&format!("\"{t}\"")) || engine.contains(&format!("\"{}\"", bounded(t)));
        assert!(written, "not in the code any more: {t}");
    }
    assert_eq!(quatrelle_engine::model::job::COPY_MAX_FOLDERS, 200);
    assert_eq!(quatrelle_engine::model::job::COPY_MAX_DEPTH, 12);
    assert_eq!(quatrelle_engine::model::job::COPY_MAX_MESSAGES, 50_000);
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in COPY_REFUSALS {
            assert!(lang.catalog().get(key).is_some(), "{}: no line for {key}", lang.code);
        }
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let homonym = error(&format!("bad parameters: {}", COPY_REFUSALS[2]));
    let unsure = error(COPY_REFUSALS[9]);
    set_current(Lang::EN);
    assert_eq!(homonym, "paramètres incorrects : il y a déjà un dossier de ce nom à cet endroit");
    assert!(unsure.starts_with("impossible de savoir"), "{unsure}");
}

/// A write of permissions not made because they changed since they were read: said in every
/// catalog's language (`model/src/job/permissions.rs`).
#[test]
fn permissions_changed_since_read_is_translated() {
    let key = quatrelle_engine::model::job::PERMISSIONS_CHANGED;
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        assert!(lang.catalog().get(key).is_some(), "{}: no line for {key}", lang.code);
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(key);
    set_current(Lang::EN);
    assert!(said.starts_with("les autorisations ont changé"), "{said}");
}

/// Why a calendar can't be shared, or an invitation answered: said in every language, whole.
#[test]
fn why_a_share_cant_be_is_translated() {
    use quatrelle_engine::PermissionsRefusal as R;
    use quatrelle_engine::model::job::{INVITATION_CHANGED, PUBLIC_LINK_APPEARED};
    let reasons = [R::NotExchange, R::NoServer, R::NoSharing, R::Graph, R::NotOwn, R::Local, R::NoFolder, R::Offline].map(R::reason);
    let server = [
        INVITATION_CHANGED,
        PUBLIC_LINK_APPEARED,
        "this server doesn't offer sharing in a way Quatrelle knows",
        "the server doesn't let this one be shared",
        "this one belongs to someone else: only they can share it",
    ];
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in reasons.iter().chain(&server) {
            assert!(lang.catalog().get(*key).is_some(), "{}: no line for {key}", lang.code);
        }
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(INVITATION_CHANGED);
    set_current(Lang::EN);
    assert!(said.starts_with("cette invitation a changé"), "{said}");
}

/// What an Exchange account says when a proxy splits its sign-ins (issue #372): the model's
/// wording, then the two servers' names, which `i18n::error` leaves as they came.
#[test]
fn a_proxy_splitting_the_sign_in_has_a_line_in_every_catalog() {
    let head = quatrelle_engine::model::PROXY_SPLIT;
    assert!(!head.contains(": "), "the head must be free of ': ': `i18n::error` cuts at the first");
    let key = format!("{head}: {{error}}");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        let line = lang.catalog().get(key.as_str()).unwrap_or_else(|| panic!("{}: no line for {key}", lang.code));
        assert!(line.ends_with("{error}"), "{}: the value goes at the end: {line}", lang.code);
    }
}

/// The proxy's doing is said in the interface's language, and the servers' names stay as they came.
#[test]
fn a_proxy_splitting_the_sign_in_is_translated() {
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(&format!("{}: EX01, EX02", quatrelle_engine::model::PROXY_SPLIT));
    set_current(Lang::EN);
    assert!(said.contains("proxy") && said.contains("mot de passe"), "{said}");
    assert!(said.ends_with("EX01, EX02"), "the servers' names changed: {said}");
    assert!(!said.contains("halves"), "left in English: {said}");
}

/// Mail Microsoft won't take over SMTP (issue #403): the model's wording alone (the window's
/// question) and before Microsoft's words, which `i18n::error` leaves as they came.
#[test]
fn sending_turned_off_has_a_line_in_every_catalog() {
    let head = quatrelle_engine::model::MICROSOFT_SMTP_CLOSED;
    assert!(!head.contains(": "), "the head must be free of ': ': `i18n::error` cuts at the first");
    let key = format!("{head}: {{error}}");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        assert!(lang.catalog().get(head).is_some(), "{}: no line for {head}", lang.code);
        let line = lang.catalog().get(key.as_str()).unwrap_or_else(|| panic!("{}: no line for {key}", lang.code));
        assert!(line.ends_with("{error}"), "{}: the value goes at the end: {line}", lang.code);
    }
    set_current(Lang::from_code("de").unwrap_or(Lang::EN));
    let said = error(&format!("{head}: permanent error (535): 5.7.139 SmtpClientAuthentication is disabled for the Tenant."));
    set_current(Lang::EN);
    assert!(said.starts_with("Microsoft nimmt") && said.ends_with("5.7.139 SmtpClientAuthentication is disabled for the Tenant."), "{said}");
}

/// The language model's server set in the clear at an address on the internet
/// (`model/src/addr/private_network.rs`): said whole as the setting is refused, and after the
/// assistant's own words ("couldn't answer", "couldn't be listed"), in every catalog's language.
#[test]
fn a_public_address_in_the_clear_is_translated() {
    let key = quatrelle_engine::model::addr::private_network::PUBLIC_IN_CLEAR;
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        let line = lang.catalog().get(key).unwrap_or_else(|| panic!("{}: no line for {key}", lang.code));
        assert!(line.contains("http://") && line.contains("https://"), "{}: the two schemes stay as they are: {line}", lang.code);
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(key);
    set_current(Lang::EN);
    assert!(said.starts_with("cette adresse est sur Internet") && said.contains("rien n’a été envoyé"), "{said}");
}

/// What a server that takes only older encryption chose (`net/src/stream.rs`,
/// `OLDER_ENCRYPTION`, after `secure connection: `): Quatrelle's wording before the server's
/// version, cipher and name, which stay as they came.
const OLDER_ENCRYPTION: &str = "the server takes only older encryption, which Quatrelle doesn't accept; its administrator can turn on TLS 1.3, or TLS 1.2 with an ECDHE key exchange and AES-GCM or ChaCha20. Asked again with the older kinds offered too, the server chose: {error}";

/// The wording is still the network crate's, every catalog has a line for it, and the server's
/// choice comes through as it was said.
#[test]
fn older_encryption_has_a_line_in_every_catalog() {
    let net = include_str!("../../../net/src/stream.rs");
    let head = OLDER_ENCRYPTION.trim_end_matches(": {error}");
    assert!(net.contains(&format!("pub const OLDER_ENCRYPTION: &str = \"{head}\";")), "not in the network crate any more");
    assert!(!head.contains(": "), "the head must be free of ': ': `i18n::error` cuts at the first");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        let line = lang.catalog().get(OLDER_ENCRYPTION).unwrap_or_else(|| panic!("{}: no line for {OLDER_ENCRYPTION}", lang.code));
        assert!(line.ends_with("{error}"), "{}: the value goes at the end: {line}", lang.code);
    }
    let chose = "TLS 1.2, TLS_DHE_RSA_WITH_AES_256_GCM_SHA384, DHE 1024 bits (pop.example.com)";
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(&format!("secure connection: {head}: {chose}"));
    set_current(Lang::EN);
    assert!(said.starts_with("connexion sécurisée : le serveur") && said.contains("Quatrelle refuse"), "{said}");
    assert!(said.ends_with(chose), "the server's choice changed: {said}");
    assert!(!said.contains("older encryption"), "left in English: {said}");
}

/// What sending refuses when the account's certificate does one thing only, as post-quantum
/// ones do (`engine/src/session/security/protect.rs`): its wording is the code's, and every
/// catalog has a line for it.
const ONE_USE_REFUSALS: [&str; 2] = [
    "your certificate only decrypts: import one that signs in File › Info › Security, or send without signing",
    "your certificate only signs: import the one that decrypts in File › Info › Security, or send without encryption",
];

/// The other refusals of S/MIME's protection of a message to send
/// (`engine/src/session/security/protect.rs`; the first one OpenPGP's and plain sending's too):
/// said in the interface's language, as the ones above.
const PROTECT_REFUSALS: [&str; 2] =
    ["the sending account is gone", "there's no certificate for this account to sign or encrypt with: import one in File › Info › Security"];

/// Before, both came up in English whatever the interface's language.
#[test]
fn the_refusals_of_s_mime_protection_are_said_translated() {
    let engine = include_str!("../../../engine/src/session/security/protect.rs");
    for whole in PROTECT_REFUSALS {
        assert!(engine.contains(&format!("\"{whole}\"")), "not in the engine any more: {whole}");
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said: Vec<String> = PROTECT_REFUSALS.iter().map(|t| error(t)).collect();
    set_current(Lang::EN);
    assert!(said[0].contains("compte") && said[1].contains("Fichier › Informations › Sécurité"), "{said:?}");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in PROTECT_REFUSALS {
            assert!(lang.catalog().get(key).is_some(), "{}: no line for {key}", lang.code);
        }
    }
}

#[test]
fn a_certificate_for_one_use_only_is_said_translated() {
    let engine = include_str!("../../../engine/src/session/security/protect.rs");
    for whole in ONE_USE_REFUSALS {
        assert!(engine.contains(&format!("\"{whole}\"")), "not in the engine any more: {whole}");
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said: Vec<String> = ONE_USE_REFUSALS.iter().map(|t| error(t)).collect();
    set_current(Lang::EN);
    for s in &said {
        assert!(s.starts_with("votre certificat sert seulement") && s.contains("Fichier › Informations"), "{s}");
    }
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in ONE_USE_REFUSALS {
            assert!(lang.catalog().get(key).is_some(), "{}: no line for {key}", lang.code);
        }
    }
}

/// What the meeting forms' commands refuse, said on the form's error line: Propose new time
/// (`engine/src/session/invite/counter.rs`), Forward meeting (`forward.rs`), Accept proposal
/// (`proposals.rs`), and why a message can't go from the account (`writing/sending.rs`). They
/// were said in English.
const PROPOSE_REFUSALS: [&str; 7] = [
    "propose a time other than the meeting's",
    "the new time ends before it starts",
    "the new time ends past what a calendar has",
    "the organizer doesn't take proposals for a new time",
    "one's own meeting is moved in its form, not proposed a new time",
    "the meeting's organizer has no address to send a new time to",
    "open the invitation first",
];
const FORWARD_REFUSALS: [&str; 7] = [
    "say who to forward it to: not yourself, nor someone already invited",
    "the organizer doesn't let this meeting be forwarded",
    "on Microsoft 365, this occurrence is forwarded only with its whole series",
    "the meeting isn't in the server's calendar yet: forward it once the calendar is read",
    "one's own meeting takes more guests in its form, not forwarded",
    "the list of people is longer than a recipient box holds",
    "open the invitation first",
];
const ACCEPT_REFUSALS: [&str; 8] = [
    "this message proposes no new time",
    "the proposal isn't for a meeting you organize from this account",
    "the proposal doesn't say which occurrence of the series it's for",
    "the occurrence the proposal is for was cancelled",
    "the proposal wasn't sent by the guest it's from",
    "the proposal's sender isn't among the meeting's guests",
    "the proposal's sender can't be confirmed",
    "the proposal is for an earlier version",
];
const SEND_BLOCKS: [&str; 4] = [
    "add an account to send mail",
    "mail can't be sent from an Outlook data file: add an account to send mail",
    "mail can't be sent from a mailbox kept only on this computer: add an account to send mail",
    "the account has no outgoing (SMTP) server: add one in its settings to send mail",
];
/// A date typed that isn't one, in the Propose new time form (`engine/src/cmd/pim.rs`).
const NOT_A_DATE: &str = "is not a date (YYYY-MM-DD or YYYY-MM-DDTHH:MM)";
/// How many people a meeting is forwarded to at most, its number written in.
fn at_most() -> String {
    format!("a meeting is forwarded to {} people at most", quatrelle_engine::MAX_FORWARD)
}

/// Every refusal the meeting forms show is still the engine's wording, and every catalog has a
/// line for it (the number of people forwarded to kept).
#[test]
fn the_meeting_forms_refusals_have_a_line_in_every_catalog() {
    let sources = [
        (include_str!("../../../engine/src/session/invite/counter.rs"), &PROPOSE_REFUSALS[..]),
        (include_str!("../../../engine/src/session/invite/forward.rs"), &FORWARD_REFUSALS[..]),
        (include_str!("../../../engine/src/session/invite/proposals.rs"), &ACCEPT_REFUSALS[..]),
        (include_str!("../../../engine/src/session/writing/sending.rs"), &SEND_BLOCKS[..]),
    ];
    for (code, refusals) in sources {
        for r in refusals {
            assert!(code.contains(&format!("\"{r}\"")), "not in the engine any more: {r}");
        }
    }
    let forward = include_str!("../../../engine/src/session/invite/forward.rs");
    assert!(forward.contains("\"a meeting is forwarded to {MAX_FORWARD} people at most\""), "not in the engine any more");
    let cmd = include_str!("../../../engine/src/cmd/pim.rs");
    assert!(cmd.contains(&format!("\"`{{k}}` {NOT_A_DATE}\"")), "not in the engine any more");
    let dates = [format!("`start` {NOT_A_DATE}"), format!("`end` {NOT_A_DATE}")];
    let all = sources.iter().flat_map(|(_, r)| r.iter().map(|r| r.to_string())).chain(dates).chain([at_most()]);
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in all.clone() {
            let line = lang.catalog().get(&key).unwrap_or_else(|| panic!("{}: no line for {key}", lang.code));
            if key == at_most() {
                assert!(line.contains(&quatrelle_engine::MAX_FORWARD.to_string()), "{}: the number changed: {line}", lang.code);
            }
            if key.contains(NOT_A_DATE) {
                assert!(line.contains("YYYY-MM-DDTHH:MM"), "{}: the form a date is typed in changed: {line}", lang.code);
            }
        }
    }
}

/// Said in the interface's language, after "not available" for a refusal of what can't be done.
#[test]
fn the_meeting_forms_refusals_are_translated() {
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let same = error(PROPOSE_REFUSALS[0]);
    let organizer = error(&format!("not available: {}", FORWARD_REFUSALS[1]));
    let smtp = error(&format!("not available: {}", SEND_BLOCKS[3]));
    let date = error(&format!("`end` {NOT_A_DATE}"));
    set_current(Lang::EN);
    assert_eq!(same, "proposez un autre horaire que celui de la réunion");
    assert_eq!(organizer, "indisponible : l’organisateur ne permet pas de transférer cette réunion");
    assert!(smtp.starts_with("indisponible : ") && smtp.contains("SMTP") && !smtp.contains("outgoing"), "{smtp}");
    assert!(date.contains("fin") && !date.contains("not a date"), "{date}");
}

/// Why signatures aren't kept (the engine's wording, in its dialog): every catalog has a line for
/// each, and what comes after it stays as it came.
#[test]
fn why_signatures_arent_kept_has_a_line_in_every_catalog() {
    use quatrelle_engine as e;
    let whole = [
        e::SIGNATURE_NEEDS_WORDS,
        e::SIGNATURE_NAME_TAKEN,
        e::SIGNATURE_HTML_EMPTY,
        e::SIGNATURE_HTML_LONG,
        e::SIGNATURES_FULL,
        e::SIGNATURES_LARGE,
        e::SIGNATURES_NOT_READ,
    ];
    let heads = [e::SIGNATURE_PICTURES_LARGE, e::SIGNATURES_NOT_KEPT].map(|h| format!("{h}: {{error}}"));
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        for key in whole.iter().copied().chain(heads.iter().map(String::as_str)) {
            assert!(!key.trim_end_matches(": {error}").contains(": "), "cut at the first: {key}");
            assert!(lang.catalog().get(key).is_some(), "{}: no line for {key}", lang.code);
        }
    }
    // The numbers they say are the ones kept to.
    assert!(e::SIGNATURES_FULL.contains(&e::SIGNATURES_MAX.to_string()) && e::SIGNATURES_LARGE.contains(&(e::SIGNATURES_FILE_MAX >> 20).to_string()));
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(&format!("{}: No space left on device (os error 28)", e::SIGNATURES_NOT_KEPT));
    set_current(Lang::EN);
    assert_eq!(said, "vos signatures n’ont pas pu être enregistrées : No space left on device (os error 28)");
}

/// What's said of a uid, or a group's reference, that several contacts have (the engine's
/// wording): every catalog has a line for each, and where they are stays as it came.
#[test]
fn a_contact_that_cant_be_told_from_another_is_said_in_every_catalog() {
    use quatrelle_engine::{SEVERAL_CONTACTS, SEVERAL_GROUPS};
    assert!(!SEVERAL_CONTACTS.contains(": "), "cut at the first");
    let head = format!("{SEVERAL_CONTACTS}: {{error}}");
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        let line = lang.catalog().get(&head).unwrap_or_else(|| panic!("{}: no line for {head}", lang.code));
        assert!(line.contains("contact.list") && line.contains("ref") && line.ends_with("{error}"), "{}: {line}", lang.code);
        assert!(lang.catalog().contains_key(SEVERAL_GROUPS), "{}: no line for {SEVERAL_GROUPS}", lang.code);
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let said = error(&format!("{SEVERAL_CONTACTS}: Contacts (ana@studio.example), Clients (ana@lab.example)"));
    set_current(Lang::EN);
    assert!(said.starts_with("plusieurs contacts") && said.ends_with("Contacts (ana@studio.example), Clients (ana@lab.example)"), "{said}");
}

/// Why a message isn't saved as an Outlook message file: the wording is still the code's, and every
/// catalog says it whole.
#[test]
fn why_a_message_isnt_saved_as_msg_has_a_line_in_every_catalog() {
    let net = include_str!("../../../net/src/data_files/pst_export/msg.rs");
    for name in ["TOO_MANY", "TOO_BIG", "NOT_MADE"] {
        let said = net.split_once(&format!("pub const {name}: &str = \"")).and_then(|(_, rest)| rest.split_once('"')).unwrap().0;
        for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
            assert!(lang.catalog().contains_key(said), "{}: no line for {said}", lang.code);
        }
    }
}

/// What a server that takes no password answers one: every catalog says it, whoever puts it (an
/// account's check, or a sign-in).
#[test]
fn a_server_that_takes_no_password_is_said_in_every_catalog() {
    let net = include_str!("../../../net/src/exchange/ews.rs");
    let said = net.split_once("pub const EWS_NO_PASSWORD: &str = \"").and_then(|(_, rest)| rest.split_once('"')).unwrap().0;
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        assert!(lang.catalog().contains_key(said), "{}: no line for {said}", lang.code);
    }
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let told = error(&format!("sign-in failed: {said}"));
    set_current(Lang::EN);
    assert!(told.starts_with("l’identification a échoué : ce serveur n’accepte aucun mot de passe"), "{told}");
}
