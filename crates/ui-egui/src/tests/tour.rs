// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The tour: every pane layout, state and dialog drawn in turn, and the File page and the
//! calendar and People tours it runs.

use super::*;

/// Every pane layout, state and dialog, in light and dark (also run in the pseudo-language by
/// the translation tests).
pub(crate) fn tour() {
    static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (mut a, dir) = app(&format!("states-{n}"));
    let ctx = egui::Context::default();
    for dark in [Some(false), Some(true)] {
        a.ui.dark = dark;
        frame(&ctx, &mut a, vec![]);
        let k = a.session.list.first().map(|m| m.key.clone()).unwrap();
        a.run("list.open", json!({"key": k.to_id()}));
        frame(&ctx, &mut a, vec![]);
        for pane in [ReadingPane::Bottom, ReadingPane::Off, ReadingPane::Right] {
            a.session.prefs.reading_pane = pane;
            frame(&ctx, &mut a, vec![]);
        }
        a.run("view.conversations", json!({}));
        a.run("view.compact", json!({}));
        frame(&ctx, &mut a, vec![]);
        a.run("view.compact", json!({}));
        a.run("mail.reply", json!({}));
        frame(&ctx, &mut a, vec![]);
        a.run("compose.attach", json!({"name": "a.txt", "data": [1, 2]}));
        a.session.prefs.reading_pane = ReadingPane::Off;
        frame(&ctx, &mut a, vec![]);
        a.session.prefs.reading_pane = ReadingPane::Right;
        a.run("compose.discard", json!({}));
        a.run("message.popOut", json!({"key": k.to_id()}));
        frame(&ctx, &mut a, vec![]);
        a.run("message.closeWindow", json!({"key": k.to_id()}));
        // Written from a data file, which can't send: the bar over the form, and Send's alert.
        let file = a.session.run("account.importPst", &json!({"path": "Archive.pst"})).unwrap()["account"].as_str().unwrap().to_string();
        a.run("mail.new", json!({"account": file}));
        frame(&ctx, &mut a, vec![]);
        a.run("compose.send", json!({}));
        frame(&ctx, &mut a, vec![]);
        a.ui.compose_alert = None;
        a.run("compose.discard", json!({}));
        a.session.accounts.retain(|x| x.config.id != file);
        a.session.take_jobs();
        // Several selected (issue #26).
        // A message's source, whole and its header only (issue #27); several selected (#26).
        a.act(crate::Action::Run("message.source", json!({"key": k.to_id()})));
        frame(&ctx, &mut a, vec![]);
        a.ui.source_headers.insert(k.clone());
        frame(&ctx, &mut a, vec![]);
        a.run("message.closeSource", json!({"key": k.to_id()}));
        a.run("list.extendNext", json!({}));
        frame(&ctx, &mut a, vec![]);
        a.run("list.open", json!({"key": k.to_id()}));
        backstage_tour(&mut a, &ctx);
        pim_tour(&mut a, &ctx);
        windows::main_ribbon::tour(&mut a, &ctx);
        updates::tour(&mut a, &ctx);
        accounts::checking::tour(&mut a, &ctx);
        accounts::oidc::finding::tour(&mut a, &ctx);
        accounts::shared_mailboxes::delegates::tour(&mut a, &ctx);
        meetings::for_someone::tour(&mut a, &ctx);
        cloud_tour(&mut a, &ctx);
        let projects = a.session.folder("sample", "Projects").cloned().unwrap();
        a.session.oauth_available = vec!["google".into()];
        for d in [
            Dialog::add_account(),
            Dialog::move_to(),
            Dialog::RenameAccount { account: "sample".into(), name: "Band mail".into(), error: Some("no".into()) },
            Dialog::ConfirmDelete { count: 2, exchange: false, asked: Vec::new(), keys: Vec::new(), refused: false },
            Dialog::ConfirmDelete { count: 1, exchange: true, asked: Vec::new(), keys: Vec::new(), refused: false },
            Dialog::ConfirmDelete { count: 2, exchange: true, asked: Vec::new(), keys: Vec::new(), refused: false },
            Dialog::ConfirmDelete { count: 1, exchange: true, asked: Vec::new(), keys: vec!["sample:1:1:INBOX".into()], refused: true },
            Dialog::ConfirmDelete {
                count: 2,
                exchange: true,
                asked: Vec::new(),
                keys: vec!["sample:1:1:INBOX".into(), "sample:1:2:INBOX".into()],
                refused: true,
            },
            Dialog::LostOnClose {
                unsent: 2,
                changes: 1,
                sending: 1,
                voices: crate::dialogs::VoicesLost { sending: 1, kept: 2, rooms: "Budget".into(), files: 1, laters: 1, not_kept: 1 },
            },
            Dialog::new_group(&a.session, &["zoe@sample.quatrelle".to_string()]),
            Dialog::ConfirmDeleteContact { uid: "zoe".into(), name: "Zoe Park".into() },
            Dialog::TalkRules(Default::default()),
            Dialog::TalkLater(Default::default()),
            Dialog::TalkEntering(Default::default()),
            Dialog::DeleteOccurrence { uid: "standup".into(), occurrence: 0, name: "Team stand-up".into(), copy: Default::default() },
            Dialog::RiskyAttachment { key: k.clone(), index: 0, name: "page.html".into(), risk: quatrelle_engine::mime::OpenRisk::WebPage },
            Dialog::RiskyAttachment { key: k.clone(), index: 0, name: "budget.docm".into(), risk: quatrelle_engine::mime::OpenRisk::Macros },
            Dialog::RiskyAttachment { key: k.clone(), index: 0, name: "facture".into(), risk: quatrelle_engine::mime::OpenRisk::Unknown },
            Dialog::RiskyComposeAttachment { compose: 1, index: 0, name: "page.html".into(), risk: quatrelle_engine::mime::OpenRisk::WebPage },
            Dialog::RiskyItemFile {
                item: crate::pim_dialogs::ItemFile {
                    of: crate::pim_dialogs::FilesOf::Event { copy: Default::default(), uid: "standup".into(), occurrence: None },
                    index: 0,
                    name: "agenda.html".into(),
                    mime: "text/html".into(),
                },
                risk: quatrelle_engine::mime::OpenRisk::WebPage,
            },
            // The properties of a message being written, everything in them set.
            Dialog::Properties(Box::new(writing::outgoing::properties::filled(&a))),
            Dialog::EmptySubject,
            Dialog::NoAttachment,
            Dialog::SendCheck(vec![
                quatrelle_engine::SendCheck::Lookalike { address: "orders@printsh0p.example".into(), like: "printshop.example".into() },
                quatrelle_engine::SendCheck::Exposed { count: 12 },
                quatrelle_engine::SendCheck::MissingAttachment,
                quatrelle_engine::SendCheck::LinksFailed { names: vec!["site.pdf".into()] },
                quatrelle_engine::SendCheck::LinksUnverified { count: 2 },
                quatrelle_engine::SendCheck::NoReceipts,
                quatrelle_engine::SendCheck::Expired,
            ]),
            Dialog::Again(
                crate::dialogs::AgainForm::from_answer(
                    "mail.editAsNew",
                    &json!({"key": "sample:1:1:INBOX", "ask": [
                        {"kind": "notYours", "author": "Zoe Park <zoe@studio.example>", "from": "riley@studio.example"},
                        {"kind": "notEncrypted"}, {"kind": "notSigned"}, {"kind": "people", "count": 2000},
                    ]}),
                )
                .unwrap(),
            ),
            Dialog::Again(
                crate::dialogs::AgainForm::from_answer("mail.resend", &json!({"key": "sample:1:1:INBOX", "ask": [{"kind": "notSigned"}]})).unwrap(),
            ),
            Dialog::edit_account(&a.session.accounts[0].config),
            {
                // Server settings with other servers allowed (the list is the account's).
                a.session.accounts[0].config.trusted_domains = vec!["icloud.com".into(), "fastmailusercontent.com".into()];
                Dialog::edit_account(&a.session.accounts[0].config)
            },
            Dialog::vacation(
                "sample",
                &quatrelle_engine::model::job::Vacation {
                    enabled: true,
                    subject: "Away".into(),
                    text: "Back soon".into(),
                    from: Some("2026-10-15".into()),
                    until: None,
                    ..Default::default()
                },
                false,
                false,
                &quatrelle_engine::model::dates::Clock::default(),
            ),
            Dialog::vacation(
                "sample",
                &quatrelle_engine::model::job::Vacation {
                    enabled: true,
                    text: "Back soon".into(),
                    external: Some("Out of office".into()),
                    outside: "known".into(),
                    html: Some("<div><b>Back</b> soon</div>".into()),
                    starts: Some("2026-10-15T15:00:00Z".into()),
                    ends: Some("2026-10-16T16:00:00Z".into()),
                    from: Some("2026-10-15".into()),
                    until: Some("2026-10-16".into()),
                    ..Default::default()
                },
                true,
                true,
                &quatrelle_engine::model::dates::Clock::new(1_791_979_200, 7200),
            ),
            Dialog::ConfirmEmpty { account: "sample".into(), folder: "Trash".into(), name: "Deleted Items".into(), for_good: true, exchange: false },
            Dialog::ConfirmEmpty { account: "sample".into(), folder: "Trash".into(), name: "Deleted Items".into(), for_good: true, exchange: true },
            Dialog::ConfirmEmpty { account: "sample".into(), folder: "INBOX".into(), name: "Inbox".into(), for_good: false, exchange: false },
            Dialog::folder_size(&a.session, "sample"),
            Dialog::ReplaceOutlookRules { account: "sample".into(), email: "riley@studio.example".into(), then: None, back: true },
            Dialog::ReplaceOutlookRules {
                account: "sample".into(),
                email: "riley@studio.example".into(),
                then: Some(crate::dialogs::RuleChange::Run("rules.server.enabled", json!({"account": "sample", "id": "R1", "enabled": false}))),
                back: true,
            },
            Dialog::ConfirmDeleteServerRule { account: "sample".into(), id: "R1".into(), name: "Cleanup".into(), back: true, replace_copy: true },
            Dialog::FolderProperties {
                name: "Inbox".into(),
                id: "sample".into(),
                account: "riley@studio.example".into(),
                location: "INBOX".into(),
                total: 7,
                unread: 3,
                size: 20_480,
            },
            {
                let mut d = Dialog::open_calendars();
                d.set_error("no access".into());
                d
            },
            Dialog::SubscribeCalendar {
                url: "webcal://holidays.example/de.ics".into(),
                name: String::new(),
                error: Some("HTTP 404".into()),
                google: None,
            },
            Dialog::new_calendar("sample"),
            Dialog::rename_calendar(
                "sample",
                &quatrelle_engine::model::pim::CalendarInfo {
                    id: "AAMkTrips=".into(),
                    name: "Trips\u{202E} and\nvisits".into(),
                    ..Default::default()
                },
            ),
            Dialog::delete_calendar(
                "sample",
                &quatrelle_engine::model::pim::CalendarInfo {
                    id: "AAMkTrips=".into(),
                    name: "Trips\u{202E} and\nvisits".into(),
                    ..Default::default()
                },
            ),
            Dialog::AddFromFile(Box::new(crate::dialogs::FileHolds {
                path: "/tmp/harvest.ics".into(),
                name: "harvest.ics".into(),
                calendar: true,
                count: 2,
                titles: vec!["Harvest day".into(), "Seed order".into()],
                already: 1,
                unreadable: 1,
                more: 3,
                into: "Calendar".into(),
                account: "riley@studio.example".into(),
                ..Default::default()
            })),
            Dialog::OpenSharedMailbox {
                with: crate::dialogs::OpenWith::of("a1", true),
                email: "support@contoso.example".into(),
                calendar: true,
                error: Some("no access".into()),
            },
            Dialog::RemoveAccount { account: "sample".into(), email: "x".into() },
            Dialog::MailboxClosed {
                account: "sample".into(),
                email: "zoe@hotmail.com".into(),
                error: format!("{}. Turn on IMAP on Outlook.com.", quatrelle_engine::model::MICROSOFT_IMAP_CLOSED),
                sending: false,
            },
            Dialog::MailboxClosed {
                account: "sample".into(),
                email: "zoe@studio.example".into(),
                error: quatrelle_engine::model::MICROSOFT_SMTP_CLOSED.into(),
                sending: true,
            },
            Dialog::add_account_with("zoe@hotmail.com", true),
            Dialog::Signature(Box::new(crate::dialogs::SignatureForm::new(&a.session, "sample", false))),
            Dialog::Signature(Box::new(crate::dialogs::SignatureForm::new(&a.session, "sample", true))),
            // My templates (upstream issue #327): a new one from what was selected in a message.
            Dialog::Templates(Box::new(crate::dialogs::TemplatesForm::new(
                &a.session,
                true,
                Some(("Our bank: Studio Lantern, IBAN on request.".into(), quatrelle_engine::mime::rich::Styles::default())),
            ))),
            Dialog::Password { account: "sample".into(), email: "x".into(), password: quatrelle_engine::model::Secret::field() },
            Dialog::trust_domain("sample", "fastmailusercontent.com"),
            Dialog::Certificate {
                account: "sample".into(),
                path: "riley.p12".into(),
                data: None,
                password: quatrelle_engine::model::Secret::field(),
            },
            Dialog::Certificate { account: "sample".into(), path: String::new(), data: None, password: quatrelle_engine::model::Secret::field() },
            Dialog::SmartCard {
                account: "sample".into(),
                module: "/usr/lib/opensc-pkcs11.so".into(),
                pin: quatrelle_engine::model::Secret::from("1234"),
            },
            Dialog::PgpKey { account: "sample".into(), path: "riley-secret.asc".into(), passphrase: Default::default() },
            Dialog::PgpBackup {
                account: "sample".into(),
                fingerprint: "AB".into(),
                path: "riley-openpgp-backup.asc".into(),
                passphrase: quatrelle_engine::model::Secret::from("a"),
                again: quatrelle_engine::model::Secret::from("b"),
            },
            Dialog::PgpForget { account: "sample".into(), fingerprint: "AB".into(), who: "riley@studio.example".into(), backed_up: false },
            Dialog::PgpForget { account: "sample".into(), fingerprint: "AB".into(), who: "riley@studio.example".into(), backed_up: true },
            Dialog::new_folder("sample", Some("Projects")),
            Dialog::new_folder("sample", None),
            Dialog::rename_folder(&projects),
            Dialog::move_folder(&projects),
            Dialog::delete_folder(&a.session, &projects),
            Dialog::NewCategory { name: "Clients".into(), color: 3, error: Some("taken".into()) },
            Dialog::Rules,
            Dialog::rule_from("zoe@studio.example", Some("sample"), true, Some("Archive")),
            Dialog::spelling(),
            Dialog::add_account_with("zoe@gmail.com", true),
            jmap_form(),
            graph_form(),
            pop_form(),
            Dialog::Preview {
                title: "notes.txt".into(),
                header: vec![("From".into(), "Zoe".into())],
                text: "line one
line two"
                    .into(),
                warning: Some(quatrelle_engine::model::lookalike::SenderWarning::Lookalike {
                    domain: "printsh0p.example".into(),
                    like: "printshop.example".into(),
                }),
            },
            Dialog::MoveEvent(Box::new(crate::dialogs::MoveForm {
                uid: "weekly".into(),
                summary: "Stand-up".into(),
                recurring: true,
                occurrence_allowed: false,
                meeting: true,
                quiet_allowed: false,
                ..Default::default()
            })),
            Dialog::MoveEvent(Box::new(crate::dialogs::MoveForm {
                uid: "review".into(),
                summary: "Review".into(),
                meeting: true,
                quiet_allowed: true,
                error: Some("refused".into()),
                ..Default::default()
            })),
        ] {
            a.ui.dialog = Some(d);
            frame(&ctx, &mut a, vec![]);
            frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
            assert!(a.ui.dialog.is_none(), "Escape closes dialogs");
        }
        a.ui.search_text = "storyboard".into();
        a.run("search.run", json!({"query": "storyboard"}));
        frame(&ctx, &mut a, vec![]);
        // The Search tab, and the classic ribbon's (their labels are looked up only there).
        a.ui.tab = crate::RibbonTab::Search;
        frame(&ctx, &mut a, vec![]);
        a.run("view.classicRibbon", json!({"on": true}));
        frame(&ctx, &mut a, vec![]);
        a.run("view.classicRibbon", json!({"on": false}));
        a.ui.tab = crate::RibbonTab::Home;
        a.run("search.run", json!({"query": "zzzz-nothing"}));
        frame(&ctx, &mut a, vec![]);
        a.run("search.clear", json!({}));
        a.run("folder.open", json!({"account": "sample", "folder": "Sent"}));
        frame(&ctx, &mut a, vec![]);
        a.run("folder.open", json!({"account": "sample", "folder": "Trash"}));
        frame(&ctx, &mut a, vec![]);
        a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    }
    // The Outbox: its folder row, list and reading pane.
    let store = a.session.store.clone().unwrap();
    let item = quatrelle_engine::store::OutboxItem {
        id: 5,
        from: "riley@studio.example".into(),
        recipients: vec!["ann@x.example".into()],
        queued: NOW,
        error: Some("network: refused".into()),
        ..Default::default()
    };
    store.outbox_add("sample", &item, b"From: riley@studio.example\r\nTo: ann@x.example\r\nSubject: Waiting\r\n\r\nLater.\r\n").unwrap();
    a.session.refresh_outbox();
    frame(&ctx, &mut a, vec![]);
    a.run("folder.outbox", json!({}));
    let k = a.session.list.first().map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": k.to_id()}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.subject.as_str()), Some("Waiting"));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    // Statuses and a notice toast.
    for st in [
        SyncStatus::Connecting,
        SyncStatus::NeedsPassword { error: "refused".into() },
        SyncStatus::NeedsTrust { site: "office365.com".into() },
        SyncStatus::Error { error: "x".repeat(300) },
        SyncStatus::Online { at: NOW },
    ] {
        a.session.apply(MailEvent::Status { account: "sample".into(), status: st });
        frame(&ctx, &mut a, vec![]);
    }
    super::pim::contact_card::directory::tour(&ctx, &mut a);
    let _ = std::fs::remove_dir_all(dir);
}

