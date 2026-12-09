// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what the connections to an account's servers showed of their encryption, in File
//! › Info › Account settings.

use quatrelle_engine::model::job::{ServerRole, ServerTls};

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1600.0);

/// What an authority on P-256 means, said under its server's line.
const P256: &str = "An authority in this server's certificate chain has an ECDSA P-256 key. Chrome will stop trusting such authorities on 15 March 2027; Quatrelle still accepts them. The server's administrator can take a certificate from an authority with a P-384 or RSA key.";

/// The texts a frame of Info draws, in order.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    frame_shapes(ctx, a, vec![], SIZE)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

fn server(role: ServerRole, host: &str, port: u16, exchange: &str, p256_authority: bool) -> ServerTls {
    let post_quantum = exchange == "X25519MLKEM768";
    ServerTls { role, host: host.into(), port, exchange: exchange.into(), post_quantum, p256_authority }
}

/// Each server joined since Quatrelle started has its line under the account's: its key
/// exchange protected against future decryption, or classic; an authority on P-256 in its chain
/// is explained under it. Nothing is said before a server is joined.
#[test]
fn the_connections_to_an_accounts_servers_are_said_in_account_settings() {
    let (mut a, _) = app("connections-said");
    let id = a.session.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    let ctx = egui::Context::default();
    crate::tests::open_at(&mut a, crate::backstage::Page::Info, "account");
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.clone());
    }
    for _ in 0..2 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "Account settings"), "{texts:?}");
    assert!(
        !texts.iter().any(|t| t == "Connections since Quatrelle started" || t.contains("key exchange") || t == P256),
        "nothing joined: {texts:?}"
    );

    let servers = vec![
        server(ServerRole::Imap, "imap.example.org", 993, "X25519MLKEM768", false),
        server(ServerRole::Smtp, "smtp.example.org", 465, "X25519", true),
        server(ServerRole::Sieve, "imap.example.org", 4190, "", false),
    ];
    a.session.apply(MailEvent::Connections { account: id.clone(), servers });
    let texts = drawn(&ctx, &mut a);
    let at = |line: &str| texts.iter().position(|t| t == line);
    assert!(at("Connections since Quatrelle started").is_some(), "{texts:?}");
    assert!(at("imap.example.org (IMAP): connection protected against future decryption (X25519MLKEM768 key exchange)").is_some(), "{texts:?}");
    let smtp = at("smtp.example.org (SMTP): classic key exchange (X25519)");
    assert!(smtp.is_some(), "{texts:?}");
    assert!(at("imap.example.org (ManageSieve): classic key exchange").is_some(), "{texts:?}");
    assert_eq!(texts.iter().filter(|t| *t == P256).count(), 1, "{texts:?}");
    assert_eq!(at(P256), smtp.map(|i| i + 1), "under its server's line: {texts:?}");

    // In French.
    a.ui.language = "fr".into();
    crate::i18n::set_current(crate::i18n::Lang::from_code("fr").unwrap());
    let texts = drawn(&ctx, &mut a);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    a.ui.language = "en".into();
    for line in [
        "Connexions depuis le démarrage de Quatrelle",
        "imap.example.org (IMAP) : connexion protégée contre le déchiffrement futur (échange de clés X25519MLKEM768)",
        "smtp.example.org (SMTP) : échange de clés classique (X25519)",
        "imap.example.org (ManageSieve) : échange de clés classique",
    ] {
        assert!(texts.iter().any(|t| t == line), "{line}: {texts:?}");
    }
    assert!(texts.iter().any(|t| t.starts_with("Une autorité de la chaîne de certificats de ce serveur a une clé ECDSA P-256.")), "{texts:?}");
}
