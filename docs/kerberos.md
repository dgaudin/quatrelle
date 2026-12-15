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

## krb5.conf caveat

Quatrelle does not read `krb5.conf` (or the Windows registry's equivalent): the realm comes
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
(gaps.md #28).
