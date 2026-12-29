// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's own sign-in page (OpenID Connect) in an account's windows: looked for by
//! itself as an Exchange account is added, once its address is typed, and in an account's
//! settings once the box is ticked; shown with its host, and waited for while the browser is on it.
//!
//! What is hostile here: the page found, which whoever answers for the address's mail server
//! chose. What is protected: where the user signs in. The host is said whole before anything
//! goes there, one off the address's domain says so, the browser opens only by a click on the
//! page's own button (or Connect or Save, once it's filled in), never by Enter in a field, and the password typed here never goes
//! with it.

use quatrelle_engine::model::addr::sign_in_page::{OIDC_CLIENT_ID, PageShown, page_shown};
use quatrelle_engine::model::{oidc_issuer_typed, valid_oidc_client_id, valid_oidc_issuer};

use super::*;
use crate::look::fields::focus_selecting_all;

/// The most addresses a window remembers having asked about.
const ASKED_MAX: usize = 32;

/// What a window knows of the page looked for.
#[derive(Clone, Debug, Default)]
pub struct PageSearch {
    /// The addresses it asked about (lower case), those left before they were answered aside.
    asked: Vec<String>,
    /// The address a password was chosen for instead.
    declined: Option<String>,
    /// The address whose page has been shown: the client ID was offered with it, once.
    offered: Option<String>,
    /// The issuer filled in from a page found, not typed: it goes with its address.
    filled: Option<String>,
    /// The box was ticked: the fields are filled in once the page is known.
    fill: bool,
    /// The page has just been found: brought into sight, wherever the window is scrolled.
    into_sight: bool,
    /// The client ID's field takes the keyboard, what it holds selected.
    select_id: bool,
    /// The password's box takes the keyboard; and whether it had it last frame.
    pub(super) to_password: bool,
    pub(super) in_password: bool,
}

/// What there is to show of the page this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Page {
    None,
    Sought,
    /// Found: its issuer, and what's said of it.
    Found(String, PageShown),
}

impl Page {
    pub(super) fn found(&self) -> bool {
        matches!(self, Page::Found(..))
    }
}

fn key(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

impl PageSearch {
    /// Asks for `email`'s page, unless this window has: whatever an earlier window was told.
    fn ask(&mut self, email: &str, acts: &mut Vec<Action>) {
        if self.asked.iter().any(|e| e == email) || !quatrelle_engine::model::addr::is_valid_email(email) {
            return;
        }
        if self.asked.len() >= ASKED_MAX {
            self.asked.remove(0);
        }
        self.asked.push(email.to_string());
        acts.push(Action::Run("account.findSignInPage", json!({"email": email, "again": true})));
    }

    /// Leaves the search under way for `email`; asked for again, it starts over.
    fn leave(&mut self, email: &str, acts: &mut Vec<Action>) {
        self.asked.retain(|e| e != email);
        acts.push(Action::Run("account.findSignInPage", json!({"stop": true})));
    }

    /// The issuer found for `email`, when this window asked.
    fn found<'a>(&self, s: &'a Session, email: &str) -> Option<&'a str> {
        s.sign_in_page(email).flatten().filter(|_| self.asked.iter().any(|e| e == email))
    }

    fn sought(&self, s: &Session, email: &str) -> bool {
        s.sign_in_page_sought() == Some(email)
    }

    /// The box just ticked: the page is looked for when none is typed, and fills in the fields
    /// once it's known.
    fn ticked(&mut self, email: &str, issuer: &str, acts: &mut Vec<Action>) {
        if issuer.trim().is_empty() {
            self.fill = true;
            self.ask(email, acts);
        }
    }

    /// Whether `issuer` was filled in from a page found, not typed.
    pub(super) fn filled_in(&self, issuer: &str) -> bool {
        self.filled.as_deref().is_some_and(|f| f == oidc_issuer_typed(issuer))
    }

    /// Tests: the box ticked for `email`, its page asked for.
    #[cfg(test)]
    pub(crate) fn tick(&mut self, email: &str) {
        self.fill = true;
        self.asked.push(email.to_string());
    }

    /// Once the page is known, the fields that are empty are filled in with it.
    fn fill_in(&mut self, s: &Session, email: &str, issuer: &mut String, client_id: &mut String) {
        if !self.fill || self.sought(s, email) {
            return;
        }
        let Some(found) = self.found(s, email) else {
            self.fill &= s.sign_in_page(email).is_none();
            return;
        };
        self.fill = false;
        if issuer.trim().is_empty() {
            *issuer = found.to_string();
            self.filled = Some(found.to_string());
            if client_id.trim().is_empty() {
                *client_id = OIDC_CLIENT_ID.to_string();
            }
        }
    }
}

