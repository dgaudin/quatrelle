// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use blake2::{Blake2b512, Digest};
use quatrelle_model::job::Release;
use quatrelle_model::vcard::base64_encode;
use ring::signature::{Ed25519KeyPair, KeyPair};

use super::*;
use crate::updates::expected_sum_with;

const TAG: &str = "v1.10.0";
const MSI: &str = "quatrelle-1.10.0-windows-x64.msi";
const MSI_SUM: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
const SUMS: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08  quatrelle-1.10.0-windows-x64.msi\n\
                    e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  quatrelle-1.10.0-windows-x64-portable.zip\n";

/// A throwaway key made in the test: its minisign public key text and the pair that signs.
fn key(seed: u8) -> (String, Ed25519KeyPair) {
    let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
    let mut raw = b"Ed".to_vec();
    raw.extend_from_slice(&[seed; 8]);
    raw.extend_from_slice(pair.public_key().as_ref());
    (base64_encode(&raw), pair)
}

/// A `.minisig` file as minisign writes it, with `kind` (`ED` prehashed, `Ed` legacy).
fn sign_as(seed: u8, kind: &[u8; 2], comment: &str, data: &[u8]) -> String {
    let (_, pair) = key(seed);
    let message = if kind == b"ED" { Blake2b512::digest(data).to_vec() } else { data.to_vec() };
    let signature = pair.sign(&message);
    let mut raw = kind.to_vec();
    raw.extend_from_slice(&[seed; 8]);
    raw.extend_from_slice(signature.as_ref());
    let mut global = signature.as_ref().to_vec();
    global.extend_from_slice(comment.as_bytes());
    format!(
        "untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {comment}\n{}\n",
        base64_encode(&raw),
        base64_encode(pair.sign(&global).as_ref())
    )
}

fn sign(seed: u8, tag: &str, data: &str) -> String {
    sign_as(seed, b"ED", &format!("Quatrelle {tag}"), data.as_bytes())
}

fn refused(keys: &[&str], tag: &str, sums: &str, sig: &str) -> String {
    verify_sums(keys, tag, sums.as_bytes(), sig).unwrap_err().to_string()
}

#[test]
fn signed_sums_pass() {
    let (a, _) = key(1);
    let (b, _) = key(2);
    let sig = sign(1, TAG, SUMS);
    verify_sums(&[&a], TAG, SUMS.as_bytes(), &sig).unwrap();
    // A second key (during a rotation) and a key that is not one are passed over.
    verify_sums(&[&b, &a], TAG, SUMS.as_bytes(), &sig).unwrap();
    verify_sums(&["not a key", &a], TAG, SUMS.as_bytes(), &sig).unwrap();
    // Windows line ends.
    verify_sums(&[&a], TAG, SUMS.as_bytes(), &sig.replace('\n', "\r\n")).unwrap();
}

#[test]
fn another_key_is_refused() {
    let (b, _) = key(2);
    assert!(refused(&[&b], TAG, SUMS, &sign(1, TAG, SUMS)).contains("aren't signed with Quatrelle's key"));
    assert!(refused(&[], TAG, SUMS, &sign(1, TAG, SUMS)).contains("aren't signed with Quatrelle's key"));
}

#[test]
fn another_tag_is_refused() {
    let (a, _) = key(1);
    // An older release's signed sums offered as a newer one's.
    assert!(refused(&[&a], "v1.11.0", SUMS, &sign(1, TAG, SUMS)).contains("another release"));
    // The wrong project name in the comment.
    let sig = sign_as(1, b"ED", &format!("MailCraft {TAG}"), SUMS.as_bytes());
    assert!(refused(&[&a], TAG, SUMS, &sig).contains("another release"));
    // The comment can't be swapped: it is signed with the rest.
    let swapped = sign(1, TAG, SUMS).replace(&format!("Quatrelle {TAG}"), "Quatrelle v1.11.0");
    assert!(refused(&[&a], "v1.11.0", SUMS, &swapped).contains("doesn't match"));
}

