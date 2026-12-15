// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The KDC client's tests: fake controllers that answer, stay silent, trickle or close.

use super::*;
use std::net::TcpListener;
use std::sync::{Arc, Mutex as StdMutex};

/// A KDC of the tests: accepts `connections` connections, reads one framed message on each,
/// answers `answer` framed the same way (or does what `mode` says).
fn fake_kdc(answer: Vec<u8>, connections: Arc<StdMutex<usize>>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(mut s) = conn else { continue };
            *connections.lock().unwrap() += 1;
            let mut prefix = [0u8; 4];
            if s.read_exact(&mut prefix).is_err() {
                continue;
            }
            let n = u32::from_be_bytes(prefix) as usize;
            let mut req = vec![0u8; n.min(MAX_ANSWER)];
            if s.read_exact(&mut req).is_err() {
                continue;
            }
            let n = u32::try_from(answer.len()).unwrap();
            if s.write_all(&n.to_be_bytes()).is_ok() {
                let _ = s.write_all(&answer);
            }
        }
    });
    port
}

/// A KDC that answers a huge length prefix, then closes.
fn huge_length_kdc() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(mut s) = conn else { continue };
            let mut prefix = [0u8; 4];
            if s.read_exact(&mut prefix).is_err() {
                continue;
            }
            let n = u32::from_be_bytes(prefix) as usize;
            let mut req = vec![0u8; n.min(MAX_ANSWER)];
            if s.read_exact(&mut req).is_err() {
                continue;
            }
            let _ = s.write_all(&0x7fff_ffffu32.to_be_bytes());
        }
    });
    port
}

/// A KDC that accepts and stays silent.
fn silent_kdc() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(s) = conn else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 64];
                let mut s = s;
                let _ = s.read(&mut buf);
                std::thread::sleep(Duration::from_secs(30));
            });
        }
    });
    port
}

/// One `KRB-ERROR` with this code, as the wire sends it.
fn krb_error(code: u32) -> Vec<u8> {
    use picky_asn1::date::GeneralizedTime;
    use picky_asn1::restricted_string::IA5String;
    use picky_asn1::wrapper::{
        ExplicitContextTag0, ExplicitContextTag1, ExplicitContextTag4, ExplicitContextTag5, ExplicitContextTag6, ExplicitContextTag9,
        ExplicitContextTag10, ExplicitContextTag12, IntegerAsn1, OctetStringAsn1, Optional,
    };
    use picky_krb::constants::types::KRB_ERROR_MSG_TYPE;
    use picky_krb::data_types::{KerberosStringAsn1, KerberosTime, Microseconds, PrincipalName, Realm};
    use picky_krb::messages::{KrbError, KrbErrorInner};
    let now = time::OffsetDateTime::now_utc();
    let e = KrbError::from(KrbErrorInner {
        pvno: ExplicitContextTag0::from(IntegerAsn1::from(vec![5])),
        msg_type: ExplicitContextTag1::from(IntegerAsn1::from(vec![KRB_ERROR_MSG_TYPE])),
        ctime: Optional::from(None),
        cusec: Optional::from(None),
        stime: ExplicitContextTag4::from(KerberosTime::from(GeneralizedTime::from(now))),
        susec: ExplicitContextTag5::from(Microseconds::from(now.microsecond().to_be_bytes().to_vec())),
        error_code: ExplicitContextTag6::from(code),
        crealm: Optional::from(None),
        cname: Optional::from(None),
        realm: ExplicitContextTag9::from(Realm::from(IA5String::from_string("EXAMPLE.ORG".into()).unwrap())),
        sname: ExplicitContextTag10::from(PrincipalName {
            name_type: picky_asn1::wrapper::ExplicitContextTag0::from(IntegerAsn1::from(vec![1])),
            name_string: picky_asn1::wrapper::ExplicitContextTag1::from(picky_asn1::wrapper::Asn1SequenceOf::from(vec![KerberosStringAsn1::from(
                IA5String::from_string("krbtgt".into()).unwrap(),
            )])),
        }),
        e_text: Optional::from(None),
        e_data: Optional::from(Some(ExplicitContextTag12::from(OctetStringAsn1::from(Vec::new())))),
    });
    picky_asn1_der::to_vec(&e).unwrap()
}

