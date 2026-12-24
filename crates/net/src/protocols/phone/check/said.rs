// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What an answer means, in plain words, what to look at on the CUCM, and who says so.

use rustls::AlertDescription as Alert;

use super::super::assumed;
use super::super::digest::Unanswerable;
use super::super::register::Refusal;
use super::super::tls::{Lost, Problem};
use super::words::Words;

/// An explanation: `(what it means, what to look at, who says so)`.
pub(super) type Why = (String, String, &'static str);

const OURS: &str = "our reading";

fn why(means: &str, look: &str, source: &'static str) -> Why {
    (means.into(), look.into(), source)
}

/// The lines of an explanation.
pub(super) fn lines((means, look, source): &Why) -> [String; 2] {
    [format!("  what it means: {means} ({source})"), format!("  what to check: {look}")]
}

/// A refusal's own words: its number, its reason and its warnings.
pub(super) fn refused(r: &Refusal, words: &Words) -> String {
    let mut out = format!("{} {}", r.status, words.theirs(&r.reason)).trim_end().to_string();
    for (code, text) in &r.warnings {
        out.push_str(&format!("; warning {code}: {}", words.theirs(text)));
    }
    out
}

/// What a refusal means, by its warnings first, then by its number.
pub(super) fn refusal(r: &Refusal) -> Why {
    let texts: Vec<String> = r.warnings.iter().map(|(_, t)| t).chain([&r.reason]).map(|t| t.to_ascii_lowercase()).collect();
    let warned = assumed::WARNINGS.iter().find(|k| texts.iter().any(|t| t.contains(k.words)));
    match warned.map(|k| (k.means, k.look, k.source)).or_else(|| assumed::status(r.status).map(|k| (k.means, k.look, k.source))) {
        Some((means, look, source)) => why(means, look, source),
        None => why(
            "not known to this check: the words above are the CUCM's own",
            "the CUCM's SIP traces at the time of the check, and Cisco's documentation for these words",
            OURS,
        ),
    }
}

/// The password's answer refused.
pub(super) fn password() -> Why {
    why(
        "the digest user or its password isn't what the CUCM has",
        "the Digest Credentials of this end user (User Management > End User), typed again; the user name, capitals included; and that the phone's Digest User is this user",
        "Cisco, System Error Messages 8.5(1), AuthenticationError",
    )
}

pub(super) fn unanswerable(why_not: Unanswerable) -> Why {
    let means = match why_not {
        Unanswerable::NotDigest => "the server asks for a password in another way than digest, or doesn't say how",
        Unanswerable::Algorithm => "the server asks for a digest in another algorithm than MD5, the only one this check has",
        Unanswerable::Protection => "the server asks for a digest of the messages' bodies too (auth-int), which this check doesn't do",
        Unanswerable::Damaged => "the server's challenge can't be read",
    };
    why(means, "that the server given is the CUCM itself, not a proxy or another make of server", OURS)
}

/// A certificate not taken.
pub(super) fn certificate(p: Problem, given: bool) -> Why {
    let (means, look) = match p {
        Problem::Unknown if given => (
            "it is neither the certificate given with --trust, nor signed by it",
            "that the file is the CallManager certificate of this very node (Cisco Unified OS Administration > Security > Certificate Management), or its authority's; if it was renewed, download it again",
        ),
        Problem::Unknown => (
            "no authority this computer trusts vouches for it, as is usual for a CUCM's own certificate",
            "download the CallManager certificate of this node (Cisco Unified OS Administration > Security > Certificate Management, Download .PEM File) and give it with --trust",
        ),
        Problem::Name => (
            "it is for other names than the server given",
            "run the check with a name the certificate has, or give this node's own CallManager certificate with --trust: the difference is then said, not refused",
        ),
        Problem::Expired => (
            "it is out of date",
            "this computer's clock; if it is right, say so when you send these lines back: renewing a CallManager certificate is the CUCM's own maintenance, not a step of this check, as every phone knows the node by it",
        ),
        Problem::NotYet => ("it isn't valid yet", "this computer's clock, and the CUCM's"),
        Problem::Distrusted => ("this computer distrusts it, or an authority it comes from", "the untrusted certificates of this computer"),
        Problem::Unusable => ("it can't be read, or it can't be a server's", "the CallManager certificate of this node"),
    };
    why(means, look, OURS)
}

/// A connection lost. `shown`: our certificate was given; `asks`: one was asked for.
pub(super) fn lost(l: &Lost, asks: bool, shown: bool) -> Why {
    const LOADED: &str = "that quatrelle-phone.pem was loaded on this node (Cisco Unified OS Administration > Security > Certificate Management, \
                          purpose CallManager-trust) and the Cisco CallManager service restarted since (that interrupts the node's phones: \
                          outside working hours); and that the test phone's security profile has the certificate's name";
    match l {
        Lost::Alert(Alert::CertificateRequired) => why("the CUCM wants a certificate and got none", "give one with --certificate", "RFC 8446"),
        Lost::Alert(Alert::HandshakeFailure | Alert::NoCertificate) if asks && !shown => {
            why("the CUCM wants a certificate and got none", "give one with --certificate", OURS)
        }
        Lost::Alert(Alert::UnknownCA | Alert::CertificateUnknown | Alert::BadCertificate | Alert::AccessDenied | Alert::HandshakeFailure)
            if shown =>
        {
            why("the CUCM doesn't recognise Quatrelle's certificate", LOADED, OURS)
        }
        Lost::Alert(Alert::CertificateExpired) => {
            why("Quatrelle's certificate is out of date for the CUCM", "the CUCM's clock and this computer's; or make a new certificate", "RFC 8446")
        }
        Lost::Alert(Alert::UnsupportedCertificate) => {
            why("the CUCM can't use this kind of certificate", "that it is the one made by quatrelle-cli phone certificate", "RFC 8446")
        }
        Lost::Alert(Alert::HandshakeFailure | Alert::ProtocolVersion | Alert::InsufficientSecurity) | Lost::Refused => why(
            "the CUCM and Quatrelle have no encryption in common",
            "to read only, as it is the whole cluster's, the TLS Ciphers enterprise parameter, and send it back with these lines: Quatrelle takes TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384 or TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256 in TLS 1.2 or 1.3, and not the older TLS_RSA_WITH_AES_128_CBC_SHA",
            "Cisco, SIP Line Messaging Guide, for the names; our reading, for the cause",
        ),
        Lost::Alert(_) => why("the CUCM ended the connection, for the reason it gives", "the CUCM's traces at the time of the check", OURS),
        Lost::Closed if shown => why("the CUCM closed the connection without saying why", LOADED, OURS),
        Lost::Closed => why(
            "the server closed the connection without saying why",
            "that this port is the SIP Phone Secure Port (System > Cisco Unified CM), that the Cisco CallManager service runs, and that no firewall inspects this connection",
            OURS,
        ),
        Lost::NotTls => why(
            "what answers on this port doesn't speak TLS",
            "the port: phones use the SIP Phone Secure Port (System > Cisco Unified CM), 5061 unless it was changed",
            "Cisco, Configure AS-SIP Endpoints, for the port",
        ),
        Lost::Late => why("the server took too long", "the network between this computer and the CUCM, and its load; then run the check again", OURS),
        Lost::Certificate | Lost::Other => why("the secure connection couldn't be made", "run the check again; then the CUCM's traces", OURS),
    }
}

/// An alert, by its name in the standard.
pub(super) fn alert(a: Alert) -> String {
    let name = format!("{a:?}");
    if name.starts_with("Unknown(") { "an unknown alert".into() } else { name }
}
