// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session as it opens: every part of it at its start, then the documents read, the
//! accounts started and the first view shown.

use super::*;

impl Session {
    /// A session over a cache. Remote accounts get a `Start` job (password from the keychain).
    pub fn open(store: Option<Store>, clock: Clock) -> Session {
        let mut s = Session::unopened(store, clock);
        s.start();
        s.follow_first_day();
        s
    }

    /// A session that only reads the cache, as AI agents' reads beside the window's session do:
    /// the accounts and their folders, calendars and tasks as the cache has them, and none of an
    /// opening's work (no account started, no Outbox handed over, no folder counted again, no new
    /// mail noted, nothing saved). Over [`Store::reading`], nothing it does later writes either.
    pub fn open_reading(store: Option<Store>, clock: Clock) -> Session {
        let mut s = Session::unopened(store, clock);
        s.load_documents();
        s.load_pim();
        s.show_imports();
        s.follow_first_day();
        s
    }

    /// Every part of a session at its start, nothing read yet.
    fn unopened(store: Option<Store>, clock: Clock) -> Session {
        let marks = changing::LocalMarks::new(store.clone());
        Session {
            store,
            accounts: Vec::new(),
            kdcs_proposals: Default::default(),
            kdcs_asked: 0,
            pages: Default::default(),
            view: View::Empty,
            list_place: None,
            filter: ListFilter::All,
            filter_keep: None,
            refused_deletes: Vec::new(),
            refused_back: Vec::new(),
            moved_across: Default::default(),
            folded: Folded::default(),
            search: None,
            search_pending: false,
            search_pace: searching::Pace::default(),
            awaiting_memo: None,
            found: None,
            older: None,
            server_asked: None,
            server_names: HashMap::new(),
            search_cut: false,
            search_folder: None,
            server_search: None,
            searches: 0,
            recent_in_memory: Vec::new(),
            download_all: None,
            showing_more: None,
            ask_password: Vec::new(),
            asked_password: HashSet::new(),
            ask_graph: Vec::new(),
            asked_graph: HashSet::new(),
            outbox_moves: Vec::new(),
            ask_trust: Vec::new(),
            asked_trust: HashSet::new(),
            refused_trust: HashSet::new(),
            photos: Default::default(),
            list: Vec::new(),
            threads: Vec::new(),
            nav: Default::default(),
            selection: Vec::new(),
            focus: None,
            anchor: None,
            reading: None,
            reading_scroll: None,
            windows: Vec::new(),
            own_windows: Default::default(),
            named: Vec::new(),
            chosen_alone: None,
            row_grown: None,
            rows_grown: HashMap::new(),
            sources: Vec::new(),
            loose: Vec::new(),
            loose_files: 0,
            compose: None,
            composes: Vec::new(),
            sent_away: Vec::new(),
            held_sends: Vec::new(),
            no_receipts: HashSet::new(),
            reported: Vec::new(),
            tracks: Default::default(),
            set_aside: Vec::new(),
            interactive: false,
            drafted: HashSet::new(),
            forwarded: HashSet::new(),
            quote_words: mime::QuoteWords::default(),
            conflict_words: pim::ConflictWords::default(),
            assistant_language: String::new(),
            prefs: Prefs::default(),
            clock,
            notices: Vec::new(),
            quiet_saves: HashSet::new(),
            keys_coming: HashSet::new(),
            drafts_returned: 0,
            draft_builds: Default::default(),
            merges: Default::default(),
            filed: Vec::new(),
            opened_file: None,
            undo: Vec::new(),
            leaving: HashMap::new(),
            revision: 0,
            pim_revision: 0,
            outbox: Vec::new(),
            flushed: BTreeSet::new(),
            rules_asked: std::collections::BTreeSet::new(),
            rules_online: std::collections::BTreeSet::new(),
            age: Default::default(),
            policy: Default::default(),
            followed_public: HashMap::new(),
            rules_refused_told: HashMap::new(),
            rules_unsent: HashMap::new(),
            rules_work: Default::default(),
            rule_changes: 0,
            dav_errors_said: HashMap::new(),
            outlook_rules_copy: HashSet::new(),
            refused_once: HashSet::new(),
            jobs: Vec::new(),
            cache: HashMap::new(),
            cache_order: Vec::new(),
            echoes: mailboxes::Echoes::default(),
            mentions_kept: Vec::new(),
            reported_counts: HashMap::new(),
            counts_stale: HashSet::new(),
            previews: HashMap::new(),
            previews_pending: HashSet::new(),
            parked: HashSet::new(),
            away_from_calendar: None,
            read_aside: HashMap::new(),
            files_coming: Default::default(),
            aside_on_disk: HashSet::new(),
            import_taken: HashSet::new(),
            pending_marks: BTreeMap::new(),
            drafts_done: Vec::new(),
            drafts_kept_there: Vec::new(),
            reply_watches: Vec::new(),
            draft_follow_ups: Vec::new(),
            cache_limit: CACHE_MESSAGES,
            #[cfg(target_arch = "wasm32")]
            todo_scan: std::sync::atomic::AtomicUsize::new(0),
            disk_lists: std::sync::Arc::new(std::sync::Mutex::new(DiskScan {
                order: Vec::new(),
                map: HashMap::new(),
                folders: Vec::new(),
                done: HashSet::new(),
                stamp: 0,
                started: false,
            })),
            link_look: LinkLook::default(),
            elsewhere: Default::default(),
            group_order_waiting: HashMap::new(),
            mail_stamp: 0,
            moves: 0,
            task_lists_memo: std::sync::Mutex::new(None),
            people_index: std::sync::Mutex::new(None),
            lists_read: (0, 0, 0),
            contacts: Contacts::default(),
            people: mailboxes::People::default(),
            senders: None,
            junk_arriving: Default::default(),
            smime: HashMap::new(),
            trust_roots: Vec::new(),
            opened: security::Opened::default(),
            opening: HashMap::new(),
            decrypt_errors: HashMap::new(),
            protecting: HashMap::new(),
            revocation: Default::default(),
            cards: Default::default(),
            pgp: Default::default(),
            scam: Default::default(),
            watch: Default::default(),
            fraud: Default::default(),
            seen_uid: HashMap::new(),
            subjects: Default::default(),
            new_mail: Vec::new(),
            envelope: Default::default(),
            rules: Vec::new(),
            foreign_rules: Vec::new(),
            rules_not_running: BTreeSet::new(),
            snoozes: Vec::new(),
            mail_words: invite::MailWords::default(),
            language_first_day: 0,
            focus_other: false,
            pictures: HashMap::new(),
            pictures_for: BTreeSet::new(),
            discovered: HashMap::new(),
            discovered_unverified: BTreeSet::new(),
            account_check: None,
            checks: 0,
            held: HashMap::new(),
            importing: HashMap::new(),
            unfinished_imports: HashMap::new(),
            ask_import: Vec::new(),
            compacting: None,
            compact_phase: CompactPhase::Starting,
            compacted: None,
            sizes: None,
            recovering: None,
            permissions: None,
            delegates: None,
            for_others: Default::default(),
            unshared: Default::default(),
            invitations: None,
            subscriptions: None,
            work: Default::default(),
            assistant: None,
            llm_models: None,
            oauth_available: Vec::new(),
            portable: false,
            jmap_only: false,
            print_fonts: None,
            print_fallbacks: Vec::new(),
            print_typefaces: Vec::new(),
            print_pictures: None,
            pdfs_asked: Vec::new(),
            pdf_number: 0,
            pdf_asked: None,
            msgs: Default::default(),
            print_paper: quatrelle_print::Paper::A4,
            open_urls: Vec::new(),
            event_account: None,
            event_calendar: None,
            arrived_invites: Default::default(),
            arrival_bounds: Default::default(),
            waiting_calendars: Vec::new(),
            vote_sending: None,
            pim: HashMap::new(),
            pim_unread: HashSet::new(),
            person_copies: Default::default(),
            task_copies: Default::default(),
            docs_unread: HashSet::new(),
            templates: Arc::default(),
            signatures: Arc::default(),
            accounts_unread: None,
            rooms: HashMap::new(),
            free_busy: HashMap::new(),
            free_busy_asked: HashMap::new(),
            mail_tips: HashMap::new(),
            mail_tips_ask: 0,
            work_sync: pim::WorkSync::default(),
            webex: pim::WebexState::default(),
            nextcloud: pim::NextcloudState::default(),
            talk: pim::TalkState::default(),
            teams: pim::TeamsState::default(),
            talk_chats: pim::TalkChats::default(),
            webex_chats: pim::WebexChats::default(),
            cloud: CloudState::default(),
            teams_meetings: pim::TeamsMeetingsState::default(),
            sample_chats: None,
            module: pim::Module::Mail,
            cal_mode: pim::CalMode::Week,
            cal_day: None,
            index: None,
            summary_index: None,
            shown: 0,
            body: Default::default(),
            marks,
            read_due: None,
            read_on_leave: None,
            body_words: HashMap::new(),
            body_words_bytes: 0,
            files: Default::default(),
            registry: Arc::new(crate::cmd::registry()),
            // Compose ids also name Outbox entries, which outlive a session: start from the clock.
            next_id: u64::try_from(clock.now.max(0)).unwrap_or(0).saturating_mul(1000),
            seed: (clock.now as u64) ^ 0x9E37_79B9_7F4A_7C15 ^ process_random(),
            build_sha: None,
            updates_stable_only: true,
            update: UpdateCheck::NotAsked,
        }
    }

