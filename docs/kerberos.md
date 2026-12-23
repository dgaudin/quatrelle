# Kerberos sign-in for on-premises Exchange (EWS)

An Exchange account can sign in with Kerberos under HTTP `Negotiate` instead of NTLMv2 or
Basic. The account's « logon security » (File › Accounts, an EWS account) chooses:

- **Négocier** (the default): Kerberos first; when it can't be tried (no controller answered,
  the server has no Kerberos name, the user unknown, the clock skew over five minutes, the
  ticket refused), NTLM under `Negotiate`, once.
- **Kerberos only**: Kerberos, never a fallback; an incomplete setting is refused at the
  challenge with `Incomplete`.
- **NTLM or Basic**: today's behaviour — the realm and the controllers are kept as they are,
  so going back to Négocier asks for nothing again. On a server that offers only `Negotiate`
  and refuses NTLM, the account is told the server may want Kerberos (§4.5's advice).
- **This computer's session**: the Kerberos ticket the computer already holds, and no password at
  all ([below](#with-this-computers-session-without-a-password)). Everything in between is about
  the three others.

The realm and the domain controllers are set beside the choice. « Find the domain controllers »
(`account.findKdcs`) asks the Autodiscover candidates — reading only their 401 — and the realm's
DNS (`_kerberos._tcp.<realm>`, SRV, most preferred first, at most five) for the controllers. No
credential is sent to get them: the password goes to the controllers only once they are
confirmed and saved with the account.

## How a sign-in goes

1. The first request goes without `Authorization`; the server's 401 offers `Negotiate`.
2. The SPNEGO token with the AP-REQ is made through the confirmed controllers only
   (`KerberosContext` over Quatrelle's own KDC client, TCP, bounded): AS exchange with
   pre-authentication (AES256/AES128 only, never RC4), then one TGS for `HTTP/<host>` — the
   host of the account's own EWS address, lower case, no port. The challenge's connection is
   held open while the KDC exchanges run, under the server's sign-in lock.
3. The request goes out again whole, with `Authorization: Negotiate <token>` — one round trip
   where NTLM needs three. POSTs are not followed, so a redirect gets no ticket.
4. The answer's `WWW-Authenticate: Negotiate` (the AP-REP) is checked; a false one is a
   refusal. Over TLS the channel binding (`tls-server-end-point`, RFC 5929) goes into the
   authenticator's checksum (RFC 4121 §4.1.1.1), so a sign-in relayed through another TLS
   connection doesn't verify — what Exchange's Extended Protection checks.

The KDC's error codes are read by Quatrelle itself (the library overwrites them) and mapped:
a refused password is an `Auth` (the account asks for it again), and the rest carry their
problem (`UnknownUser`, `Skew`, `AccountLocked`, `NoServiceName`, `Rc4Only`, `OtherRealm`,
`NoKdc`, `TicketRefused`, `BadAnswer`), said in words in the account's window.

## The guard

For the whole run, per principal name (so the requests', Autodiscover's and the notifications'
clients share it): a password the realm refused once is not sent again on its own — not to the
KDC, nor to the server as NTLM, whether the 401 offered `Negotiate` or only `NTLM` (§4.4), each
refusal counting toward locking the account. Only a keyed fingerprint
of (principal, password) is kept, never either, so a new password lifts the refusal by itself;
the user typing the password (`account.setPassword`), even the same one, lifts it too, and that
password is sent once (a refusal that wasn't the password's — a busy server, a controller not
up to date yet — held the right one back otherwise). Controllers that went unanswered are left
alone for ten minutes: NTLM in Négocier, `NoKdc` in Kerberos only.

## What a network observer sees

- To the KDC (TCP/88, or the port saved): the AS/TGS exchanges — the principal name, the realm,
  the requested `HTTP/<host>`, timestamps, nonces. Kerberos itself; no password on the wire
  (pre-authentication only).
- To the Exchange server: one `Authorization: Negotiate <base64 SPNEGO token>` per sign-in —
  the AP-REQ, which carries the service ticket (encrypted with the service's key) and the
  authenticator (encrypted with the session key, holding the channel-binding hash). No
  password. Over HTTPS the token is inside TLS.
- DNS: the `_kerberos._tcp.<realm>` SRV lookup.
- Nothing is logged: neither the password, nor the tokens (the fakes count them, the tests
  assert none reaches a log), nor the KDC's error texts — only the error codes.

## With this computer's session, without a password

The session here is the one opened on the computer: whoever signed in to Windows with a domain
account, or got a ticket with `kinit`. The system makes the token for the Exchange server from
its own ticket; Quatrelle never sees the ticket or its keys, asks for no password and keeps none.

What the computer needs:

| System | What it takes |
|---|---|
| Windows | Joined to the organisation's domain, the session opened with a domain account. Nothing to install (SSPI). |
| Linux, FreeBSD | MIT Kerberos's library, loaded only when it's wanted: `krb5-libs` (Fedora, RHEL), `libgssapi-krb5-2` (Debian, Ubuntu); `kinit` to get a ticket, unless the session's sign-in already does (`krb5-workstation`, `krb5-user`). `klist` shows it. |
| Flatpak | Not possible: the sandbox doesn't reach the ticket. Take the `.deb` or the `.rpm`. |
| macOS, browser | Not in this version: the choice isn't shown, and the command says so. |

In the app: File › Accounts, an *Exchange server (EWS)*, « This computer's session, without a
password ». From a command: `account.add` with `"logonSecurity": "session"`; it takes no
`password`. The realm and the controllers aren't asked for: the system knows them (its domain, or
`krb5.conf`).

How it goes, where it differs from the above:

- **Kerberos only, over https only.** An `http` address is refused when it's saved and again at
  the connection. The system's own fallback to NTLM is never sent: the token is looked at first
  (`crates/shield/src/logon.rs`).
- **For the account's own server only:** the ticket is asked for `HTTP/<host>` of its EWS address,
  or of an Autodiscover address Quatrelle already allows for its domain. No delegation is asked
  for, so the server can't act as the user elsewhere. The host is taken as it's named: under Linux
  the library would follow its aliases in the DNS (its default on Debian and Ubuntu), and whoever
  holds a name could be given a ticket for another server. The Exchange server needs a Kerberos name
  (an SPN) for the address people use, as it does for Windows; the domain's controllers say its
  realm, and `[domain_realm]` in `krb5.conf` isn't read for it.
- **The server's proof is checked by the system:** one that doesn't verify is a refusal, and the
  connection isn't kept; a success that carries none is taken, as with a password. At most three
  tokens go on one connection.
- **The system may be slow** (a controller far away): it's asked on a thread of its own, left
  behind after 30 seconds. While one is, for a host, no other is started for five minutes: the account
  says that the domain doesn't answer.
- **A session the domain refuses** (its password changed elsewhere, the account locked) isn't asked of
  it again by itself for fifteen minutes, whatever is opened meanwhile: each time may count toward
  locking the account. Send / Receive asks again.
- **A password kept from before is neither read nor sent,** and such an account never asks for one.
  To go back to a password, choose another logon security: it's asked for at the next connection.

What the account says when it can't sign in: no ticket (sign in to Windows with the domain
account, or `kinit`), no domain controller answering, the clocks apart: these are tried again by
themselves, less and less often (from 5 seconds to 5 minutes). The library missing, a server the
domain doesn't know, a ticket the server refused, a session the domain refuses (its password changed
elsewhere, the account locked): these wait for Send / Receive.

Tested against the fake Exchange with a stand-in for the system's part. Under Linux, against the real
thing too: MIT Kerberos (no ticket, one that ran out, a controller off, an alias of the DNS, a false
answer, an NTLM mechanism beside it), and an Active Directory of Samba with a grommunio server. Under
Windows, that a computer outside a domain gives nothing; and, reported by someone who called this part
(`quatrelle_shield`'s `logon`) from a program of their own on a Windows 11 joined to its domain, that
an Exchange 2016 takes the ticket, with and without the channel binding, and that its answer verifies
(issue #3). An address the domain has no name for (an alias) is said so. The whole app on a Windows
domain is still to be confirmed (gaps.md #27).

## krb5.conf caveat

With a password, Quatrelle does not read `krb5.conf` (or the Windows registry's equivalent): the realm comes
from the account, the controllers from the saved list or the realm's SRV records. A site whose
KDCs are named only in `krb5.conf` (or whose realm differs from the address's domain) needs its
controllers entered by hand after « Find the domain controllers » proposes the realm's. DNS
SRV for the realm is the usual discovery; where DNS has none, the controllers are confirmed
explicitly.

## Tested against

The fake KDC (`crates/net/src/fakes/fake_ews/server/kdc.rs`, `picky-krb`, test-only) and the
fake EWS's Kerberos-only mode (`server/negotiate.rs`, `sspi`'s server side plus the channel
binding checked itself): the round trip, the kept connection not going back to the KDC, the
ticket's host, binding and AP-REP refusals, redirects, NTLM accounts unchanged, the incomplete
Kerberos-only refusal, the guard's refusals and lifts across the three clients (requests,
Autodiscover, notifications) and on an NTLM-only offer, the fallback on an unknown user and on a
clock skew, the §4.5 advice, an IPv6 controller and server end to end, the probe, Autodiscover in
Kerberos, the worker's sign-in, and no secret in the log. Not yet confirmed on a real domain
(gaps.md #27).
