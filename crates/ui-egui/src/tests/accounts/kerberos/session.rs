// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an Exchange account that signs in with this computer's session — the choice in the
//! two account windows (no password, realm or controllers to give), what its troubles say, and
//! nowhere a password to change for it.

use super::*;
use quatrelle_engine::model::SyncStatus;
use quatrelle_engine::model::addr::kerberos::SESSION_SIGN_IN;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1600.0);
const CHOICE: &str = "This computer's session, without a password (Kerberos)";
/// Every problem a sign-in with the session can meet, as the network side names it.
const PROBLEMS: [&str; 8] = ["NoTicket", "NoKdc", "Skew", "Unsupported", "NoServiceName", "AccountLocked", "TicketRefused", "BadAnswer"];

/// The texts drawn once the window has settled.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> String {
    for _ in 0..10 {
        frame_sized(ctx, a, vec![], SIZE);
    }
    let texts = frame_shapes(ctx, a, vec![], SIZE).into_iter().filter_map(|s| match s {
        egui::Shape::Text(t) => Some(t.galley.text().to_string()),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

fn click(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("{label} isn't drawn"));
    click_at(ctx, a, at, 1, SIZE);
}

/// An account kept on this computer's session, its jobs taken.
fn kept(a: &mut MailApp) -> String {
    let p = json!({"email": "ana@example.org", "ews": "https://mail.example.org/EWS/Exchange.asmx", "logonSecurity": "session"});
    let id = a.session.run("account.add", &p).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    id
}

/// Add an email account: the choice made, the password, the realm and the controllers are gone,
/// Connect is ready with the address alone, and a password typed before goes nowhere.
#[test]
fn the_session_asks_for_no_password_realm_or_controllers() {
    if !SESSION_SIGN_IN {
        return;
    }
    let (mut a, dir) = app("session-form");
    let ctx = egui::Context::default();
    let mut d = Dialog::add_account_with("ana@example.org", true);
    if let Dialog::AddAccount(f) = &mut d {
        f.ews = true;
        f.password.0.push_str("typed-before");
    }
    a.ui.dialog = Some(d);
    let texts = drawn(&ctx, &mut a);
    assert!(texts.contains("Password") && texts.contains("Domain controllers, one per line"), "{texts}");
    click(&ctx, &mut a, CHOICE);
    let texts = drawn(&ctx, &mut a);
    for gone in ["Password", "Domain controllers, one per line", "Find the domain controllers"] {
        assert!(!texts.lines().any(|l| l == gone), "{gone} is still there: {texts}");
    }
    assert!(texts.contains("Signs in as whoever opened this computer's session.") && texts.contains("kinit"), "{texts}");
    let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_mut() else { panic!("the Add account window") };
    let p = f.params();
    assert_eq!(p["logonSecurity"], "session");
    for gone in ["password", "kerberosRealm", "kerberosKdcs"] {
        assert!(p.get(gone).is_none(), "{gone} goes with the params");
    }
    f.password.0.clear();
    // Connect answers with the address alone.
    a.session.take_jobs();
    click(&ctx, &mut a, "Connect");
    let asked = matches!(a.ui.dialog.as_ref(), Some(Dialog::AddAccount(f)) if f.check.running(&a.session));
    assert!(asked || a.session.accounts.iter().any(|x| x.config.email == "ana@example.org"), "Connect did nothing");
    let _ = std::fs::remove_dir_all(dir);
}

/// Another choice made after it brings the password back, and its own settings.
#[test]
fn leaving_the_session_brings_the_password_back() {
    let (mut a, dir) = app("session-left");
    let ctx = egui::Context::default();
    let mut d = Dialog::add_account_with("ana@example.org", true);
    if let Dialog::AddAccount(f) = &mut d {
        f.ews = true;
        f.kerberos.session = true;
        f.kerberos.realm = "EXAMPLE.ORG".into();
    }
    a.ui.dialog = Some(d);
    assert!(!drawn(&ctx, &mut a).lines().any(|l| l == "Password"));
    click(&ctx, &mut a, "Kerberos only");
    let texts = drawn(&ctx, &mut a);
    assert!(texts.lines().any(|l| l == "Password") && texts.contains("Domain controllers, one per line"), "{texts}");
    let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_ref() else { panic!("the Add account window") };
    let p = f.params();
    assert_eq!((p["logonSecurity"].as_str(), p["kerberosRealm"].as_str()), (Some("kerberos"), Some("EXAMPLE.ORG")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Server settings: the kept choice is shown; taking the session is checked before it's saved,
/// leaving it isn't (this window has no password to check with: the next connection asks).
#[test]
fn the_settings_window_shows_and_changes_the_choice() {
    // Only where the system lends its ticket can an account be set to it.
    if !SESSION_SIGN_IN {
        return;
    }
    let (mut a, dir) = app("session-edit");
    let ctx = egui::Context::default();
    let id = kept(&mut a);
    let config = a.session.account(&id).unwrap().config.clone();
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&config) else { panic!("the server settings") };
    assert!(e.kerberos.session && !e.sign_in_changed());
    a.ui.dialog = Some(Dialog::EditAccount(e.clone()));
    let texts = drawn(&ctx, &mut a);
    assert!(texts.contains(CHOICE) && !texts.contains("Domain controllers, one per line"), "{texts}");
    e.kerberos.session = false;
    assert!(!e.sign_in_changed(), "nothing to check it with");
    let mut other = config.clone();
    other.kerberos = None;
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&other) else { panic!("the server settings") };
    e.kerberos.session = true;
    assert!(e.sign_in_changed(), "the session is tried before it's kept");
    let _ = std::fs::remove_dir_all(dir);
}

/// Account settings has no « Password… » for it, and its link tries again rather than asking
/// for a password.
#[test]
fn nothing_offers_a_password_for_it() {
    // Only where the system lends its ticket can an account be set to it.
    if !SESSION_SIGN_IN {
        return;
    }
    let (mut a, dir) = app("session-info");
    let ctx = egui::Context::default();
    let id = kept(&mut a);
    crate::tests::open_at(&mut a, crate::backstage::Page::Info, "account");
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.clone());
    }
    let texts = drawn(&ctx, &mut a);
    assert!(texts.contains("Server settings…") && !texts.contains("Password…") && !texts.contains("Sign in again…"), "{texts}");
    a.ui.backstage = None;
    a.session.apply(MailEvent::Status { account: id.clone(), status: SyncStatus::Error { error: "session: NoTicket".into() } });
    a.act(crate::Action::SignInAgain(id));
    assert!(a.ui.dialog.is_none(), "no window to type in");
    let _ = std::fs::remove_dir_all(dir);
}

