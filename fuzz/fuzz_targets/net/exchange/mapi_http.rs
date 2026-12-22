// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MAPI over HTTP, what an Exchange server answers read as hostile. The input's first byte says
//! what the rest is read as: a whole answer (its progress lines, its own header fields), the
//! answers to `Connect` and `Disconnect`, `Execute`'s for each of the five buffers a submission
//! and calling it off take, Autodiscover's `mapiHttp`, the cookies set, an EntryID. Never a panic, and what's taken
//! is within its bounds.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::mapi::{bodies, discover, ids, rops, wire};

const EWS: &str = "https://mail.example.com/EWS/Exchange.asmx";

fuzz_target!(|data: &[u8]| {
    let Some((kind, rest)) = data.split_first() else { return };
    match kind % 10 {
        0 => {
            let headers = [("X-ResponseCode".to_string(), "0".to_string())];
            if let Ok(body) = wire::payload(200, &headers, rest) {
                assert!(rest.len() <= wire::MAX_BODY && rest.ends_with(body), "a body that isn't its end");
                let _ = bodies::connected(body);
            }
        }
        1 => assert!(bodies::connected(rest).is_err() || rest.starts_with(&[0; 8])),
        2 => assert!(bodies::disconnected(rest).is_err() || rest.starts_with(&[0; 8])),
        k @ 3..=6 => {
            // The operations' buffer in its frame, or bare (the fuzzer needn't get the frame right).
            let held = match bodies::executed(rest) {
                Ok(held) => {
                    assert!(rest.starts_with(&[0; 8]) && held.len() <= bodies::MAX_ROP_OUT as usize);
                    held
                }
                Err(_) => rest.to_vec(),
            };
            match k {
                3 => {
                    if let Ok(m) = rops::logged_on(&held) {
                        assert_ne!(m.handle, u32::MAX, "a mailbox without a handle");
                    }
                }
                4 => {
                    if let Ok((folder, message)) = rops::short_ids_read(&held) {
                        assert!([folder, message].iter().all(|id| held.windows(8).any(|w| w == id)));
                    }
                }
                5 => assert!(rops::opened(&held).ok() != Some(u32::MAX), "a message without a handle"),
                _ => {
                    if rops::aborted(&held).is_ok() {
                        assert!(held.windows(2).any(|w| w == [0x34, 0]), "called off though it doesn't say so");
                    }
                    if matches!(rops::submitted(&held), rops::Submitted::Taken) {
                        // The operation's own answer: 0x32, its handle's place, 0.
                        assert!(held.windows(6).any(|w| w == [0x32, 1, 0, 0, 0, 0]), "taken though it doesn't say so");
                    }
                }
            }
        }
        7 => {
            if let Ok(end) = discover::endpoint(EWS, &String::from_utf8_lossy(rest)) {
                let id = end.url.strip_prefix("https://mail.example.com/mapi/emsmdb/?MailboxId=");
                let plain = |b: u8| b.is_ascii_alphanumeric() || b"@.{}_-".contains(&b);
                assert!(id.is_some_and(|i| i.len() <= discover::MAX_MAILBOX_ID && i.bytes().all(plain)), "asked elsewhere: {}", end.url);
            }
        }
        8 => {
            let mut jar = wire::Jar::default();
            for line in String::from_utf8_lossy(rest).lines() {
                let kept = jar.take(&[("Set-Cookie".to_string(), line.to_string())]).is_ok();
                if let (true, Some(all)) = (kept, jar.header()) {
                    assert!(all.len() <= wire::MAX_JAR && all.split("; ").count() >= 1 && !all.contains(['\r', '\n']));
                }
            }
        }
        _ => assert_eq!(ids::EntryId::read(rest).is_some(), rest.len() == ids::ENTRY_ID && rest[..4] == [0; 4] && rest[20..22] == [7, 0]),
    }
});