pub(super) fn jmap_form() -> Dialog {
    let mut d = Dialog::add_account_with("zoe@fastmail.example", true);
    if let Dialog::AddAccount(f) = &mut d {
        f.jmap = true;
        f.jmap_url = " https://api.fastmail.example/jmap/session".into();
        f.password = "pw".into();
    }
    d
}

pub(super) fn pop_form() -> Dialog {
    let mut d = Dialog::add_account_with("ana@example.org", true);
    if let Dialog::AddAccount(f) = &mut d {
        f.imap_host = "imap.example.org".into();
        f.smtp_host = "smtp.example.org".into();
        f.pop = true;
        f.pop_host = "pop.example.org".into();
        f.pop_port = "995".into();
        f.pop_security = quatrelle_engine::model::Security::Tls;
        f.pst = "C:/Mail/old.pst".into();
        f.password = "pw".into();
    }
    d
}

pub(super) fn graph_form() -> Dialog {
    let mut d = Dialog::add_account_with("ana@contoso.example", true);
    if let Dialog::AddAccount(f) = &mut d {
        f.graph = true;
    }
    d
}

/// The File page at one of the sections of Info or Options (`backstage/sections.rs`).
pub(crate) fn open_at(a: &mut MailApp, page: crate::backstage::Page, section: &str) {
    a.ui.backstage = Some(crate::backstage::Backstage::at(page, section));
}