/// A KDC request as `sspi` frames it: the message with its 4-byte big-endian length prefix.
fn request(url: &str, msg: &[u8]) -> NetworkRequest {
    framed(NetworkProtocol::Tcp, url, msg)
}

fn request_protocol(protocol: NetworkProtocol, url: &str) -> NetworkRequest {
    framed(protocol, url, &[0x6a, 1, 2, 3])
}

fn framed(protocol: NetworkProtocol, url: &str, msg: &[u8]) -> NetworkRequest {
    let mut data = (msg.len() as u32).to_be_bytes().to_vec();
    data.extend_from_slice(msg);
    NetworkRequest { protocol, url: url::Url::parse(url).unwrap(), data }
}

/// The answer's message, without its framing prefix.
fn unframed(answer: &[u8]) -> &[u8] {
    answer.get(4..).unwrap_or(answer)
}

#[test]
fn an_ipv6_controller_is_reached_through_brackets() {
    // The saved host is without brackets; the URL given to sspi carries them, and the
    // answer's host (with brackets) is still recognized as a confirmed controller.
    let l = TcpListener::bind("[::1]:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let answered = Arc::new(StdMutex::new(0usize));
    let counted = answered.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            use std::io::{Read, Write};
            let mut s = s;
            let mut prefix = [0u8; 4];
            if s.read_exact(&mut prefix).is_ok() {
                let n = u32::from_be_bytes(prefix) as usize;
                let mut body = vec![0u8; n];
                if s.read_exact(&mut body).is_ok() {
                    *counted.lock().unwrap() += 1;
                    let mut answer = Vec::new();
                    answer.extend_from_slice(&prefix);
                    answer.extend_from_slice(&body);
                    let _ = s.write_all(&answer);
                }
            }
        }
    });
    let c = KdcClient::new(vec![("::1".to_string(), port)]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800));
    assert_eq!(c.kdc_url(), format!("tcp://[::1]:{port}"), "the IPv6 literal is bracketed in the URL");
    c.send(&request(&c.kdc_url(), &[0x6a, 1, 2, 3])).expect("the [::1] controller is one of the confirmed list");
    assert_eq!(*answered.lock().unwrap(), 1);
    assert!(c.seen().reached);
    // An unconfirmed port on the same address is refused without a connection.
    assert!(c.send(&request(&format!("tcp://[::1]:{}", port + 1), &[0x6a, 1, 2, 3])).is_err());
}

#[test]
fn a_trickling_kdc_is_cut_off_at_the_deadline() {
    // A controller that answers one byte per second: with a per-read I/O timeout alone the
    // exchange could be held for one timeout per byte; the absolute deadline cuts it.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut msg = [0u8; 64];
            let _ = s.read(&mut msg);
            for b in 0..40u8 {
                if s.write_all(&[b]).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
    let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)])
        .with_timeouts(Duration::from_millis(500), Duration::from_secs(60))
        .with_exchange_deadline(Duration::from_secs(2));
    let start = std::time::Instant::now();
    let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1, 2, 3])).unwrap_err();
    let held = start.elapsed();
    assert!(held < Duration::from_secs(10), "the exchange was held {held:?} past the 2 s deadline");
    assert!(format!("{e}").contains("ran out of time"), "{e}");
    assert!(!c.seen().reached);
}

