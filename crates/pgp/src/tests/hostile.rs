// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Trying to break it: what decompresses to too much, packets nested without end, a user ID
//! someone else certified, a key's own certification passed off as a signature on mail, and keys
//! by the hundred.

use pgp::types::{CompressionAlgorithm, KeyDetails as _};

use super::*;

/// A new-format packet: `tag`, a length, the body.
fn packet(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0xC0 | tag, 0xFF];
    out.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// A literal data packet holding `data`.
fn literal(data: &[u8]) -> Vec<u8> {
    let mut body = vec![b'b', 0, 0, 0, 0, 0];
    body.extend_from_slice(data);
    packet(11, &body)
}

#[test]
fn what_decompresses_to_too_much_is_refused() {
    let ana = unlocked("Ana <ana@posteo.example>");
    let big = vec![0u8; MAX + 1024];
    let mut b = pgp::composed::MessageBuilder::from_bytes("", big).seipd_v1(&mut rng(), pgp::crypto::sym::SymmetricKeyAlgorithm::AES256);
    let key: pgp::composed::SignedPublicKey = pgp::composed::Deserializable::from_bytes(&ana.public[..]).unwrap();
    b.encrypt_to_key(&mut rng(), &key.public_subkeys[0]).unwrap();
    b.compression(CompressionAlgorithm::ZLIB);
    let sealed = b.to_vec(&mut rng()).unwrap();
    assert!(sealed.len() < 1 << 20, "a small message: {}", sealed.len());
    assert_eq!(decrypt(&sealed, &[&ana.secret], &[]).unwrap_err(), Error::TooBig);
}

/// A compression bomb to a key GnuPG made: 70 MiB of zeros, compressed (ZLIB) to a few hundred
/// kilobytes and encrypted to Riley. Reading stops at [`MAX`]: never the 70 MiB. And a part of
/// 70 MiB said to be encrypted isn't read at all.
#[test]
fn a_message_that_decompresses_past_max_is_refused() {
    let riley = read_secret_key(&gnupg::testdata("riley-secret.asc"), "").unwrap();
    let public = public_keys(&gnupg::testdata("riley.asc")).unwrap().remove(0);
    assert!(same_key(&riley.public, &public));
    let key: pgp::composed::SignedPublicKey = pgp::composed::Deserializable::from_bytes(&public[..]).unwrap();
    let mut b =
        pgp::composed::MessageBuilder::from_bytes("", vec![0u8; 70 << 20]).seipd_v1(&mut rng(), pgp::crypto::sym::SymmetricKeyAlgorithm::AES256);
    b.encrypt_to_key(&mut rng(), &key.public_subkeys[0]).unwrap();
    b.compression(CompressionAlgorithm::ZLIB);
    let sealed = b.to_vec(&mut rng()).unwrap();
    assert!(sealed.len() < 1 << 20, "a small message: {}", sealed.len());
    assert_eq!(decrypt(&sealed, &[&riley.secret], &[&public]).unwrap_err(), Error::TooBig);
    // Seventy mebibytes said to be an encrypted message: refused before rPGP sees it.
    let mut part = b"-----BEGIN PGP MESSAGE-----\n\n".to_vec();
    part.resize(70 << 20, b'A');
    assert_eq!(decrypt(&part, &[&riley.secret], &[]).unwrap_err(), Error::TooBig);
    assert!(!is_encrypted(&part));
    assert!(recipients(&part).is_empty());
}

/// What decompresses to too much is found before the buffer holding it grows past [`MAX`]:
/// `read_to_end` on a reader cut at `MAX + 1` doubled it to twice `MAX` first.
#[test]
fn reading_stops_at_max_without_growing_past_it() {
    /// A reader that hands out a thousand bytes at a time, as a decompressor may.
    struct Dribble<R>(R);
    impl<R: std::io::Read> std::io::Read for Dribble<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(1000);
            self.0.read(&mut buf[..n])
        }
    }
    let fail = Error::Decrypt;
    assert_eq!(crate::message::read_capped(&mut std::io::repeat(0), MAX, &fail).unwrap_err(), Error::TooBig);
    let all = crate::message::read_capped(&mut Dribble(std::io::Read::take(std::io::repeat(7), MAX as u64)), MAX, &fail).unwrap();
    assert_eq!(all.len(), MAX);
    assert!(all.capacity() <= MAX, "{}", all.capacity());
    assert_eq!(crate::message::read_capped(&mut Dribble(&b"short"[..]), MAX, &fail).unwrap(), b"short");
}