/// The File page: every page, in the tour's languages and themes, and every section of Info
/// and Options.
pub(crate) fn backstage_tour(a: &mut MailApp, ctx: &egui::Context) {
    for page in [crate::backstage::Page::Info, crate::backstage::Page::Open, crate::backstage::Page::Options, crate::backstage::Page::About] {
        a.act(crate::Action::Backstage(page));
        frame(ctx, a, vec![]);
    }
    for (page, sections) in [
        (crate::backstage::Page::Info, ["account", "replies", "mailbox", "rules", "security", "nextcloud"].as_slice()),
        (crate::backstage::Page::Options, ["general", "mail", "calendar", "teams", "assistant", "search", "junk", "security", "data"].as_slice()),
    ] {
        for section in sections {
            open_at(a, page, section);
            frame(ctx, a, vec![]);
        }
    }
    // Compact Now: the page while attachments are made smaller, the window while it's compacted
    // in place, and the page with its sizes after.
    if let Some(id) = a.session.accounts.first().map(|x| x.config.id.clone()) {
        a.act(crate::Action::Backstage(crate::backstage::Page::Info));
        a.session.compacting = Some(id.clone());
        a.session.compact_phase = quatrelle_engine::CompactPhase::Recompressing { done: 1_200, total: 4_000 };
        frame(ctx, a, vec![]);
        a.session.compact_phase = quatrelle_engine::CompactPhase::InPlace;
        frame(ctx, a, vec![]);
        a.session.compacting = None;
        a.session.compact_phase = quatrelle_engine::CompactPhase::Starting;
        a.session.compacted =
            Some(quatrelle_engine::Compacted { account: id, before: 40_000_000_000, after: 12_000_000_000, recompressed: 9_000_000_000 });
        frame(ctx, a, vec![]);
        a.session.compacted = None;
    }
    a.ui.backstage = None;
}