/// Each problem is said in words, in every language, with what to do: `kinit` stays in the line
/// for a missing ticket on Linux; a few words of it in the status bar. No other error is taken
/// for one of these.
#[test]
fn every_problem_is_said_in_every_language() {
    use crate::i18n::{LANGUAGES, Lang, error, set_current};
    for lang in LANGUAGES.iter() {
        set_current(Lang::from_code(lang.code).unwrap_or(Lang::EN));
        for problem in PROBLEMS {
            let said = error(&format!("session: {problem}"));
            assert!(!said.contains("session: ") && said.chars().count() > 15, "{}: {problem}: {said}", lang.code);
            if problem == "NoTicket" && !cfg!(windows) {
                assert!(said.contains("kinit"), "{}: {said}", lang.code);
            }
            if lang.code != "en" {
                set_current(Lang::EN);
                assert_ne!(said, error(&format!("session: {problem}")), "{}: left in English", lang.code);
                set_current(Lang::from_code(lang.code).unwrap_or(Lang::EN));
            }
        }
    }
    set_current(Lang::EN);
    assert!(crate::dialogs::session_status("session: NoTicket").is_some());
    for other in ["kerberos: NoKdc", "the session: ended", "session: "] {
        assert!(crate::dialogs::session_note(other).is_none(), "{other}");
    }
}
