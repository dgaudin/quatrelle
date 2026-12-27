// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts brought in from a file and written to one, on a native disk and in the browser.

use crate::*;

/// The most characters of a search said again.
const SEARCH_SAID: usize = 60;

impl ContactsScope {
    /// What the File page exports: everyone, unless an address book is chosen in People (and is
    /// still there). What's searched for in People counts only when that's the view the page was
    /// opened from: a search left there earlier would make a part pass for the whole.
    pub(crate) fn of_file_page(s: &Session, st: &UiState) -> ContactsScope {
        let query = if s.module == Module::People { st.people_query.clone() } else { String::new() };
        let there = |(account, book): &&(String, String)| crate::people::all_books(s).iter().any(|(a, b, _)| a == account && b.id == *book);
        ContactsScope { query, book: st.people_book.as_ref().filter(there).cloned() }
    }

    pub(crate) fn account(&self) -> Option<&str> {
        self.book.as_ref().map(|(account, _)| account.as_str())
    }

    pub(crate) fn book(&self) -> Option<&str> {
        self.book.as_ref().map(|(_, book)| book.as_str())
    }

    /// What keeps it from being everyone, a sentence each: none when it is.
    pub(crate) fn said(&self, s: &Session) -> Vec<String> {
        let search = (!self.query.trim().is_empty())
            .then(|| tf!("Only those the search “{query}” finds.", query = crate::widgets::shorten(self.query.trim(), SEARCH_SAID)));
        let books = if self.book.is_some() { crate::people::all_books(s) } else { Vec::new() };
        let accounts = books.iter().map(|(account, _, _)| account).collect::<std::collections::BTreeSet<_>>().len();
        let chosen = books.iter().find(|(account, b, _)| self.account() == Some(account) && self.book() == Some(&b.id));
        // (A shared one is named by whoever shares it.)
        let book = chosen.map(|(_, b, email)| quatrelle_engine::model::pim::plain_name(&crate::people::book_label(b, email, accounts)));
        search.into_iter().chain(book.map(|book| tf!("Only those of the address book {book}.", book = book))).collect()
    }

    fn params(&self, path: &std::path::Path) -> Value {
        let mut params = serde_json::Map::new();
        params.insert("path".into(), json!(path.to_string_lossy()));
        params.insert("query".into(), json!(self.query.clone()));
        if let Some((account, book)) = &self.book {
            params.insert("account".into(), json!(account));
            params.insert("book".into(), json!(book));
        }
        Value::Object(params)
    }
}

/// A refusal in the interface's language, without the engine's word for it.
fn why(error: &quatrelle_engine::CmdError) -> String {
    crate::i18n::error(error.to_string().trim_start_matches("bad parameters: "))
}

/// A number of a command's answer.
fn counted(answer: &Value, field: &str) -> u64 {
    answer.get(field).and_then(Value::as_u64).unwrap_or(0)
}

impl MailApp {
    /// Ask for a contacts file natively, or with the browser's byte-backed picker.
    pub(crate) fn import_contacts(&mut self) {
        if self.services.pick_later("contacts") {
            return;
        }
        if let Some(path) = self.file_answer_one(FileAsk::Contacts, Action::ImportContacts) {
            self.open_handed(&path.to_string_lossy());
            let to = self.people_place();
            if let Some(Dialog::AddFromFile(f)) = &self.ui.dialog
                && !f.calendar
                && let Some(to) = to.filter(|to| *to != f.to)
            {
                self.file_into(&to);
            }
        }
    }

    /// The address book chosen in People, when contacts can be added to it: where an import from
    /// there starts out, as Outlook's does with the folder shown.
    fn people_place(&self) -> Option<dialogs::FilePlace> {
        let (account, place) = self.ui.people_book.clone()?;
        let open = self.session.pim.get(&account)?.books.iter().any(|b| b.id == place && !b.read_only && b.id != quatrelle_engine::GROUPS_BOOK);
        open.then_some(dialogs::FilePlace { account, place })
    }

