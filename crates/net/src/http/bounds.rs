// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a request's connections may go, judged at each one: the first and every redirect's.

use super::*;

/// Where a request's connections may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bounds {
    /// Wherever its names resolve ([`send`]).
    Anywhere,
    /// The internet only ([`send_public`]).
    Internet,
    /// Anywhere over https; in the clear, this computer and the private networks only
    /// ([`send_private_in_clear`]).
    PrivateInClear,
}

impl Bounds {
    /// Where a connection to `url` may go.
    pub(super) fn reach(self, url: &Url) -> stream::Reach {
        match self {
            Bounds::Anywhere => stream::Reach::Anywhere,
            Bounds::Internet => stream::Reach::Internet,
            Bounds::PrivateInClear if url.https => stream::Reach::Anywhere,
            Bounds::PrivateInClear => stream::Reach::PrivateNetwork,
        }
    }
}

/// [`send`] where an `http://` address, every redirect's included, reaches only this computer or
/// a private network: one that resolves to the internet is refused before anything is sent
/// ([`quatrelle_model::addr::private_network::PUBLIC_IN_CLEAR`]), and the connection goes to the
/// address checked. `https://` goes anywhere. For a server whose words mustn't cross the
/// internet unencrypted: the language model's, which is sent the text of messages and a key.
pub fn send_private_in_clear(req: &Request) -> Result<Response> {
    send_to(req, Bounds::PrivateInClear, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the clear, the private network; over https, anywhere; the other bounds as they were.
    #[test]
    fn in_the_clear_only_the_private_network() {
        let at = |u: &str| Url::parse(u).unwrap();
        assert_eq!(Bounds::PrivateInClear.reach(&at("http://10.0.0.5:11434/v1")), stream::Reach::PrivateNetwork);
        assert_eq!(Bounds::PrivateInClear.reach(&at("HTTP://llm.example.com/v1")), stream::Reach::PrivateNetwork);
        assert_eq!(Bounds::PrivateInClear.reach(&at("https://llm.example.com/v1")), stream::Reach::Anywhere);
        assert_eq!(Bounds::Anywhere.reach(&at("http://203.0.113.5/")), stream::Reach::Anywhere);
        assert_eq!(Bounds::Internet.reach(&at("https://203.0.113.5/")), stream::Reach::Internet);
    }
}
