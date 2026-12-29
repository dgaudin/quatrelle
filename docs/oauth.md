# Browser sign-in (OAuth)

Microsoft (Outlook.com, Hotmail, Live and Microsoft 365) and Google no longer accept passwords
from mail apps over IMAP, POP and SMTP: they want their own sign-in in the browser (RFC 8252 with
PKCE). Providers only give tokens to a registered app, and the registration belongs to whoever
ships Quatrelle, so a copy of Quatrelle offers *Sign in with Microsoft* / *Sign in with Google*
only when it was given a registration:

| Setting | What it is |
|---|---|
| `QUATRELLE_MICROSOFT_CLIENT_ID` | the Application (client) ID of a Microsoft Entra app registration |
| `QUATRELLE_GOOGLE_CLIENT_ID`, `QUATRELLE_GOOGLE_CLIENT_SECRET` | a Google "Desktop app" OAuth client (its secret isn't secret for installed apps) |

They're read when Quatrelle runs, or built in when they're set while building. The test release
workflow (`release-wip.yml`) passes the repository secrets of those names to the build; without
them the build offers passwords only, and an Outlook.com address can't be added (the Add account
dialog says why). The signed release (`release.yml`) runs the shared
`storytold/craft-common-actions` workflow, which accepts only the secrets it declares: to give it
sign-in, that workflow needs a pass-through for these settings, added by whoever ships it with
their own registration.

An account can also bring **its own Microsoft registration** — an organisation's single-tenant
one — which stands in for the built-in one (and works where none is built in): see
[Your organisation's own registration](#your-organisations-own-registration-single-tenant).

## Registering Quatrelle with Microsoft

1. In the Microsoft Entra admin centre (any Microsoft account will do), **App registrations ›
   New registration**: a name, and *Accounts in any organizational directory and personal
   Microsoft accounts*.
2. **Authentication › Add a platform › Mobile and desktop applications**, redirect URI
   `http://localhost`; also add `http://127.0.0.1` and `http://127.0.0.1/` (Quatrelle listens
   on `http://127.0.0.1:<port>/`: Microsoft lets loopback redirects use any port, but the path
   has to match). Turn on **Allow public client flows**. No client secret.
3. **API permissions:** nothing has to be added. Quatrelle asks for what it needs when someone
   signs in (IMAP and SMTP access at `outlook.office.com` with `offline_access` for an IMAP
   account; Graph's `Mail.ReadWrite`, `Mail.ReadWrite.Shared`, `Mail.Send`, `Mail.Send.Shared`,
   `MailboxSettings.ReadWrite`, `Calendars.ReadWrite`, `Calendars.ReadWrite.Shared`,
   `Contacts.ReadWrite` and `Tasks.ReadWrite` (Microsoft To Do) for Exchange Online through
   Graph — the `.Shared` ones open the shared mailboxes and calendars the person was given), and
   the person approves it on Microsoft's page. A sign-in refused `Tasks.ReadWrite` (an organisation
   that approved Quatrelle before it) is asked again at once without it, so the mail still
   signs in; its tasks come once it signs in again with it. Listing them here as delegated permissions only shows them in advance.

   A permission added to that list (as the `.Shared` ones were) makes Microsoft ask everyone to
   approve the app **again** at their next sign-in: tokens granted before don't carry it, and
   Quatrelle asks for the whole list each time it refreshes one. Nothing is lost; the browser
   opens once more.
4. Copy the **Application (client) ID** into the repository secret
   `QUATRELLE_MICROSOFT_CLIENT_ID` (Settings › Secrets and variables › Actions), or set it in
   the environment before starting Quatrelle to try it.

Personal accounts (Outlook.com, Hotmail, Live) can approve an unverified app; work and school
accounts often can't until the publisher is verified (a Microsoft AI Cloud Partner Program ID
under **Branding & properties**), or their administrator approves Quatrelle for the organisation.

A personal Microsoft account made with another provider's address (a Gmail address, say) has a
hidden mailbox address (`outlook_…@outlook.com`): mail sent through Graph goes out from it, and
SMTP refuses the sign-in (535 5.7.3) even though it covers sending. An Outlook.com address added
to the account and made its **primary alias** (account.live.com › Manage how you sign in) fixes
both; then the account is added once, with that address.

Sign in once with a test account: if Microsoft says the redirect URI doesn't match
(`AADSTS50011`), check the two loopback addresses in step 2.

## Your organisation's own registration (single tenant)