#[test]
fn sums_changed_after_signing_are_refused() {
    let (a, _) = key(1);
    let sig = sign(1, TAG, SUMS);
    let changed = SUMS.replacen("9f86", "9f87", 1);
    assert!(refused(&[&a], TAG, &changed, &sig).contains("signature doesn't match its checksums"));
    assert!(refused(&[&a], TAG, &format!("{SUMS}\n"), &sig).contains("doesn't match"));
}

#[test]
fn the_legacy_ed_kind_is_refused() {
    let (a, _) = key(1);
    let legacy = sign_as(1, b"Ed", &format!("Quatrelle {TAG}"), SUMS.as_bytes());
    assert!(refused(&[&a], TAG, SUMS, &legacy).contains("aren't signed with Quatrelle's key"));
}

#[test]
fn an_oversized_or_broken_signature_is_refused() {
    let (a, _) = key(1);
    let good = sign(1, TAG, SUMS);
    let lines: Vec<&str> = good.lines().collect();
    let big = format!("{}{}", good, "x".repeat(5 << 10));
    assert!(big.len() > MAX_SIG);
    let cases = [
        big,
        String::new(),
        "\n\n\n\n".into(),
        "untrusted comment: x\n".into(),
        format!("{}\n{}\n", lines[0], lines[1]),
        format!("{}\n{}\n{}\n", lines[0], lines[1], lines[2]),
        format!("{}\n{}!\n{}\n{}\n", lines[0], lines[1], lines[2], lines[3]),
        format!("{}\n{}\n{}\n{}!\n", lines[0], lines[1], lines[2], lines[3]),
        // Standard base64 with its padding cut, and the URL-safe alphabet: not taken.
        format!("{}\n{}\n{}\n{}\n", lines[0], lines[1].trim_end_matches('='), lines[2], lines[3]),
        format!("{}\n{}\n{}\n{}\n", lines[0], lines[1].replace('+', "-"), lines[2], lines[3]),
        format!("{good}extra line\n"),
        "RWQ\nRWQ\nRWQ\nRWQ".into(),
        "é".repeat(100),
    ];
    for sig in &cases {
        assert!(verify_sums(&[&a], TAG, SUMS.as_bytes(), sig).is_err(), "{sig:.60}");
    }
    // An odd key is not a panic either.
    for odd in ["", "R", "RW==", &"A".repeat(10_000), "é"] {
        assert!(verify_sums(&[odd], TAG, SUMS.as_bytes(), &good).is_err());
    }
}

/// A real signature by the minisign program (0.12), made for these tests from a throwaway key
/// with `trusted comment: MailCraft v0.43.0-test.5` (taken from the upstream project's tests; no
/// minisign was at hand to sign one with Quatrelle's comment). It checks out when the comment
/// asked for is that one; its legacy kind (`-l`) with the same key does not.
#[test]
fn the_minisign_programs_signatures_are_read() {
    const KEY_C: &str = "RWR9AA6l0wsvIX/2JGXGUxP+1skFenLKXfiPR5nCn/DlP4XQSC5SyqZ2";
    const SUMS_C: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08  mailcraft-0.43.0-windows-x64.msi\n\
                          e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  mailcraft-0.43.0-windows-x64-portable.zip\n";
    const BY_MINISIGN: &str = "untrusted comment: signature from minisign secret key\n\
                               RUR9AA6l0wsvIakTlaCuOsUZoY4gxvm3qrP9RfUKTgBeN00UBezyUQf2KwZUNYwDzPguFafA698Jrxc3G6RcIszZJ2OFAeZ8AA0=\n\
                               trusted comment: MailCraft v0.43.0-test.5\n\
                               Gd3u0OrEZyTTR8aONTGHTFpczGPPxoDyLkyuL5eAVyDu1Am/SEyDebt3z3/rFtg3HFjJPvUWbfTYCCh5VrXTBg==\n";
    const LEGACY: &str = "untrusted comment: signature from minisign secret key\n\
                          RWR9AA6l0wsvISUa/HGCi2xltvlSIWigougALWNq1/e0P7fygWjTXIG+FgrteI/T34iGjmPg0ACrgXe0DZ+AtUlCN+6Vc981pQI=\n\
                          trusted comment: MailCraft v0.43.0-test.5\n\
                          zyy+AiJzrQ+0elVw0fzCPw9/MNCldBQlH1g1a5noJcPMOcvJbL4MT81+FHajhq6p7q8MgUnPFaPijLeJzLbxDA==\n";
    verify_with_comment(&[KEY_C], "v0.43.0-test.5", "MailCraft v0.43.0-test.5", SUMS_C.as_bytes(), BY_MINISIGN).unwrap();
    // Under Quatrelle's own rule the comment names another project: refused.
    assert!(refused(&[KEY_C], "v0.43.0-test.5", SUMS_C, BY_MINISIGN).contains("another release"));
    let legacy = verify_with_comment(&[KEY_C], "v0.43.0-test.5", "MailCraft v0.43.0-test.5", SUMS_C.as_bytes(), LEGACY).unwrap_err().to_string();
    assert!(legacy.contains("aren't signed"), "{legacy}");
}