/// B3: a KRB-ERROR's code is kept only until an exchange succeeds — a later failure must
/// not be read through a stale code.
#[test]
fn a_successful_exchange_clears_the_error_code() {
    let err = krb_error(37);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let answers = Arc::new(StdMutex::new(vec![err, vec![0x6b, 1, 2, 3]]));
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut prefix = [0u8; 4];
            if s.read_exact(&mut prefix).is_ok() {
                let n = u32::from_be_bytes(prefix) as usize;
                let mut body = vec![0u8; n];
                if s.read_exact(&mut body).is_ok() {
                    let answer = answers.lock().unwrap().remove(0);
                    let mut framed = (answer.len() as u32).to_be_bytes().to_vec();
                    framed.extend_from_slice(&answer);
                    let _ = s.write_all(&framed);
                }
            }
        }
    });
    let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800));
    let url = format!("tcp://127.0.0.1:{port}");
    c.send(&request(&url, &[0x6a, 1])).expect("the KRB-ERROR answer");
    assert_eq!(c.seen().error.map(|e| e.code), Some(37), "the code was read");
    c.send(&request(&url, &[0x6a, 2])).expect("the second answer");
    assert_eq!(c.seen().error, None, "a successful exchange cleared the stale code");
}

#[test]
fn only_the_saved_kdcs_are_reached() {
    let seen = Arc::new(StdMutex::new(0usize));
    let port = fake_kdc(krb_error(24), seen.clone());
    let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
    // Outside the list: refused, no connection opened anywhere.
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let other_port = other.local_addr().unwrap().port();
    drop(other);
    assert!(c.send(&request(&format!("tcp://127.0.0.1:{other_port}"), &[0x6a, 9])).is_err());
    assert!(c.send(&request("tcp://kdc9.example.org:88", &[0x6a, 9])).is_err());
    // Another scheme towards a saved controller: refused too.
    assert!(c.send(&request_protocol(NetworkProtocol::Udp, &format!("udp://127.0.0.1:{port}"))).is_err());
    assert!(c.send(&request_protocol(NetworkProtocol::Http, &format!("http://127.0.0.1:{port}"))).is_err());
    assert_eq!(*seen.lock().unwrap(), 0, "no connection opened");
    // The saved one: answered.
    let answer = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 9])).unwrap();
    assert_eq!(krb_error_code(unframed(&answer)), Some(24));
    assert_eq!(*seen.lock().unwrap(), 1);
    assert_eq!(c.seen().error, Some(KrbErrorSeen { code: 24, from_tgs: false }));
}

#[test]
fn the_next_kdc_is_tried_when_one_doesnt_answer() {
    let seen = Arc::new(StdMutex::new(0usize));
    let port = fake_kdc(krb_error(24), seen.clone());
    // A closed port first (nothing listens there), the answering one second.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_port = closed.local_addr().unwrap().port();
    drop(closed);
    let c = KdcClient::new(vec![("127.0.0.1".into(), closed_port), ("127.0.0.1".into(), port)]);
    let answer = c.send(&request(&format!("tcp://127.0.0.1:{closed_port}"), &[0x6a, 1])).unwrap();
    assert_eq!(krb_error_code(unframed(&answer)), Some(24), "the second KDC answered");
    let s = c.seen();
    assert!(s.reached && s.exchanges == 1);
}

#[test]
fn a_huge_length_is_refused_before_allocating() {
    let port = huge_length_kdc();
    let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
    let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).unwrap_err();
    assert!(e.to_string().contains("cap"), "{e}");
    // 256 Kio + 1: also refused.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(mut s) = conn else { continue };
            let mut prefix = [0u8; 4];
            if s.read_exact(&mut prefix).is_err() {
                continue;
            }
            let n = u32::from_be_bytes(prefix) as usize;
            let mut req = vec![0u8; n.min(MAX_ANSWER)];
            if s.read_exact(&mut req).is_err() {
                continue;
            }
            let _ = s.write_all(&(MAX_ANSWER as u32 + 1).to_be_bytes());
        }
    });
    let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
    assert!(c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).is_err());
}

