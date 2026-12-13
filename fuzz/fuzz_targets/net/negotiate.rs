// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A server's `Negotiate` token in a `WWW-Authenticate` header, read whole: the header by
//! Quatrelle's challenge reader, the base64 token decoded, then the SPNEGO `NegTokenInit` /
//! `NegTokenTarg` and the AP-REQ / AP-REP inside read by `picky-krb` — hostile input, so every
//! parse is behind a `catch_unwind`, capped, and never a panic.
#![no_main]

use base64::Engine as _;
use libfuzzer_sys::fuzz_target;
use std::panic::{catch_unwind, AssertUnwindSafe};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let headers: Vec<String> = text.split('\n').map(str::to_string).collect();
    for c in quatrelle_net::http::challenges(&headers) {
        if !c.scheme.eq_ignore_ascii_case("negotiate") {
            continue;
        }
        // A legacy `Negotiate <token68>` is kept as a parameter with an empty name.
        let Some(tok) = c.param("").map(str::trim).filter(|t| !t.is_empty()) else { continue };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(tok) else { continue };
        assert!(bytes.len() <= 64 * 1024, "a token within the cap");
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // The SPNEGO wrapper: [APPLICATION 0] { mech OID, negToken }.
            if let Ok(init) = picky_asn1_der::from_bytes::<picky_krb::gss_api::ApplicationTag0<picky_krb::gss_api::GssApiNegInit>>(&bytes) {
                let _ = picky_asn1_der::to_vec(&init).map(|v| v.len());
            }
            if let Ok(targ) = picky_asn1_der::from_bytes::<picky_krb::gss_api::NegTokenTarg1>(&bytes) {
                let _ = picky_asn1_der::to_vec(&targ).map(|v| v.len());
                if let Some(resp) = targ.0.response_token.0 {
                    read_kerberos_message(&resp.0.0);
                }
            }
            // A raw AP-REQ or AP-REP.
            read_kerberos_message(&bytes);
        }));
    }
});

/// One Kerberos message in a GSS token: the AP-REQ or the AP-REP, read and re-serialized within
/// a bound.
fn read_kerberos_message(bytes: &[u8]) {
    if let Ok(ap_req) = picky_asn1_der::from_bytes::<picky_krb::messages::ApReq>(bytes) {
        let n = picky_asn1_der::to_vec(&ap_req).map(|v| v.len()).unwrap_or(0);
        assert!(n <= bytes.len().saturating_mul(4).saturating_add(64), "{n} for {}", bytes.len());
    }
    if let Ok(ap_rep) = picky_asn1_der::from_bytes::<picky_krb::messages::ApRep>(bytes) {
        let n = picky_asn1_der::to_vec(&ap_rep).map(|v| v.len()).unwrap_or(0);
        assert!(n <= bytes.len().saturating_mul(4).saturating_add(64), "{n} for {}", bytes.len());
    }
}
