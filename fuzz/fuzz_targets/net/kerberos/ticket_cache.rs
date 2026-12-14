// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The service ticket read out of a KDC's raw answers (the pre-authentication `KRB-ERROR`, the
//! AS-REP and the TGS-REP) for the ticket cache: hostile bytes through the password's key, the
//! decryption and the DER readers of `picky-krb`, all behind a `catch_unwind` and capped. Whatever
//! the bytes, the answer is only "kept" or "not kept", never a panic. The input is read two
//! ways: split in three by two 16-bit lengths, and whole as each of the three answers. The first
//! byte also chooses a third reading: the rest as a server's answer token to a fixed kept
//! ticket's token (the AP-REP check, `finish_cached`).
#![no_main]

use libfuzzer_sys::fuzz_target;

const PASSWORD: &str = "a fabricated password for the fuzz target";

fuzz_target!(|data: &[u8]| {
    // The server's token, checked against a fixed kept ticket (every fourth first byte).
    if let Some((first, token)) = data.split_first()
        && first % 4 == 0
    {
        let _ = quatrelle_net::server_answer_is_accepted(token);
    }
    // The whole input as each answer.
    let _ = quatrelle_net::ticket_is_kept(PASSWORD, data, data, data);
    // Three pieces, cut where the first four bytes say.
    if let Some((head, rest)) = data.split_at_checked(4) {
        let first = usize::from(u16::from_be_bytes([head[0], head[1]])).min(rest.len());
        let (error, rest) = rest.split_at(first);
        let second = usize::from(u16::from_be_bytes([head[2], head[3]])).min(rest.len());
        let (as_rep, tgs_rep) = rest.split_at(second);
        let _ = quatrelle_net::ticket_is_kept(PASSWORD, error, as_rep, tgs_rep);
    }
});