#[test]
fn a_silent_kdc_times_out() {
    let port = silent_kdc();
    let c = KdcClient::new(vec![("127.0.0.1".into(), port)]).with_timeouts(Duration::from_millis(200), Duration::from_millis(300));
    let start = std::time::Instant::now();
    let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(5), "the test's short timeout was used: {:?}", start.elapsed());
    assert!(!c.seen().reached);
    assert!(e.to_string().contains("127.0.0.1"), "{e}");
}

#[test]
fn no_more_than_eight_exchanges() {
    let seen = Arc::new(StdMutex::new(0usize));
    let port = fake_kdc(krb_error(0), seen.clone());
    let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
    for _ in 0..MAX_EXCHANGES {
        assert!(c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).is_ok());
    }
    let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).unwrap_err();
    assert!(e.to_string().contains("8"), "{e}");
    assert_eq!(c.seen().exchanges, MAX_EXCHANGES);
}

#[test]
fn the_error_code_is_read_from_the_answer() {
    let seen = Arc::new(StdMutex::new(0usize));
    let port = fake_kdc(krb_error(24), seen.clone());
    let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
    // An answer to an AS-REQ (tag 10).
    c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 0, 0])).unwrap();
    assert_eq!(c.seen().error, Some(KrbErrorSeen { code: 24, from_tgs: false }));
    // An answer to a TGS-REQ (tag 12).
    c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6c, 0, 0])).unwrap();
    assert_eq!(c.seen().error, Some(KrbErrorSeen { code: 24, from_tgs: true }));
}

#[test]
fn junk_is_not_an_error_code() {
    assert_eq!(krb_error_code(&[0x7e, 0xff, 0xff]), None);
    assert_eq!(krb_error_code(&[0x6a, 0x7e]), None, "not a KRB-ERROR");
    assert_eq!(krb_error_code(&[]), None);
    assert_eq!(krb_error_code(&krb_error(37)), Some(37));
}

