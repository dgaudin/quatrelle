// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's settings checked before it's added (Connect) or its servers are saved (Save):
//! each server signed in to once (`account.check`), then the account added or saved as it was
//! checked. What failed is said under the field it's about while the window is open, rather than
//! found once the account is there. A certificate refused is a certificate to check, said with
//! the names it's made out to, never one to go on past from here. Where what failed may not be
//! the settings (nothing answered, no network), the account can be added (or saved) anyway.

use super::*;
use quatrelle_engine::AccountCheck;
use quatrelle_engine::model::{Checked, CheckedAt};

/// A form's check: what was asked, and the answer already acted on.
#[derive(Clone, Debug, Default)]
pub struct Check {
    /// The session's latest check before this form asked (the form's is past it), and the
    /// params checked: what's added or saved once they pass, whatever was typed since.
    asked: Option<(u64, serde_json::Value)>,
    /// The answer already acted on, by its number.
    seen: u64,
}

/// What a check said under one field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub error: String,
    /// The server's certificate was refused: a certificate to check.
    pub certificate: bool,
}

/// What a check said, by where: the window says each under its field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub password: Option<Note>,
    pub incoming: Option<Note>,
    pub outgoing: Option<Note>,
    /// The outgoing server's own password (its own user name signs in to it).
    pub smtp_password: Option<Note>,
    /// What failed may not be the settings (no network, a server down for now).
    pub anyway: bool,
}

/// The fields a check says something under, in the window's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Password,
    Incoming,
    Outgoing,
    SmtpPassword,
}

impl Said {
    /// Something to say about the servers' rows (Server settings opens for it).
    pub fn in_servers(&self) -> bool {
        self.incoming.is_some() || self.outgoing.is_some() || self.smtp_password.is_some()
    }

    /// What's said under `field`.
    pub fn at(&self, field: Field) -> Option<&Note> {
        match field {
            Field::Password => self.password.as_ref(),
            Field::Incoming => self.incoming.as_ref(),
            Field::Outgoing => self.outgoing.as_ref(),
            Field::SmtpPassword => self.smtp_password.as_ref(),
        }
    }

    /// The first field something is said under.
    pub fn first(&self) -> Option<Field> {
        [Field::Password, Field::Incoming, Field::Outgoing, Field::SmtpPassword].into_iter().find(|f| self.at(*f).is_some())
    }
}

impl Check {
    /// Check `params` (`account.check`'s: `account.add`'s, or `account.update`'s).
    pub(crate) fn ask(&mut self, s: &Session, params: serde_json::Value, acts: &mut Vec<Action>) {
        self.forget();
        self.asked = Some((s.account_check().map_or(0, |c| c.check), params.clone()));
        acts.push(Action::Submit("account.check", params));
    }

    /// The command refused the params (said on the form's error line): nothing is being checked.
    pub(crate) fn refused(&mut self) {
        self.forget();
    }

    /// The params asked about wiped, then dropped: they carry the password typed.
    fn forget(&mut self) {
        if let Some((_, params)) = self.asked.as_mut() {
            crate::wipe_strings(params);
        }
        self.asked = None;
    }

    /// The form's check, when it asked for one.
    fn current<'a>(&self, s: &'a Session) -> Option<&'a AccountCheck> {
        let (after, _) = self.asked.as_ref()?;
        s.account_check().filter(|c| c.check > *after)
    }

    /// Being checked: asked, and not answered yet.
    pub(crate) fn running(&self, s: &Session) -> bool {
        self.asked.is_some() && !self.current(s).is_some_and(AccountCheck::done)
    }

    /// Asked, and answered.
    pub(crate) fn answered(&self, s: &Session) -> bool {
        self.current(s).is_some_and(AccountCheck::done)
    }

    /// The answer, the first frame it's there (to act on once), with the params it checked.
    pub(crate) fn fresh<'a>(&mut self, s: &'a Session) -> Option<(&'a AccountCheck, serde_json::Value)> {
        let c = self.current(s).filter(|c| c.done() && c.check != self.seen)?;
        self.seen = c.check;
        Some((c, self.checked_params()?))
    }

    /// The params checked, to add or save anyway.
    pub(crate) fn checked_params(&self) -> Option<serde_json::Value> {
        self.asked.as_ref().map(|(_, p)| p.clone())
    }

    /// Whether the form still says what was checked: going on anyway goes on with that, so it's
    /// offered only until a field is changed (then the button checks again). `params`, the
    /// form's now (with its password), are wiped once compared.
    pub(crate) fn still(&self, mut params: serde_json::Value) -> bool {
        let same = self.asked.as_ref().is_some_and(|(_, p)| *p == params);
        crate::wipe_strings(&mut params);
        same
    }

    /// What the form's last answer said, by field (`own_smtp`: the outgoing server has its own
    /// user name and password).
    pub(crate) fn said(&self, s: &Session, own_smtp: bool) -> Said {
        let Some(c) = self.current(s).filter(|c| c.done()) else { return Said::default() };
        let mut said = Said { anyway: c.may_add_anyway(), ..Said::default() };
        for (checked, outgoing) in [(&c.incoming, false), (&c.outgoing, true)] {
            let Some(Checked::Failed { error, at }) = checked else { continue };
            // A certificate is said under its server's row: the name there may be what's wrong.
            let slot = match at {
                CheckedAt::Password if outgoing && own_smtp => &mut said.smtp_password,
                CheckedAt::Password => &mut said.password,
                _ if outgoing => &mut said.outgoing,
                _ => &mut said.incoming,
            };
            if slot.is_none() {
                *slot = Some(Note { error: error.clone(), certificate: *at == CheckedAt::Certificate });
            }
        }
        said
    }
}

