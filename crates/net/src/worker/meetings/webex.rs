// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The pool: Webex's jobs. Its calls run one after the other on a thread of their own, started
//! with the first of them: a change never overtakes the one before it. The sign-in is shared with
//! the chat (`webex/access.rs`): two refreshes of the token never race. Signing in waits on the
//! browser, so it has a thread to itself.

use quatrelle_model::pim::webex::{WebexMe, assumed};
use quatrelle_model::{WEBEX_REDIRECT_PORT, WebexError};

use crate::oauth::{self, Provider};
use crate::webex::access::{SharedAccess, locked};
use crate::webex::{CHAT_SCOPES, SECRET_KEY, Webex, keyring, provider, scope};
use crate::worker::*;

/// How long the sign-in in the browser is waited for.
const SIGN_IN_WAIT: Duration = Duration::from_secs(5 * 60);

impl Pool {
    pub(in crate::worker) fn webex(&mut self, job: Job) {
        match job {
            Job::WebexSignIn { client_id, chat } => self.webex_sign_in(client_id, chat),
            Job::SetWebexSecret { secret } => {
                if secret.0.trim().is_empty() {
                    self.creds.delete_secret(&keyring(), SECRET_KEY);
                } else if let Err(e) = self.creds.set_secret(&keyring(), SECRET_KEY, secret.0.trim()) {
                    self.sink.emit(Event::Notice { account: String::new(), message: format!("the Webex client secret couldn't be kept: {e}") });
                }
            }
            job => self.webex_in_turn(job),
        }
    }

    /// Browser sign-in, on a thread of its own: the page opens through the UI (`Event::OpenUrl`)
    /// and the refresh token goes to the keychain.
    fn webex_sign_in(&mut self, client_id: String, chat: bool) {
        let (sink, creds, access) = (self.sink.clone(), self.creds.clone(), self.webex_access.clone());
        let spawned = std::thread::Builder::new().name("webex-sign-in".into()).spawn(move || {
            let mut open = |url: &str| -> std::result::Result<(), String> {
                sink.emit(Event::OpenUrl { url: url.to_string() });
                Ok(())
            };
            let signed = integration(&client_id, &creds, chat)
                .and_then(|p| sign_in(&p, WEBEX_REDIRECT_PORT, chat, Webex::sharing(access.clone()), &access, &mut open));
            sink.emit(match signed {
                Ok(In { user, me }) => Event::WebexSignedIn { user, me, error: None },
                Err(e) => Event::WebexSignedIn { user: None, me: None, error: Some(e) },
            });
        });
        if let Err(e) = spawned {
            self.sink.emit(Event::WebexSignedIn { user: None, me: None, error: Some(WebexError::Failed(e.to_string())) });
        }
    }

    /// Hand a job to the thread of Webex's calls, started the first time.
    fn webex_in_turn(&mut self, job: Job) {
        if self.webex_jobs.is_none() {
            match start(self.sink.clone(), self.webex_access.clone(), Webex::sharing) {
                Ok(tx) => self.webex_jobs = Some(tx),
                Err(e) => return self.webex_not_started(job, WebexError::Failed(e.to_string())),
            }
        }
        if let Some(tx) = &self.webex_jobs {
            let _ = tx.send(job);
        }
    }

    /// A job no thread can run: answered with why, and a sign-out is done here, as nothing can
    /// race it.
    fn webex_not_started(&mut self, job: Job, why: WebexError) {
        let error = Some(why);
        match job {
            Job::WebexCreate { ask, .. } => self.sink.emit(Event::WebexCreated { ask, meeting: None, error }),
            Job::WebexUpdate { id, .. } => self.sink.emit(Event::WebexUpdated { id, meeting: None, error }),
            Job::WebexDelete { id, .. } => self.sink.emit(Event::WebexDeleted { id, error }),
            Job::WebexSignOut => locked(&self.webex_access).sign_out(),
            _ => {}
        }
    }
}