/// A real signature by the minisign program (0.12) with Quatrelle's own trusted comment, as
/// `packaging/sign-sums.sh` makes it (`minisign -S -t "Quatrelle v1.10.0"`), from a throwaway key
/// deleted once it had signed: it checks out for v1.10.0, and for no other release or contents.
#[test]
fn a_signature_made_as_the_release_makes_it_checks_out() {
    const KEY_Q: &str = "RWRF8mIHAlEcXT/PWh6rOt4KYSjfiJilS98umhaKkFYZJL4/Zw6OwU3s";
    const SUMS_Q: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08  quatrelle-1.10.0-windows-x64.msi\n\
                          e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  quatrelle-1.10.0-windows-x64-portable.zip\n";
    const BY_MINISIGN: &str = "untrusted comment: signature from minisign secret key\n\
                               RURF8mIHAlEcXTQX1v70mhPgM96CLhFJI4XYpodLlZPgapRGw/LY6nHTZUyxBD8lJAhUhkHSXmSCRCWSVfemFq+14dPyntvZ7g0=\n\
                               trusted comment: Quatrelle v1.10.0\n\
                               CQdSQp/zPo21kSewXLnDFLIjOj3hZFN53zyqent3WX/qswdo39HLb7izfLDCKNso3A7h9HC/HReC7ex43YchAA==\n";
    verify_sums(&[KEY_Q], "v1.10.0", SUMS_Q.as_bytes(), BY_MINISIGN).unwrap();
    assert!(refused(&[KEY_Q], "v1.10.1", SUMS_Q, BY_MINISIGN).contains("another release"));
    let changed = SUMS_Q.replacen("9f86", "9f87", 1);
    assert!(verify_sums(&[KEY_Q], "v1.10.0", changed.as_bytes(), BY_MINISIGN).is_err());
    // The project's own key didn't sign it.
    assert!(refused(KEYS, "v1.10.0", SUMS_Q, BY_MINISIGN).contains("aren't signed"));
}

#[test]
fn the_trusted_comment_names_the_release() {
    assert_eq!(trusted_comment(TAG), "Quatrelle v1.10.0");
}

#[test]
fn every_key_built_in_is_one() {
    for key in KEYS {
        assert!(read_key(key).is_some(), "{key:?} isn't a minisign public key (the `RW…` line of its .pub file)");
    }
}

// --- expected_sum_with, against a release served on this computer ---

fn ok(body: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
}

fn release(base: &str, sha256: &str) -> Release {
    Release {
        tag: TAG.into(),
        download: format!("{base}/download/{TAG}/{MSI}"),
        sha256: sha256.into(),
        sums: format!("{base}/download/{TAG}/SHA256SUMS.txt"),
        sums_sig: format!("{base}/download/{TAG}/SHA256SUMS.txt.minisig"),
        ..Default::default()
    }
}

#[test]
fn signed_releases_give_their_signed_line() {
    let (a, _) = key(1);
    // The same as GitHub's record, or with none.
    for digest in [MSI_SUM, ""] {
        let (base, seen) = crate::http::tests::serve(vec![ok(SUMS), ok(&sign(1, TAG, SUMS))]);
        assert_eq!(expected_sum_with(&[&a], &release(&base, digest)).unwrap(), MSI_SUM);
        let seen = seen.join().unwrap();
        assert!(seen[0].starts_with("GET /download/v1.10.0/SHA256SUMS.txt ") && seen[1].contains("SHA256SUMS.txt.minisig"), "{seen:?}");
    }
}