mod tour3_tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex as StdMutex};
    use std::time::Duration;

    fn request(url: &str, msg: &[u8]) -> NetworkRequest {
        let mut data = (msg.len() as u32).to_be_bytes().to_vec();
        data.extend_from_slice(msg);
        NetworkRequest { protocol: NetworkProtocol::Tcp, url: url::Url::parse(url).unwrap(), data }
    }

    /// B8: a controller that read the whole request then closed without answering may have
    /// processed it — the next confirmed controller is not tried.
    #[test]
    fn no_second_controller_after_the_request_was_written_whole() {
        use std::io::{Read, Write};
        // KDC 1: reads one framed request, then closes without answering.
        let l1 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p1 = l1.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l1.incoming().flatten() {
                let mut s = s;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_ok() {
                    let n = u32::from_be_bytes(prefix) as usize;
                    let mut body = vec![0u8; n];
                    let _ = s.read_exact(&mut body);
                    let _ = s.write_all(&[]); // nothing; close
                }
            }
        });
        // KDC 2: a normal fake that counts its requests.
        let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p2 = l2.local_addr().unwrap().port();
        let seen2 = Arc::new(StdMutex::new(0usize));
        let counted = seen2.clone();
        std::thread::spawn(move || {
            for s in l2.incoming().flatten() {
                *counted.lock().unwrap() += 1;
                let mut s = s;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_ok() {
                    let n = u32::from_be_bytes(prefix) as usize;
                    let mut body = vec![0u8; n];
                    if s.read_exact(&mut body).is_ok() {
                        let mut answer = Vec::new();
                        answer.extend_from_slice(&prefix);
                        answer.extend_from_slice(&body);
                        let _ = s.write_all(&answer);
                    }
                }
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".to_string(), p1), ("127.0.0.1".to_string(), p2)])
            .with_timeouts(Duration::from_millis(500), Duration::from_millis(800));
        let e = c.send(&request(&format!("tcp://127.0.0.1:{p1}"), &[0x6a, 1, 2, 3])).unwrap_err();
        assert!(format!("{e}").contains("127.0.0.1"), "{e}");
        assert_eq!(*seen2.lock().unwrap(), 0, "the second controller was never contacted after the first read the request");
    }

    /// M1: a resolver that hangs is let go at its timeout (the thread isn't joined).
    #[test]
    fn a_hung_resolver_does_not_hold_the_exchange() {
        let c = KdcClient::new(vec![("kdc.example.invalid".to_string(), 88)]).with_resolver(
            Duration::from_millis(300),
            Arc::new(|_: &str, _: u16| {
                std::thread::sleep(Duration::from_secs(8));
                Ok(Vec::new())
            }),
        );
        let start = std::time::Instant::now();
        let e = c.send(&request("tcp://kdc.example.invalid:88", &[0x6a, 1])).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(3), "held {:?} by the resolver", start.elapsed());
        assert!(format!("{e}").contains("timed out"), "{e}");
    }

    /// M1: the body of the answer under the absolute deadline: the prefix at once, then one
    /// byte per second (a read timeout alone is re-armed by every byte).
    #[test]
    fn a_kdc_trickling_the_body_is_cut_off_at_the_deadline() {
        use std::io::{Read, Write};
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut msg = [0u8; 64];
                let _ = s.read(&mut msg);
                if s.write_all(&1000u32.to_be_bytes()).is_err() {
                    continue;
                }
                for _ in 0..40 {
                    if s.write_all(&[7]).is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)])
            .with_timeouts(Duration::from_millis(500), Duration::from_secs(60))
            .with_exchange_deadline(Duration::from_secs(2));
        let start = std::time::Instant::now();
        let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1, 2, 3])).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(8), "held {:?}", start.elapsed());
        assert!(format!("{e}").contains("ran out of time"), "{e}");
    }

    /// Two controllers: the first reads the request then says nothing (or closes, when `closes`); the second answers by
    /// echoing the request and counts its connections. What `send` of a request with this tag
    /// gives, and how many requests the second one saw.
    fn first_fails_second_answers(tag: u8, closes: bool) -> (sspi::Result<Vec<u8>>, usize) {
        use std::io::{Read, Write};
        let l1 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p1 = l1.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l1.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut s = s;
                    let mut buf = [0u8; 64];
                    let _ = s.read(&mut buf);
                    if !closes {
                        std::thread::sleep(Duration::from_secs(20));
                    }
                });
            }
        });
        let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p2 = l2.local_addr().unwrap().port();
        let seen2 = Arc::new(StdMutex::new(0usize));
        let counted = seen2.clone();
        std::thread::spawn(move || {
            for s in l2.incoming().flatten() {
                let mut s = s;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_ok() {
                    let mut body = vec![0u8; u32::from_be_bytes(prefix) as usize];
                    if s.read_exact(&mut body).is_ok() {
                        *counted.lock().unwrap() += 1;
                        let _ = s.write_all(&prefix);
                        let _ = s.write_all(&body);
                    }
                }
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".to_string(), p1), ("127.0.0.1".to_string(), p2)])
            .with_timeouts(Duration::from_millis(500), Duration::from_millis(400));
        let answer = c.send(&request(&format!("tcp://127.0.0.1:{p1}"), &[tag, 1, 2, 3]));
        let reached = c.seen().reached;
        assert_eq!(answer.is_ok(), reached);
        let n = *seen2.lock().unwrap();
        (answer, n)
    }

    /// A controller silent after reading the request is let go for the next one, AS-REQ included.
    #[test]
    fn a_controller_silent_after_the_request_lets_the_next_one_answer() {
        for tag in [0x6a, TGS_REQ_TAG] {
            let (answer, seen2) = first_fails_second_answers(tag, false);
            let answer = answer.expect("the second controller answered");
            assert_eq!(answer.get(4..), Some(&[tag, 1, 2, 3][..]));
            assert_eq!(seen2, 1);
        }
    }

    /// A TGS-REQ the first controller read and then closed on goes to the next one (it carries a
    /// ticket, not a proof of the password).
    #[test]
    fn a_tgs_request_a_controller_closed_on_goes_to_the_next_one() {
        let (answer, seen2) = first_fails_second_answers(TGS_REQ_TAG, true);
        assert!(answer.is_ok());
        assert_eq!(seen2, 1);
    }

    /// An AS-REQ (it carries the pre-authentication) a controller read and closed on is never
    /// sent to a second one.
    #[test]
    fn an_as_request_a_controller_closed_on_never_goes_to_the_next_one() {
        let (answer, seen2) = first_fails_second_answers(0x6a, true);
        assert!(answer.is_err());
        assert_eq!(seen2, 0, "the second controller never saw the AS-REQ");
    }

    /// A wait cut by the absolute deadline, not by the I/O timeout, says the exchange ran out
    /// of time: the system's own words for a timed-out read differ (`EAGAIN` on Linux and
    /// macOS, `WSAETIMEDOUT` on Windows), and a trickling controller's last byte may arrive
    /// just after the deadline or just before.
    #[test]
    fn a_wait_cut_by_the_deadline_says_the_exchange_ran_out_of_time() {
        use std::io::{Read, Write};
        // Silent after the request (`prefix` false), or after the length prefix (true).
        for prefix in [false, true] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for s in l.incoming().flatten() {
                    let mut s = s;
                    let mut msg = [0u8; 64];
                    let _ = s.read(&mut msg);
                    if prefix && s.write_all(&1000u32.to_be_bytes()).is_err() {
                        continue;
                    }
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
            let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)])
                .with_timeouts(Duration::from_millis(500), Duration::from_secs(60))
                .with_exchange_deadline(Duration::from_millis(700));
            let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1, 2, 3])).unwrap_err();
            assert!(format!("{e}").contains("ran out of time"), "prefix {prefix}: {e}");
        }
    }
}