    /// The documents read, the accounts started and the first view shown.
    fn start(&mut self) {
        let s = self;
        s.load_documents();
        s.adopt_signatures();
        // Outboxes whose hand-over was cut short, handed over again ahead of the accounts' starts.
        let moves =
            s.store.as_ref().and_then(|st| st.load_doc::<Vec<(String, String)>>(crate::session::accounts::OUTBOX_MOVES).ok()).unwrap_or_default();
        s.resume_outbox_moves(moves);
        let mut local = Vec::new();
        for a in &s.accounts {
            if a.is_local() {
                local.push(a.config.id.clone());
            } else {
                s.jobs.push(Job::Start { account: a.config.clone(), password: None });
            }
        }
        s.teams_start();
        s.nextcloud_start();
        s.webex_start();
        // Counted again on opening, unless big: a big data file's counts were kept as it came in
        // and with every change since (counting meant reading its every folder's list).
        for id in &local {
            s.read_unfinished(id);
        }
        for id in local {
            let kept: u64 = s.account(&id).map(|a| a.folders.iter().map(|f| u64::from(f.total)).sum()).unwrap_or(0);
            if kept <= RECOUNT_MAX {
                s.recount_local(&id, None);
            }
        }
        // What's already cached isn't new.
        let inboxes: Vec<(String, String)> =
            s.accounts.iter().filter_map(|a| a.folder(FolderRole::Inbox).map(|f| (a.config.id.clone(), f.path.clone()))).collect();
        for (a, f) in inboxes {
            s.note_new_mail(&a, &f);
        }
        for id in s.accounts.iter().map(|a| a.config.id.clone()).collect::<Vec<_>>() {
            s.mark_junk(&id);
        }
        s.mark_sent();
        s.refresh_outbox();
        s.fetch_signature_pictures();
        s.load_pim();
        s.take_in_imports();
        s.load_smime();
        s.set_view(s.default_view());
        s.refresh_list();
    }

    /// A session with no cache (tests, previews).
    pub fn blank() -> Session {
        Session::open(None, Clock::default())
    }
}
