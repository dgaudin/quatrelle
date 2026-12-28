// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An Exchange account's « logon security » (Kerberos under Negotiate): the form's list and its
//! realm and domain-controller fields, with a button that asks `account.findKdcs` — no
//! credential is sent to get them — and the words for each Kerberos problem a check can say.

use super::*;
use quatrelle_engine::model::addr::kerberos::{KDC_PORT, KerberosProblem, LogonSecurity, SESSION_SIGN_IN, kdc_target, realm_of};

/// Whether a proposed controller looks off: outside the realm's own domain, or on a port other
/// than 88. The proposal is shown in warning color when one does (a hostile DNS can name
/// anything in `_kerberos._tcp.<realm>`).
pub(crate) fn suspicious_controller(kdcs: &[String], realm: &str) -> bool {
    let dom = realm.to_ascii_lowercase();
    kdcs.iter().any(|k| match kdc_target(k) {
        None => true,
        Some((h, p)) => p != KDC_PORT || (h != dom && !h.ends_with(&format!(".{dom}"))),
    })
}

/// The Kerberos part of an account form (EWS accounts, not on the organisation's sign-in page).
#[derive(Clone, Debug)]
pub struct KerberosForm {
    pub security: LogonSecurity,
    /// The realm in capitals (`EXAMPLE.ORG`).
    pub realm: String,
    /// The confirmed controllers, one per line (`host` or `host:port`).
    pub kdcs: String,
    /// This computer's session signs in, whatever the three above say (they stay as they were).
    pub session: bool,
}

impl Default for KerberosForm {
    fn default() -> Self {
        KerberosForm { security: LogonSecurity::Negotiate, realm: String::new(), kdcs: String::new(), session: false }
    }
}

impl KerberosForm {
    pub fn of(c: &AccountConfig) -> Self {
        match &c.kerberos {
            Some(k) => KerberosForm { security: k.security, realm: k.realm.clone(), kdcs: k.kdcs.join("\n"), session: k.session },
            None => KerberosForm::default(),
        }
    }

    /// The params `account.add` / `account.update` read: the security choice, and the realm and
    /// controllers when it isn't NTLM. With this computer's session, no password goes either (one
    /// typed before the choice was made is wiped), nor what isn't shown.
    pub fn params(&self, p: &mut serde_json::Value) {
        if self.session {
            if let Some(mut password) = p.as_object_mut().and_then(|o| o.remove("password")) {
                crate::wipe_strings(&mut password);
            }
            p["logonSecurity"] = json!("session");
            return;
        }
        let code = match self.security {
            LogonSecurity::Negotiate => "negotiate",
            LogonSecurity::Ntlm => "ntlm",
            LogonSecurity::Kerberos => "kerberos",
        };
        p["logonSecurity"] = json!(code);
        if self.security != LogonSecurity::Ntlm {
            p["kerberosRealm"] = json!(self.realm.trim());
            p["kerberosKdcs"] = json!(self.kdcs.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>());
        }
    }

    /// Whether how the account signs in was chosen here: another choice than the one it starts with,
    /// or a realm or controllers given.
    pub(crate) fn chosen(&self) -> bool {
        self.session || self.security != LogonSecurity::Negotiate || !self.realm.trim().is_empty() || !self.kdcs.trim().is_empty()
    }

    /// Whether the realm as typed is one.
    fn realm_ok(&self) -> bool {
        self.realm.trim().is_empty() || realm_of(&self.realm).is_some()
    }

