// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server on localhost: connections kept open, NTLM or Basic sign-in, and each request routed to the data.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

mod kdc;
mod negotiate;

pub use kdc::{FakeKdc, KdcMode, PASSWORD_STR};
pub use negotiate::{KerberosOnly, accept, ap_options, authenticator_in, binding_md5};

use super::*;

pub struct Server {
    pub url: String,
    pub data: Arc<Mutex<Data>>,
    /// Ends the listening thread when the server is dropped.
    pub(crate) _stop: Stop,
}

pub(super) fn respond(s: &mut impl Write, chunked: bool, status: u16, headers: &[(&str, String)], body: &[u8]) {
    let framing = if chunked { "Transfer-Encoding: chunked".to_string() } else { format!("Content-Length: {}", body.len()) };
    // The server's clock, as Exchange gives it (the client sets a new mail's time beside it).
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let date = crate::fakes::fake_graph::http_date(i64::try_from(now).unwrap_or(0));
    let mut head = format!("HTTP/1.1 {status} X\r\nContent-Type: text/xml; charset=utf-8\r\nDate: {date}\r\n{framing}\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = s.write_all(head.as_bytes());
    if chunked {
        for piece in body.chunks(7) {
            let _ = write!(s, "{:x}\r\n", piece.len());
            let _ = s.write_all(piece);
            let _ = s.write_all(b"\r\n");
        }
        let _ = s.write_all(b"0\r\n\r\n");
    } else {
        let _ = s.write_all(body);
    }
}

/// Count one down; whether there was one.
pub(super) fn take_one(n: &mut usize) -> bool {
    if *n == 0 {
        return false;
    }
    *n -= 1;
    true
}

/// Start the server; it runs until the test process ends.
/// Whether `op` names one folder, one of the mailbox's own that Exchange doesn't name (not its
/// Inbox, Sent Items, a shared mailbox's), holding mail.
fn one_ordinary_folder(d: &Data, op: &El) -> bool {
    let named: Vec<&El> = op.child("FolderIds").map(|f| f.kids.iter().collect()).unwrap_or_default();
    let [one] = named.as_slice() else { return false };
    let Some(id) = d.folder_id(one) else { return false };
    d.folders.iter().any(|f| f.id == id && f.owner.is_empty() && f.known.is_none() && f.class == "IPF.Note")
}

pub fn serve(data: Data) -> Server {
    serve_at(data, "127.0.0.1:0")
}

/// Start the server on an address of its own (an IPv6 loopback for the IPv6 tests).
pub fn serve_on(data: Data, at: &str) -> Server {
    serve_at(data, at)
}

/// Start the server on an address of its own.
pub(super) fn serve_at(data: Data, at: &str) -> Server {
    let l = TcpListener::bind(at).unwrap();
    let a = l.local_addr().unwrap();
    // An IPv6 literal is written in brackets in a URL.
    let host = if a.is_ipv6() { format!("[{}]", a.ip()) } else { a.ip().to_string() };
    let url = format!("http://{host}:{}/EWS/Exchange.asmx", a.port());
    let mut data = data;
    data.url = url.clone();
    let data = Arc::new(Mutex::new(data));
    let shared = data.clone();
    let stop = Stop::new(&l);
    let done = stop.flag();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            if done.load(Ordering::SeqCst) {
                break;
            }
            let Ok(s) = conn else { continue };
            // An answer's head and body are two writes: the second waited some 40 ms for the
            // first to be acknowledged, at every request on a connection kept open.
            let _ = s.set_nodelay(true);
            let shared = shared.clone();
            std::thread::spawn(move || serve_connection(s, &shared));
        }
    });
    Server { url, data, _stop: stop }
}

