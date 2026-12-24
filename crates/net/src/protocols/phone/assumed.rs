// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is supposed of a real CUCM, and only here: none was met yet. Each says where it comes from,
//! and what would be seen if it were wrong. A line that proves wrong is put right here, and nowhere
//! else.
//!
//! The sources, read on 24 December 2026 (`docs/phone.md` has their addresses):
//! **AS-SIP**, Cisco's *Feature Configuration Guide*, release 15, "Configure AS-SIP Endpoints";
//! **Security**, Cisco's *Security Guide*, release 15, "Phone Security"; **SIP Line**, Cisco's *SIP
//! Line Messaging Guide (Standard)*, 12.0(1); **Alarms**, Cisco's *System Error Messages*, 8.5(1), the
//! reasons given with a registration refused; **forums**, what people reported; **ours**, nobody's
//! but our own reading.

use std::time::Duration;

/// The port of telephones over TLS (AS-SIP: "The default value is 5061"), and the one in clear, only
/// looked at (SIP's own, RFC 3261). Wrong: `port 5061: closed`, on a server that has the service.
pub const SECURE_PORT: u16 = 5061;
pub const CLEAR_PORT: u16 = 5060;

/// Where a telephone registers: `sip:` and the server as it was typed, with neither port nor
/// `sips:` (AS-SIP shows a `uri` of `sip:` and an address alone). Wrong: a 4xx to the first `REGISTER`, before any
/// challenge.
pub fn registrar(host: &str) -> String {
    format!("sip:{host}")
}

/// The line: its number at the server, in `From` and `To` (SIP Line: "The directory number must
/// appear in the To and From header of the REGISTER, and it must be numeric"). Wrong: 404, or a
/// warning about the line.
pub fn line(number: &str, host: &str) -> String {
    format!("sip:{number}@{host}")
}

/// Where the telephone is reached: this end of the very connection, marked as TLS (ours: SIP Line
/// has the number at the address and port, for TCP). `address` has its brackets when it is IPv6.
/// Wrong: a 4xx or 5xx after the password was taken, or a `200` without this contact.
pub fn contact(number: &str, address: &str) -> String {
    format!("sip:{number}@{address};transport=tls")
}

/// The telephone's name as Cisco's own telephones give it, with its MAC address, in the contact
/// (forums: a CUCM that answered `Device name missing` without it). SIP Line and AS-SIP say a
/// telephone of another make is known by its digest user alone: it is only said when `--device` is
/// given. Wrong: a warning about the device's name.
pub fn instance(mac: &str) -> String {
    format!("+sip.instance=\"<urn:uuid:00000000-0000-0000-0000-{}>\"", mac.to_ascii_lowercase())
}

/// How long a registration is asked for, in seconds: the interval CUCM gives by default (SIP Line:
/// "default 120 seconds"), so that one that couldn't be taken back soon ends by itself. Wrong: 423,
/// which is answered once with what it asks for.
pub const EXPIRES: u32 = 120;
/// The longest registration asked for after a 423: more would outlast the check for too long.
pub const EXPIRES_MAX: u32 = 3600;

/// How long what the CUCM sends is waited for, once registered: the message waiting light is
/// "always sent during registration of a line" (SIP Line). Wrong: `message waiting light: not
/// announced`, though the line has a mailbox.
pub const LISTEN: Duration = Duration::from_secs(12);

/// What a call to the line is answered while the check runs, and what is said of it (ours: with a line
/// on several telephones, CUCM is thought to go on ringing the others, as it does when one of them is
/// busy). Wrong: whoever calls hears the busy tone at once, though another telephone of the line is
/// free.
pub const BUSY: (u16, &str) = (486, "Busy Here");
pub const BUSY_SAID: &str = "a call came during the check: answered busy; if the line has other phones, they should go on ringing (our reading)";

/// The event a message waiting light comes with (SIP Line, RFC 3842).
pub const MESSAGE_WAITING: &str = "message-summary";

/// How long the certificate made is valid. What it says of itself ([`quatrelle_smime::made`]): that it
/// is for either end of a TLS connection and isn't an authority's; that CUCM takes a self-signed one
/// that says so is ours. Wrong: the connection refused with `unknown_ca` though the certificate was
/// loaded.
pub const CERTIFICATE_DAYS: u32 = 730;