Work and school accounts often can't approve an app the organisation hasn't admitted. Rather
than wait for the publisher of a Quatrelle build to be verified, an organisation can register
Quatrelle itself (steps 1 and 2 above, with *Accounts in this organizational directory only*,
and its administrator granting consent under API permissions), and give each account that
registration in **Add account › Server settings › Microsoft sign-in: your organisation's own app
registration** (also in the account's settings afterwards):

| Field | What goes there |
|---|---|
| Application (client) ID | the registration's Application (client) ID |
| Tenant | the directory's id or its domain (`contoso.onmicrosoft.com`); `organizations` or `consumers` restrict to work-and-school or personal accounts; empty means `common`, any account |

Both are kept with the account (`oauth_client_id`, `oauth_tenant` in `accounts.json`, no secret
among them), and the sign-in then goes to `https://login.microsoftonline.com/<tenant>/…` with
that client id, in place of the built-in `QUATRELLE_MICROSOFT_CLIENT_ID` and `common`. A copy of
Quatrelle built without any registration adds such an account all the same: the Add account
dialog says where to give one. Changing the registration of an account means signing in again
(the sign-in kept for the old one is no good for the new one; Quatrelle asks when it fails).

From the command line: `account.add` and `account.update` take `oauthClientId` and
`oauthTenant` (`null` or empty puts the built-in one back).

## Your organisation's own sign-in page (OpenID Connect, for EWS)

An Exchange server run by the organisation itself (grommunio in its `oidc` mode, a Keycloak of
its own…) can sign users in on its own page instead of taking their password: Quatrelle then
speaks OpenID Connect to that page and carries the token it gets to the server's EWS, as a
`Bearer` (the server answers `401 WWW-Authenticate: Bearer` when it wants one). The account is
added with **Exchange server (EWS) › Sign in on your organisation's own page**, giving the page's
address (the **issuer**, `https://…`) and the **Application (client) ID** registered there; no
password is asked or stored. They're kept with the account (`oidc_issuer`, `oidc_client_id` in
`accounts.json`, no secret among them), and changing either forgets the sign-in kept for the
old one and asks for a new one.

**The page is found by itself.** Add an account and type the address. When its domain publishes no
settings and an Exchange server answers for it, **Exchange server (EWS)** is chosen by itself (else it's
under *Server settings*); before it asks for a password, Quatrelle looks for the page, as Outlook and phones do, and shows
where it is — "You are going to sign in on auth.example.org". Nothing opens until **Sign in on this
page** is clicked; **Use a password** and the page typed by hand stay there. Where the server takes no
password at all, one typed before is put away and isn't tried. A page that isn't on the
address's own domain says so: that is usual, and worth a look. Nothing found, or no answer within 15
seconds, leaves the window as it is without a search. In the settings of an account that is there
already, ticking *Sign in on your organisation's own page* looks for it and fills in the two fields
when they're empty; an account that signs in on a page keeps it, whatever its server announces later.

How it's found, for whoever runs the server:

1. `https://autodiscover.<domain>/autodiscover/autodiscover.xml`, then
   `https://<domain>/autodiscover/autodiscover.xml`, are asked without signing in, and without saying
   for whom. The first to answer `401` is the one that counts. Its challenge names an authority:
   `WWW-Authenticate: Bearer client_id="…", authorization_uri="https://mail.example.org/adfs/oauth2/authorize", …`
2. The part before `/oauth2/authorize` (or `/oauth2/v2.0/authorize`) is asked for its
   `/.well-known/openid-configuration`, of which the `issuer` alone is taken: the endpoints there are
   made for Outlook. The authority has to be on one of those two hosts or on the address's own site.
3. That issuer is shown, and asked nothing until the click; then its own discovery document is read
   and checked as for a page typed by hand.

All of it is over https with the certificate checked, no redirect followed, 64 KB a document. Two
`Bearer` challenges naming different authorities, an authority on another site, in figures or
Microsoft's, find nothing (a Microsoft 365 address goes through Graph, below).

No server says which **Application (client) ID** Quatrelle has at the provider. It offers `quatrelle`:
**register it under that name**, and nobody has anything to type. When the provider doesn't know the ID,
its page says so in the browser and Quatrelle hears nothing: **Cancel**, while it waits, goes back to
the ID to change it.

