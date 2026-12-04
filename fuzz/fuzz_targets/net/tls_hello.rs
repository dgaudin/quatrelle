// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A server's answer to the hello that asks what older encryption it takes, after it refused
//! Quatrelle's own: its records, its ServerHello, certificates passed over and a DHE key, read
//! in small pieces (as a socket hands them over), then said in words. Never a panic; never more
//! than the cap read; a choice only of a version and a suite that were offered, a key's length
//! only for DHE; and over a connection, nothing written but the hello. The same bytes as a
//! server name for the hello.
#![no_main]

use std::io::{self, Read, Write};

use libfuzzer_sys::fuzz_target;
use quatrelle_net::stream::legacy::{self, MOST};

/// The server's side of the connection: its answer, handed over 97 bytes at most at a time,
/// and what the client writes.
struct Server<'a> {
    data: &'a [u8],
    read: usize,
    written: Vec<u8>,
}

impl Read for Server<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.data.len()).min(97);
        let (now, rest) = self.data.split_at(n);
        buf[..n].copy_from_slice(now);
        self.data = rest;
        self.read += n;
        Ok(n)
    }
}

impl Write for Server<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fuzz_target!(|data: &[u8]| {
    let mut server = Server { data, read: 0, written: Vec::new() };
    let choice = legacy::question(&mut server, "pop.example.com");
    assert_eq!(server.written, legacy::hello("pop.example.com"), "something written besides the hello");
    assert!(server.read <= MOST, "{} bytes read", server.read);
    if let Some(c) = choice {
        let suite = legacy::name(c.suite).expect("a suite that wasn't offered");
        assert!(c.dh_bits.is_none() || suite.starts_with("TLS_DHE_"), "a key's length for {suite}");
        assert!(c.dh_bits.is_none_or(|bits| bits <= 8 * usize::from(u16::MAX)));
        if let Some(said) = legacy::said(&c) {
            assert!(said.contains(suite) && said.len() < 120, "{said}");
        }
    }
    let host = String::from_utf8_lossy(data);
    let hello = legacy::hello(&host);
    assert!(hello.len() < 1024, "a hello of {} bytes", hello.len());
});
