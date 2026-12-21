// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which addresses are on this computer or a private network: the only places a server set to be
//! reached in the clear (`http://`) may be, so what is sent to it never crosses the internet
//! unencrypted. The language model's server is one: the text of the messages asked about and its
//! key go to it.

use std::net::IpAddr;

/// Why a server set to be reached in the clear (`http://`) wasn't: its address is on the
/// internet, where what is sent to it (the text of messages, a key) could be read on the way.
/// Said in full, free of `: `, so the interface says it in its language.
pub const PUBLIC_IN_CLEAR: &str = "this address is on the internet and starts with http://, so what is sent to it would cross the internet unencrypted; nothing was sent. Use its https:// address, or a server on this computer or its network";

/// Whether `ip` is on this computer or a private network: loopback (127.0.0.0/8, `::1`), private
/// (10/8, 172.16/12, 192.168/16, the shared 100.64/10), link-local (169.254/16, fe80::/10) or
/// unique local (fc00::/7). An IPv4 address written as IPv6 (`::ffff:a.b.c.d`) is judged as
/// itself. Anything else is public.
pub fn is_private_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            let loopback = a == 127;
            let private = a == 10 || (a == 172 && (b & 0xf0) == 16) || (a == 192 && b == 168);
            let shared = a == 100 && (b & 0xc0) == 64;
            let link_local = a == 169 && b == 254;
            loopback || private || shared || link_local
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_network(IpAddr::V4(v4));
            }
            let [first, ..] = v6.segments();
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Whether `url` goes in the clear (`http://`) to an IP address written in it that is public:
/// refused as soon as it's set. A name isn't judged here: what it resolves to is, when Quatrelle
/// connects (the network layer, the guard that counts).
pub fn public_in_clear(url: &str) -> bool {
    let url = url.trim();
    let plain = url.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("http://"));
    if !plain {
        return false;
    }
    let Some(host) = super::trust::url_host(url) else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.parse::<IpAddr>().is_ok_and(|ip| !is_private_network(ip))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private(ip: &str) -> bool {
        is_private_network(ip.parse().unwrap())
    }

    /// The owner's list (1.12) and nothing more: each block, and the addresses just outside it.
    #[test]
    fn only_this_computer_and_the_private_networks_are_private() {
        for ip in [
            "127.0.0.1",
            "127.255.255.254",
            "::1",
            "10.0.0.1",
            "10.255.255.255",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.0.10",
            "192.168.255.255",
            "100.64.0.1",
            "100.127.255.254",
            "169.254.1.1",
            "fe80::1",
            "febf::1",
            "fc00::1",
            "fd12:3456::1",
            "::ffff:10.1.2.3",
            "::ffff:192.168.1.1",
            "::ffff:127.0.0.1",
        ] {
            assert!(private(ip), "{ip} is on a private network");
        }
        for ip in [
            "203.0.113.5",
            "198.51.100.7",
            "192.0.2.1",
            "172.15.255.255",
            "172.32.0.1",
            "100.63.255.255",
            "100.128.0.1",
            "169.253.1.1",
            "192.169.0.1",
            "11.0.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "2001:db8::5",
            "3fff::1",
            "fec0::1",
            "fe7f::1",
            "fe00::1",
            "::",
            "ff02::1",
            "::ffff:203.0.113.5",
            "::ffff:198.51.100.7",
        ] {
            assert!(!private(ip), "{ip} is public");
        }
    }

    /// The engine's early refusal: `http://` to a public IP written in the address. A name, a
    /// private address and `https://` are left to the network layer (or allowed).
    #[test]
    fn a_public_address_in_the_clear_is_seen_in_the_url() {
        for url in [
            "http://203.0.113.5/v1",
            " HTTP://203.0.113.5:8080/v1 ",
            "http://[2001:db8::5]/v1",
            "http://[::ffff:203.0.113.5]:11434/v1",
            "http://user@203.0.113.5/v1",
        ] {
            assert!(public_in_clear(url), "{url}");
        }
        for url in [
            "https://203.0.113.5/v1",
            "http://10.0.0.5:11434/v1",
            "http://192.168.1.20/v1",
            "http://127.0.0.1:11434/v1",
            "http://[::1]:11434/v1",
            "http://[fd00::5]/v1",
            "http://localhost:11434/v1",
            "http://llm.example.com/v1",
            "",
            "ftp://203.0.113.5/",
        ] {
            assert!(!public_in_clear(url), "{url}");
        }
    }
}