impl AccountForm {
    /// The address was changed: the search for the one before is left, and what a page found for it
    /// filled in goes.
    pub(super) fn page_address_changed(&mut self, s: &Session, acts: &mut Vec<Action>) {
        if let Some(sought) = s.sign_in_page_sought().filter(|e| *e != key(&self.email)).map(str::to_string) {
            self.page.leave(&sought, acts);
        }
        // Nor is its page waited for in the browser any more.
        if waiting(self.oidc, &self.check, s) {
            leave(&mut self.check, &mut self.page, acts);
            self.page.select_id = false;
        }
        if self.page.filled.take().is_some_and(|f| f == self.oidc_issuer) {
            self.oidc = false;
            self.oidc_issuer.clear();
        }
        if self.page.offered.take().is_some() && self.oidc_issuer.trim().is_empty() && self.oidc_client_id == OIDC_CLIENT_ID {
            self.oidc_client_id.clear();
        }
        (self.page.declined, self.page.fill) = (None, false);
    }

    /// Whether the account is one an Exchange server's own page could sign in: not Microsoft's,
    /// nor one whose logon security was chosen (this computer's session, Kerberos, NTLM).
    fn may_have_a_page(&self, s: &Session, email: &str) -> bool {
        let microsoft = matches!(s.discovered.get(email), Some(Some((Some(c), _))) if c.graph.is_some());
        self.ews && !self.graph && !self.kerberos.chosen() && !microsoft
    }

    /// Looks for the page of the address typed, once, before a password is asked: called when the
    /// address's box doesn't have the keyboard.
    pub(super) fn look_for_page(&mut self, ui: &Ui, s: &Session, acts: &mut Vec<Action>) {
        let (email, before) = (key(&self.email), acts.len());
        if self.may_have_a_page(s, &email) && self.page.declined.as_deref() != Some(&email) && self.oidc_issuer.trim().is_empty() {
            self.page.ask(&email, acts);
        }
        // What's asked shows from the next frame.
        if acts.len() > before {
            ui.ctx().request_repaint();
        }
    }

    /// What there is to show of the page for the address typed: nothing once a password was
    /// chosen, or another page typed.
    pub(super) fn page(&mut self, s: &Session) -> Page {
        let email = key(&self.email);
        if !self.may_have_a_page(s, &email) || !self.oidc && self.page.declined.as_deref() == Some(&email) {
            return Page::None;
        }
        if self.page.sought(s, &email) {
            return if self.oidc { Page::None } else { Page::Sought };
        }
        let Some(found) = self.page.found(s, &email) else { return Page::None };
        let typed = oidc_issuer_typed(&self.oidc_issuer);
        if typed != found && (self.oidc || !typed.is_empty()) {
            return Page::None;
        }
        let Some(shown) = page_shown(&email, found) else { return Page::None };
        let found = found.to_string();
        if self.page.offered.as_deref() != Some(&email) {
            self.page.offered = Some(email);
            self.page.into_sight = true;
            if self.oidc_client_id.trim().is_empty() {
                self.oidc_client_id = OIDC_CLIENT_ID.to_string();
            }
        }
        Page::Found(found, shown)
    }

    /// Whether `page`, as it's shown, is the only way in: its server takes no password, so none is
    /// asked for or tried unless the user says so.
    pub(super) fn page_alone(&self, s: &Session, page: &Page) -> bool {
        page.found() && s.sign_in_page_alone(&self.email)
    }