/// Calendar (each view, an event open) and People (someone picked, the form open).
pub(crate) fn pim_tour(a: &mut MailApp, ctx: &egui::Context) {
    a.run("view.module", json!({"name": "calendar"}));
    for mode in ["day", "workWeek", "week", "sevenDays", "month"] {
        a.run("calendar.view", json!({"mode": mode}));
        frame(ctx, a, vec![]);
    }
    pim::calendar_hours::tour(a, ctx);
    let item =
        a.session.agenda(a.session.local_midnight(a.session.cal_days().0), a.session.local_midnight(a.session.cal_days().1)).into_iter().next();
    if let Some(it) = item {
        a.ui.dialog = Dialog::open_event(&a.session, &it.uid, it.occurrence);
        frame(ctx, a, vec![]);
    }
    a.ui.dialog = Some(Dialog::new_event(&a.session, None));
    frame(ctx, a, vec![]);
    // A meeting with guests and a room, its Room Finder open and its Scheduling Assistant
    // showing everyone's hours (the rooms and hours still being read too).
    let mut d = Dialog::new_event(&a.session, None);
    if let Dialog::Event(f) = &mut d {
        f.guests = "Zoe Park <zoe@studio.example>".into();
        f.add_room("Sound Lab", "sound.lab@studio.example");
        f.finder = Some(crate::pim_dialogs::RoomFinderUi::default());
        f.scheduling = true;
    }
    a.ui.dialog = Some(d);
    frame(ctx, a, vec![]);
    frame(ctx, a, vec![]);
    a.session.rooms.insert("sample".into(), quatrelle_engine::Fetched::Loading);
    a.session.free_busy.clear();
    frame(ctx, a, vec![]);
    a.session.rooms.insert("sample".into(), quatrelle_engine::Fetched::Failed("no directory".into()));
    frame(ctx, a, vec![]);
    a.ui.dialog = None;
    // The calendar's search: what it finds, each switch, and nothing found.
    for (q, when) in [
        ("a", quatrelle_engine::EventWhen::All),
        ("stand-up", quatrelle_engine::EventWhen::Past),
        ("review", quatrelle_engine::EventWhen::Upcoming),
        ("nothing-like-it", quatrelle_engine::EventWhen::Upcoming),
    ] {
        a.ui.cal_search.query = q.into();
        a.ui.cal_search.when = when;
        frame(ctx, a, vec![]);
    }
    a.ui.cal_search = Default::default();
    a.run("view.module", json!({"name": "people"}));
    frame(ctx, a, vec![]);
    a.ui.person = a.session.people("").first().map(|p| p.card.uid.clone());
    frame(ctx, a, vec![]);
    if let Some(p) = a.session.people("").first() {
        a.ui.dialog = Some(Dialog::edit_contact(&p.who, &p.card));
        frame(ctx, a, vec![]);
    }
    a.ui.dialog = None;
    // Contacts, tasks and someone's card in windows of their own, drawn apart as on a desktop
    // (egui draws them in the page without a renderer): two contacts at once, a new one untitled.
    ctx.set_embed_viewports(false);
    frame(ctx, a, vec![]);
    let cards: Vec<_> = a.session.people("").into_iter().filter(|p| !a.session.person_read_only(&p.card.uid)).take(2).map(|p| p.card).collect();
    for c in &cards {
        a.act(crate::Action::Dialog(Dialog::edit_contact(&c.uid, c)));
    }
    a.act(crate::Action::Dialog(Dialog::new_contact()));
    // A task in its window too, and one deleted while it's open.
    for subject in ["Tour task", "Tour task deleted"] {
        if let Ok(v) = a.session.run("task.create", &json!({ "subject": subject }))
            && let Some(uid) = v["uid"].as_str()
        {
            a.act(crate::Action::TaskWindow(uid.to_string()));
        }
    }
    // Someone's card, in an address book only read, in its window.
    {
        use quatrelle_engine::model::pim::{BookInfo, StoredCard};
        let p = a.session.pim_mut("sample");
        p.books.push(BookInfo { id: "tour-directory".into(), name: "Tour directory".into(), read_only: true, ..Default::default() });
        let card =
            quatrelle_engine::model::vcard::Card { uid: "tour-card".into(), given: "Tour".into(), family: "Card".into(), ..Default::default() };
        p.cards.push(StoredCard { book: "tour-directory".into(), card, ..Default::default() });
    }
    a.act(crate::Action::PersonWindow { uid: "tour-card".into(), people: false });
    for _ in 0..2 {
        frame(ctx, a, vec![]);
    }
    if let Some(uid) = a.session.tasks("Tour task deleted", false).first().map(|r| r.task.uid.clone()) {
        a.run("task.delete", json!({ "uid": uid }));
    }
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
    a.ui.item_windows.clear();
    let p = a.session.pim_mut("sample");
    p.cards.retain(|c| c.book != "tour-directory");
    p.books.retain(|b| b.id != "tour-directory");
    ctx.set_embed_viewports(true);
    frame(ctx, a, vec![]);
    a.ui.people_query = "nobody-at-all".into();
    frame(ctx, a, vec![]);
    a.ui.people_query.clear();
    // Notes: the grid, and a note open in its window (its bar and its ⋯).
    a.run("view.module", json!({"name": "notes"}));
    frame(ctx, a, vec![]);
    if let Some(n) = a.session.notes("").first() {
        crate::notes::open(&mut a.ui, &n.note);
        for _ in 0..3 {
            frame(ctx, a, vec![]);
        }
        a.ui.note_windows.clear();
    }
    a.run("view.module", json!({"name": "mail"}));
    frame(ctx, a, vec![]);
}

