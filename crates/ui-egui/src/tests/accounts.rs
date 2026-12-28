// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the account forms, the File page and its options.

use super::*;

mod archiving;
mod automatic_replies;
pub(super) mod checking;
mod connections;
mod importing;
mod kerberos;
mod nextcloud;
pub(super) mod oidc;
mod pgp;
mod read_receipts;
mod recovering;
mod sections;
mod sending_off;
mod settings;
pub(super) mod shared_mailboxes;
mod trust;

#[test]
fn the_account_form_adds_exchange_accounts() {
    let (mut a, dir) = app("graph-form");
    let p = match graph_form() {
        Dialog::AddAccount(f) => f.params(),
        _ => serde_json::Value::Null,
    };
    assert_eq!((p["graph"].clone(), p.get("password")), (serde_json::json!(true), None), "Microsoft sign-in, no password");
    a.session.oauth_available = vec!["microsoft".into()];
    let mut p = p;
    p["oauth"] = serde_json::json!("microsoft");
    a.act(crate::Action::Submit("account.add", p));
    let added = a.session.accounts.iter().find(|x| x.config.email == "ana@contoso.example").unwrap();
    assert!(added.config.graph.is_some() && added.config.oauth.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Microsoft 365: a domain whose mail is at Exchange Online is proposed through Graph when its
/// settings come back; the organisation's own app registration (client ID and tenant) goes with
/// the account — which is added though this copy has no sign-in built in — and the account's
/// settings dialog shows and changes it.
#[test]
fn microsoft_365_domains_are_proposed_through_graph_with_their_own_registration() {
    let (mut a, dir) = app("m365");
    let ctx = egui::Context::default();
    a.ui.dialog = Some(Dialog::add_account_with("zoe@contoso.example", true));
    frame(&ctx, &mut a, vec![]);
    let mut c = quatrelle_engine::model::AccountConfig::guess("zoe@contoso.example");
    c.graph = Some(quatrelle_engine::model::GRAPH_URL.into());
    c.oauth = Some("microsoft".into());
    a.session.apply(MailEvent::Discovered {
        email: "zoe@contoso.example".into(),
        config: Some(Box::new(c)),
        source: "Microsoft 365".into(),
        unverified: false,
    });
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AddAccount(f)) = a.ui.dialog.as_mut() else { panic!("the Add account dialog") };
    assert!(f.graph, "proposed through Graph");
    assert!(f.signs_in_with_microsoft());
    f.client_id = " 11111111-2222-3333-4444-555555555555 ".into();
    f.tenant = "contoso.onmicrosoft.com".into();
    let p = f.params();
    assert_eq!(
        (p["graph"].as_bool(), p["oauthClientId"].as_str(), p["oauthTenant"].as_str()),
        (Some(true), Some("11111111-2222-3333-4444-555555555555"), Some("contoso.onmicrosoft.com"))
    );
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Submit("account.add", p));
    assert!(a.ui.dialog.is_none(), "added, though no sign-in is built in: it brings its own");
    let config = a.session.accounts.iter().find(|x| x.config.email == "zoe@contoso.example").unwrap().config.clone();
    assert_eq!(config.oauth_tenant.as_deref(), Some("contoso.onmicrosoft.com"));
    // Its settings show the registration, and change it.
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&config) else { panic!("the server settings") };
    assert_eq!((e.oauth.as_deref(), e.client_id.as_str()), (Some("microsoft"), "11111111-2222-3333-4444-555555555555"));
    e.tenant = "organizations".into();
    a.ui.dialog = Some(Dialog::EditAccount(e.clone()));
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Submit("account.update", e.params()));
    let config = a.session.account(&config.id).unwrap().config.clone();
    assert_eq!((config.oauth_client_id.is_some(), config.oauth_tenant.as_deref()), (true, Some("organizations")));
    // An IMAP account of Microsoft's can give one too; a plain one has nowhere to.
    let mut f = crate::dialogs::AccountForm { email: "zoe@outlook.example".into(), ..Default::default() };
    f.guess();
    assert!(f.signs_in_with_microsoft());
    assert!(f.params().get("oauthClientId").is_none(), "none given: nothing sent");
    f.email = "zoe@studio.example".into();
    f.guess();
    assert!(!f.signs_in_with_microsoft());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_file_page_shows_accounts_replies_space_and_options() {
    let (mut a, dir) = app("backstage");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    backstage_tour(&mut a, &ctx);
    // A server account: its automatic replies are asked for once, and shown when they arrive.
    let id = a.session.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.take_jobs();
    a.act(crate::Action::Backstage(crate::backstage::Page::Info));
    if let Some(b) = a.ui.backstage.as_mut() {
        b.account = Some(id.clone());
    }
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.session.account(&id).unwrap().vacation, quatrelle_engine::VacationState::Loading), "asked the server");
    a.session.apply(quatrelle_engine::model::Event::Vacation {
        account: id.clone(),
        vacation: Some(quatrelle_engine::model::job::Vacation {
            enabled: true,
            text: "Away".into(),
            until: Some("2026-10-20".into()),
            ..Default::default()
        }),
        error: None,
    });
    a.session.apply(quatrelle_engine::model::Event::Quota { account: id.clone(), used: 3 << 30, limit: 15 << 30 });
    frame(&ctx, &mut a, vec![]);
    // The replies dialog saves through the command; bad dates are reported in it.
    let mut d = Dialog::vacation(&id, &Default::default(), false, false, &Default::default());
    if let Dialog::Vacation(f) = &mut d {
        f.enabled = true;
        f.text = "Back Monday".into();
        f.dated = true;
        f.until = "20 October".into();
    }
    a.ui.dialog = Some(d);
    let p = match &a.ui.dialog {
        Some(Dialog::Vacation(f)) => f.params(),
        _ => serde_json::Value::Null,
    };
    a.act(crate::Action::Submit("account.setVacation", p));
    assert!(matches!(&a.ui.dialog, Some(Dialog::Vacation(f)) if f.error.as_deref().is_some_and(|e| e.contains("not a date"))));
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    // Escape leaves the File page too.
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(a.ui.backstage.is_none() && a.ui.dialog.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_account_form_adds_jmap_accounts() {
    let (mut a, dir) = app("jmap-form");
    let p = match jmap_form() {
        Dialog::AddAccount(f) => f.params(),
        _ => serde_json::Value::Null,
    };
    assert_eq!(p["jmap"], "https://api.fastmail.example/jmap/session");
    assert!(p.get("imapHost").is_none(), "no IMAP servers for a JMAP account");
    a.act(crate::Action::Submit("account.add", p));
    let added = a.session.accounts.iter().find(|x| x.config.email == "zoe@fastmail.example").unwrap();
    assert!(added.config.jmap.is_some() && !added.is_local());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_account_form_adds_pop_accounts_with_their_old_data_file() {
    let (mut a, dir) = app("pop-form");
    let p = match pop_form() {
        Dialog::AddAccount(f) => f.params(),
        _ => serde_json::Value::Null,
    };
    assert_eq!((p["pop"].clone(), p["popHost"].clone(), p["popPort"].clone()), (json!(true), json!("pop.example.org"), json!(995)));
    assert_eq!((p["popDelete"].clone(), p["pst"].clone()), (json!(false), json!("C:/Mail/old.pst")), "a copy stays on the server");
    assert_eq!((p["popKeepDays"].clone(), p["popDeleteWithTrash"].clone()), (json!(14), json!(false)), "for 14 days, as Outlook's default");
    assert!(p.get("imapHost").is_none(), "no IMAP server for a POP account");
    a.act(crate::Action::Submit("account.add", p));
    let added = a.session.accounts.iter().find(|x| x.config.email == "ana@example.org").unwrap();
    assert!(added.config.pop.is_some() && !added.is_local());
    assert_eq!(added.config.pop_keep_days, Some(14));
    // Its server settings edit the POP server, and when the server's copy goes.
    let Dialog::EditAccount(mut e) = Dialog::edit_account(&added.config) else { panic!() };
    assert_eq!(e.params()["popHost"], "pop.example.org");
    (e.pop_keep.for_days, e.pop_keep.until_deleted) = (false, true);
    assert_eq!((e.params()["popKeepDays"].clone(), e.params()["popDeleteWithTrash"].clone()), (json!(0), json!(true)));
    e.pop_keep.keep = false;
    assert_eq!((e.params()["popDelete"].clone(), e.params()["popDeleteWithTrash"].clone()), (json!(true), json!(false)));
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #353: the server settings of an IMAP account have its root folder path (Outlook's Root
/// folder path), sent with the rest; empty: INBOX when every folder is under it.
#[test]
fn the_server_settings_carry_the_root_folder_path() {
    let mut c = quatrelle_engine::model::AccountConfig::guess("zoe@example.org");
    c.id = "a1".into();
    c.root_folder = Some("INBOX.".into());
    let Dialog::EditAccount(mut f) = Dialog::edit_account(&c) else { panic!("the server settings") };
    assert_eq!(f.root_folder, "INBOX.");
    assert_eq!(f.params()["rootFolder"], "INBOX.");
    f.root_folder = String::new();
    assert_eq!(f.params()["rootFolder"], "");
}

/// Issue #1: a shared mailbox is a mailbox of its own in the folder pane, after the account's
/// folders, open or collapsed (its unread mail then beside its name); a special folder under the
/// server's own name draws as it is.
#[test]
fn a_shared_mailbox_draws_as_a_mailbox_of_its_own() {
    use quatrelle_engine::model::{Folder, FolderRole};
    let (mut a, dir) = app("shared-mailbox");
    let mut folders = a.session.account("sample").unwrap().folders.clone();
    if let Some(inbox) = folders.iter_mut().find(|f| f.role == FolderRole::Inbox) {
        inbox.name = Some("Postvak IN".into());
    }
    let shared = |path: &str, role: FolderRole, unread: u32| Folder {
        account: "sample".into(),
        path: path.into(),
        delimiter: Some('/'),
        selectable: true,
        unread,
        mailbox: Some("test@studio.example".into()),
        mailbox_role: role,
        ..Default::default()
    };
    folders.push(shared("Test Grommunio/Postvak IN", FolderRole::Inbox, 3));
    folders.push(shared("Test Grommunio", FolderRole::Other, 0));
    folders.push(shared("Test Grommunio/Postvak IN/Orders", FolderRole::Other, 0));
    a.session.apply(MailEvent::Folders { account: "sample".into(), folders });
    let paths: Vec<String> = a.session.account("sample").unwrap().folders.iter().map(|f| f.path.clone()).collect();
    assert_eq!(&paths[paths.len() - 3..], ["Test Grommunio", "Test Grommunio/Postvak IN", "Test Grommunio/Postvak IN/Orders"]);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("folder.open", json!({"account": "sample", "folder": "Test Grommunio/Postvak IN"}));
    frame(&ctx, &mut a, vec![]);
    // In Favorites it says whose Inbox it is.
    a.run("folder.favorite", json!({"account": "sample", "folder": "Test Grommunio/Postvak IN", "on": true}));
    a.run("view.collapse", json!({"key": "folder:sample/Test Grommunio"}));
    frame(&ctx, &mut a, vec![]);
    let e = a.session.run("folder.rename", &json!({"account": "sample", "folder": "Test Grommunio/Postvak IN", "name": "X"})).unwrap_err();
    assert!(e.to_string().contains("can't be renamed"), "{e}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #3: Server settings show the outgoing server's own sign-in; left alone, its kept
/// password stays (none is sent), and turned off it goes back to the incoming server's.
#[test]
fn server_settings_keep_the_outgoing_servers_own_sign_in() {
    let mut c = quatrelle_engine::model::AccountConfig::guess("zoe@example.org");
    c.id = "a1".into();
    c.smtp_username = Some("relay-user".into());
    let Dialog::EditAccount(mut f) = Dialog::edit_account(&c) else { panic!("the server settings") };
    assert!(f.smtp_sign_in.own && f.smtp_sign_in.kept);
    let p = f.params();
    assert_eq!(p["smtpUsername"], "relay-user");
    assert!(p.get("smtpPassword").is_none(), "the kept password stays");
    f.smtp_sign_in.password = "new".into();
    assert_eq!(f.params()["smtpPassword"], "new");
    f.smtp_sign_in.own = false;
    assert!(f.params()["smtpUsername"].is_null());
}

/// Issue #4: online only, from the account forms and File › Options. Added with it ticked (on
/// from the start when portable), the account's mail is kept in memory; Options lists a switch
/// for each account that can be online only (not the sample mailbox), and Account settings keeps it.
#[test]
fn an_account_is_kept_online_only_from_the_forms() {
    let (mut a, dir) = app("online-only");
    let ctx = egui::Context::default();
    a.session.portable = true;
    a.ui.dialog = Some(Dialog::add_account_with("zoe@example.org", false));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let mut p = match &mut a.ui.dialog {
        Some(Dialog::AddAccount(f)) => {
            assert_eq!(f.online_only, Some(true), "ticked when portable");
            f.password = "pw".into();
            f.params()
        }
        _ => serde_json::Value::Null,
    };
    assert_eq!(p["onlineOnly"], json!(true));
    p["imapHost"] = json!("mail.example.org");
    a.act(crate::Action::Submit("account.add", p));
    let id = a.session.accounts.iter().find(|x| x.config.email == "zoe@example.org").map(|x| x.config.id.clone()).unwrap();
    assert!(a.session.store.as_ref().unwrap().is_online_only(&id));

    // File › Options and Info draw it; the switch turns it off.
    crate::tests::backstage_tour(&mut a, &ctx);
    a.act(crate::Action::Run("account.onlineOnly", json!({"account": id, "on": false})));
    assert!(!a.session.store.as_ref().unwrap().is_online_only(&id));

    // Account settings: the box is as the account is; ticked and saved, it's online only again.
    let config = a.session.account(&id).unwrap().config.clone();
    let mut d = Dialog::edit_account(&config);
    let p = match &mut d {
        Dialog::EditAccount(f) => {
            assert!(!f.online_only);
            f.online_only = true;
            f.params()
        }
        _ => serde_json::Value::Null,
    };
    a.ui.dialog = Some(d);
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Submit("account.update", p));
    assert!(a.session.store.as_ref().unwrap().is_online_only(&id));
    // Not portable: a new account isn't, unless asked.
    a.session.portable = false;
    a.ui.dialog = Some(Dialog::add_account_with("ana@example.org", false));
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(&a.ui.dialog, Some(Dialog::AddAccount(f)) if f.online_only == Some(false) && f.params().get("onlineOnly").is_none()));
    let _ = std::fs::remove_dir_all(dir);
}

/// Folder Size: each side is drawn while it's asked for, then as it comes in (the server's with
/// the mailbox's limits), sorted by a heading, and asked again by Refresh.
#[test]
fn folder_size_shows_each_side_as_it_comes_in() {
    use quatrelle_engine::model::{Event, FolderSize, Job, MailboxQuota};
    let (mut a, dir) = app("folder-size");
    let ctx = egui::Context::default();
    let id = a
        .session
        .run("account.add", &json!({"email": "riley@contoso.example", "ews": "mail.contoso.example", "username": "CONTOSO\\riley", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.take_jobs();
    a.session.run("account.folderSizes", &json!({"account": id})).unwrap();
    a.ui.dialog = Some(Dialog::folder_size(&a.session, &id));
    assert!(matches!(a.ui.dialog, Some(Dialog::FolderSize { server: true, .. })), "an account with a server opens on its side");
    frame(&ctx, &mut a, vec![]);
    let f = |path: &[&str], size: u64| FolderSize { path: path.iter().map(|p| p.to_string()).collect(), size, items: 3, folder: None };
    let folders = vec![f(&["Boîte de réception"], 3 << 30), f(&["Boîte de réception", "Projets"], 1 << 30), f(&["Calendrier"], 5 << 20)];
    let quota = MailboxQuota { warning: 9 << 30, send: 19 << 29, receive: 10 << 30 };
    a.session.apply(Event::FolderSizes { account: id.clone(), server: true, folders, quota: Some(quota), error: None });
    frame(&ctx, &mut a, vec![]);
    if let Some(Dialog::FolderSize { server, sort, .. }) = &mut a.ui.dialog {
        *sort = crate::dialogs::SizeSort::Total;
        *server = false;
    }
    frame(&ctx, &mut a, vec![]);
    a.session.apply(Event::FolderSizes { account: id.clone(), server: false, folders: Vec::new(), quota: None, error: Some("damaged".into()) });
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_some(), "still open");
    a.session.take_jobs();
    a.act(crate::Action::Run("account.folderSizes", json!({"account": id})));
    assert!(a.session.take_jobs().contains(&Job::ServerFolderSizes { account: id.clone() }), "Refresh asks again");
    let _ = std::fs::remove_dir_all(dir);
}

/// A dozen accounts waiting for their password: the status bar shows as many as fit and "+N"
/// for the rest, never over "Items" and "Unread" on its left (they ran over them).
#[test]
fn many_accounts_waiting_dont_cover_the_counts() {
    let (mut a, dir) = app("status-many");
    let ctx = egui::Context::default();
    for n in 0..12 {
        let c = quatrelle_engine::model::AccountConfig::guess(&format!("waiting{n}@studio.example"));
        a.session.add_account(c, None).unwrap();
    }
    let ids: Vec<String> = a.session.accounts.iter().filter(|x| x.config.email.starts_with("waiting")).map(|x| x.config.id.clone()).collect();
    assert_eq!(ids.len(), 12);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), ..Default::default() };
    let mut texts = Vec::new();
    for _ in 0..3 {
        for id in &ids {
            a.session.apply(MailEvent::Status { account: id.clone(), status: SyncStatus::NeedsPassword { error: String::new() } });
        }
        let mut out = ctx.run_ui(input.clone(), |ui| a.ui(ui));
        out.textures_delta.clear();
        texts = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.pos.y > 675.0 => Some((t.galley.job.text.clone(), t.pos.x, t.pos.x + t.galley.size().x)),
                _ => None,
            })
            .collect();
    }
    let counts_end = texts.iter().filter(|(s, ..)| s.starts_with("Items") || s.starts_with("Unread")).map(|(_, _, r)| *r).fold(0.0, f32::max);
    let waiting: Vec<_> = texts.iter().filter(|(s, ..)| s.contains("waiting") && s.contains(':') || s.starts_with('+')).collect();
    assert!(counts_end > 0.0, "{texts:?}");
    assert!(waiting.iter().any(|(s, ..)| s.starts_with('+')), "the rest as +N: {texts:?}");
    assert!(waiting.iter().all(|(_, l, _)| *l > counts_end), "nothing over the counts: {texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// On the File page, a row's buttons stay beside its words, never over them, whatever the
/// language: in French the data file's three buttons were drawn over « Conservé sur cet
/// ordinateur » and its path, and widened their card past the others.
#[test]
fn the_file_pages_buttons_never_cover_their_words() {
    let (mut a, dir) = app("file-page-fr");
    let ctx = egui::Context::default();
    a.ui.language = "fr".into();
    crate::tests::open_at(&mut a, crate::backstage::Page::Info, "mailbox");
    let size = egui::vec2(1100.0, 2400.0);
    for _ in 0..10 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let drawn: Vec<(String, egui::Rect)> = frame_shapes(&ctx, &mut a, vec![], size)
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) if !t.galley.text().trim().is_empty() => {
                Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2())))
            }
            _ => None,
        })
        .collect();
    // The buttons that went under their words stay right under them (centred in the page's
    // height, they were 700 points further down).
    let at = |text: &str| drawn.iter().find(|(t, _)| t == text).map(|(_, r)| *r);
    let (Some(words), Some(button)) = (at("Sur cet ordinateur"), at("Compacter maintenant")) else { panic!("the data file's row") };
    assert!(button.min.y > words.min.y && button.min.y - words.min.y < 100.0, "{words:?} {button:?}");
    let texts: Vec<egui::Rect> = drawn.iter().map(|(_, r)| r.shrink(1.0)).collect();
    assert!(texts.len() > 20, "{} texts", texts.len());
    for (i, x) in texts.iter().enumerate() {
        for y in texts.iter().skip(i + 1) {
            assert!(!x.intersects(*y), "words over words: {x:?} and {y:?}");
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Privacy chooses when pictures from the web load: from the people known at
/// first, always in two clicks (an Outlook set so loads them all, 27/10).
#[test]
fn the_options_choose_when_pictures_load() {
    let (mut a, dir) = app("options-pictures");
    let ctx = egui::Context::default();
    crate::tests::open_at(&mut a, crate::backstage::Page::Options, "security");
    let size = egui::vec2(1100.0, 4600.0);
    let now = settled_text_at(&ctx, &mut a, "From my contacts and the senders I trust", size).expect("the setting, as at first");
    click_at(&ctx, &mut a, now, 1, size);
    let always = settled_text_at(&ctx, &mut a, "Always", size).expect("its choices");
    click_at(&ctx, &mut a, always, 1, size);
    frame_sized(&ctx, &mut a, vec![], size);
    assert_eq!(a.session.prefs.pictures, quatrelle_engine::PictureLoading::Always);
    let _ = std::fs::remove_dir_all(dir);
}

/// A POP account's Server settings warn when its POP or SMTP server has no encryption, as
/// adding the account does, and stay quiet when both are encrypted.
#[test]
fn a_pop_accounts_server_settings_warn_without_encryption() {
    use quatrelle_engine::model::{AccountConfig, Security, ServerConfig};
    let (mut a, dir) = app("pop-settings-clear");
    let ctx = egui::Context::default();
    let draw = |a: &mut MailApp, pop: Security, smtp: Security| {
        let mut config = AccountConfig::guess("ana@example.org");
        config.pop = Some(ServerConfig { host: "pop.example.org".into(), port: 995, security: pop });
        config.smtp = ServerConfig { host: "smtp.example.org".into(), port: 25, security: smtp };
        a.ui.dialog = Some(Dialog::edit_account(&config));
        let mut drawn = String::new();
        for _ in 0..20 {
            drawn = frame_shapes(&ctx, a, vec![], egui::vec2(1280.0, 1400.0))
                .iter()
                .filter_map(|s| match s {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            if drawn.contains("Without encryption your password travels in the clear") {
                break;
            }
        }
        drawn
    };
    let warning = "Without encryption your password travels in the clear";
    assert!(draw(&mut a, Security::Tls, Security::None).contains(warning), "SMTP in the clear");
    assert!(draw(&mut a, Security::None, Security::Tls).contains(warning), "POP in the clear");
    assert!(!draw(&mut a, Security::Tls, Security::Tls).contains(warning), "both encrypted");
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #466: an account added from the form says so, and its Inbox opens (the window just
/// closed before, saying nothing).
#[test]
fn an_account_added_says_so_and_opens_its_inbox() {
    let (mut a, dir) = app("account-added-notice");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Submit("account.add", json!({"email": "zoe@example.org", "password": "pw"})));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.notices.iter().any(|n| n.text == "Account added: zoe@example.org" && !n.error), "{:?}", a.session.notices);
    let id = a.session.accounts.iter().find(|x| x.config.email == "zoe@example.org").map(|x| x.config.id.clone()).unwrap();
    assert_eq!(&a.session.view, &quatrelle_engine::View::Folder { account: id, folder: "INBOX".into() }, "its Inbox opens");
    let _ = std::fs::remove_dir_all(dir);
}

/// Every box a password, a passphrase, a PIN or a key is typed in keeps nothing of it in its undo
/// history once drawn: the account's (Add, Sign in again, its outgoing server's), a certificate's,
/// a smart card's, OpenPGP's, Nextcloud's, and on the File page the assistant's key and Webex's
/// client secret.
#[test]
fn no_secrets_box_keeps_what_was_typed_in_its_history() {
    use crate::look::secret_box::tests::{TYPED, held};
    use quatrelle_engine::model::Secret;
    let (mut a, dir) = app("secret-boxes");
    let account = sample::SAMPLE_ACCOUNT.to_string();
    let typed = || Secret::from(TYPED);
    let mut add = Dialog::add_account_with("zoe@example.org", true);
    if let Dialog::AddAccount(f) = &mut add {
        f.password = typed();
        f.smtp_sign_in.own = true;
        f.smtp_sign_in.password = typed();
    }
    let config = a.session.account(&account).map(|x| x.config.clone()).expect("the sample account");
    let mut nextcloud = Dialog::nextcloud_password(&config);
    if let Dialog::NextcloudPassword(f) = &mut nextcloud {
        f.password = typed();
    }
    // What a frame's boxes keep: how many there are, and whether any history holds the secret.
    let kept = |ctx: &egui::Context| -> (usize, bool) {
        let states: Vec<egui::text_edit::TextEditState> = ctx.data(|d| d.iter_temp_by_type().cloned().collect());
        let holds = states.iter().any(|st| {
            let (texts, in_flux) = held(st.undoer());
            in_flux || texts.iter().any(|t| t.contains(TYPED))
        });
        (states.len(), holds)
    };
    let windows = vec![
        ("Sign in again", Dialog::Password { account: account.clone(), email: config.email.clone(), password: typed() }),
        ("Add an account", add),
        ("Import certificate", Dialog::Certificate { account: account.clone(), path: "/home/me/me.p12".into(), data: None, password: typed() }),
        ("Use a smart card", Dialog::SmartCard { account: account.clone(), module: "opensc-pkcs11".into(), pin: typed() }),
        ("Import an OpenPGP key", Dialog::PgpKey { account: account.clone(), path: "/home/me/key.asc".into(), passphrase: typed() }),
        (
            "Back up an OpenPGP key",
            Dialog::PgpBackup {
                account: account.clone(),
                fingerprint: "AB12CD34".into(),
                path: "/home/me/backup.asc".into(),
                passphrase: typed(),
                again: typed(),
            },
        ),
        ("Sign in to Nextcloud", nextcloud),
    ];
    for (name, d) in windows {
        let ctx = egui::Context::default();
        a.ui.dialog = Some(d);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        assert!(a.ui.dialog.is_some(), "{name}: still open");
        let (boxes, holds) = kept(&ctx);
        assert!(boxes > 0 && !holds, "{name}: {boxes} boxes, one keeps the secret in its history: {holds}");
    }
    a.ui.dialog = None;
    for (section, field) in [("assistant", egui::Id::unique(("options-llm", "key"))), ("webex", egui::Id::unique(("options-webex", "secret")))] {
        let ctx = egui::Context::default();
        ctx.data_mut(|d| d.insert_temp(field, TYPED.to_string()));
        super::open_at(&mut a, crate::backstage::Page::Options, section);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let (boxes, holds) = kept(&ctx);
        assert!(boxes > 0 && !holds, "Options › {section}: {boxes} boxes, one keeps the secret in its history: {holds}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