/// Requests on one kept-open connection: NTLM signs it in once.
fn serve_connection(mut s: std::net::TcpStream, shared: &Arc<Mutex<Data>>) {
    // The connection's number, which its NTLM challenge is made of: each connection's its own, as
    // a real server's are (an answer to one is refused on another).
    let number = {
        let mut d = shared.lock().unwrap();
        if take_one(&mut d.between.connections_closed) {
            drop(d);
            let _ = s.shutdown(std::net::Shutdown::Both);
            return;
        }
        d.connections += 1;
        d.connections
    };
    let mut reader = BufReader::new(s.try_clone().unwrap());
    let mut signed_in = false;
    let mut challenge: Option<crate::ntlm::Challenge> = None;
    let mut answered = 0usize;
    // The AP-REP of the Kerberos sign-in, to send back with the answer to the request that
    // carried the AP-REQ (the token is counted, never kept).
    let mut ap_rep: Option<String> = None;
    loop {
        let mut first = String::new();
        if reader.read_line(&mut first).unwrap_or(0) == 0 {
            return;
        }
        if answered > 0 && take_one(&mut shared.lock().unwrap().drop_kept) {
            let _ = s.shutdown(std::net::Shutdown::Both);
            return;
        }
        answered += 1;
        let chunked = shared.lock().unwrap().chunked;
        let (mut len, mut auth, mut routed, mut anchor, mut cookie) = (0usize, String::new(), String::new(), String::new(), String::new());
        let mut agent = String::new();
        let mut all: Vec<(String, String)> = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                all.push((k.to_string(), v.trim().to_string()));
                if k.eq_ignore_ascii_case("content-length") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if k.eq_ignore_ascii_case("authorization") {
                    auth = v.trim().to_string();
                }
                if k.eq_ignore_ascii_case("x-publicfoldermailbox") {
                    routed = v.trim().to_string();
                }
                if k.eq_ignore_ascii_case("x-anchormailbox") {
                    anchor = v.trim().to_string();
                }
                if k.eq_ignore_ascii_case("cookie") {
                    cookie = v.trim().to_string();
                }
                if k.eq_ignore_ascii_case("user-agent") {
                    agent = v.trim().to_string();
                }
                if k.eq_ignore_ascii_case("host") {
                    let mut d = shared.lock().unwrap();
                    if d.hosts.len() < 10_000 {
                        d.hosts.push(v.trim().to_string());
                    }
                }
            }
        }
        let mut body = vec![0u8; len];
        let _ = reader.read_exact(&mut body);
        let only = {
            let mut d = shared.lock().unwrap();
            d.agents.push(agent.clone());
            d.authorizations.push(auth.split(' ').next().unwrap_or_default().to_string());
            if auth.is_empty() {
                d.no_auth.push(first.trim().to_string());
            }
            d.only_agent.clone()
        };
        if only.is_some_and(|o| o != agent) {
            respond(&mut s, chunked, 403, &[], b"Forbidden");
            continue;
        }
        if let Some(to) = shared.lock().unwrap().redirect_302.clone() {
            respond(&mut s, chunked, 302, &[("Location", to)], b"");
            continue;
        }
        // MAPI over HTTP (`route/mapi.rs`): nothing there, or a sign-in refused there alone.
        let nspi = first.starts_with("POST /mapi/nspi/?MailboxId=") && shared.lock().unwrap().mapi.book.offered;
        let mapi = nspi || first.starts_with("POST /mapi/emsmdb/?MailboxId=");
        if first.contains("/mapi/") {
            let (missing, refuses) = {
                let mut d = shared.lock().unwrap();
                d.mapi.hits += 1;
                (d.mapi.script.missing || !mapi, d.mapi.script.refuses_sign_in)
            };
            if missing {
                respond(&mut s, chunked, 404, &[], b"");
                continue;
            }
            if refuses {
                let scheme = if auth.starts_with("Bearer ") { "Bearer realm=\"x\", error=\"invalid_token\"" } else { "NTLM" };
                respond(&mut s, chunked, 401, &[("WWW-Authenticate", scheme.into())], b"Sign in");
                continue;
            }
        }
        let (grom_auth, bearer_expected, any_bearer, basic, ntlm_only) = {
            let d = shared.lock().unwrap();
            (d.grommunio.auth, d.bearer_expected.clone(), d.bearer, d.basic, d.ntlm_only)
        };
        let bearer_token = auth.get(..7).filter(|p| p.eq_ignore_ascii_case("bearer ")).map(|_| auth[7..].trim().to_string());
        // grommunio's modes: `Oidc` takes only the bearer token it was given, `Mixed` takes that
        // token and the password as Exchange does. A password (Basic, NTLM, or nothing) under
        // `Oidc` is refused with a Bearer-only challenge, even on an open connection.
        let bearer_mode = grom_auth == GromAuth::Oidc || any_bearer || (bearer_token.is_some() && bearer_expected.is_some());
        if bearer_mode {
            let (accept, challenge) = {
                let mut d = shared.lock().unwrap();
                let token_ok = bearer_token.as_deref().is_some_and(|t| any_bearer || bearer_expected.as_deref() == Some(t));
                // A scripted refusal comes first, even for the right token: the first bearer
                // request, or the first one carrying the named operation, once.
                let text = String::from_utf8_lossy(&body);
                let op_hit = d.bearer_refuse_op.as_ref().is_some_and(|op| text.contains(&format!("<m:{op}"))) && d.bearer_op_refusals == 0;
                if op_hit {
                    d.bearer_op_refusals += 1;
                }
                let once_hit = d.bearer_refuse_once && d.bearer_refusals == 0 && token_ok;
                if token_ok && !op_hit && !once_hit {
                    (true, None)
                } else {
                    d.bearer_refusals += 1;
                    let invalid = if op_hit || once_hit { ", error=\"invalid_token\"" } else { "" };
                    (false, Some(format!("Bearer realm=\"x\"{invalid}")))
                }
            };
            if accept {
                shared.lock().unwrap().bearer_seen.push(bearer_token.clone().unwrap_or_default());
            } else {
                respond(&mut s, chunked, 401, &[("WWW-Authenticate", challenge.unwrap_or_default())], b"");
                continue;
            }
        } else if basic {
            let expected = format!("Basic {}", crate::imap::base64(format!("{DOMAIN}\\{USER}:{PASSWORD}").as_bytes()));
            if auth != expected {
                respond(&mut s, chunked, 401, &[("WWW-Authenticate", "Basic realm=\"x\"".into())], b"");
                continue;
            }
        } else {
            // « Kerberos only » mode: a `Negotiate` token on a connection not signed in yet is
            // checked (the AP-REQ, and the channel binding when one is expected); anything else
            // is challenged with what this mode offers.
            let kerberos = shared.lock().unwrap().kerberos.clone();
            // Signed in before this request: a gateway that forgets after each one tells it 401.
            let signed_before = signed_in;
            if let Some(k) = kerberos.as_ref() {
                let token = auth.strip_prefix("Negotiate ").or_else(|| auth.strip_prefix("negotiate ")).and_then(unb64);
                // NTLM sent under the name `Negotiate` (a Négocier account's fallback): not a
                // Kerberos token — it goes to the NTLM sign-in below, like `NTLM …`.
                let ntlm_in_negotiate = token.as_ref().is_some_and(|t| t.starts_with(b"NTLMSSP\0"));
                if !signed_in && ntlm_in_negotiate && k.refuse_ntlm {
                    // This server wants Kerberos only: NTLM is refused even under Negotiate.
                    let hs: Vec<(&str, String)> = k.challenges().iter().map(|c| ("WWW-Authenticate", c.clone())).collect();
                    respond(&mut s, chunked, 401, &hs, b"Sign in");
                    continue;
                }
                if !signed_in && !ntlm_in_negotiate {
                    match token {
                        Some(t) => match negotiate::accept(k, &t) {
                            Ok(rep) => {
                                if k.fail_after_ticket {
                                    respond(&mut s, chunked, 500, &[], b"Server error");
                                    continue;
                                }
                                let said = format!("Negotiate {}", crate::imap::base64(&rep));
                                if k.wants_another() {
                                    respond(&mut s, chunked, 401, &[("WWW-Authenticate", said)], b"Sign in");
                                    continue;
                                }
                                signed_in = true;
                                shared.lock().unwrap().handshakes += 1;
                                ap_rep = Some(k.says_instead.as_ref().map_or(said, |t| format!("Negotiate {t}")));
                            }
                            Err(_) => {
                                let hs: Vec<(&str, String)> = k.challenges().iter().map(|c| ("WWW-Authenticate", c.clone())).collect();
                                respond(&mut s, chunked, 401, &hs, b"Sign in");
                                continue;
                            }
                        },
                        None => {
                            // NTLM stays reachable when this mode offers it too (the fallback).
                            let ntlm = k.offer_ntlm_too && auth.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("ntlm "));
                            if !ntlm {
                                let hs: Vec<(&str, String)> = k.challenges().iter().map(|c| ("WWW-Authenticate", c.clone())).collect();
                                respond(&mut s, chunked, 401, &hs, b"Sign in");
                                continue;
                            }
                        }
                    }
                }
            }
            // A connection the server no longer has signed in (it was recycled, or the session
            // expired): the request is refused once, as Exchange does.
            let forgets_each = signed_before && kerberos.as_ref().is_some_and(|k| k.forget_each);
            if signed_in && (std::mem::take(&mut shared.lock().unwrap().forget_sign_in) || forgets_each) {
                signed_in = false;
            }
            // An NTLM sign-in on a connection signed in starts its sign-in again, as IIS does: an
            // answer to another connection's challenge, handed to this one by a proxy (issue
            // #372), isn't taken for this one's sign-in.
            if signed_in && auth.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("ntlm ")) {
                signed_in = false;
                challenge = None;
            }
            if !signed_in {
                match auth.strip_prefix("NTLM ").or_else(|| auth.strip_prefix("Negotiate ")).and_then(unb64) {
                    Some(m) if m.get(8) == Some(&1) => {
                        // The challenge goes back under the name the client used (`NTLM`, or
                        // `Negotiate` when it sends its NTLM there).
                        let name = if auth.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("ntlm ")) { "NTLM" } else { "Negotiate" };
                        let c = crate::ntlm::make_challenge((0x0909_0909_0909_0909u64 ^ number as u64).to_le_bytes(), &[]);
                        challenge = crate::ntlm::challenge(&c).ok();
                        respond(&mut s, chunked, 401, &[("WWW-Authenticate", format!("{name} {}", crate::imap::base64(&c)))], b"Sign in with NTLM");
                        continue;
                    }
                    Some(m) if m.get(8) == Some(&3) => {
                        let (changed, ntlm_as, ntlm_pw) = {
                            let d = shared.lock().unwrap();
                            (d.password_changed, d.ntlm_as.clone(), d.ntlm_password.clone())
                        };
                        let (domain, user) = ntlm_as.unwrap_or_else(|| (DOMAIN.to_string(), USER.to_string()));
                        let pw = ntlm_pw.unwrap_or_else(|| PASSWORD.to_string());
                        let ok = !changed && challenge.as_ref().is_some_and(|c| crate::ntlm::verify(c, &m, &user, &domain, &pw));
                        if !ok {
                            let text = String::from_utf8_lossy(&body);
                            let op = text
                                .split_once("<soap:Body><m:")
                                .map(|(_, o)| o.chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>());
                            shared.lock().unwrap().refused_sign_ins.push(op.unwrap_or_default());
                            let offers: Vec<(&str, String)> = if ntlm_only {
                                vec![("WWW-Authenticate", "NTLM".into())]
                            } else {
                                vec![("WWW-Authenticate", "NTLM".into()), ("WWW-Authenticate", "Negotiate".into())]
                            };
                            respond(&mut s, chunked, 401, &offers, b"Sign in");
                            continue;
                        }
                        signed_in = true;
                        shared.lock().unwrap().handshakes += 1;
                    }
                    _ => {
                        let offers: Vec<(&str, String)> = if ntlm_only {
                            vec![("WWW-Authenticate", "NTLM".into())]
                        } else {
                            vec![("WWW-Authenticate", "Negotiate".into()), ("WWW-Authenticate", "NTLM".into())]
                        };
                        respond(&mut s, chunked, 401, &offers, b"Sign in");
                        continue;
                    }
                }
            }
        }
        if take_one(&mut shared.lock().unwrap().busy) {
            let fault = "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault>\
                <faultcode>a:ErrorServerBusy</faultcode><faultstring>The server cannot service this request right now. Try again later.</faultstring>\
                <detail><e:ResponseCode xmlns:e=\"http://schemas.microsoft.com/exchange/services/2006/errors\">ErrorServerBusy</e:ResponseCode>\
                <e:Message xmlns:e=\"http://schemas.microsoft.com/exchange/services/2006/errors\">The server cannot service this request right now. Try again later.</e:Message>\
                <t:MessageXml xmlns:t=\"http://schemas.microsoft.com/exchange/services/2006/types\"><t:Value Name=\"BackOffMilliseconds\">10</t:Value></t:MessageXml>\
                </detail></s:Fault></s:Body></s:Envelope>";
            respond(&mut s, chunked, 500, &[], fault.as_bytes());
            continue;
        }
        // The offline address book's folder.
        if let Some(name) = first.strip_prefix(&format!("GET {OAB_PATH}")).and_then(|r| r.split(' ').next()) {
            let mut d = shared.lock().unwrap();
            d.offline_asked.push(name.to_string());
            let found = d.offline_book.iter().find(|(n, _)| n == name).map(|(_, b)| b.clone());
            drop(d);
            respond(&mut s, chunked, if found.is_some() { 200 } else { 404 }, &[], &found.unwrap_or_default());
            continue;
        }
        if mapi {
            let answer = {
                let mut d = shared.lock().unwrap();
                if nspi { d.nspi_answer(&all, &body) } else { d.mapi_answer(&all, &body) }
            };
            let super::route::mapi::Answer::Sent { status, headers, body } = answer else {
                let _ = s.shutdown(std::net::Shutdown::Both);
                return;
            };
            let headers: Vec<(&str, String)> = headers.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
            respond(&mut s, chunked, status, &headers, &body);
            continue;
        }
        let doc = parse(&String::from_utf8_lossy(&body));
        // Autodiscover: this server's own address.
        if doc.find("Autodiscover").is_some_and(|a| a.find("EMailAddress").is_some()) {
            let (url, pf, hierarchy) = {
                let d = shared.lock().unwrap();
                (d.ews_url_said.clone().unwrap_or_else(|| d.url.clone()), d.pf_mailbox.clone(), d.pf_hierarchy.clone())
            };
            // The public folder mailbox, asked for by its GUID: its address.
            let asked = doc.find("EMailAddress").map(|e| e.text.clone()).unwrap_or_default();
            // An address to ask about instead (Exchange hybrid: the cloud mailbox's).
            let elsewhere = shared.lock().unwrap().redirect_addr.iter().find(|(from, _)| *from == asked).map(|(_, to)| to.clone());
            if let Some(to) = elsewhere {
                let answer = format!(
                    "<?xml version=\"1.0\"?><Autodiscover><Response><Account><Action>redirectAddr</Action>\
                     <RedirectAddr>{}</RedirectAddr></Account></Response></Autodiscover>",
                    esc(&to)
                );
                respond(&mut s, chunked, 200, &[], answer.as_bytes());
                continue;
            }
            if let Some(pf) = pf.filter(|_| asked.starts_with(PF_GUID)) {
                let answer = format!(
                    "<?xml version=\"1.0\"?><Autodiscover><Response><User><DisplayName>Public folders</DisplayName>\
                     <AutoDiscoverSMTPAddress>{pf}</AutoDiscoverSMTPAddress></User><Account><AccountType>email</AccountType><Action>settings</Action>\
                     <Protocol><Type>EXCH</Type><EwsUrl>{url}</EwsUrl></Protocol></Account></Response></Autodiscover>"
                );
                respond(&mut s, chunked, 200, &[], answer.as_bytes());
                continue;
            }
            // The account's (unless scripted to fail): its server, and its public folder hierarchy
            // mailbox.
            if shared.lock().unwrap().zones.discovery_fails() {
                respond(&mut s, chunked, 500, &[], b"");
                continue;
            }
            let public =
                hierarchy.map(|h| format!("<PublicFolderInformation><SmtpAddress>{h}</SmtpAddress></PublicFolderInformation>")).unwrap_or_default();
            // Mailboxes mapped to the account (full access, automapped), as Outlook is told.
            let mapped: String = shared
                .lock()
                .unwrap()
                .shared
                .iter()
                .filter(|b| b.automap)
                .map(|b| {
                    let id = if b.legacy {
                        format!("<LegacyDN>{}</LegacyDN><Server>mbx.contoso.example</Server>", legacy_dn(&b.address))
                    } else {
                        format!("<SmtpAddress>{}</SmtpAddress><OwnerSmtpAddress>{}</OwnerSmtpAddress>", b.address, b.address)
                    };
                    format!("<AlternativeMailbox><Type>Delegate</Type><DisplayName>{}</DisplayName>{id}</AlternativeMailbox>", esc(&b.name))
                })
                .collect();
            // Its online archive, when it has one.
            let archive = shared
                .lock()
                .unwrap()
                .archive
                .as_ref()
                .map(|a| {
                    let name = if a.name.is_empty() { String::new() } else { format!("<DisplayName>{}</DisplayName>", esc(&a.name)) };
                    let address = a.address.as_ref().map(|s| format!("<SmtpAddress>{}</SmtpAddress>", esc(s))).unwrap_or_default();
                    format!(
                        "<AlternativeMailbox><Type>Archive</Type>{name}{address}<OwnerSmtpAddress>riley@contoso.example</OwnerSmtpAddress></AlternativeMailbox>"
                    )
                })
                .unwrap_or_default();
            // MAPI over HTTP, to a client that says it knows it: Exchange then leaves out the others.
            let capable = all.iter().any(|(k, v)| k.eq_ignore_ascii_case("X-MapiHttpCapability") && v.parse::<u32>().is_ok_and(|n| n > 0));
            let (mapi, others) = {
                let mut d = shared.lock().unwrap();
                (d.mapi_protocol(capable, legacy_dn(&asked)), !capable || d.grommunio.keeps_exch)
            };
            let oab = if shared.lock().unwrap().offline_book.is_empty() {
                String::new()
            } else {
                format!("<OABUrl>https://elsewhere.example{OAB_PATH}</OABUrl>")
            };
            let exch = if others { format!("<Protocol><Type>EXCH</Type><EwsUrl>{url}</EwsUrl>{oab}</Protocol>") } else { String::new() };
            let public = format!("{mapi}{public}{mapped}{archive}");
            let answer = format!(
                "<?xml version=\"1.0\"?><Autodiscover><Response><User><DisplayName>Riley</DisplayName><LegacyDN>{}</LegacyDN>\
                 <AutoDiscoverSMTPAddress>{}</AutoDiscoverSMTPAddress></User><Account><AccountType>email</AccountType><Action>settings</Action>\
                 {exch}{public}</Account></Response></Autodiscover>",
                esc(&legacy_dn(&asked)),
                esc(&asked)
            );
            respond(&mut s, chunked, 200, &[], answer.as_bytes());
            continue;
        }
        let Some(op) = doc.find("Body").and_then(|b| b.kids.first()).cloned() else {
            respond(
                &mut s,
                chunked,
                500,
                &[],
                b"<soap:Envelope><soap:Body><soap:Fault><faultstring>no operation</faultstring></soap:Fault></soap:Body></soap:Envelope>",
            );
            continue;
        };
        // Changes told as they happen: the subscription (the server it lives on said in a
        // cookie), and the answer kept open that carries them; once it ends, the connection
        // takes the next request (still signed in), as Exchange's does.
        if op.name == "Subscribe" {
            let message = {
                let mut d = shared.lock().unwrap();
                d.calls.push(op.name.clone());
                d.subscribe(&op)
            };
            let xml = format!(
                "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><m:SubscribeResponse xmlns:m=\"m\" xmlns:t=\"t\">\
                 <m:ResponseMessages>{}</m:ResponseMessages></m:SubscribeResponse></s:Body></s:Envelope>",
                message.replace("<m:R ", "<m:SubscribeResponseMessage ").replace("</m:R>", "</m:SubscribeResponseMessage>")
            );
            respond(&mut s, chunked, 200, &[("Set-Cookie", format!("{}; path=/", super::streaming::BACKEND))], xml.as_bytes());
            continue;
        }
        if op.name == "GetStreamingEvents" {
            super::streaming::stream_events(&mut s, shared, &op, &cookie, ap_rep.take());
            continue;
        }
        // A search held until the test lets go (`sync_gate`), or its time is out.
        if op.name == "FindItem" {
            let mut d = shared.lock().unwrap();
            if let Some(most) = d.sync_gate {
                let since = std::time::Instant::now();
                d.held_searches += 1;
                while d.sync_gate.is_some() && since.elapsed() < most {
                    drop(d);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    d = shared.lock().unwrap();
                }
                d.held_searches -= 1;
            }
        }
        // Slow answers: the fork holds every mail search (`slow_sync`), the shared version only
        // a mail folder's listing and not a PIM folder's (`hold`); whole messages and `GetFolder` too.
        let hold = {
            let mut d = shared.lock().unwrap();
            // The calendars' and contacts' sync held once, at its first search.
            if op.name == "FindItem"
                && d.pim_folder(op.child("ParentFolderIds").and_then(|p| p.kids.first()))
                && let Some(h) = d.slow_pim.take()
            {
                drop(d);
                std::thread::sleep(h);
                d = shared.lock().unwrap();
            }
            d.hold
                .filter(|_| op.name == "FindItem" && !d.pim_folder(op.child("ParentFolderIds").and_then(|p| p.kids.first())))
                .or_else(|| d.slow_sync.filter(|_| op.name == "FindItem"))
                .or_else(|| d.slow_sources.filter(|_| op.name == "GetItem" && op.find("IncludeMimeContent").is_some_and(|m| m.text == "true")))
                .or_else(|| d.slow_counts.filter(|_| op.name == "GetFolder"))
        };
        if let Some(h) = hold {
            std::thread::sleep(h);
        }
        // A big mailbox's full sync: each of its own folders read slowly, the Inbox aside.
        let slow_folder = {
            let d = shared.lock().unwrap();
            d.slow_mail_folders.filter(|_| op.name == "GetFolder" && one_ordinary_folder(&d, &op))
        };
        if let Some(h) = slow_folder {
            std::thread::sleep(h);
            shared.lock().unwrap().slow_mail_folders_done += 1;
        }
        // Items' properties, slowly: how many are asked at the same time is kept.
        let slow = {
            let mut d = shared.lock().unwrap();
            let asked =
                op.name == "GetItem" && op.find("BaseShape").is_some_and(|b| b.text.trim() != "IdOnly" || op.find("AdditionalProperties").is_some());
            let slow = d.slow_items.filter(|_| asked);
            if slow.is_some() {
                d.items_in_flight += 1;
                d.most_items_in_flight = d.most_items_in_flight.max(d.items_in_flight);
            }
            slow
        };
        if let Some(h) = slow {
            std::thread::sleep(h);
            shared.lock().unwrap().items_in_flight -= 1;
        }
        // Appointments and contacts given, each costing its time.
        if op.name == "GetItem" {
            let cost = {
                let mut d = shared.lock().unwrap();
                let asked = op.child("ItemIds").map(|l| l.kids.iter().filter_map(|k| k.attr("Id")).collect::<Vec<_>>()).unwrap_or_default();
                let n = asked.iter().filter(|id| d.pim.iter().any(|(i, _, _)| i == *id)).count();
                d.pim_given += n;
                d.pim_item_cost.map(|c| c * u32::try_from(n).unwrap_or(0))
            };
            if let Some(c) = cost {
                std::thread::sleep(c);
            }
        }
        // A mailbox without a picture, as Exchange 2016 tells of it: HTTP 404, nothing else.
        if op.name == "GetUserPhoto" && op.text_of("Email").is_some_and(|e| e.ends_with("@http404.example")) {
            respond(&mut s, chunked, 404, &[], b"");
            continue;
        }
        let mut d = shared.lock().unwrap();
        // A calendar's or a contacts folder's changes, told apart from a mail folder's.
        let sync_of = op.child("SyncFolderId").and_then(|f| f.kids.first());
        let pim_changes = op.name == "SyncFolderItems"
            && (d.pim_folder(sync_of) || sync_of.and_then(|f| f.attr("Id")).is_some_and(|id| matches!(id, "calendar" | "contacts")));
        if op.name == "SyncFolderItems"
            && d.synced.len() < 100_000
            && let Some(folder) = sync_of.and_then(|f| d.folder_id(f))
        {
            d.synced.push(folder);
        }
        d.calls.push(if pim_changes { "SyncFolderItems pim".into() } else { op.name.clone() });
        if op.name == "UpdateItem" {
            d.updates.push(super::xml(&op));
        }
        if op.name == "UpdateInboxRules" && d.rule_updates.len() < 1000 {
            d.rule_updates.push(super::xml(&op));
        }
        // The search for what messages are, cut short: the connection closed, unanswered.
        if d.kinds_cut && op.name == "FindItem" && op.find("Restriction").and_then(super::fields::kinds_search).is_some() {
            d.calls.push("FindItem kinds cut".into());
            drop(d);
            let _ = s.shutdown(std::net::Shutdown::Both);
            return;
        }
        // The directory scripted not to answer.
        if op.name == "ResolveNames" && d.zones.directory_silent {
            drop(d);
            respond(&mut s, chunked, 500, &[], b"");
            continue;
        }
        // The work hours scripted to fail.
        if let Some(status) = d.work_time.fails.filter(|_| op.name.ends_with("UserConfiguration") && super::route::work_time::is_work_hours(&op)) {
            drop(d);
            respond(&mut s, chunked, status, &[], b"");
            continue;
        }
        if let Some(fault) = d.delegates_fault(&op) {
            drop(d);
            respond(&mut s, chunked, 500, &[], fault.as_bytes());
            continue;
        }
        // An operation grommunio doesn't know, or a configuration it won't keep.
        if (op.name == "FindPeople" && d.grommunio.unknown_find_people) || d.grommunio.refuses(&op) {
            drop(d);
            let (status, body) = super::Grommunio::unknown_request(&op.name);
            respond(&mut s, chunked, status, &[], body.as_bytes());
            continue;
        }
        // Reminders (Exchange 2013 and later), under the version the request asked for.
        if super::reminders::is_reminders(&op.name) {
            let version = doc.find("RequestServerVersion").and_then(|v| v.attr("Version")).unwrap_or_default().to_string();
            let answer = d.reminders_answer(&op, &version);
            drop(d);
            let Some((status, body)) = answer else {
                let _ = s.shutdown(std::net::Shutdown::Both);
                return;
            };
            respond(&mut s, chunked, status, &[], body.as_bytes());
            continue;
        }
        let version = doc.find("RequestServerVersion").and_then(|v| v.attr("Version")).unwrap_or_default().to_string();
        d.asked_version.clone_from(&version);
        if d.refuses_previews(&op, &version) {
            if op.name == "GetItem" {
                d.item_shapes.push("preview refused".into());
            }
            drop(d);
            let fault = "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault>\
                <faultcode>a:ErrorInvalidPropertyRequest</faultcode><faultstring>The property can't be used in this request.</faultstring>\
                <detail><e:ResponseCode xmlns:e=\"http://schemas.microsoft.com/exchange/services/2006/errors\">ErrorInvalidPropertyRequest</e:ResponseCode>\
                </detail></s:Fault></s:Body></s:Envelope>";
            respond(&mut s, chunked, 500, &[], fault.as_bytes());
            continue;
        }
        // How the items were asked for; a field the schema doesn't know refuses the whole request.
        if op.name == "GetItem" {
            let base = op.find("BaseShape").map(|b| b.text.trim().to_string()).unwrap_or_default();
            let named = super::fields_named(&op);
            let fields = base == "IdOnly" && named.iter().any(|u| u.starts_with("calendar:"));
            let source = op.find("IncludeMimeContent").is_some_and(|m| m.text == "true");
            d.item_shapes.push(if fields {
                "fields".into()
            } else if source {
                "MimeContent".into()
            } else {
                base
            });
            if source {
                d.source_routes.push(if routed.is_empty() { anchor.clone() } else { routed.clone() });
            }
            let unknown = named.iter().any(|u| (u.starts_with("item:") || u.starts_with("message:")) && !super::MICROSOFT_FIELDS.contains(u));
            if unknown || (fields && d.refuse_fields) || (d.refuse_text && named.contains(&"item:Body")) {
                drop(d);
                let fault = "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault>\
                    <faultcode>a:ErrorSchemaValidation</faultcode><faultstring>The request failed schema validation.</faultstring>\
                    <detail><e:ResponseCode xmlns:e=\"http://schemas.microsoft.com/exchange/services/2006/errors\">ErrorSchemaValidation</e:ResponseCode>\
                    </detail></s:Fault></s:Body></s:Envelope>";
                respond(&mut s, chunked, 500, &[], fault.as_bytes());
                continue;
            }
        }
        d.routed = routed;
        d.anchored = anchor.clone();
        if !anchor.is_empty() && d.anchors.len() < 1000 {
            d.anchors.push(anchor);
        }
        let filing = op.name == "CopyItem" || (op.name == "CreateItem" && op.attr("MessageDisposition") == Some("SaveOnly"));
        d.between.down |= filing && take_one(&mut d.between.creates_lost);
        if d.between.down {
            drop(d);
            let _ = s.shutdown(std::net::Shutdown::Both);
            return;
        }
        let (name, parts) = d.route(&op);
        // Sent (or filed), and the connection closed before the answer.
        let sending = op.name == "SendItem" || (op.name == "CreateItem" && op.attr("MessageDisposition").is_some_and(|m| m.starts_with("Send")));
        let filing = filing && d.between.creates_cut > 0 && !take_one(&mut d.between.cut_skips);
        if (sending && take_one(&mut d.sends_cut)) || (filing && take_one(&mut d.between.creates_cut)) || d.delegates_cut(&op) {
            drop(d);
            let _ = s.shutdown(std::net::Shutdown::Both);
            return;
        }
        if let Some(code) = d.answering.faults.filter(|_| sending) {
            drop(d);
            let fault = format!(
                "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault>\
                 <faultcode>a:{code}</faultcode><faultstring>The server couldn't go on.</faultstring>\
                 <detail><e:ResponseCode xmlns:e=\"http://schemas.microsoft.com/exchange/services/2006/errors\">{code}</e:ResponseCode>\
                 </detail></s:Fault></s:Body></s:Envelope>"
            );
            respond(&mut s, chunked, 500, &[], fault.as_bytes());
            continue;
        }
        // Sent for later, and answered with a page that isn't EWS (a proxy's, say).
        if (op.name == "CreateItem" || op.name == "SendItem") && d.garbles(&op) {
            drop(d);
            respond(&mut s, chunked, 200, &[], b"<html><body>Service temporarily rerouted</body></html>");
            continue;
        }
        let header = d.version_header();
        let grommunio = d.grommunio.clone();
        drop(d);
        // Operations Exchange answers in the response element itself, not in a list of
        // response messages: automatic replies, room lists and rooms, free/busy (the delegates' say
        // where meeting requests go beside theirs).
        let plain = name.starts_with("GetUserOof")
            || name.starts_with("SetUserOof")
            || matches!(
                name.as_str(),
                "GetRoomListsResponse"
                    | "GetRoomsResponse"
                    | "GetUserAvailabilityResponse"
                    | "GetUserRetentionPolicyTagsResponse"
                    | "FindPeopleResponse"
                    | "GetDelegateResponse"
                    | "AddDelegateResponse"
                    | "UpdateDelegateResponse"
                    | "RemoveDelegateResponse"
            );
        let inner = if plain {
            parts.concat()
        } else {
            let tag = if name == "GetMailTipsResponse" {
                "MailTipsResponseMessageType".to_string()
            } else {
                name.trim_end_matches("Response").to_string() + "ResponseMessage"
            };
            format!(
                "<m:ResponseMessages>{}</m:ResponseMessages>",
                parts.concat().replace("<m:R ", &format!("<m:{tag} ")).replace("</m:R>", &format!("</m:{tag}>"))
            )
        };
        let xml = grommunio.worded(format!(
            "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\">{header}<s:Body><m:{name} xmlns:m=\"m\" xmlns:t=\"t\">{inner}</m:{name}></s:Body></s:Envelope>"
        ));
        let mut headers: Vec<(&str, String)> = Vec::new();
        if let Some(rep) = ap_rep.take() {
            headers.push(("WWW-Authenticate", rep));
        }
        respond(&mut s, chunked, 200, &headers, xml.as_bytes());
    }
}