    /// The section, in an account form. `email`/`username` are what `account.findKdcs` asks
    /// about; the button queues it and fills the fields from the latest proposal.
    pub fn ui(&mut self, ui: &mut Ui, t: &Tokens, w: f32, s: &Session, acts: &mut Vec<Action>, email: &str, username: &str) {
        ui.add_space(6.0);
        ui.label(RichText::new(tl!("Logon security")).strong().small());
        for (security, words) in [
            (LogonSecurity::Negotiate, tl!("Kerberos, then NTLM if it can't be used (Négocier)")),
            (LogonSecurity::Ntlm, tl!("NTLM or Basic, as the server proposes")),
            (LogonSecurity::Kerberos, tl!("Kerberos only")),
        ] {
            if ui.radio(!self.session && self.security == security, words).clicked() {
                (self.security, self.session) = (security, false);
            }
        }
        // Where the system can lend its session's ticket; an account set so elsewhere (its files
        // brought here) shows it all the same.
        if SESSION_SIGN_IN || self.session {
            if ui.radio(self.session, tl!("This computer's session, without a password (Kerberos)")).clicked() {
                self.session = true;
            }
            if self.session {
                super::session::needs(ui, t);
                return;
            }
        }
        if self.security == LogonSecurity::Ntlm {
            return;
        }
        ui.add(
            egui::Label::new(
                RichText::new(tl!(
                    "For an Exchange server that signs in through your organisation's domain: the realm and its domain controllers. Nothing is sent to them until you confirm them here."
                ))
                .color(t.faint)
                .small(),
            )
            .wrap(),
        );
        ui.add_space(4.0);
        ui.label(RichText::new(tl!("Kerberos realm")).color(t.dim).small());
        let typed = ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut self.realm).hint_text("EXAMPLE.ORG").char_limit(253));
        // A realm is in capitals: what is typed shows so at once (same length, the cursor stays).
        if typed.changed() {
            self.realm.make_ascii_uppercase();
        }
        if !self.realm_ok() {
            ui.label(RichText::new(tl!("A realm is capitals, digits, dots and hyphens, no dot at either end.")).color(t.warn).small());
        }
        ui.add_space(4.0);
        ui.label(RichText::new(tl!("Domain controllers, one per line")).color(t.dim).small());
        ui.add_sized([w, 52.0], egui::TextEdit::multiline(&mut self.kdcs).hint_text("kdc1.example.org\nkdc2.example.org:88").char_limit(1024));
        // Wrapped: on one line, what the button does made the window as wide as its words.
        ui.horizontal_wrapped(|ui| {
            if ui.add_sized([196.0, 26.0], egui::Button::new(tl!("Find the domain controllers"))).clicked() {
                let mut v = json!({ "email": email });
                if !username.trim().is_empty() {
                    v["username"] = json!(username.trim());
                }
                acts.push(Action::Run("account.findKdcs", v));
            }
            // B4: the button only looks; what it finds is shown for the user to adopt with
            // « Use these » — nothing is adopted by the click itself.
            ui.label(
                RichText::new(tl!("It only looks, sending no credential: what it finds is shown here, and adopted only with « Use these »."))
                    .color(t.faint)
                    .small(),
            );
            // The latest proposal for the address, once it came back: use it as it is.
            if let Some(p) = s.kdcs_proposal(email).and_then(|p| p.clone()) {
                if ui.button(tl!("Use these")).clicked() {
                    self.realm = p.realm.clone();
                    self.kdcs = p.kdcs.join("\n");
                }
                let suspicious = suspicious_controller(&p.kdcs, &p.realm);
                ui.label(
                    RichText::new(tf!("Realm {realm}, controllers: {kdcs}", realm = p.realm, kdcs = p.kdcs.join(", ")))
                        .color(if suspicious { t.warn } else { t.dim })
                        .small(),
                );
                if suspicious {
                    ui.label(
                        RichText::new(tl!("One of these controllers is outside the realm's domain or on an unusual port: check it before saving."))
                            .color(t.warn)
                            .small(),
                    );
                }
            } else if s.kdcs_proposal(email).is_some() {
                ui.label(RichText::new(tl!("No candidate server took Kerberos (Negotiate).")).color(t.dim).small());
            }
        });
    }
}

/// What a Kerberos problem says in the account's window, with what to do about it. The check's
/// error names it as `kerberos: <variant>`; [`note_for_error`] reads that back.
pub(crate) fn problem_line(p: KerberosProblem) -> &'static str {
    match p {
        KerberosProblem::Incomplete => tl!("The realm and the domain controllers aren't both set."),
        KerberosProblem::NameNotInRealm => tl!("The user name isn't of this realm: use REALM\\user or user@REALM."),
        KerberosProblem::NoKdc => tl!("No domain controller answered: check that they are reachable, or choose NTLM for now."),
        KerberosProblem::UnknownUser => tl!("The realm doesn't know this user name."),
        KerberosProblem::Skew => tl!("This computer's clock and the realm's differ by more than five minutes."),
        KerberosProblem::AccountLocked => tl!("The account is locked, disabled or expired on the realm."),
        KerberosProblem::NoServiceName => tl!("The server has no Kerberos name for itself: ask its administrator, or use NTLM."),
        KerberosProblem::Rc4Only => tl!("The realm offers only RC4, which is never used: use NTLM."),
        KerberosProblem::TicketRefused => tl!("The server refused the Kerberos ticket."),
        KerberosProblem::OtherRealm => tl!("The realm sent the account to another realm; this version doesn't follow it."),
        KerberosProblem::BadAnswer => tl!("The realm's answer couldn't be read."),
        // Of this computer's session only, which has its own words (`session.rs`).
        KerberosProblem::NoTicket | KerberosProblem::Unsupported => {
            tl!("Signing in with this computer's session didn't work. Send / Receive tries again.")
        }
    }
}

/// The Kerberos problem named in a check's error (`kerberos: <variant>`), as its line — `None`
/// when the error isn't a Kerberos one.
pub(crate) fn note_for_error(error: &str) -> Option<String> {
    let variant = error.trim().strip_prefix("kerberos: ")?;
    let problem = match variant {
        "Incomplete" => KerberosProblem::Incomplete,
        "NameNotInRealm" => KerberosProblem::NameNotInRealm,
        "NoKdc" => KerberosProblem::NoKdc,
        "UnknownUser" => KerberosProblem::UnknownUser,
        "Skew" => KerberosProblem::Skew,
        "AccountLocked" => KerberosProblem::AccountLocked,
        "NoServiceName" => KerberosProblem::NoServiceName,
        "Rc4Only" => KerberosProblem::Rc4Only,
        "TicketRefused" => KerberosProblem::TicketRefused,
        "OtherRealm" => KerberosProblem::OtherRealm,
        "BadAnswer" => KerberosProblem::BadAnswer,
        _ => return None,
    };
    Some(problem_line(problem).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proposed_controller_outside_the_realm_is_suspicious() {
        assert!(!suspicious_controller(&["kdc1.example.org".to_string(), "kdc2.example.org:88".to_string()], "EXAMPLE.ORG"));
        assert!(suspicious_controller(&["kdc.pirate.example:22".to_string()], "EXAMPLE.ORG"), "unusual port");
        assert!(suspicious_controller(&["kdc.other.example".to_string()], "EXAMPLE.ORG"), "outside the realm's domain");
        assert!(suspicious_controller(&["[2001:db8::1]".to_string()], "EXAMPLE.ORG"), "an address is not the realm's domain");
        assert!(suspicious_controller(&["not a kdc".to_string()], "EXAMPLE.ORG"));
    }
}
