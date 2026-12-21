// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the reading pane's security bar for OpenPGP mail (lot 3b), with GnuPG's keys and
//! mail (`crates/pgp/testdata`): a signature unknown, good (and how its key came), changed after
//! signing, by another address's key; a key that changed; mail decrypted, and mail encrypted to
//! a key Quatrelle doesn't have. With `QUATRELLE_FRAME_PNG` set to a folder, each is painted
//! there, light and dark.

use super::super::list::follow_up::{Textures, frame_with};
use super::*;
use quatrelle_engine::model::Private;
use quatrelle_engine::model::job::{PgpChange, PgpSignature, PgpWork, Weakness};
use quatrelle_engine::pgp;

/// After GnuPG made the test keys.
const PGP_NOW: i64 = 1_800_000_000;

/// The app over the sample mailbox at [`PGP_NOW`] (the window's clock is its services').
fn app_later(name: &str) -> (MailApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("quatrelle-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    sample::seed_if_empty(&store, NOW).unwrap();
    let s = Session::open(Some(store), Clock::new(PGP_NOW, 0));
    (MailApp::new(s, Box::new(NullBackend), Box::new(NullServices(PGP_NOW))), dir)
}

fn pgpdata(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../pgp/testdata").join(name)).unwrap()
}

/// `raw` put at the top of the sample Inbox, opened.
fn open(a: &mut MailApp, raw: &[u8]) -> MessageKey {
    let store = a.session.store.clone().unwrap();
    let mut st = store.load_folder("sample", "INBOX").unwrap();
    let uid = st.messages.iter().map(|m| m.key.uid).max().unwrap_or(0) + 1;
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: st.validity.max(1), uid };
    st.messages.insert(0, quatrelle_engine::mime::summary_from_full(raw, key.clone(), Default::default(), raw.len() as u32, PGP_NOW));
    store.write_body(&key, raw).unwrap();
    store.save_folder("sample", "INBOX", &st).unwrap();
    a.session.apply(MailEvent::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    a.run("list.open", json!({"key": key.to_id()}));
    key
}

/// Ana's mail, its `Autocrypt:` header (when given) bringing `autocrypt`'s key.
fn from_ana(autocrypt: Option<&[u8]>, content_type: &str, body: &str) -> Vec<u8> {
    let mut m =
        String::from("From: Ana L. <ana@posteo.example>\r\nTo: riley@studio.example\r\nSubject: Proof\r\nDate: Sat, 24 Oct 2026 09:00:00 +0000\r\n");
    if let Some(k) = autocrypt {
        m.push_str(&pgp::autocrypt::header("ana@posteo.example", k, false));
    }
    m.push_str(&format!("MIME-Version: 1.0\r\nContent-Type: {content_type}\r\n\r\n{body}"));
    m.into_bytes()
}

fn signed_by_ana(autocrypt: Option<&[u8]>) -> String {
    let body = format!(
        "--sig\r\n{}\r\n--sig\r\nContent-Type: application/pgp-signature; name=\"signature.asc\"\r\n\r\n{}\r\n--sig--\r\n",
        String::from_utf8_lossy(&pgpdata("ana-part.txt")),
        String::from_utf8_lossy(&pgpdata("ana-part.sig"))
    );
    let raw = from_ana(autocrypt, "multipart/signed; micalg=pgp-sha512; protocol=\"application/pgp-signature\"; boundary=\"sig\"", &body);
    String::from_utf8(raw).unwrap()
}

/// Plays the network layer: what was asked to be decrypted, with Riley's key.
fn answer_decrypt(a: &mut MailApp) {
    let riley = pgp::read_secret_key(&pgpdata("riley-secret.asc"), "").unwrap();
    for j in a.session.take_jobs() {
        let quatrelle_engine::model::Job::Pgp { work: PgpWork::Decrypt { key, data, verify_with, ask, .. }, .. } = j else { continue };
        let keys: Vec<&[u8]> = verify_with.iter().map(Vec::as_slice).collect();
        let d = pgp::decrypt(&data, &[&riley.secret], &keys).unwrap();
        let signature = d.check.map(|c| match c {
            pgp::Check::Good { key, at, weak, until } => {
                let weak = weak
                    .into_iter()
                    .map(|w| match w {
                        pgp::Weakness::Sha1 => Weakness::Sha1,
                        pgp::Weakness::ShortKey(b) => Weakness::ShortKey(b),
                    })
                    .collect();
                PgpSignature::Good { key, at, weak, until }
            }
            pgp::Check::ShortKey(bits) => PgpSignature::ShortKey { bits },
            pgp::Check::Bad => PgpSignature::Bad,
            pgp::Check::Unknown(key_id) => PgpSignature::Unknown { key_id },
        });
        a.session.apply(MailEvent::PgpDecrypted { key, ask, content: Some(Private(d.data)), signature, keys: Vec::new(), error: None });
    }
}

/// The texts drawn once the pane has settled, light and dark, each painted as `name` when
/// pictures are asked for; the light ones.
fn drawn(ctx: &egui::Context, a: &mut MailApp, tex: &mut Textures, name: &str) -> Vec<String> {
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut light = Vec::new();
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        for _ in 0..8 {
            frame_with(ctx, a, tex, vec![], None);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("pgp-bar-{name}-{theme}.png")));
        let (_, shapes) = frame_with(ctx, a, tex, vec![], png);
        let texts: Vec<String> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        if !dark {
            light = texts;
        }
    }
    light
}

