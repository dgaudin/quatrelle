// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a connection may go, judged on the addresses its server's name resolves to: the ones
//! then connected to, never a second answer of the DNS (which could name another place).

use super::*;

use quatrelle_model::addr::private_network::{PUBLIC_IN_CLEAR, is_private_network};

/// Where a connection may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Wherever the name resolves.
    Anywhere,
    /// The internet only ([`is_public`]): what a message makes Quatrelle fetch never reaches this
    /// computer or its network.
    Internet,
    /// This computer and the private networks only ([`is_private_network`]): a server reached in
    /// the clear, so what is sent to it never crosses the internet unencrypted.
    PrivateNetwork,
}

/// The most addresses a name's answer is read for.
const MAX_ADDRESSES: usize = 64;

/// The addresses `host` resolves to: the system's resolver, or in a test the ones it gave
/// ([`resolve_in_test`]), the DNS never asked for them.
pub(super) fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>> {
    #[cfg(test)]
    if let Some(ips) = NAMES.with(|n| n.borrow().iter().find(|(h, _)| h.eq_ignore_ascii_case(host)).map(|(_, ips)| ips.clone())) {
        return Ok(ips.into_iter().take(MAX_ADDRESSES).map(|ip| SocketAddr::new(ip, port)).collect());
    }
    // A name that doesn't resolve is almost always a mistyped or guessed server name.
    let addrs = (host, port).to_socket_addrs().map_err(|e| no_such_server(host, &e))?;
    Ok(addrs.take(MAX_ADDRESSES).collect())
}

/// Of the addresses `host` resolved to, the ones `reach` lets a connection go to; a refusal when
/// it had some and none is let.
pub(super) fn reachable(host: &str, found: Vec<SocketAddr>, reach: Reach) -> Result<Vec<SocketAddr>> {
    let lets = |a: &SocketAddr| match reach {
        Reach::Anywhere => true,
        Reach::Internet => is_public(a.ip()),
        Reach::PrivateNetwork => is_private_network(a.ip()),
    };
    let had = !found.is_empty();
    let kept: Vec<SocketAddr> = found.into_iter().filter(lets).collect();
    if had && kept.is_empty() {
        return Err(match reach {
            Reach::PrivateNetwork => NetError::Refused(PUBLIC_IN_CLEAR.into()),
            Reach::Internet | Reach::Anywhere => {
                NetError::Protocol(format!("{host} is on this computer or its network: only addresses on the internet are fetched"))
            }
        });
    }
    Ok(kept)
}

#[cfg(test)]
thread_local! {
    /// The names this test thread resolves itself, and to what ([`resolve_in_test`]).
    static NAMES: std::cell::RefCell<Vec<(String, Vec<std::net::IpAddr>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// From now on, on this test's thread, `host` resolves to `ips` without the DNS being asked.
#[cfg(test)]
pub(crate) fn resolve_in_test(host: &str, ips: &[std::net::IpAddr]) {
    NAMES.with(|n| {
        let mut n = n.borrow_mut();
        n.retain(|(h, _)| !h.eq_ignore_ascii_case(host));
        n.push((host.to_string(), ips.to_vec()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ips: &[&str]) -> Vec<SocketAddr> {
        ips.iter().map(|ip| SocketAddr::new(ip.parse().unwrap(), 80)).collect()
    }

    /// In the clear: the private network's addresses are kept (10.x, a name inside), the
    /// internet's dropped, and a name with only those is refused in words, before any connection.
    #[test]
    fn in_the_clear_only_the_private_network_is_reached() {
        let kept = reachable("llm.example.org", at(&["10.1.2.3"]), Reach::PrivateNetwork).unwrap();
        assert_eq!(kept, at(&["10.1.2.3"]));
        let kept = reachable("llm.example.org", at(&["203.0.113.5", "192.168.1.20", "fd00::5"]), Reach::PrivateNetwork).unwrap();
        assert_eq!(kept, at(&["192.168.1.20", "fd00::5"]), "only the checked addresses are connected to");
        let e = reachable("llm.example.org", at(&["203.0.113.5", "2001:db8::5"]), Reach::PrivateNetwork).unwrap_err();
        assert!(matches!(&e, NetError::Refused(m) if m == PUBLIC_IN_CLEAR), "{e}");
        // The other ways are as they were.
        assert_eq!(reachable("x.example.org", at(&["203.0.113.5"]), Reach::Anywhere).unwrap(), at(&["203.0.113.5"]));
        assert!(reachable("x.example.org", at(&["10.1.2.3"]), Reach::Internet).is_err());
    }

    /// A test's name resolves to what the test said, on its thread only.
    #[test]
    fn a_test_resolves_its_own_names() {
        resolve_in_test("llm.example.com", &["203.0.113.5".parse().unwrap()]);
        assert_eq!(resolve("LLM.example.com", 8080).unwrap(), vec![SocketAddr::new("203.0.113.5".parse().unwrap(), 8080)]);
        let elsewhere = std::thread::spawn(|| NAMES.with(|n| n.borrow().len())).join().unwrap();
        assert_eq!(elsewhere, 0, "another thread's names are its own");
    }
}