    /// A password instead: the search is left, the page put away, the password's box ready.
    fn use_a_password(&mut self, s: &Session, acts: &mut Vec<Action>) {
        let email = key(&self.email);
        if self.page.sought(s, &email) {
            self.page.leave(&email, acts);
        }
        (self.oidc, self.page.fill, self.page.to_password) = (false, false, true);
        self.page.declined = Some(email);
    }

    /// Under the address and the name: the page looked for, found, or waited for in the browser.
    pub(super) fn page_ui(&mut self, ui: &mut Ui, s: &Session, t: &Tokens, page: &Page, acts: &mut Vec<Action>) {
        if waiting(self.oidc, &self.check, s) {
            ui.add_space(6.0);
            wait_ui(ui, t, &self.email, &self.oidc_issuer);
            return;
        }
        match page {
            Page::None => {}
            Page::Sought => {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    looking(ui, t);
                    if ui.button(tl!("Use a password")).clicked() {
                        self.use_a_password(s, acts);
                    }
                });
            }
            Page::Found(issuer, shown) => {
                ui.add_space(6.0);
                let at = self.found_ui(ui, s, t, issuer, shown, acts);
                if std::mem::take(&mut self.page.into_sight) {
                    ui.scroll_to_rect(at, None);
                }
            }
        }
    }

    /// The page found: where it is, the client ID it knows Quatrelle by, and its button. Where
    /// it's drawn.
    fn found_ui(&mut self, ui: &mut Ui, s: &Session, t: &Tokens, issuer: &str, shown: &PageShown, acts: &mut Vec<Action>) -> egui::Rect {
        let frame = egui::Frame::new().fill(t.chrome).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
            let w = ui.available_width();
            ui.set_width(w);
            // Off the address's domain, whose page it is isn't known: only who announced it.
            let whose = match &shown.off {
                None => tl!("Your organisation has its own sign-in page").to_string(),
                Some(domain) => tf!("The mail server of {domain} announces a sign-in page", domain = domain),
            };
            ui.add(egui::Label::new(RichText::new(whose).strong()).wrap());
            ui.add_space(2.0);
            page_said(ui, t, shown);
            ui.label(RichText::new(tl!("in your browser: no password stored")).color(t.faint).small());
            ui.add_space(6.0);
            client_id_field(ui, t, w, &mut self.oidc_client_id, &mut self.page.select_id);
            ui.add_space(6.0);
            let ready = valid_oidc_client_id(self.oidc_client_id.trim()) && !self.check.running(s);
            // (On two lines where the words are long: the window stays as wide as it was.)
            ui.horizontal_wrapped(|ui| {
                // One whose name imitates the domain isn't put forward.
                let go = if shown.imitates {
                    ui.add_enabled(ready, egui::Button::new(tl!("Sign in on this page")))
                } else {
                    widgets::accent_button(ui, crate::icons::Icon::Person, "Sign in on this page", t, ready)
                };
                if go.clicked() {
                    (self.oidc, self.error) = (true, None);
                    self.oidc_issuer = issuer.to_string();
                    self.page.filled = Some(issuer.to_string());
                    self.check.ask(s, self.params(), acts);
                }
                if ui.button(tl!("Use a password")).clicked() {
                    self.use_a_password(s, acts);
                }
            });
        });
        frame.response.rect
    }
}

/// Whether the browser is on the page and waited for: the check of an account that signs in there.
pub(super) fn waiting(oidc: bool, check: &Check, s: &Session) -> bool {
    oidc && check.running(s)
}

/// The wait left (Cancel, Escape): nothing more is heard of the page, and the client ID's field is
/// ready to be changed.
fn leave(check: &mut Check, page: &mut PageSearch, acts: &mut Vec<Action>) {
    check.refused();
    page.select_id = true;
    acts.push(Action::Run("account.stopCheck", json!({})));
}