fn has(texts: &[String], wanted: &str) -> bool {
    texts.iter().any(|t| t.contains(wanted))
}

#[test]
fn the_security_bar_says_what_openpgp_found() {
    let (mut a, dir) = app_later("pgp-bar");
    let ctx = egui::Context::default();
    let mut tex = Textures::default();
    frame_with(&ctx, &mut a, &mut tex, vec![], None);
    let ana = pgp::public_keys(&pgpdata("ana.asc")).unwrap().remove(0);
    // Ana's key isn't known.
    open(&mut a, signed_by_ana(None).as_bytes());
    let t = drawn(&ctx, &mut a, &mut tex, "unknown");
    assert!(has(&t, "Signed with the OpenPGP key ") && has(&t, "which Quatrelle doesn't have, so the signature can't be checked."), "{t:?}");
    // It came with her mail: the signature holds, by a key that isn't proof it's hers, and the
    // bar says what to do about it.
    open(&mut a, signed_by_ana(Some(&ana)).as_bytes());
    let t = drawn(&ctx, &mut a, &mut tex, "unconfirmed");
    assert!(has(&t, "Signed by Ana Exemple <ana@posteo.example>: the signature holds, but its key isn't confirmed (OpenPGP key "), "{t:?}");
    assert!(has(&t, "Their key came with their own mail, and anyone can send a key in someone's name."), "{t:?}");
    // Confirmed in File › Info › Security: the bar says the signature is hers.
    let fingerprint = pgp::info(&ana).unwrap().fingerprint;
    a.session.run("pgp.confirmPublic", &json!({"email": "ana@posteo.example", "fingerprint": fingerprint})).unwrap();
    let t = drawn(&ctx, &mut a, &mut tex, "good");
    assert!(has(&t, "Signed by Ana Exemple <ana@posteo.example>: the signature holds (OpenPGP key "), "{t:?}");
    assert!(has(&t, "You confirmed their key."), "{t:?}");
    // Forgotten, it comes again with her next mail, as any key from mail.
    a.session.run("pgp.forgetPublic", &json!({"email": "ana@posteo.example"})).unwrap();
    open(&mut a, signed_by_ana(Some(&ana)).as_bytes());
    // Changed after it was signed.
    open(&mut a, signed_by_ana(None).replace("is approved", "is rejected").as_bytes());
    let t = drawn(&ctx, &mut a, &mut tex, "broken");
    assert!(has(&t, "The signature doesn't hold: the message was changed after it was signed"), "{t:?}");
    // Ana's signature on someone else's mail.
    open(&mut a, signed_by_ana(None).replace("From: Ana L. <ana@posteo.example>", "From: Boss <boss@posteo.example>").as_bytes());
    let t = drawn(&ctx, &mut a, &mut tex, "other-address");
    assert!(has(&t, "Signed by Ana Exemple <ana@posteo.example>, but its key is for ana@posteo.example, not for the sender."), "{t:?}");
    // Encrypted to Riley, who has no key yet: said, and how to read it.
    let to_riley = String::from_utf8(pgpdata("ana-to-riley.asc")).unwrap();
    let encrypted = |armored: &str| {
        let body = format!(
            "--enc\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\r\n--enc\r\n\
Content-Type: application/octet-stream; name=\"encrypted.asc\"\r\n\r\n{armored}\r\n--enc--\r\n"
        );
        from_ana(None, "multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=\"enc\"", &body)
    };
    open(&mut a, &encrypted(&to_riley));
    let t = drawn(&ctx, &mut a, &mut tex, "no-key");
    assert!(has(&t, "This message is encrypted to a key Quatrelle doesn't have."), "{t:?}");
    assert!(has(&t, "make or import your OpenPGP key in File › Info › Security"), "{t:?}");
    assert!(!has(&t, "encrypted.asc"), "nothing of it but the bar: {t:?}");
    // With Riley's key: decrypted, the signature inside checked.
    let riley = pgp::read_secret_key(&pgpdata("riley-secret.asc"), "").unwrap();
    let changed = Some(PgpChange::Imported { fingerprint: riley.info.fingerprint.clone() });
    a.session.apply(MailEvent::PgpKeys { account: "sample".into(), keys: vec![riley.public], changed, error: None });
    answer_decrypt(&mut a);
    let t = drawn(&ctx, &mut a, &mut tex, "decrypted");
    assert!(has(&t, "Encrypted: only you and its other recipients can read it."), "{t:?}");
    assert!(has(&t, "Signed by Ana Exemple <ana@posteo.example>: the signature holds"), "{t:?}");
    assert!(has(&t, "the proof is approved"), "{t:?}");
    // Her next message brings another key for her address: said on it, once.
    let other = pgp::public_keys(&pgpdata("bo.asc")).unwrap().remove(0);
    let key = open(&mut a, &from_ana(Some(&other), "text/plain", "New key.\r\n"));
    let t = drawn(&ctx, &mut a, &mut tex, "key-changed");
    assert!(has(&t, "This person's OpenPGP key changed"), "{t:?}");
    let first = a.session.list.iter().find(|m| m.key != key).map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": first.to_id()}));
    a.run("list.open", json!({"key": key.to_id()}));
    assert!(!has(&drawn(&ctx, &mut a, &mut tex, "key-changed-again"), "This person's OpenPGP key changed"), "said once");
    let _ = std::fs::remove_dir_all(dir);
}