    /// The file asked about goes `to` that calendar or address book: read again, as who is there
    /// already isn't the same. Refused, the question stays as it was and why is said.
    pub(crate) fn file_into(&mut self, to: &dialogs::FilePlace) {
        let Some(Dialog::AddFromFile(f)) = &mut self.ui.dialog else { return };
        let (name, path) = (f.name.clone(), f.path.clone());
        let picked = f.picked.take();
        let read = match &picked {
            Some(data) => self.session.open_picked(&name, data, to.as_file_into()),
            None => self.session.run("file.open", &to.params(&path)),
        };
        let Some(Dialog::AddFromFile(f)) = &mut self.ui.dialog else { return };
        match (read, picked) {
            (Ok(v), Some(data)) => **f = dialogs::FileHolds::from_picked_answer(&v, name, data),
            (Ok(v), None) if matches!(v.get("kind").and_then(Value::as_str), Some("calendar" | "contacts")) => {
                **f = dialogs::FileHolds::from_answer(&v);
            }
            // The file isn't what it was: nothing of it is added from here.
            (Ok(_), None) => self.ui.dialog = None,
            (Err(e), data) => {
                f.picked = data;
                self.session.notice(tf!("Couldn't open {file}: {error}", file = name, error = why(&e)), true);
            }
        }
    }

    /// Preview a browser-picked contacts file with the same confirmation as a native one.
    pub(crate) fn open_picked_contacts(&mut self, name: String, data: Vec<u8>) {
        if matches!(self.ui.dialog.as_ref(), Some(Dialog::AddFromFile(_))) {
            self.session.notice(tl!("Finish or close the dialog open in the main window first."), true);
            return;
        }
        if data.len() > quatrelle_engine::model::vcard::csv::MAX_INPUT_BYTES {
            self.session.notice(tl!("This file is too big to import"), true);
            return;
        }
        match self.session.open_picked(&name, &data, self.people_place().unwrap_or_default().as_file_into()) {
            Ok(v) => {
                self.ui.backstage = None;
                if v.get("kind").and_then(Value::as_str) == Some("contacts") {
                    self.ui.dialog = Some(Dialog::AddFromFile(Box::new(dialogs::FileHolds::from_picked_answer(&v, name, data))));
                } else {
                    self.ui.dialog = Some(Dialog::preview(&v, &self.session.clock));
                }
            }
            Err(e) => self.session.notice(tf!("Couldn't open {file}: {error}", file = name, error = why(&e)), true),
        }
    }

    /// Add a calendar or contacts file which the user agreed to, and show it.
    pub(crate) fn add_file(&mut self, path: &str, to: &dialogs::FilePlace) {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        let result = self.session.run("file.add", &to.params(path));
        self.finish_add_file(&name, result);
    }

    /// Add the bytes kept by the browser confirmation dialog.
    pub(crate) fn add_picked_contacts(&mut self, name: &str, data: Vec<u8>, to: &dialogs::FilePlace) {
        let result = self.session.add_picked(name, &data, to.as_file_into());
        self.finish_add_file(name, result);
    }

    fn finish_add_file(&mut self, name: &str, result: quatrelle_engine::CmdResult) {
        match result {
            Ok(v) => {
                let left_out = counted(&v, "skipped");
                let left_out =
                    if left_out > 0 { format!(" {}", tf!("Left out because they couldn't be read: {n}", n = left_out)) } else { String::new() };
                let calendar = v.get("kind").and_then(Value::as_str) == Some("calendar");
                let added = if calendar {
                    self.run("view.calendar", json!({}));
                    tf!("Added to your calendar from {file}: {n}", file = name, n = counted(&v, "added"))
                } else {
                    self.run("view.people", json!({}));
                    tf!("Added to your contacts from {file}: {n}", file = name, n = counted(&v, "added"))
                };
                self.session.notice(format!("{added}{left_out}"), false);
            }
            Err(e) => self.session.notice(tf!("Couldn't open {file}: {error}", file = name, error = why(&e)), true),
        }
    }

    /// Export the captured people view as CSV. The browser serializes without a path and
    /// downloads; the native command writes only after the system's Save dialog answers.
    pub(crate) fn export_contacts_csv(&mut self, scope: ContactsScope) {
        if self.services.downloads() {
            match self.session.contacts_csv(&scope.query, scope.account(), scope.book()) {
                Ok(csv) => {
                    // The browser shows its own download; this service has no failure answer to report.
                    self.services.download("contacts.csv", &csv.bytes);
                    self.say_written("contacts.csv", csv.contacts as u64, &scope);
                    self.say_csv_left_out(csv.incomplete as u64, csv.groups as u64);
                }
                Err(e) => self.contacts_not_exported(e),
            }
            return;
        }
        if let Some(v) = self.contacts_saved("contacts.exportCsv", "contacts.csv", &scope, Action::ExportContactsCsv(scope.clone())) {
            self.say_csv_left_out(counted(&v, "incomplete"), counted(&v, "groups"));
        }
    }

