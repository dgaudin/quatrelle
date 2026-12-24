// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether a Cisco telephone exchange (Unified Communications Manager, "CUCM") takes Quatrelle as
//! an encrypted telephone of another make ("Third-party AS-SIP Endpoint"): what `quatrelle-cli
//! phone check` asks before any audio is written (`docs/phone.md`). It registers a telephone and
//! takes it back; it makes no call, answers none, and has neither sound nor window.
//!
//! * [`sip`] and [`digest`]: the messages, and the answer to a challenge. Pure.
//! * [`register`]: the registration, message by message, with neither network nor clock: it is given
//!   bytes and the time, and gives bytes and what it found. What telephoning will be built on.
//! * [`tls`]: the connection, to a server recognised by the usual roots, by an authority given, or
//!   by being the very certificate given.
//! * [`certificate`]: the certificate Quatrelle shows, made and kept in two files.
//! * [`check`]: one after the other, and what is said of it.
//! * [`assumed`]: what is supposed of a real CUCM, and only there.

pub(crate) mod assumed;
pub mod certificate;
pub mod check;
pub mod digest;
pub mod register;
pub mod sip;
pub mod tls;