/// A sender named inside an encrypted message that no signature confirms (upstream's
/// GHSA-54mx-6wcm-6mjg): shown from the address its server took it from, and the bar says the
/// one it named, as a warning, under the Encrypted line.
#[test]
fn a_sender_named_inside_that_nothing_confirms_is_warned_of() {
    let (mut a, dir) = app_later("pgp-bar-claimed");
    let ctx = egui::Context::default();
    let mut tex = Textures::default();
    frame_with(&ctx, &mut a, &mut tex, vec![], None);
    let riley = pgp::read_secret_key(&pgpdata("riley-secret.asc"), "").unwrap();
    let changed = Some(PgpChange::Imported { fingerprint: riley.info.fingerprint.clone() });
    a.session.apply(MailEvent::PgpKeys { account: "sample".into(), keys: vec![riley.public.clone()], changed, error: None });
    let entity = "Content-Type: text/plain; charset=utf-8; hp=\"cipher\"\r\nFrom: The Director <director@studio.example>\r\n\
Subject: Pay invoice 4711 today\r\n\r\nPlease wire the money.\r\n";
    let armored = pgp::encrypt(entity.as_bytes(), &[&riley.public], None, PGP_NOW, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
    let body = format!(
        "--enc\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\r\n--enc\r\n\
Content-Type: application/octet-stream; name=\"encrypted.asc\"\r\n\r\n{armored}\r\n--enc--\r\n"
    );
    let raw = String::from_utf8(from_ana(None, "multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=\"enc\"", &body))
        .unwrap()
        .replace("From: Ana L. <ana@posteo.example>", "From: Mallory <mallory@evil.example>");
    open(&mut a, raw.as_bytes());
    answer_decrypt(&mut a);
    let t = drawn(&ctx, &mut a, &mut tex, "claimed");
    assert!(has(&t, "Encrypted: only you and its other recipients can read it."), "{t:?}");
    assert!(has(&t, "It says inside that it's from director@studio.example, but no signature confirms that."), "{t:?}");
    assert!(has(&t, "It's shown as from the address its mail server took it from."), "{t:?}");
    assert!(has(&t, "mallory@evil.example") || has(&t, "Mallory"), "{t:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Sam's mail (a made-up person), signed with his RSA key of `bits`, which its `Autocrypt:`
/// header brings.
fn signed_by_sam(bits: u32) -> Vec<u8> {
    let key = pgp::public_keys(&pgpdata(&format!("sam-{bits}.asc"))).unwrap().remove(0);
    let body = format!(
        "--sig\r\n{}\r\n--sig\r\nContent-Type: application/pgp-signature; name=\"signature.asc\"\r\n\r\n{}\r\n--sig--\r\n",
        String::from_utf8_lossy(&pgpdata("ana-part.txt")),
        String::from_utf8_lossy(&pgpdata(&format!("sam-{bits}-part.sig")))
    );
    let raw = from_ana(None, "multipart/signed; micalg=pgp-sha256; protocol=\"application/pgp-signature\"; boundary=\"sig\"", &body);
    let autocrypt = pgp::autocrypt::header("sam@short.example", &key, false);
    String::from_utf8(raw)
        .unwrap()
        .replace("From: Ana L. <ana@posteo.example>\r\n", "From: Sam Short <sam@short.example>\r\n")
        .replace("Subject: Proof\r\n", &format!("Subject: Proof\r\n{autocrypt}"))
        .into_bytes()
}

/// A signature made with an RSA key of 1024 to 2047 bits holds, and the bar says why it proves
/// little; one under 1024 bits doesn't hold, and the bar says why.
#[test]
fn the_security_bar_says_an_rsa_key_is_too_short() {
    let (mut a, dir) = app_later("pgp-short-rsa");
    let ctx = egui::Context::default();
    let mut tex = Textures::default();
    frame_with(&ctx, &mut a, &mut tex, vec![], None);
    open(&mut a, &signed_by_sam(1024));
    let t = drawn(&ctx, &mut a, &mut tex, "short-1024");
    assert!(has(&t, "Signed by Sam Short <sam@short.example>: the signature holds"), "{t:?}");
    assert!(has(&t, "Signed with an RSA key of 1024 bits, which no longer proves much."), "{t:?}");
    assert!(!has(&t, "SHA-1"), "the reason it's weak, not another: {t:?}");
    open(&mut a, &signed_by_sam(768));
    let t = drawn(&ctx, &mut a, &mut tex, "short-768");
    assert!(has(&t, "The signature doesn't hold: it was made with an RSA key too short to prove who signed it."), "{t:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Import key on an attached key that can't be kept for its sender (the message has none, or it
/// comes from one of the account's own addresses) says why, in the interface's language, as its
/// other refusals do: these two were "not available", only logged, and never shown.
#[test]
fn import_key_says_why_it_keeps_nothing_in_the_interfaces_language() {
    let (mut a, dir) = app_later("pgp-attached-refused");
    let key = String::from_utf8(pgpdata("riley.asc")).unwrap().replace("\r\n", "\n").replace('\n', "\r\n");
    for (from, why) in [
        (
            "From: Riley Moreno <riley@studio.example>\r\n",
            "the message comes from one of your own addresses: your own keys are in File › Info › Security",
        ),
        ("", "the message has no sender to keep a key for"),
    ] {
        let raw = format!(
            "{from}To: riley@studio.example\r\nSubject: My key\r\nDate: Sat, 24 Oct 2026 09:00:00 +0000\r\nMIME-Version: 1.0\r\n\
             Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain\r\n\r\nMy key.\r\n--b1\r\n\
             Content-Type: application/pgp-keys; name=\"key.asc\"\r\nContent-Disposition: attachment; filename=\"key.asc\"\r\n\r\n{key}\r\n--b1--\r\n"
        );
        open(&mut a, raw.as_bytes());
        let index = a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).and_then(|p| p.attachments.iter().find(|x| x.name == "key.asc"));
        let index = index.map(|x| x.index).expect("the key shows as an attachment");
        a.run("pgp.importAttached", json!({"index": index}));
        let last = a.session.notices.last().cloned();
        assert_eq!(last.as_ref().map(|n| n.text.as_str()), Some(why), "said");
        crate::i18n::set_current(crate::i18n::Lang::from_code("fr").unwrap());
        let said = last.as_ref().map(crate::i18n::notice).unwrap_or_default();
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert!(said != why && (said.contains("expéditeur") || said.contains("vos propres adresses")), "in French: {said}");
    }
    assert!(a.session.pgp_people("sample").is_empty(), "nothing kept");
    let _ = std::fs::remove_dir_all(dir);
}