#[test]
fn packets_nested_without_end_dont_overflow() {
    // Thousands of compressed packets ("uncompressed" algorithm) around a literal one.
    let mut m = literal(b"deep");
    for _ in 0..5000 {
        let mut body = vec![0u8];
        body.extend_from_slice(&m);
        m = packet(8, &body);
    }
    assert!(open(&m, &[]).is_err());
    let _ = is_encrypted(&m);
    let _ = recipients(&m);
    // A few levels read.
    let mut m = literal(b"shallow");
    for _ in 0..2 {
        let mut body = vec![0u8];
        body.extend_from_slice(&m);
        m = packet(8, &body);
    }
    assert_eq!(open(&m, &[]).unwrap().data, b"shallow");
    // Thousands of one-pass signature packets, none ended.
    let ops = packet(4, &[3, 0, 8, 22, 1, 2, 3, 4, 5, 6, 7, 8, 0]);
    let many: Vec<u8> = std::iter::repeat_n(ops, 5000).flatten().chain(literal(b"x")).collect();
    assert!(open(&many, &[]).is_err() || open(&many, &[]).is_ok_and(|d| d.check.is_some()));
}

/// Eve's user ID, with her own signature, put on Ana's key: not Ana's, so mail to Eve's
/// address isn't encrypted to Ana's key, nor Ana's signatures taken as Eve's.
#[test]
fn a_user_id_someone_else_certified_doesnt_count() {
    let (ana, eve) = (unlocked("Ana <ana@posteo.example>"), unlocked("Eve <eve@posteo.example>"));
    let mut a: pgp::composed::SignedPublicKey = pgp::composed::Deserializable::from_bytes(&ana.public[..]).unwrap();
    let e: pgp::composed::SignedPublicKey = pgp::composed::Deserializable::from_bytes(&eve.public[..]).unwrap();
    a.details.users.extend(e.details.users.clone());
    let forged = pgp::ser::Serialize::to_bytes(&a).unwrap();
    let i = info(&forged).unwrap();
    assert_eq!(i.emails, ["ana@posteo.example"]);
    assert!(!i.is_for("eve@posteo.example"));
}

/// Every copy of Ana's public key carries her signature on her user ID. Lifted from it, with
/// what it signed (her key and user ID, RFC 9580 §5.2.4) as the "message", it's never Ana's
/// signature on mail: only a signature over a document (binary or text) is one
/// (GHSA-h834-358q-rx97, fixed in rPGP 0.21.1).
#[test]
fn a_key_s_own_certification_isn_t_a_signature_on_mail() {
    let ana = unlocked("Ana <ana@posteo.example>");
    let key: pgp::composed::SignedPublicKey = pgp::composed::Deserializable::from_bytes(&ana.public[..]).unwrap();
    let user = &key.details.users[0];
    let cert = &user.signatures[0];
    assert_eq!(cert.typ(), Some(pgp::packet::SignatureType::CertPositive));
    let (body, uid) = (key.primary_key.to_bytes().unwrap(), user.id.to_bytes().unwrap());
    let mut signed = vec![0x99];
    signed.extend_from_slice(&u16::try_from(body.len()).unwrap().to_be_bytes());
    signed.extend_from_slice(&body);
    signed.push(0xB4);
    signed.extend_from_slice(&u32::try_from(uid.len()).unwrap().to_be_bytes());
    signed.extend_from_slice(&uid);
    let sig = packet(2, &cert.to_bytes().unwrap());

    // As a detached signature (PGP/MIME's multipart/signed) over that "message".
    assert_eq!(verify(&signed, &sig, &[&ana.public]).unwrap(), Check::Bad);
    // As a signed message: the signature, then the "message" as its literal data.
    let mut message = sig.clone();
    message.extend_from_slice(&literal(&signed));
    let opened = open(&message, &[&ana.public]).unwrap();
    assert_eq!((opened.data, opened.check), (signed, Some(Check::Bad)));
}

#[test]
fn a_file_of_many_keys_is_read_so_far() {
    let ana = unlocked("Ana <ana@posteo.example>");
    let many: Vec<u8> = std::iter::repeat_n(ana.public.clone(), KEYS_MAX * 3).flatten().collect();
    assert_eq!(public_keys(&many).unwrap().len(), KEYS_MAX);
    // Armor with mixed line ends and trailing spaces around it still reads.
    let p: pgp::composed::SignedPublicKey = pgp::composed::Deserializable::from_bytes(&ana.public[..]).unwrap();
    let armored = p.to_armored_string(Default::default()).unwrap().replace('\n', "\r\n");
    assert_eq!(public_keys(format!("  \r\n{armored}   \n").as_bytes()).unwrap().len(), 1);
}