/// The window closed (or its form replaced): what was asked about is wiped with it.
impl Drop for Check {
    fn drop(&mut self) {
        self.forget();
    }
}

/// Where the window is told to scroll to what a check said.
fn scroll_id() -> egui::Id {
    egui::Id::unique("account-check-said")
}

/// A check failed: the window scrolls to the first thing it says (a server's row can be below
/// the fold, the buttons all there is in sight).
pub(crate) fn scroll_to_said(ui: &Ui) {
    ui.data_mut(|d| d.insert_temp(scroll_id(), true));
}

/// Something said at `r`: scrolled to, when it's the first since the answer.
fn shown_at(ui: &Ui, r: egui::Rect) {
    if ui.data_mut(|d| d.remove_temp::<bool>(scroll_id())).unwrap_or(false) {
        ui.scroll_to_rect(r, Some(egui::Align::Center));
    }
}

/// A failure under its field, when there's one: a certificate refused with what to do about it
/// (no way past it here); under the first, why the account may go on anyway, when it may.
pub(crate) fn under(ui: &mut Ui, t: &Tokens, said: &Said, field: Field) {
    let Some(note) = said.at(field) else { return };
    ui.add_space(2.0);
    let r = ui
        .scope(|ui| {
            if note.certificate {
                ui.label(RichText::new(tl!("Certificate to check")).strong().color(t.danger).small());
            }
            // Quatrelle's own wording in the catalogs, a server's text as it came.
            let error = crate::i18n::error(&note.error);
            ui.add(egui::Label::new(RichText::new(error).color(t.danger).small()).wrap());
            let more = if note.certificate {
                Some(tl!(
                    "Quatrelle connects only to a server whose certificate it can check. Check the server name, or ask whoever runs the server."
                ))
            } else if said.anyway && said.first() == Some(field) {
                Some(tl!("A server didn't answer as expected. Check the settings, or go on anyway: Quatrelle keeps trying to connect."))
            } else {
                None
            };
            if let Some(more) = more {
                ui.add(egui::Label::new(RichText::new(more).color(t.dim).small()).wrap());
            }
        })
        .response
        .rect;
    shown_at(ui, r);
}

/// The window's main button `ok`, `also` beside it when there's one (Add anyway, already in the
/// interface's language), and Cancel: whether each was pressed. `busy`: the settings being
/// checked, a spinner beside the buttons. The main button is the default one, pressed by Enter,
/// unless it opens the browser on a page that was found (`click_only`): a click says it was read.
pub(crate) fn buttons(ui: &mut Ui, t: &Tokens, ok: &str, ok_enabled: bool, also: Option<&str>, busy: bool, click_only: bool) -> (bool, bool, bool) {
    let mut res = (false, false, false);
    if !in_footer(ui) {
        ui.add_space(10.0);
    }
    button_row(ui, |ui| {
        res.0 = widgets::primary_button(ui, ok, t, ok_enabled).clicked();
        if let Some(also) = also {
            res.1 = ui.button(also).clicked();
        }
        res.2 = ui.button(tl!("Cancel")).clicked();
        if busy {
            ui.label(RichText::new(tl!("Checking the settings…")).color(t.dim).small());
            ui.spinner();
        }
    });
    res.0 |= ok_enabled && !click_only && !res.1 && !res.2 && enter(ui);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each failure lands under its field: the outgoing server's own password apart, a refused
    /// certificate under its server's row, and a refused password never added anyway.
    #[test]
    fn each_failure_is_said_under_its_field() {
        let mut s = Session::open(None, quatrelle_engine::model::dates::Clock::new(0, 0));
        let mut acts = Vec::new();
        let mut c = Check::default();
        let params = serde_json::json!({"email": "riley@studio.example", "password": "pw"});
        c.ask(&s, params.clone(), &mut acts);
        assert!(matches!(acts.as_slice(), [Action::Submit("account.check", _)]) && c.running(&s));
        let n = s.run("account.check", &params).unwrap()["check"].as_u64().unwrap();
        assert!(c.running(&s) && c.said(&s, false) == Said::default());
        let failed = |at, error: &str| Checked::Failed { error: error.into(), at };
        s.apply(quatrelle_engine::model::Event::AccountChecked {
            check: n,
            incoming: failed(CheckedAt::Certificate, "The certificate shows mail.corp.test"),
            outgoing: failed(CheckedAt::Password, "sign-in failed: no"),
        });
        assert!(!c.running(&s));
        let said = c.said(&s, true);
        assert_eq!(said.incoming, Some(Note { error: "The certificate shows mail.corp.test".into(), certificate: true }));
        assert_eq!((said.smtp_password.as_ref().map(|n| n.error.as_str()), said.password.as_ref()), (Some("sign-in failed: no"), None));
        assert!(said.in_servers() && !said.anyway, "neither a certificate nor a password refused is gone on past");
        assert_eq!(c.said(&s, false).password.map(|n| n.error), Some("sign-in failed: no".to_string()));
        assert_eq!(c.said(&s, false).first(), Some(Field::Password));
        // Acted on once; going on anyway only with what was checked.
        assert!(c.fresh(&s).is_some() && c.fresh(&s).is_none());
        assert!(c.still(params.clone()) && !c.still(serde_json::json!({"email": "riley@studio.example", "password": "pw2"})));
        assert!(crate::tests::wiped::was("pw2"), "the form's params wiped once compared");
        c.refused();
        assert!(!c.running(&s) && c.said(&s, false) == Said::default());
    }
}