/// The integration to sign in with, asking for the chat's permissions too (`chat`) or not.
fn integration(client_id: &str, creds: &Arc<dyn Credentials>, chat: bool) -> std::result::Result<Provider, WebexError> {
    let failed = |text: &str| WebexError::Failed(text.to_string());
    let secret = creds.get_secret(&keyring(), SECRET_KEY).ok_or_else(|| failed("the client secret isn't set"))?;
    let p = provider(client_id, &secret).ok_or_else(|| failed("the client id or the client secret can't be used"))?;
    Ok(Provider { scope: scope(chat), ..p })
}

/// Who signed in: their address, when Webex says, and who the chat is for, when it was asked for and
/// Webex doesn't say that it refused it.
struct In {
    user: Option<String>,
    me: Option<WebexMe>,
}

/// Sign in through the browser, which comes back to this port, on the caller's thread. The sign-in
/// kept is replaced once this one is done, and by nothing less.
fn sign_in(
    p: &Provider,
    port: u16,
    chat: bool,
    mut webex: Webex,
    access: &SharedAccess,
    open: &mut dyn FnMut(&str) -> std::result::Result<(), String>,
) -> std::result::Result<In, WebexError> {
    let failed = |text: &str| WebexError::Failed(text.to_string());
    let t = oauth::authorize_on(p, port, "", None, open, SIGN_IN_WAIT).map_err(|e| match oauth::browser_error(&e) {
        Some(code) if assumed::refused_by_admin(code) => WebexError::NotAllowed { code: code.to_string() },
        _ => failed(&e.to_string()),
    })?;
    let refresh = t.refresh.filter(|r| !r.is_empty()).ok_or_else(|| failed("Webex gave no lasting sign-in; try again"))?;
    let refresh = oauth::unsealed(&refresh).map_err(|e| failed(&e.to_string()))?;
    {
        let mut access = locked(access);
        access.signed_in(&refresh).map_err(|e| failed(&format!("the sign-in couldn't be kept in the keychain: {e}")))?;
        access.integration(&p.client_id);
    }
    let given: Vec<&str> = t.granted.split_whitespace().collect();
    let chat = chat && (given.is_empty() || CHAT_SCOPES.iter().all(|s| given.contains(s)));
    let who = webex.who();
    // Someone else signed in meanwhile: that says it itself.
    let ours = who.as_ref().is_none_or(|w| locked(access).owned_by(webex.sign_in(), &w.id));
    let who = who.filter(|_| ours);
    let user = who.as_ref().map(|w| w.address.clone()).filter(|address| !address.is_empty());
    Ok(In { user, me: who.filter(|w| chat && w.usable()) })
}

/// Start the thread of Webex's calls; `client` makes the client of the sign-in.
fn start(sink: Sink, access: SharedAccess, client: impl Fn(SharedAccess) -> Webex + Send + 'static) -> std::io::Result<Sender<Job>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("webex".into()).spawn(move || run(&rx, &sink, &access, client))?;
    Ok(tx)
}

/// Run jobs in the order they came, until the pool goes. Another client id is another integration,
/// whose token is its own.
fn run(rx: &Receiver<Job>, sink: &Sink, access: &SharedAccess, client: impl Fn(SharedAccess) -> Webex) {
    let mut webex = client(access.clone());
    for job in rx {
        match &job {
            Job::WebexCreate { client_id, .. } | Job::WebexUpdate { client_id, .. } | Job::WebexDelete { client_id, .. } => {
                locked(access).integration(client_id);
            }
            // Here, not at once: what was asked before it is done first.
            Job::WebexSignOut => {
                locked(access).sign_out();
                continue;
            }
            _ => continue,
        }
        if let Some(answer) = call(&mut webex, job) {
            sink.emit(answer);
        }
    }
}