/// A standalone or timestamp signature covers one byte of what it's checked over: the sender's
/// own, lifted from elsewhere, would hold over any text that starts alike. Only signatures over a
/// message (binary or text) count.
#[test]
fn only_signatures_over_a_message_count() {
    use pgp::packet::{SignatureConfig, SignatureType, Subpacket, SubpacketData};
    use pgp::types::SigningKey as _;
    let ana = unlocked("Ana <ana@posteo.example>");
    let key = crate::message::secret(&ana.secret).unwrap();
    for typ in [SignatureType::Standalone, SignatureType::Timestamp] {
        let mut config = SignatureConfig::from_key(&mut rng(), &key.primary_key, typ).unwrap();
        config.hashed_subpackets = vec![
            Subpacket::regular(SubpacketData::IssuerFingerprint(key.primary_key.fingerprint())).unwrap(),
            Subpacket::regular(SubpacketData::SignatureCreationTime(crate::stamp(NOW))).unwrap(),
        ];
        // rPGP makes none itself: hashed and signed by hand, over the one byte such a signature covers.
        let mut hasher = config.hash_alg.new_hasher().unwrap();
        hasher.update(b"C");
        let len = config.hash_signature_data(&mut hasher).unwrap();
        hasher.update(&config.trailer(len).unwrap());
        let hash = hasher.finalize();
        let bytes = key.primary_key.sign(&pgp::types::Password::empty(), config.hash_alg, &hash).unwrap();
        let made = pgp::packet::Signature::from_config(config, [hash[0], hash[1]], bytes).unwrap();
        let signature = pgp::composed::DetachedSignature::new(made).to_armored_bytes(Default::default()).unwrap();
        let said = verify(b"Content-Type: text/plain\r\n\r\nPay Eve.\r\n", &signature, &[&ana.public]).unwrap();
        assert_eq!(said, Check::Bad, "{typ:?}");
    }
}

/// A block in a text is opened within a few megabytes: GnuPG's, eight kilobytes that hold six
/// megabytes, is refused before it's all decompressed, and read where there's room.
#[test]
fn a_block_is_opened_within_what_its_reader_takes() {
    let block = gnupg::testdata("compressed-inline.asc");
    assert!(block.len() < 16 << 10);
    assert_eq!(open_within(&block, &[], 4 << 20).unwrap_err(), Error::TooBig);
    assert_eq!(open(&block, &[]).unwrap().data.len(), 6 << 20);
}

/// An MPI: its length in bits, then its bytes, none leading with zero.
fn mpi(n: u128) -> Vec<u8> {
    let bytes = n.to_be_bytes();
    let from = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len());
    let mut out = u16::try_from(128 - n.leading_zeros()).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(&bytes[from..]);
    out
}

/// An RSA secret key (version 4, not locked) whose two primes are the same one: the rsa crate
/// takes it (p·q is n, d·e is 1 modulo p − 1), and p has no inverse modulo itself, which rPGP
/// before 0.22 panicked on as it read the key. What a keychain's entry could hold, or a key file
/// someone imports.
fn one_prime_twice() -> Vec<u8> {
    // The largest prime under 2³², and the usual exponent (not a factor of p − 1).
    let (p, e) = (4_294_967_291_i128, 65_537_i128);
    // d: e's inverse modulo p − 1.
    let (mut r, mut r1, mut t, mut t1) = (p - 1, e, 0_i128, 1_i128);
    while r1 != 0 {
        let q = r / r1;
        (r, r1) = (r1, r - q * r1);
        (t, t1) = (t1, t - q * t1);
    }
    assert_eq!(r, 1);
    let d = t.rem_euclid(p - 1);
    let n = |v: i128| mpi(u128::try_from(v).unwrap());
    let mut body = vec![4];
    body.extend_from_slice(&u32::try_from(NOW).unwrap().to_be_bytes());
    body.push(1);
    body.extend(n(p * p));
    body.extend(n(e));
    // Not locked: d, p, q (p again), u, then a checksum.
    body.push(0);
    for v in [d, p, p, 1] {
        body.extend(n(v));
    }
    body.extend_from_slice(&[0, 0]);
    packet(5, &body)
}

