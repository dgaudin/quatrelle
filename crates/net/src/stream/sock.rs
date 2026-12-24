// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Reading a socket that is given a while, then asked again: how a connection held open is listened
//! to (IMAP's IDLE, the servers' events, Nextcloud's Client Push), a slice at a time.
//!
//! On Windows a read whose timeout runs out says now and then that it is still going on
//! (`WSA_IO_PENDING`, 997) in place of `TimedOut`, and what it may have taken by then is lost: the
//! connection couldn't be read on, and was opened again for nothing. So what came is looked for
//! first, which takes nothing, and read once it is there, which waits no more.

use std::io::{self, Read, Write};
use std::net::TcpStream;

use super::still_pending;

/// The socket under a TLS connection, read as [`read`] does.
pub struct Sock(pub(crate) TcpStream);

impl Read for Sock {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        read(&mut self.0, buf)
    }
}

impl Write for Sock {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn write_vectored(&mut self, bufs: &[io::IoSlice<'_>]) -> io::Result<usize> {
        self.0.write_vectored(bufs)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// `sock` read into `buf`, within its read timeout: one that ran out can always be read again.
pub(super) fn read(sock: &mut TcpStream, buf: &mut [u8]) -> io::Result<usize> {
    if cfg!(windows) { looked_first(sock, |s| s.peek(&mut [0u8; 1]), buf) } else { sock.read(buf) }
}

/// `s` read into `buf` once `look` finds something there (its end included). A look that Windows
/// says is still going on found nothing: `TimedOut`, as when it says so itself.
fn looked_first<S: Read>(s: &mut S, look: impl Fn(&S) -> io::Result<usize>, buf: &mut [u8]) -> io::Result<usize> {
    if !buf.is_empty()
        && let Err(e) = look(s)
    {
        return Err(if still_pending(&e) { io::ErrorKind::TimedOut.into() } else { e });
    }
    s.read(buf)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::net::TcpListener;
    use std::time::Duration;

    use super::super::{Stream, Timeouts, nothing_yet};
    use super::*;

    /// A socket whose looks answer as told, and that counts its reads.
    struct Told {
        looks: RefCell<VecDeque<io::Result<usize>>>,
        reads: usize,
    }

    impl Read for Told {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads += 1;
            buf[0] = b'x';
            Ok(1)
        }
    }

    fn told(s: &Told) -> io::Result<usize> {
        s.looks.borrow_mut().pop_front().unwrap()
    }

    /// Nothing is read before something is there, so nothing is lost by a wait that ran out, however
    /// Windows says it; and a connection that failed is still said to have.
    #[test]
    fn nothing_is_taken_before_it_is_there() {
        let looks = [Err(io::Error::from_raw_os_error(997)), Err(io::ErrorKind::TimedOut.into()), Err(io::ErrorKind::ConnectionReset.into()), Ok(1)];
        let mut s = Told { looks: RefCell::new(looks.into()), reads: 0 };
        let mut buf = [0u8; 8];
        let first = looked_first(&mut s, told, &mut buf).unwrap_err();
        // 997 means that on Windows alone.
        assert_eq!(first.kind() == io::ErrorKind::TimedOut, cfg!(windows), "{first}");
        assert_eq!(looked_first(&mut s, told, &mut buf).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(looked_first(&mut s, told, &mut buf).unwrap_err().kind(), io::ErrorKind::ConnectionReset);
        assert_eq!(s.reads, 0, "read before anything was there");
        assert_eq!(looked_first(&mut s, told, &mut buf).unwrap(), 1);
        assert_eq!(s.reads, 1);
    }

    /// On a real socket: silent, it is asked again as often as wanted; then what comes is read whole,
    /// then its end.
    #[test]
    fn a_silent_connection_is_read_on() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let sock = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (mut other, _) = l.accept().unwrap();
        let mut s = Stream::Plain(sock);
        s.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        let mut buf = [0u8; 8];
        for _ in 0..20 {
            let e = s.read(&mut buf).unwrap_err();
            assert!(nothing_yet(&e), "{e}");
        }
        other.write_all(b"hello").unwrap();
        drop(other);
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        assert_eq!(all, b"hello");
    }
}