/// Run a job with its client; what it came to.
fn call(webex: &mut Webex, job: Job) -> Option<Event> {
    let split = |answer: std::result::Result<_, WebexError>| match answer {
        Ok(meeting) => (Some(meeting), None),
        Err(e) => (None, Some(e)),
    };
    match job {
        Job::WebexCreate { ask, site, fields, quiet, .. } => {
            let (meeting, error) = split(webex.create(&site, &fields, quiet));
            Some(Event::WebexCreated { ask, meeting, error })
        }
        Job::WebexUpdate { id, before, after, quiet, .. } => {
            let (meeting, error) = split(webex.update(&id, &before, &after, quiet));
            Some(Event::WebexUpdated { id, meeting, error })
        }
        Job::WebexDelete { id, quiet, .. } => {
            let error = webex.delete(&id, quiet).err();
            Some(Event::WebexDeleted { id, error })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use quatrelle_model::WebexFields;

    use super::*;
    use crate::fake_webex::{self, Data, SECRET, Server};
    use crate::webex::REFRESH_KEY;

    fn fields() -> WebexFields {
        WebexFields { title: "Budget".into(), start: 1_793_610_000, end: 1_793_613_600, timezone: "Europe/Paris".into(), recurrence: None }
    }

    /// A keychain holding the client secret and a sign-in.
    fn signed_in() -> Arc<MemoryCredentials> {
        let creds = Arc::new(MemoryCredentials::default());
        creds.set_secret(&keyring(), SECRET_KEY, SECRET).unwrap();
        creds.set_secret(&keyring(), REFRESH_KEY, "r1").unwrap();
        creds
    }

    /// A pool whose Webex thread calls the fake, and its keychain, [`signed_in`].
    fn pool_on(server: &Server, name: &str) -> (Pool, Arc<MemoryCredentials>) {
        let creds = signed_in();
        let mut pool = Pool::new(crate::fake::tests_store(name), creds.clone());
        locked(&pool.webex_access).token_url = format!("{}/access_token", server.base);
        let api = server.base.clone();
        let client = move |access: SharedAccess| at(&api, &access);
        pool.webex_jobs = Some(start(pool.sink.clone(), pool.webex_access.clone(), client).unwrap());
        (pool, creds)
    }

    /// The meetings' client of the fake's API.
    fn at(api: &str, access: &SharedAccess) -> Webex {
        let mut w = Webex::sharing(access.clone());
        w.api = api.into();
        w
    }

    fn answers(pool: &Pool, how_many: usize) -> Vec<Event> {
        (0..how_many).filter_map(|_| pool.wait(Duration::from_secs(10))).collect()
    }

    /// The update and the delete go before the creation has answered: only their order on the
    /// one thread makes `m1` there for them.
    #[test]
    fn jobs_run_in_order_on_one_thread() {
        let server = fake_webex::serve(Data::default());
        let (mut pool, _) = pool_on(&server, "webex-order");
        let after = WebexFields { title: "Budget, moved".into(), ..fields() };
        pool.submit(Job::WebexCreate { ask: 7, client_id: "C1".into(), site: "acme.webex.com".into(), fields: fields(), quiet: false });
        pool.submit(Job::WebexUpdate { client_id: "C1".into(), id: "m1".into(), before: fields(), after, quiet: false });
        pool.submit(Job::WebexDelete { client_id: "C1".into(), id: "m1".into(), quiet: true });
        match &answers(&pool, 3)[..] {
            [
                Event::WebexCreated { ask: 7, meeting: Some(made), error: None },
                Event::WebexUpdated { id: updated, meeting: Some(changed), error: None },
                Event::WebexDeleted { id: deleted, error: None },
            ] => assert_eq!((made.id.as_str(), changed.id.as_str(), updated.as_str(), deleted.as_str()), ("m1", "m1", "m1", "m1")),
            other => panic!("{other:?}"),
        }
        let data = server.data.lock().unwrap();
        assert_eq!(data.calls, ["POST /v1/access_token", "POST /v1/meetings", "PATCH /v1/meetings/m1", "DELETE /v1/meetings/m1?sendEmail=false"]);
    }

    /// A token belongs to an integration: another client id starts again, the same one doesn't.
    #[test]
    fn another_client_id_takes_a_new_client() {
        let server = fake_webex::serve(Data::default());
        let (mut pool, _) = pool_on(&server, "webex-clients");
        for client_id in ["C1", "C1", "C2"] {
            pool.submit(Job::WebexDelete { client_id: client_id.into(), id: "gone".into(), quiet: false });
        }
        assert_eq!(answers(&pool, 3).len(), 3);
        assert_eq!(server.data.lock().unwrap().refreshes, 2);
    }

    /// Signing out takes its turn: a refresh going on would put the token back after it.
    #[test]
    fn signing_out_takes_its_turn() {
        let server = fake_webex::serve(Data::default());
        let (mut pool, creds) = pool_on(&server, "webex-sign-out");
        pool.submit(Job::WebexCreate { ask: 7, client_id: "C1".into(), site: "acme.webex.com".into(), fields: fields(), quiet: false });
        pool.submit(Job::WebexSignOut);
        pool.submit(Job::WebexDelete { client_id: "C1".into(), id: "m1".into(), quiet: false });
        match &answers(&pool, 2)[..] {
            [Event::WebexCreated { meeting: Some(_), error: None, .. }, Event::WebexDeleted { error: Some(WebexError::SignIn), .. }] => {}
            other => panic!("{other:?}"),
        }
        assert_eq!(creds.get_secret(&keyring(), REFRESH_KEY), None);
        assert_eq!(creds.get_secret(&keyring(), SECRET_KEY).as_deref().map(String::as_str), Some(SECRET), "the integration's secret stays");
    }

    /// A pool left on the production client, with all a sign-in needs, as a test that forgot the
    /// fake would have it: every call stops at the refusal for tests, which is what `send_to`
    /// alone answers (not a network failure, which would prove nothing).
    #[test]
    fn a_keychain_that_could_sign_in_still_never_reaches_webex() {
        let mut pool = Pool::new(crate::fake::tests_store("webex-real"), signed_in());
        pool.submit(Job::WebexCreate { ask: 7, client_id: "C1".into(), site: "acme.webex.com".into(), fields: fields(), quiet: false });
        pool.submit(Job::WebexUpdate { client_id: "C1".into(), id: "m1".into(), before: fields(), after: fields(), quiet: false });
        pool.submit(Job::WebexDelete { client_id: "C1".into(), id: "m1".into(), quiet: false });
        let refused = |e: &Option<WebexError>| matches!(e, Some(WebexError::Failed(why)) if why.contains(crate::http::REAL_WEBEX));
        match &answers(&pool, 3)[..] {
            [
                Event::WebexCreated { meeting: None, error: created, .. },
                Event::WebexUpdated { meeting: None, error: updated, .. },
                Event::WebexDeleted { error: deleted, .. },
            ] => assert!(refused(created) && refused(updated) && refused(deleted), "{created:?} {updated:?} {deleted:?}"),
            other => panic!("{other:?}"),
        }
    }

    /// The browser comes back to Quatrelle with this query; and the page it was shown.
    fn sign_in_with(server: &Server, back: &'static str, chat: bool) -> (std::result::Result<In, WebexError>, Arc<MemoryCredentials>, String) {
        let creds = signed_in();
        let kept: Arc<dyn Credentials> = creds.clone();
        let access = crate::webex::access::Access::shared("C1", kept.clone());
        let token_url = format!("{}/access_token", server.base);
        locked(&access).token_url.clone_from(&token_url);
        let p = Provider { token_url, ..integration("C1", &kept, chat).unwrap() };
        let mut shown = String::new();
        let mut open = |url: &str| {
            shown = oauth::unpct(url);
            let get = |k: &str| url.split(['?', '&']).find_map(|kv| kv.strip_prefix(&format!("{k}="))).map(oauth::unpct).unwrap_or_default();
            let (redirect, state) = (get("redirect_uri"), get("state"));
            std::thread::spawn(move || {
                let _ = crate::http::get(&format!("{redirect}?{back}&state={state}"), 10_000);
            });
            Ok(())
        };
        let r = sign_in(&p, 0, chat, at(&server.base, &access), &access, &mut open);
        (r, creds, shown)
    }

    fn kept(creds: &MemoryCredentials) -> Option<String> {
        creds.get_secret(&keyring(), REFRESH_KEY).map(|r| r.to_string())
    }

    /// One sign-in for both: the chat's permissions are asked for with the meetings', and only when the
    /// chat is used.
    #[test]
    fn the_chat_asks_for_its_permissions_with_the_meetings() {
        let chat = Some(fake_webex::sample::account("http://127.0.0.1:1/v1"));
        let server = fake_webex::serve(Data { chat, ..Data::default() });
        let (r, creds, page) = sign_in_with(&server, "code=c1", true);
        let signed = r.unwrap();
        let me = signed.me.unwrap();
        assert!(me.usable() && !me.org.is_empty() && me.name == "Quixote Morgan", "{me:?}");
        assert_eq!(signed.user, Some(me.address));
        assert_eq!(kept(&creds).as_deref(), Some("first"));
        let asked = page.split("&scope=").nth(1).and_then(|s| s.split("&state=").next()).unwrap().to_string();
        let expected = "meeting:schedules_read meeting:schedules_write spark:people_read spark:rooms_read spark:messages_read \
                        spark:memberships_read spark:kms spark:messages_write";
        assert_eq!(asked, expected);

        let (r, _, page) = sign_in_with(&server, "code=c1", false);
        assert_eq!(r.unwrap().me, None, "nobody the chat may be for");
        assert!(page.contains("&scope=meeting:schedules_read meeting:schedules_write spark:people_read&state="), "{page}");
    }

    /// Hostile, or an administrator's no: the meetings' sign-in stays, and only a plain code is said.
    #[test]
    fn a_sign_in_refused_leaves_the_one_before() {
        let server = fake_webex::serve(Data::default());
        for (back, why) in [
            ("error=policy_denied", Some(WebexError::NotAllowed { code: "policy_denied".into() })),
            ("error=access_denied", None),
            ("error=policy_denied%20%3Cb%3E", None),
        ] {
            let (r, creds, _) = sign_in_with(&server, back, true);
            let Err(e) = r else { panic!("signed in by {back}") };
            assert!(why.is_none_or(|why| e == why) || matches!(e, WebexError::Failed(_)), "{back}: {e:?}");
            assert_eq!(matches!(e, WebexError::NotAllowed { .. }), back == "error=policy_denied");
            assert_eq!(kept(&creds).as_deref(), Some("r1"), "{back}");
        }
        // The browser's word taken, the integration's refused.
        server.data.lock().unwrap().latest = Some("another".into());
        let (r, creds, _) = sign_in_with(&server, "code=c1", true);
        assert!(r.is_err());
        assert_eq!(kept(&creds).as_deref(), Some("r1"));
    }

    /// Webex says which permissions it gave: without the chat's, the chat has no one.
    #[test]
    fn a_sign_in_without_the_chats_permissions_is_the_meetings_alone() {
        let chat = Some(fake_webex::sample::account("http://127.0.0.1:1/v1"));
        let scope = Some("spark:people_read meeting:schedules_read meeting:schedules_write".into());
        let server = fake_webex::serve(Data { chat, scope, ..Data::default() });
        let signed = sign_in_with(&server, "code=c1", true).0.unwrap();
        assert!(signed.me.is_none() && signed.user.is_some());
    }

    #[test]
    fn the_client_secret_is_kept_and_forgotten() {
        let creds = Arc::new(MemoryCredentials::default());
        let mut pool = Pool::new(crate::fake::tests_store("webex-secret"), creds.clone());
        pool.submit(Job::SetWebexSecret { secret: Secret::from(" s3cret ") });
        assert_eq!(creds.get_secret(&keyring(), SECRET_KEY).as_deref().map(String::as_str), Some("s3cret"));
        pool.submit(Job::SetWebexSecret { secret: Secret::from("  ") });
        assert_eq!(creds.get_secret(&keyring(), SECRET_KEY), None);
    }

    #[test]
    fn signing_in_needs_the_client_secret() {
        let mut pool = Pool::new(crate::fake::tests_store("webex-no-secret"), Arc::new(MemoryCredentials::default()));
        pool.submit(Job::WebexSignIn { client_id: "C1".into(), chat: false });
        let refused = WebexError::Failed("the client secret isn't set".into());
        assert_eq!(answers(&pool, 1), [Event::WebexSignedIn { user: None, me: None, error: Some(refused) }]);
    }
}