/// A secret key that made rPGP panic as it was read ([`one_prime_twice`]): signing, encrypting,
/// extending or backing up with it is an error, never a panic. A panic inside rPGP is
/// [`a_panic_inside_rpgp_is_an_error`]'s.
#[test]
fn a_secret_key_whose_primes_are_the_same_is_an_error() {
    let hostile = one_prime_twice();
    let kept = Unlocked { secret: hostile.clone(), public: Vec::new(), info: KeyInfo::default() };
    let bo = unlocked("Bo <bo@example.org>");
    assert!(sign(b"text", &hostile, NOW, &mut rng()).is_err());
    assert!(encrypt(b"text", &[&bo.public], Some(&hostile), NOW, &mut rng()).is_err());
    assert!(extend(&kept, NOW, &mut rng()).is_err());
    assert!(backup(&kept, "pass phrase", &mut rng()).is_err());
    assert!(read_secret_key(&hostile, "").is_err());
}

/// A generator that can't give numbers panics, as Quatrelle's (`UnwrapErr` over the system's)
/// does when the system's fails.
struct NoNumbers;

impl rand_core::TryRng for NoNumbers {
    type Error = std::convert::Infallible;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        panic!("no random numbers")
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        panic!("no random numbers")
    }
    fn try_fill_bytes(&mut self, _: &mut [u8]) -> Result<(), Self::Error> {
        panic!("no random numbers")
    }
}

impl rand_core::TryCryptoRng for NoNumbers {}

/// rPGP panicking inside, whatever the cause (here the generator it's handed): an error.
#[test]
fn a_panic_inside_rpgp_is_an_error() {
    let bo = unlocked("Bo <bo@example.org>");
    assert!(encrypt(b"text", &[&bo.public], None, NOW, &mut NoNumbers).is_err());
    assert!(generate("Bo", "bo@example.org", NOW, &mut NoNumbers).is_err());
    assert!(backup(&bo, "pass phrase", &mut NoNumbers).is_err());
}

/// How long `f` takes, looked at from another thread: more than `secs` fails at once, so a read
/// that would take minutes doesn't hold the tests.
fn within(secs: u64, what: &str, f: impl FnOnce() + Send + 'static) {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        f();
        let _ = done.send(());
    });
    assert!(wait.recv_timeout(std::time::Duration::from_secs(secs)).is_ok(), "{what}: more than {secs} s");
}

/// A signed text of many short lines is read in a time that grows with its size, not with its
/// square: rPGP before 0.22 went back over all the text before each line to find its signature.
#[test]
fn a_signed_text_of_many_lines_is_read_in_no_time() {
    let text = format!(
        "-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\n{}-----BEGIN PGP SIGNATURE-----\n\niQ==\n-----END PGP SIGNATURE-----\n",
        "a\n".repeat(1 << 20)
    );
    within(20, "a signed text of 2 MiB", move || assert!(verify_cleartext(text.as_bytes(), &[]).is_err()));
}

/// The same for the lines at the head of an armored block, and for what's after its end.
#[test]
fn an_armored_block_of_many_header_lines_is_read_in_no_time() {
    let head = format!("-----BEGIN PGP MESSAGE-----\n{}\niQ==\n-----END PGP MESSAGE-----\n", "Comment: x\n".repeat(400_000));
    let foot = format!("-----BEGIN PGP MESSAGE-----\n\niQ==\n{}-----END PGP MESSAGE-----\n", "=".repeat(4 << 20));
    within(20, "4 MiB of armor", move || {
        for block in [head, foot] {
            assert!(!is_encrypted(block.as_bytes()));
            assert!(open(block.as_bytes(), &[]).is_err());
            assert!(verify(b"text", block.as_bytes(), &[]).is_err());
        }
    });
}

/// An RSA message whose session key happens to start with a zero byte is written shorter than the
/// key (an OpenPGP number carries no leading zeros): one in 256, and it opens as the others.
#[test]
fn an_rsa_session_key_shorter_than_the_key_opens() {
    let sam = short_rsa::sam(2048);
    let short = (0..8192).find_map(|_| {
        let armored = encrypt(b"hello", &[&sam.public], None, NOW, &mut rng()).unwrap();
        let short = {
            let (message, _) = pgp::composed::Message::from_reader(armored.as_bytes()).unwrap();
            let pgp::composed::Message::Encrypted { esk, .. } = message else { return None };
            let pgp::composed::Esk::PublicKeyEncryptedSessionKey(p) = esk.first()? else { return None };
            let pgp::types::PkeskBytes::Rsa { mpi } = p.values().ok()? else { return None };
            mpi.len() < 256
        };
        short.then_some(armored)
    });
    assert_eq!(decrypt(short.expect("one in 256").as_bytes(), &[&sam.secret], &[]).unwrap().data, b"hello");
}