impl Dialog {
    /// Whether the window waits for a sign-in page in the browser.
    pub(crate) fn waits_for_a_page(&self, s: &Session) -> bool {
        match self {
            Dialog::AddAccount(f) => waiting(f.oidc, &f.check, s),
            Dialog::EditAccount(f) => waiting(f.oidc, &f.check, s),
            _ => false,
        }
    }

    /// Cancel or Escape while the browser is waited for: back to the client ID, the window open.
    /// Whether it was waiting. Not waiting, the window closes: a sign-in its check made in the
    /// browser goes with it.
    pub(crate) fn leave_the_page(&mut self, s: &Session, acts: &mut Vec<Action>) -> bool {
        if !self.waits_for_a_page(s) {
            let made = match self {
                Dialog::AddAccount(f) => f.check.answered(s),
                Dialog::EditAccount(f) => f.check.answered(s),
                _ => false,
            };
            if made {
                acts.push(Action::Run("account.stopCheck", json!({})));
            }
            return false;
        }
        match self {
            Dialog::AddAccount(f) => {
                leave(&mut f.check, &mut f.page, acts);
                // A page typed by hand has its fields under Server settings.
                f.advanced |= !f.page(s).found();
            }
            Dialog::EditAccount(f) => leave(&mut f.check, &mut f.page, acts),
            _ => {}
        }
        true
    }
}

/// The page is being looked for.
fn looking(ui: &mut Ui, t: &Tokens) {
    ui.spinner();
    ui.label(RichText::new(tl!("Looking for your organisation's sign-in page…")).color(t.faint).small());
}

/// Where the page is: its host, whole, and what's to be known of it.
fn page_said(ui: &mut Ui, t: &Tokens, shown: &PageShown) {
    let said = tf!("You are going to sign in on {host}", host = shown.host);
    let r = ui.add(egui::Label::new(with_host(ui, &said, &shown.host, t.text)).wrap());
    read_as_it_shows(ui, &r);
    let Some(domain) = &shown.off else { return };
    let said = tf!(
        "This page isn't on {domain}, your address's domain. Many organisations have theirs elsewhere: if you don't know this name, ask your administrator before you go on.",
        domain = domain
    );
    ui.add(egui::Label::new(RichText::new(said).color(t.warn).small()).wrap());
    if shown.imitates {
        let said = tf!("Its name looks like {domain}, and isn't: check it letter by letter.", domain = domain);
        ui.add(egui::Label::new(RichText::new(said).color(t.danger).small()).wrap());
    }
}

/// A screen reader reads it when it comes, wherever the keyboard is.
fn read_as_it_shows(ui: &Ui, r: &egui::Response) {
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
}

/// `text` with `host` in bold in it.
fn with_host(ui: &Ui, text: &str, host: &str, color: egui::Color32) -> egui::text::LayoutJob {
    let size = egui::TextStyle::Body.resolve(ui.style()).size;
    let mut job = egui::text::LayoutJob::default();
    let mut add = |part: &str, font| job.append(part, 0.0, egui::TextFormat::simple(font, color));
    match text.split_once(host) {
        Some((before, after)) => {
            add(before, theme::regular(size));
            add(host, theme::bold(size));
            add(after, theme::regular(size));
        }
        None => add(text, theme::regular(size)),
    }
    job
}

/// The browser is on the page: what to do there, and if it shows an error (the provider says it
/// in the browser alone: Quatrelle is told nothing).
fn wait_ui(ui: &mut Ui, t: &Tokens, email: &str, issuer: &str) {
    egui::Frame::new().fill(t.chrome).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let said = match page_shown(email, &oidc_issuer_typed(issuer)) {
            Some(p) => tf!("Finish signing in in your browser, on {host}.", host = p.host),
            None => tl!("Finish signing in in your browser.").to_string(),
        };
        ui.horizontal_top(|ui| {
            ui.spinner();
            let r = ui.add(egui::Label::new(RichText::new(said).color(t.text)).wrap());
            read_as_it_shows(ui, &r);
        });
        ui.add_space(4.0);
        let help = tl!("If the page shows an error, check the application ID with your administrator: Cancel brings you back to it.");
        ui.add(egui::Label::new(RichText::new(help).color(t.dim).small()).wrap());
    });
}