What the administrator creates at the provider (Keycloak, Entra ID, grommunio's own, …):

1. A **public client** (no secret), with the client ID `quatrelle` (any other works, typed by each
   person): authorization code flow, **PKCE with S256**, declared in `code_challenge_methods_supported` of the discovery
   document (Quatrelle refuses a provider that doesn't declare it — the field absent, or
   `plain` alone, is a refusal).
2. Redirect URIs `http://127.0.0.1/` with **any port** (RFC 8252 lets loopback redirects use an
   ephemeral port; Quatrelle listens on `http://127.0.0.1:<port>/`).
3. The **audience of the mail server** (grommunio's client id, say) among the audiences the access
   token is for, and an **`email` claim** in the ID token: Quatrelle checks the token's issuer,
   audience, expiry and nonce, and that its `email` is the account's own address, before it uses
   it. A token for anyone else is refused.
4. For grommunio, gromox 3.15 or later: `http_auth_outlook` set to `mixed` (a password is still
   taken) or `oidc` (it no longer is), with the provider's realm as `oidc_issuer` and the
   audience above in `oidc_audiences`. It is off by default. A proxy in front of it has to pass
   `/adfs/` on, with the `Host` header, or the page isn't found.

Once the page is confirmed, Quatrelle asks the issuer only for `https://<issuer>/.well-known/openid-configuration`, and sends
the token only to the issuer's own token endpoint (and its own revocation endpoint, below), the
account's own Autodiscover host (`https://autodiscover.<domain>/…`), and the EWS address that
host names (https, on the account's domain or a subdomain, or a site the user allowed). A redirect to another domain is
asked about first, never followed on its own.

**Removing the account gives its sign-in back** (RFC 7009): the account is gone from Quatrelle at
once, then the token kept for it (the refresh token, or for a sign-in that gave none, the access
token while it runs; the newest, when the keychain has an older one, and the one a refresh under
way then brings) is sent, with its `token_type_hint` and the client ID, to the
`revocation_endpoint` the issuer's discovery document publishes, so a copy left behind (a
keychain's backup) no longer opens the mailbox. Only to an `https` endpoint on the issuer's own
host, never redirected: an issuer that publishes none, or one elsewhere, is sent nothing. It
takes at most 25 seconds and never holds the removal; closing Quatrelle waits for it two seconds at
most. A refusal or no answer is written to the
log, never the token. Google's and Microsoft's sign-ins aren't given back this way: Microsoft
publishes no revocation endpoint and Google's is on another host than its issuer; their tokens
leave the keychain with the account.

The command line has no OpenID Connect sign-in in this version: `quatrelle-cli sync` on such an
account stops with words, and the account is signed in from the app.

To change an account's mode afterwards, open its **Server settings** (File › Info › Account
settings): ticking *Sign in on your organisation's own page* and giving the two fields makes the
account an OpenID Connect one (`oauth` becomes `oidc`; Save checks first, as Connect does — the
browser sign-in is the check), and unticking it (the two fields go back as null) returns the
account to its password: the sign-in kept for the page is forgotten and the password is asked
again through the usual Password box. A half pair (one field only) is refused.

## Microsoft 365 domains are proposed through Graph

When the address typed into Add account belongs to a domain whose mail **Microsoft 365** hosts —
its mail exchanger is Exchange Online's (`<domain>.mail.protection.outlook.com`), or the domain's
`_autodiscover._tcp` record points at Microsoft — the dialog proposes **Exchange (Microsoft 365)**
through Graph rather than IMAP, which organisations often switch off there. The IMAP settings
found, if any, stay under Server settings for whoever picks IMAP and SMTP anyway. Outlook.com,
Hotmail and Live addresses aren't affected: those are known by their domain.

## When an Outlook.com or Hotmail account doesn't connect

- **"Microsoft doesn't accept passwords from mail apps":** the account was added with a password
  (an older Quatrelle, or a password typed in). Click **Sign in with Microsoft** in the status bar
  (or on the account's right-click menu): the browser opens, and the account keeps its mail.
  Quatrelle no longer offers a password for these addresses when it can sign in with Microsoft.
- **"Microsoft signed you in, but its mail server won't open this mailbox over IMAP"** (the
  server's words: *User is authenticated but not connected*): the token is good, but IMAP won't
  open the mailbox. Either IMAP is switched off for it (Outlook.com › Settings › Mail ›
  Forwarding and IMAP › *Let devices and apps use IMAP*, off by default on new accounts; for a
  work account, the organisation's administrator), or the browser signed in as **another
  account** than the one added (a browser already signed in to Microsoft picks that one). Quatrelle
  asks Microsoft who signed in, tries that address once, and otherwise names it in the message.
  Turn IMAP on, or sign in again with the right account, then choose Sync; or **Use Microsoft
  Graph**, which reaches the mailbox without IMAP (and brings its calendar and contacts): the
  account starts again through Graph.

## Webex: a fixed port, and a client secret

Webex is not a mail sign-in; it schedules meetings (see [webex.md](webex.md)). Its sign-in uses
the same browser flow with two differences:

- **A fixed redirect port, 53683.** An integration on developer.webex.com registers each Redirect
  URI exactly, port included (`http://127.0.0.1:53683/`). The ephemeral port the other sign-ins
  use can't match it, so Webex's listens on this one port. If it is in use, the sign-in says so.
- **A client secret, even with PKCE.** Webex's token request requires `client_secret`. Nothing is
  built into Quatrelle: the integration is the user's own, its client id is a setting, and its
  secret is typed into Options and kept in the system keychain, never in a file.
