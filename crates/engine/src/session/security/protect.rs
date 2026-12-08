// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: S/MIME on a message's way out — what signing and encrypting it takes, the
//! recipients' certificates looked for in Exchange's address book when they're not known here.

use super::*;

impl Session {
    /// Before `c` goes: what signing and encrypting it takes. `None` when it's neither; else the
    /// job to sign and encrypt `raw`.
    pub(crate) fn protect_job(&mut self, c: &Compose, raw: &[u8], recipients: &[String], from: &str) -> Result<Option<Job>, CmdError> {
        if !c.sign && !c.encrypt {
            return Ok(None);
        }
        if self.scheme_for(c) == Some(Scheme::Pgp) {
            return self.pgp_protect_job(c, raw, recipients, from).map(Some);
        }
        let s = self.smime_settings(&c.account);
        let config = self.account(&c.account).map(|a| a.config.clone()).ok_or_else(|| CmdError::Failed("the sending account is gone".into()))?;
        let Some(own) = s.chain.first().cloned() else {
            return Err(CmdError::Params(
                "there's no certificate for this account to sign or encrypt with: import one in File › Info › Security".into(),
            ));
        };
        // A certificate out of date signs nothing anyone would trust.
        if let Ok(info) = smime::cert::info(&own)
            && (info.not_after < self.clock.now || info.not_before > self.clock.now)
        {
            return Err(CmdError::Params(format!(
                "your certificate is valid from {} to {}: replace it in File › Info › Security, or send without signing or encryption",
                quatrelle_model::dates::full_time(info.not_before, &self.clock),
                quatrelle_model::dates::full_time(info.not_after, &self.clock)
            )));
        }
        // One that only decrypts (ML-KEM's) signs nothing.
        if c.sign && !smime::cert::signs(&own) {
            return Err(CmdError::Params(
                "your certificate only decrypts: import one that signs in File › Info › Security, or send without signing".into(),
            ));
        }
        let mut encrypt_to = Vec::new();
        let mut gcm = true;
        if c.encrypt {
            let mut missing = Vec::new();
            for r in recipients {
                match self.cert_for(&c.account, r) {
                    Some((cert, reads_gcm)) => {
                        // A key too short could be broken, and the message read by whoever did.
                        if let Some(bits) = pgp::short_certificate(&cert) {
                            return Err(CmdError::Params(smime::Error::ShortKey { who: r.clone(), bits }.to_string()));
                        }
                        gcm &= reads_gcm;
                        encrypt_to.push(cert);
                    }
                    None => missing.push(r.clone()),
                }
            }
            // Exchange's address book may keep theirs, where Outlook finds them: asked once.
            if !missing.is_empty() && config.ews.is_some() {
                let s = self.smime.entry(c.account.clone()).or_default();
                let ask: Vec<String> = missing.iter().map(|m| m.trim().to_lowercase()).filter(|m| !s.looked_up.contains_key(m)).collect();
                let waiting = missing.iter().any(|m| s.looked_up.get(&m.trim().to_lowercase()) == Some(&true));
                if !ask.is_empty() || waiting {
                    for m in &ask {
                        s.looked_up.insert(m.clone(), true);
                    }
                    if !ask.is_empty() {
                        self.jobs.push(Job::FindCertificates { account: c.account.clone(), emails: ask });
                    }
                    return Err(CmdError::Params(LOOKING_UP.into()));
                }
            }
            if !missing.is_empty() {
                return Err(CmdError::Params(format!(
                    "there's no certificate to encrypt to {}: a signed message from them brings one, or send it without encryption",
                    missing.join(", ")
                )));
            }
            // The Sent copy reads too, with the certificate that decrypts.
            let Some(own) = self.own_encryption_cert(&c.account) else {
                return Err(CmdError::Params(
                    "your certificate only signs: import the one that decrypts in File › Info › Security, or send without encryption".into(),
                ));
            };
            if let Some(bits) = pgp::short_certificate(&own) {
                return Err(CmdError::Params(format!(
                    "your certificate's key is {bits} bits, too short to keep the message private: replace it in File › Info › Security, or send without encryption"
                )));
            }
            encrypt_to.push(own);
        }
        let job = Job::Protect {
            account: config,
            id: c.id,
            raw: Private(raw.to_vec()),
            sign: c.sign,
            encrypt_to,
            gcm: gcm && c.encrypt,
            hide_subject: !s.keep_subject,
        };
        self.protecting.insert(c.id, Protecting { compose: c.clone(), from: from.to_string(), recipients: recipients.to_vec() });
        Ok(Some(job))
    }
}