/// What a refusal's words mean (a password refused is a second 401 to an answer whose nonce wasn't too
/// old: RFC 2617; Security: the nonce lasts 10 minutes by default), from the `Warning` CUCM adds to it or from its reason.
pub struct Known {
    /// In the words, in lower case.
    pub words: &'static str,
    pub means: &'static str,
    /// What to look at on the CUCM.
    pub look: &'static str,
    pub source: &'static str,
}

const FORUMS: &str = "seen on forums";
const ALARMS: &str = "Cisco, System Error Messages 8.5(1)";

/// The warnings known. In the order looked for: the first one found is said. Wrong: an explanation
/// that doesn't fit; the words themselves are always said beside it.
pub const WARNINGS: &[Known] = &[
    Known {
        words: "unable to find device/user in database",
        means: "no phone goes with this digest user",
        look: "the phone's Digest User is the user given with --user, and only this phone has that user",
        source: FORUMS,
    },
    Known {
        words: "device type mismatch",
        means: "the phone is configured as another kind of phone",
        look: "the test phone's type is Third-party AS-SIP Endpoint; if not, delete that test phone, and add it again with that type",
        source: ALARMS,
    },
    Known {
        words: "db config error",
        means: "the phone isn't configured, or not completely",
        look: "the phone exists under Device > Phone, was saved, and has its line, its profiles and its digest user",
        source: ALARMS,
    },
    Known {
        words: "unable to find a device handler",
        means: "the CUCM node that answered doesn't know this phone",
        look: "the server given is a node of the phone's Cisco Unified CM Group (through its Device Pool), and the phone has a line",
        source: FORUMS,
    },
    Known {
        words: "device handler is shutting down",
        means: "the phone was being reset",
        look: "wait a minute and run the check again",
        source: "Cisco bug CSCto63870, as a search shows it",
    },
    Known {
        words: "line not configured",
        means: "the phone has no line with this number",
        look: "the phone has a directory number, the one given with --line",
        source: FORUMS,
    },
    Known {
        words: "device name missing",
        means: "this CUCM wants the phone's name in the registration",
        look: "run the check again with --device and the MAC address given to the phone",
        source: FORUMS,
    },
    Known {
        words: "sip trunk disallows register",
        means: "this computer's address is the one of a SIP trunk, which can't be a phone",
        look: "whether a SIP trunk has this computer's address as its destination; if one has, leave it and run the check from another computer",
        source: FORUMS,
    },
];

/// What a refusal's number means, when no warning says more.
pub fn status(status: u16) -> Option<Known> {
    let known = |means, look, source| Some(Known { words: "", means, look, source });
    match status {
        403 => known(
            "the CUCM doesn't allow it, or not in this state",
            "the test phone's Device Security Profile is the one made for it (Encrypted, TLS, digest), and Apply Config was done on this phone since",
            "Cisco, SIP Line Messaging Guide, for the meaning; our reading, for what to check",
        ),
        404 => known(
            "the digest user isn't one of a phone",
            "the phone's Digest User is the user given with --user, and the line given with --line is on that phone",
            "Cisco, SIP Line Messaging Guide",
        ),
        405 => known(
            "this port or address isn't for phones",
            "the port given is the node's SIP Phone Secure Port (System > Cisco Unified CM); and whether a SIP trunk has this computer's address: if one has, run the check from another computer",
            "our reading",
        ),
        407 => known(
            "something between this computer and the CUCM asks for a password of its own",
            "the server given is the CUCM itself, not a proxy",
            "our reading",
        ),
        423 => known(
            "the registration asked for is too short",
            "the Timer Register Expires of the test phone's own SIP profile; and, to read only as it is every phone's, the station keepalive interval of the service parameters",
            "Cisco, SIP Line Messaging Guide, for the meaning; our reading, for what to check",
        ),
        500 | 503 => known(
            "the CUCM couldn't take the registration",
            "the phone was saved and applied, the Cisco CallManager service runs on this node, and the node is in the phone's Cisco Unified CM Group",
            "our reading",
        ),
        _ => None,
    }
}