/// A controller's name that resolves first to an address that can't be reached (an IPv6 one
/// on a machine without an IPv6 route): its next address is tried, and answers.
#[test]
fn a_controllers_next_address_is_tried() {
    let connections = Arc::new(StdMutex::new(0usize));
    let port = fake_kdc(vec![0x6b, 1, 2, 3], connections.clone());
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let c = KdcClient::new(vec![("kdc.example.test".to_string(), 88)])
        .with_timeouts(Duration::from_millis(500), Duration::from_millis(800))
        .with_resolver(
            Duration::from_secs(2),
            Arc::new(move |_: &str, _: u16| Ok(vec![SocketAddr::from(([127, 0, 0, 1], closed)), SocketAddr::from(([127, 0, 0, 1], port))])),
        );
    let answer = c.send(&request("tcp://kdc.example.test:88", &[0x6a, 1, 2, 3])).expect("the second address answers");
    assert_eq!(unframed(&answer), &[0x6b, 1, 2, 3]);
    assert_eq!(*connections.lock().unwrap(), 1);
}

/// A confirmed controller that answers every exchange slowly, each within its own deadline,
/// can't hold the sign-in (and the identity's lock) past the deadline of all its exchanges.
#[test]
fn a_slow_controller_cant_hold_the_sign_in_past_its_deadline() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut prefix = [0u8; 4];
            if s.read_exact(&mut prefix).is_err() {
                continue;
            }
            let mut body = vec![0u8; u32::from_be_bytes(prefix) as usize];
            if s.read_exact(&mut body).is_err() {
                continue;
            }
            std::thread::sleep(Duration::from_millis(300));
            let _ = s.write_all(&prefix).and_then(|()| s.write_all(&body));
        }
    });
    let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)])
        .with_timeouts(Duration::from_millis(500), Duration::from_secs(2))
        .with_overall_deadline(Duration::from_millis(700));
    let start = Instant::now();
    let answered: Vec<bool> = (0..6).map(|_| c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1, 2, 3])).is_ok()).collect();
    let held = start.elapsed();
    assert!(held < Duration::from_millis(1500), "held {held:?} past the 700 ms deadline");
    assert!(answered.iter().any(|ok| !ok), "an exchange past the deadline is refused: {answered:?}");
}