/// Nextcloud's files: the window in each of its steps (a listing, a folder refused, how to
/// attach, the rights before links are made), a link's rights, a big file offered as a link,
/// the pieces of a message's links in each state, and the bar of passwords to send apart.
pub(crate) fn cloud_tour(a: &mut MailApp, ctx: &egui::Context) {
    use quatrelle_engine::model::NextcloudCaps;
    use quatrelle_engine::model::cloud::{CloudEntry, LinkId, LinkPolicy, LinkRights, Listing, Place, SharedLink};
    use quatrelle_engine::model::job::Secret;
    use quatrelle_engine::{LinkAttachment, LinkState, Listed, PasswordReminder};
    let account = quatrelle_engine::sample::SAMPLE_ACCOUNT;
    a.session.run("nextcloud.settings", &json!({"account": account, "server": "https://cloud.example.org"})).unwrap();
    let server = a.session.account(account).unwrap().config.nextcloud.clone().unwrap();
    a.session.apply(MailEvent::NextcloudSignedIn { account: account.into(), server, user: Some("ana".into()), error: None });
    let links = LinkPolicy { allowed: true, password_asked: true, expire_days: Some(30), expire_enforced: true, ..LinkPolicy::default() };
    a.session.apply(MailEvent::NextcloudChecked {
        account: account.into(),
        caps: Some(NextcloudCaps { links, ..NextcloudCaps::default() }),
        error: None,
        token_user: None,
    });
    a.session.take_jobs();
    a.run("mail.new", json!({}));
    let compose = a.session.compose.as_ref().map_or(0, |c| c.id);
    let file = |name: &str, size| CloudEntry {
        path: format!("/Projects/{name}"),
        name: name.into(),
        size: Some(size),
        modified: Some(NOW - 86_400),
        shareable: true,
        writable: true,
        ..CloudEntry::default()
    };
    let folder = CloudEntry { path: "/Projects/Drafts".into(), name: "Drafts".into(), folder: true, shareable: true, ..CloudEntry::default() };
    let listing = Listing { path: "/Projects".into(), entries: vec![folder, file("Plan.pdf", 240_000), file("film.mov", 90 << 20)], more: true };
    a.session
        .cloud
        .listings
        .insert(1, Listed { account: account.into(), of: Place::Folder("/Projects".into()), listing: Some(listing), error: None });
    a.session.cloud.listings.insert(
        2,
        Listed { account: account.into(), of: Place::Folder("/Gone".into()), listing: None, error: Some("Nextcloud answered 404".into()) },
    );
    a.session.cloud.listings.insert(
        3,
        Listed {
            account: account.into(),
            of: Place::Named("plan".into()),
            listing: Some(Listing {
                path: "/".into(),
                entries: vec![CloudEntry {
                    path: "/Archives/Plans/Plan 2025.pdf".into(),
                    name: "Plan 2025.pdf".into(),
                    favorite: true,
                    ..file("x", 9)
                }],
                more: true,
            }),
            error: None,
        },
    );
    for (n, of) in (4..).zip([Place::Recent, Place::Favorites]) {
        a.session.cloud.listings.insert(n, Listed { account: account.into(), of, listing: Some(Listing::default()), error: None });
    }
    let form = |path: &str, step, picked: Vec<CloudEntry>| crate::dialogs::CloudForm {
        account: account.into(),
        accounts: vec![account.into(), "work".into()],
        here: crate::dialogs::CloudScreen { of: Place::Folder(path.into()), ..Default::default() },
        picked,
        step,
        as_link: true,
        rights: crate::dialogs::RightsForm { protect: true, must_expire: true, download: true, ..crate::dialogs::RightsForm::default() },
        compose,
        ..crate::dialogs::CloudForm::default()
    };
    use crate::dialogs::CloudStep;
    let both = vec![file("Plan.pdf", 240_000), file("film.mov", 90 << 20)];
    let one = vec![file("Plan.pdf", 240_000)];
    let typed = |of: Place, query: &str| {
        let here = crate::dialogs::CloudScreen { of, query: query.into(), ..Default::default() };
        Dialog::CloudFiles(Box::new(crate::dialogs::CloudForm { here, ..form("/Projects", CloudStep::Browse, Vec::new()) }))
    };
    let shared = |id: u64, edit: bool, protected: bool| SharedLink {
        at: LinkId { id, token: format!("tok{id}"), path: format!("/f{id}") },
        rights: LinkRights { edit, expires: Some("2027-01-20".into()), ..LinkRights::default() },
        protected,
    };
    let rights_of = LinkAttachment {
        local: 3,
        account: account.into(),
        name: "Plan.pdf".into(),
        shared: Some(shared(3, true, true)),
        state: LinkState::Ready,
        ..LinkAttachment::default()
    };
    for d in [
        Dialog::CloudFiles(Box::new(form("/Projects", CloudStep::Browse, one.clone()))),
        Dialog::CloudFiles(Box::new(form("/Gone", CloudStep::Browse, Vec::new()))),
        typed(Place::Recent, ""),
        typed(Place::Favorites, ""),
        Dialog::LinkRights(Box::new(crate::dialogs::RightsForm::for_link(&a.session, &rights_of).unwrap())),
        Dialog::BigFile(crate::dialogs::BigFileForm { path: "film.mov".into(), size: 90 << 20 }),
        Dialog::BigFile(crate::dialogs::BigFileForm { path: "film.mov".into(), size: 200 << 20 }),
    ] {
        a.ui.dialog = Some(d);
        frame(ctx, a, vec![]);
        frame(ctx, a, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(a.ui.dialog.is_none(), "Escape closes dialogs");
    }
    // What a search says, the account changed with files picked, how they go and their links'
    // rights: Escape first undoes those.
    let changing = crate::dialogs::CloudForm { leaving: Some("work".into()), ..form("/Projects", CloudStep::Browse, one) };
    for d in [
        typed(Place::Folder("/Projects".into()), "plan"),
        typed(Place::Folder("/Projects".into()), "film"),
        typed(Place::Recent, "plan"),
        typed(Place::Favorites, "p"),
        Dialog::CloudFiles(Box::new(changing)),
        Dialog::CloudFiles(Box::new(form("/Projects", CloudStep::Question, both.clone()))),
        Dialog::CloudFiles(Box::new(form("/Projects", CloudStep::Rights, both))),
    ] {
        a.ui.dialog = Some(d);
        frame(ctx, a, vec![]);
        frame(ctx, a, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(a.ui.dialog.is_some(), "still open");
        frame(ctx, a, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(a.ui.dialog.is_none(), "Escape closes dialogs");
    }
    // The message's links, in each state.
    let piece = |local: u64, name: &str, state: LinkState, shared: Option<SharedLink>| LinkAttachment {
        local,
        account: account.into(),
        path: format!("/{name}"),
        name: name.into(),
        size: Some(1_000),
        writable: true,
        shared,
        state,
        ..LinkAttachment::default()
    };
    if let Some(c) = a.session.compose.as_mut() {
        c.links = vec![
            piece(1, "Making.pdf", LinkState::Making, None),
            piece(2, "Read.pdf", LinkState::Ready, Some(shared(2, false, false))),
            piece(3, "Edit.pdf", LinkState::Ready, Some(shared(3, true, true))),
            piece(4, "Unchecked.pdf", LinkState::Unverified, Some(shared(4, false, false))),
            piece(5, "Gone.pdf", LinkState::Failed("This link is gone".into()), None),
        ];
    }
    frame(ctx, a, vec![]);
    let drawn = frame_shapes(ctx, a, vec![], egui::vec2(1280.0, 800.0));
    assert!(drawn.iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "Unchecked.pdf")), "the pieces drawn");
    if let Some(c) = a.session.compose.as_mut() {
        c.links.clear();
    }
    a.run("compose.discard", json!({}));
    // The passwords to send apart: one line each, the others counted.
    for n in 0..4 {
        a.session
            .cloud
            .reminders
            .push(PasswordReminder { names: vec![format!("Plan-{n}.pdf"), "Budget.xlsx".into()], password: Secret::from("Bright-Stone-77") });
    }
    frame(ctx, a, vec![]);
    let drawn = frame_shapes(ctx, a, vec![], egui::vec2(1280.0, 800.0));
    let bar = |n: &str| drawn.iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text().contains(n)));
    assert!(bar("Plan-2.pdf") && !bar("Plan-3.pdf"), "the bar drawn, three lines");
    a.session.cloud.reminders.clear();
    a.session.cloud.listings.clear();
    a.session.take_jobs();
}