#[test]
fn a_github_digest_that_disagrees_is_refused() {
    let (a, _) = key(1);
    let (base, _) = crate::http::tests::serve(vec![ok(SUMS), ok(&sign(1, TAG, SUMS))]);
    let other = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let e = expected_sum_with(&[&a], &release(&base, other)).unwrap_err().to_string();
    assert!(e.contains("isn't the one"), "{e}");
}

#[test]
fn a_release_refused_by_the_network_path() {
    let (a, _) = key(1);
    // Another key, other sums after signing, another tag's signature.
    let (b, _) = key(2);
    let (base, _) = crate::http::tests::serve(vec![ok(SUMS), ok(&sign(1, TAG, SUMS))]);
    assert!(expected_sum_with(&[&b], &release(&base, "")).unwrap_err().to_string().contains("aren't signed"));
    // A draft redone after signing: its sums changed, the signature kept.
    let (base, _) = crate::http::tests::serve(vec![ok(&SUMS.replacen("9f86", "0f86", 1)), ok(&sign(1, TAG, SUMS))]);
    let e = expected_sum_with(&[&a], &release(&base, "")).unwrap_err().to_string();
    assert!(e.contains("doesn't match"), "{e}");
    let (base, _) = crate::http::tests::serve(vec![ok(SUMS), ok(&sign(1, "v1.9.0", SUMS))]);
    assert!(expected_sum_with(&[&a], &release(&base, "")).unwrap_err().to_string().contains("another release"));
}

#[test]
fn an_unsigned_release_is_refused_once_there_are_keys() {
    let (a, _) = key(1);
    // Nothing is fetched (no server): GitHub's record alone doesn't do once there is a key.
    let unsigned = Release { sums_sig: String::new(), ..release("http://127.0.0.1:9", MSI_SUM) };
    assert!(expected_sum_with(&[&a], &unsigned).unwrap_err().to_string().contains("isn't signed"));
    let bare = Release { sums: String::new(), ..release("http://127.0.0.1:9", MSI_SUM) };
    assert!(expected_sum_with(&[&a], &bare).is_err());
}

#[test]
fn without_keys_the_sums_are_used_as_before() {
    let unsigned = Release { sums_sig: String::new(), ..release("http://127.0.0.1:9", MSI_SUM) };
    assert_eq!(expected_sum_with(&[], &unsigned).unwrap(), MSI_SUM);
    // No digest: the line of the unsigned sums.
    let (base, _) = crate::http::tests::serve(vec![ok(SUMS)]);
    assert_eq!(expected_sum_with(&[], &release(&base, "")).unwrap(), MSI_SUM);
}

/// The signature is found beside the checksums, and an installer named with a `+` and a tag
/// longer than the 64 characters `Release::tag` keeps are read as the release names them.
#[test]
fn long_tags_and_plus_signs_are_named_as_the_release_names_them() {
    let (a, _) = key(1);
    let tag = "v1.10.0-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa+build.7";
    let sums = format!("{MSI_SUM}  quatrelle-1.10.0+build.7-windows-x64.msi\n");
    let (base, _) = crate::http::tests::serve(vec![ok(&sums), ok(&sign(1, tag, &sums))]);
    let dir = format!("{base}/download/{}", tag.replace('+', "%2B"));
    let release = Release {
        tag: tag.chars().take(64).collect(),
        download: format!("{dir}/quatrelle-1.10.0%2Bbuild.7-windows-x64.msi"),
        sums: format!("{dir}/SHA256SUMS.txt"),
        sums_sig: format!("{dir}/SHA256SUMS.txt.minisig"),
        ..Default::default()
    };
    assert!(release.download.contains("%2B") && release.tag.len() < tag.len());
    assert_eq!(expected_sum_with(&[&a], &release).unwrap(), MSI_SUM);
}
