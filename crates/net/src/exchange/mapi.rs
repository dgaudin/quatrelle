// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MAPI over HTTP, as little of it as Delay Delivery needs ([`submit`]): a message EWS made in
//! the account's Outbox on the server, with the time it's to go at, is opened and submitted
//! (`RopSubmitMessage`), so the server keeps it until then and sends it itself, as it does for
//! Outlook. Written from Microsoft's open specifications alone: [MS-OXCMAPIHTTP] (the requests),
//! [MS-OXCRPC] (the extended buffers), [MS-OXCROPS] and [MS-OXCSTOR] (the operations, "ROPs"),
//! [MS-OXCDATA] (the identifiers), [MS-OXOMSG] (submission), [MS-OXDSCLI] (Autodiscover).
//!
//! Hostile: everything the server answers. Every size is bounded before anything is kept, every
//! byte is read through [`Cut`], which never reads past the end, and an answer that isn't the
//! very one asked for is a refusal ([`Fail`]): nothing in it is skipped in the hope that the rest
//! is right. What a refusal says goes to the log, so it never carries the server's words, the
//! account's X.500 name, its `MailboxId` nor a cookie: numbers and Quatrelle's own words only.

use std::fmt;

use crate::NetError;

pub(crate) mod abort;
pub mod bodies;
pub mod discover;
pub mod ids;
pub mod nspi;
pub mod rops;
pub(crate) mod submit;
pub mod wire;

/// Why a step of the submission didn't go through, in words that can go to the log.
#[derive(Debug)]
pub enum Fail {
    /// The server doesn't offer MAPI over HTTP, or not in a way Quatrelle takes.
    NotOffered(&'static str),
    /// An HTTP status other than 200 ([MS-OXCMAPIHTTP] 2.2.2.2).
    Http(u16),
    /// An `X-ResponseCode` other than 0 ([MS-OXCMAPIHTTP] 2.2.3.3.3).
    Code(u32),
    /// A `StatusCode` other than 0 in an answer's body.
    Status(u32),
    /// An `ErrorCode` other than 0 in an answer's body.
    Error(u32),
    /// An operation refused: its `RopId` and its `ReturnValue`.
    Rop { rop: u8, value: u32 },
    /// An answer that isn't what was asked for: what's wrong with it.
    Unreadable(&'static str),
    /// The request didn't get through, or the sign-in failed.
    Net(NetError),
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fail::NotOffered(why) => write!(f, "not offered: {why}"),
            Fail::Http(status) => write!(f, "HTTP {status}"),
            Fail::Code(code) => write!(f, "X-ResponseCode {code}"),
            Fail::Status(code) => write!(f, "StatusCode {code:#010x}"),
            Fail::Error(code) => write!(f, "ErrorCode {code:#010x}"),
            Fail::Rop { rop, value } => write!(f, "ROP {rop:#04x} returned {value:#010x}"),
            Fail::Unreadable(what) => write!(f, "unreadable answer: {what}"),
            // Its kind alone: an error's words may hold the server's.
            Fail::Net(e) => f.write_str(match e {
                NetError::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => "no answer in time",
                NetError::Io(_) | NetError::Closed(_) => "the connection failed",
                NetError::Tls(_) => "no secure connection",
                NetError::Auth(_) => "the sign-in was refused",
                NetError::Split(_) => "a proxy split the sign-in",
                NetError::Kerberos(_) | NetError::Session(_) => "Kerberos couldn't sign in",
                NetError::Later(_) => "the server is busy",
                _ => "the request failed",
            }),
        }
    }
}

type Read<T> = std::result::Result<T, Fail>;

/// Bytes a server sent, read from the front: each read is checked, none goes past the end.
#[derive(Clone, Copy)]
pub(crate) struct Cut<'a>(&'a [u8]);

impl<'a> Cut<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Cut<'a> {
        Cut(bytes)
    }

    /// The next `n` bytes.
    pub(crate) fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    /// The next `N` bytes, as an array.
    pub(crate) fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    pub(crate) fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(u8::from_le_bytes)
    }

    pub(crate) fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    /// What's left, whole.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.0
    }
}

#[cfg(test)]
mod tests;