    /// [`MailApp::export_contacts_csv`] as one file of contact cards, which holds everything.
    pub(crate) fn export_contacts_vcf(&mut self, scope: ContactsScope) {
        if self.services.downloads() {
            let mut bytes = Vec::new();
            match self.session.write_contacts_vcf(&scope.query, scope.account(), scope.book(), &mut bytes) {
                Ok(said) => {
                    self.services.download("contacts.vcf", &bytes);
                    self.say_written("contacts.vcf", said.contacts.saturating_add(said.groups) as u64, &scope);
                    self.say_vcf_left_out(&said.answer());
                }
                Err(e) => self.contacts_not_exported(e),
            }
            return;
        }
        if let Some(v) = self.contacts_saved("contacts.exportVcf", "contacts.vcf", &scope, Action::ExportContactsVcf(scope.clone())) {
            self.say_vcf_left_out(&v);
        }
    }

    /// Ask where to save an export (`again` once that's answered), then write it: the command's
    /// answer once it's saved, and said to be with how many it has.
    fn contacts_saved(&mut self, command: &'static str, name: &str, scope: &ContactsScope, again: Action) -> Option<Value> {
        let path = self.file_answer_one(FileAsk::Save(name.into()), again)?;
        match self.session.run(command, &scope.params(&path)) {
            Ok(v) => {
                // (A CSV's groups are those left out of it, a `.vcf`'s those in it.)
                let groups = if v.get("groupsLeftOut").is_some() { counted(&v, "groups") } else { 0 };
                self.say_written(&path.display().to_string(), counted(&v, "contacts").saturating_add(groups), scope);
                Some(v)
            }
            Err(e) => {
                self.contacts_not_exported(e);
                None
            }
        }
    }

    /// Say how many contacts went in `file`, and what kept it from being everyone.
    fn say_written(&mut self, file: &str, contacts: u64, scope: &ContactsScope) {
        let written = tf!("Contacts written to {file}: {n}.", file = file, n = contacts);
        let said: Vec<String> = std::iter::once(written).chain(scope.said(&self.session)).collect();
        self.session.notice(said.join(" "), false);
    }

    fn say_csv_left_out(&mut self, incomplete: u64, groups: u64) {
        let incomplete = (incomplete > 0).then(|| {
            tf!(
                "Contacts with more than a CSV file can hold (a picture, a sixth e-mail address…): {n}. “Export contacts (.vcf)” makes a file that keeps everything.",
                n = incomplete
            )
        });
        self.say_left_out([incomplete, (groups > 0).then(|| tf!("Contact groups left out: {n}.", n = groups))]);
    }

    /// What `contacts.exportVcf` answered couldn't be in the file, or isn't yet.
    fn say_vcf_left_out(&mut self, v: &Value) {
        let [coming, groups, pictures] = ["coming", "groupsLeftOut", "picturesLeftOut"].map(|field| counted(v, field));
        let [refused, past] = ["picturesNotGiven", "picturesPastHeld"].map(|field| counted(v, field));
        self.say_left_out([
            (coming > 0)
                .then(|| tf!("Pictures and contact groups still coming from the server: {n}. Export again in a moment to have them.", n = coming)),
            (groups > 0).then(|| tf!("Contact groups left out, with a member who has no address or can't be read here: {n}.", n = groups)),
            (refused > 0).then(|| tf!("Pictures the server didn't give, though asked more than once: {n}.", n = refused)),
            (past > 0).then(|| {
                tf!(
                    "Pictures left out, more than can be kept at once: {n}. Export one address book at a time, or search for some, to have them.",
                    n = past
                )
            }),
            (pictures > 0).then(|| tf!("Pictures left out, too big to be kept on this computer: {n}.", n = pictures)),
        ]);
    }

    /// Say what an export couldn't take: a notice of its own, which stays as an error's does.
    fn say_left_out(&mut self, said: impl IntoIterator<Item = Option<String>>) {
        let said: Vec<String> = said.into_iter().flatten().collect();
        if !said.is_empty() {
            self.session.notice(said.join(" "), true);
        }
    }

    fn contacts_not_exported(&mut self, error: quatrelle_engine::CmdError) {
        self.session.notice(tf!("Couldn't export contacts: {error}", error = why(&error)), true);
    }
}