/// The public client ID registered at the page for Quatrelle.
fn client_id_field(ui: &mut Ui, t: &Tokens, w: f32, client_id: &mut String, select: &mut bool) {
    let name = tl!("Application (client) ID");
    ui.label(RichText::new(name).color(t.dim).small());
    let r = ui.add_sized([w, 26.0], egui::TextEdit::singleline(client_id).hint_text(OIDC_CLIENT_ID).char_limit(100)).accessible_name(name);
    focus_selecting_all(ui, &r, client_id, select);
    let typed = client_id.trim();
    if !typed.is_empty() && !valid_oidc_client_id(typed) {
        ui.label(RichText::new(tl!("That isn't an application (client) ID.")).color(t.warn).small());
    } else {
        let help = tl!("Leave it as it is unless your administrator gave you another.");
        ui.add(egui::Label::new(RichText::new(help).color(t.faint).small()).wrap());
    }
}

/// The page's part of an account's form.
pub(super) struct PageFields<'a> {
    pub on: &'a mut bool,
    pub issuer: &'a mut String,
    pub client_id: &'a mut String,
    pub search: &'a mut PageSearch,
    pub email: &'a str,
    /// The page is shown above with its client ID and its button (the Add account window's).
    pub shown_above: bool,
}

/// Sign in on the organisation's own OpenID Connect page (an Exchange server whose organisation
/// runs its own sign-in, grommunio in `oidc` mode, a Keycloak of its own…): its issuer's address
/// and the public client ID registered there. Ticked with no page typed, the page is looked for
/// and fills them in. Ticked, no password is asked; Connect waits for both fields to check
/// ([`AccountForm::oidc_ready`]).
pub(super) fn fields(ui: &mut Ui, t: &Tokens, w: f32, s: &Session, f: PageFields<'_>, acts: &mut Vec<Action>) {
    let email = key(f.email);
    ui.add_space(6.0);
    let was = *f.on;
    widgets::checkbox_wrapped(ui, f.on, tl!("Sign in on your organisation's own page (OpenID Connect)"));
    if !*f.on {
        return;
    }
    // (Known from the next frame on: what an earlier window was told isn't taken.)
    if was {
        f.search.fill_in(s, &email, f.issuer, f.client_id);
    } else {
        f.search.ticked(&email, f.issuer, acts);
        ui.ctx().request_repaint();
    }
    ui.add(
        egui::Label::new(
            RichText::new(tl!("The organisation's sign-in page: you sign in there in the browser, and no password is stored."))
                .color(t.faint)
                .small(),
        )
        .wrap(),
    );
    if f.search.sought(s, &email) {
        ui.horizontal_wrapped(|ui| looking(ui, t));
    }
    let name = tl!("Sign-in page address");
    ui.label(RichText::new(name).color(t.dim).small());
    ui.add_sized([w, 26.0], egui::TextEdit::singleline(f.issuer).hint_text("https://login.example.com/realms/mail")).accessible_name(name);
    let typed = oidc_issuer_typed(f.issuer);
    if !typed.is_empty() && !valid_oidc_issuer(&typed) {
        ui.label(RichText::new(tl!("That isn't a sign-in page address (https://…).")).color(t.warn).small());
    }
    if f.shown_above {
        return;
    }
    // Filled in, not typed: said as it is before the browser opens there.
    if f.search.filled_in(&typed)
        && let Some(shown) = page_shown(&email, &typed)
    {
        page_said(ui, t, &shown);
    }
    client_id_field(ui, t, w, f.client_id, &mut f.search.select_id);
}

/// The settings of an account whose page is waited for in the browser.
pub(super) fn wait_in_settings(ui: &mut Ui, t: &Tokens, f: &EditForm, s: &Session) {
    if waiting(f.oidc, &f.check, s) {
        ui.add_space(6.0);
        wait_ui(ui, t, &f.email, &f.oidc_issuer);
    }
}
