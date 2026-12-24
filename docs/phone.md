# Telephone: does your CUCM accept Quatrelle?

Quatrelle doesn't make phone calls. One day it may, through a company's own telephone exchange, Cisco
Unified Communications Manager (CUCM). Before any of that is built, one question needs an answer that
only a real CUCM can give: **does it accept Quatrelle as an encrypted phone of another make** (a
*Third-party AS-SIP Endpoint*, over TLS)?

`quatrelle-cli phone check` answers that question and no other. It registers a test line for a moment,
says what happened, and takes the registration back. It makes no call, answers none, carries no sound,
saves no setting, and never speaks to a phone port in clear. Quatrelle is not made, approved or
supported by Cisco.

- [1. What to run](#1-what-to-run)
- [2. What the CUCM's administrator sets up](#2-what-the-cucms-administrator-sets-up)
- [3. Reading what it says](#3-reading-what-it-says)
- [4. What is sent, and what is shown](#4-what-is-sent-and-what-is-shown)
- [5. What a real CUCM must still confirm](#5-what-a-real-cucm-must-still-confirm)
- [6. Sources](#6-sources)

## 1. What to run

Each step is of use alone. From a computer that reaches the CUCM as phones do:

1. **The server alone.** Nothing to prepare on the CUCM.

   ```
   quatrelle-cli phone check --server cucm.example
   ```

   It says whether port 5061 is open, which encryption the server takes, which certificate it shows and
   whether it is recognised. A CUCM's certificate is usually its own (self-signed), so this first run
   normally ends with `server recognised: no`.

2. **The server recognised.** Download the node's certificate: *Cisco Unified OS Administration ›
   Security › Certificate Management*, the **CallManager** certificate, *Download .PEM File*. **Download it,
   and nothing else:** *Regenerate* and *Delete*, on the same page, change the certificate every phone knows
   this node by. Compare its fingerprint with the one step 1 printed (with `--names`, when an authority signed
   it), then:

   ```
   quatrelle-cli phone check --server cucm.example --trust CallManager.pem
   ```

   `--trust` takes that certificate, or the one of the authority that signed it, in PEM or DER. There is
   no option to accept any certificate.

3. **Quatrelle's own certificate**, by which the CUCM recognises the phone:

   ```
   quatrelle-cli phone certificate --name quatrelle-phone.studio.example --out phone-trial
   ```

   It writes `quatrelle-phone.pem`, to load on the CUCM (section 2), and `quatrelle-phone.key`, **a
   secret**: it never leaves this computer, and is deleted after the trial. No file is ever written over. On
   Windows the key has the permissions of its folder: give `--out` a folder of your own profile. The certificate
   says that it isn't an authority's: its key can sign for this phone, and vouch for nothing else.

4. **The registration**, once section 2 is done, with the test line and the test user made there, **never
   those of a phone in use**: the check would register in its place, then leave it unregistered.

   ```
   quatrelle-cli phone check --server cucm.example --trust CallManager.pem \
       --certificate phone-trial --line 2001 --user quatrelle-test
   ```

   It asks for the digest password, which doesn't show as it is typed: it is never an argument, nor read
   from a variable. `--device` followed by the phone's MAC address says that too, for a CUCM that answers
   `Device name missing`; leave it out otherwise.

**Ctrl+C** stops it, the line unregistered first. A second Ctrl+C leaves at once: the registration then
ends by itself, normally within two minutes.

## 2. What the CUCM's administrator sets up

Everything below is **added** for the trial, under names of its own: a test user, a test phone, a test line,
with nobody's number on it. No user, phone, line, profile, certificate or parameter you already have is
changed. Where one of yours isn't what a step expects, stop there, and say so when you send the lines back:
that is an answer too.

> **One step interrupts phones. Step 3 restarts the *Cisco CallManager* service of a node: every phone
> registered to that node loses its registration (it goes to the next node of its group if it has one, and is
> dead until the service is back if it hasn't), the node's trunks and gateways stop, and calls may be cut.
> Do it outside working hours, or on a test node.** The other steps interrupt nothing: do them all first, and
> step 3 last, so that one restart is enough. Without such a moment, leave section 2 for later: steps 1 and 2 of
> section 1 change nothing on the CUCM, and what they print is already of use.

Menus are those of Cisco Unified CM Administration, release 15, in Cisco's own guides (section 6), unless said
otherwise. The steps marked † are not in Cisco's AS-SIP guide: they are our reading, as are the effects and the
warnings given here. The names and numbers (`quatrelle-test`, `2001`…) are examples: check that yours are free.

1. **The digest user.** *User Management › End User › Add New*: a User ID (`quatrelle-test`), a Last Name,
   and **Digest Credentials**, a password made for this trial. A new user, never one who has a phone: one user
   goes with one third-party phone only, as such a phone sends no MAC address and is known by its user. With the
   user of a real phone, the check would take that phone's place, then leave it unregistered.
2. **The port and the mode, to read only.** *System › Cisco Unified CM*, the node: **SIP Phone Secure Port**,
   5061 unless it was changed. If it is another, don't change it, every encrypted phone of the node uses it: give
   it to the check, `--server cucm.example:5071`. *System › Enterprise Parameters*: **Cluster Security Mode**, 0
   (not secure) or 1 (mixed). Don't change it either, that touches every phone of the cluster: write it down, and
   send it back with the lines.
3. **The certificate.** † **This is the step that interrupts phones: see above, and choose the moment first.**
   *Cisco Unified OS Administration › Security › Certificate Management › Upload Certificate/Certificate chain*:
   `quatrelle-phone.pem`, with the purpose **CallManager-trust** and no other (*CallManager*, without `-trust`, is
   the node's own certificate). It is added beside those already there, and copied to every node of the cluster.
   Then, at the moment chosen, *Cisco Unified Serviceability › Tools › Control Center – Feature Services*: restart
   *Cisco CallManager*, on the node given with `--server` and on no other. Cisco's security guide has a
   certificate loaded for phones of its preferred vendors; it doesn't say so of AS-SIP endpoints.
4. **The security profile.** *System › Security › Phone Security Profile › Add New*, *Third-party AS-SIP
   Endpoint*, *SIP*. A new one: a change to a profile in use resets the phones that have it.
   - *Name*: † exactly the certificate's name (`quatrelle-phone.studio.example`). The security guide asks
     this of preferred vendors' phones: the profile's name must match the certificate's DNS name exactly.
   - *Device Security Mode*: **Encrypted**.
   - **Enable Digest Authentication**: checked.
5. **The SIP profile.** *Device › Device Settings › SIP Profile*: *Copy* the standard one, give the copy a name,
   and check **Assured Services SIP conformance** in the copy (required for third-party AS-SIP phones). Never in
   the standard one: your phones have it.
6. **The phone.** *Device › Phone › Add New › Third-Party AS-SIP Endpoint*:
   - *MAC Address*: any that no other phone has, for example `02AABBCCDDEE`.
   - *Device Pool*, *Phone Button Template*, *Owner User ID*, *Device Trust Mode*: as for your other phones; the
     node of step 3 must be in the Cisco Unified CM Group of that device pool.
   - *Device Security Profile* and *SIP Profile*: those of steps 4 and 5.
   - *Digest User*: the user of step 1.
   - *Require DTMF Reception* and *Early Offer support for voice and video calls*: they matter to calls, not
     to this check.
7. **The line.** Look first in *Call Routing › Route Plan Report* that the test number (`2001` here) isn't
   there. Then on the phone, *Add a new DN*: that number. If the page shows that another device has it already, stop
   and take another number: the line would be shared, what you change in it would change for its owner, and its
   calls would reach the check. *Save*, then *Apply Config* on this phone.
8. **The user's phone.** Back in the test user's page, *Device Association*: the phone just made.
9. **The firewall.** TCP from this one computer to the node's SIP Phone Secure Port. An inspection of TLS on the
   way would be seen as another certificate, and refused.

**After the trial**, delete what was added, and only that: the test phone, its line (*Route Plan Report*, once it
has no phone), the two profiles, the user; in *Certificate Management*, the **CallManager-trust** certificate
whose common name is the one given to `--name`, and no other of that list: phones and trunks rely on them. Then
delete the folder with the key from the computer. No restart is needed for this: the service may go on taking
the certificate until its next one, and nobody has its key any more.

## 3. Reading what it says

A run that goes well, against the tests' own server:

```
server: <server>, port 5061
server's name: found, 1 address(es), 1 of them private: <address>
port 5061: open, in 2 ms
encryption: TLS 1.2, TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384
certificate asked of Quatrelle: yes, and required (without one, the connection was refused)
server's certificate: RSA 2048, from 2026-12-24 to 2027-01-23, no other sent with it
  SHA-256 70:0C:94:EE:…
  subject: <server>, the one given; issued by: itself (self-signed); names: <server>, the one given
server recognised: yes, it is the one given with --trust
Quatrelle's certificate: <certificate>, from 2026-12-24 to 2028-12-23
  SHA-256 B1:2C:55:FB:…
secure connection with Quatrelle's certificate: made
password asked for: yes (digest, MD5)
registered: yes, for 120 s, in 11 ms
unregistered: yes
message waiting light: announced
CUCM accepts Quatrelle as an encrypted phone: yes
next step: …
```

The line that matters is `CUCM accepts Quatrelle as an encrypted phone`:

- **yes**: the test line was registered over TLS, with the certificate and the password.
- **no**: the CUCM refused, and said so.
- **not known yet**: the check didn't get that far, or got no clear answer.

A refusal is followed by *what it means*, with **who says so**: a guide of Cisco's, *seen on forums* (what
people reported, not checked), or *our reading*. An answer the check doesn't know is given as it is.

| It says | Look at |
|---|---|
| `port 5061: closed` or `no answer` | the port's number (section 2, step 2), whether the *Cisco CallManager* service runs, the firewall: to look at, not to restart |
| `server recognised: no` | the certificate given with `--trust`: this node's own, downloaded again if it was renewed |
| `server recognised: not known` | the server ended the connection before it could be judged: the port's number, and what inspects connections on the way |
| `no encryption in common` | the *TLS Ciphers* enterprise parameter, to read only, as it is the whole cluster's: Quatrelle takes the ECDHE ones with AES GCM, not `TLS_RSA_WITH_AES_128_CBC_SHA`. Send its value back rather than change it |
| `refused by the server (TLS alert: …)`, or `closed by the server without a word`, once Quatrelle's certificate was shown | steps 3 and 4 of section 2. Both can be the same refusal: a server that hangs up as it says why may not be heard, on Windows above all |
| `the password was refused: 401` | the test user's digest credentials and name, the test phone's *Digest User* |
| `404`, `Unable to find device/user in database` | the test phone's *Digest User*, and its line |
| `503`, `device type mismatch` | the test phone's type |
| `403` | the test phone's security profile |

`message waiting light: announced` means that the CUCM sent the state of the line's voice mail by itself, as
its guide says it does. `not announced` changes nothing to the answer.

## 4. What is sent, and what is shown

- **To the server**, before it is recognised: a TLS greeting, which carries the server's name as it was
  typed, and nothing else. When it refuses every encryption offered, a second greeting asks which older ones
  it would take. A second connection then shows Quatrelle's certificate and registers the line. Port 5060, in
  clear, is only looked at when the secure port doesn't answer: opened and closed, without a byte.
- **The password** never leaves the computer: the CUCM gets a digest of it, over the verified connection
  only. It is kept encrypted in memory while the check runs, and written nowhere.
- **To anyone else**: nothing. A server that sends the phone to another one isn't followed.
- **A call** that rings the test line during the check is answered *busy* by Quatrelle. If the line had other
  phones, they should go on ringing (our reading, not checked): one more reason for a line of its own.
- **The lines printed** are made to be sent back as they are. They never have the password nor anything of the
  digest. The line, the user, the MAC address, the servers' names, the IP addresses and the certificates'
  names are words in their place (`<line>`, `<user>`, `<server>`…). In the CUCM's own words, a word goes whole as
  soon as it holds one of these names, or four characters of one in a row; so does whatever looks like a number
  of six digits or more, an address, a computer's name or an account, the check's or not. A common word can go
  with them: `phone`, when the certificate is named `quatrelle-phone`. What nothing tells from another word
  stays, such as the surname of somebody the check never heard of: read the lines before sending them.
- **The certificates'** dates stay, and the fingerprint of one that signed itself. That of a server's certificate
  signed by an authority is left out: public authorities publish what they sign, and the server's name is found
  there by it. `--names` shows everything, for the person at the screen.

## 5. What a real CUCM must still confirm

This was built from Cisco's public guides, and tried against a server of the tests' own and against Asterisk
18 and 24 (TLS, a certificate required, digest): **never yet against a CUCM**. What is supposed of it is in
`crates/net/src/protocols/phone/assumed.rs`, and nowhere else. To be confirmed:

- that a *Third-party AS-SIP Endpoint* set to *Encrypted* registers with a self-signed certificate, where that
  certificate is to be loaded, and which name of it must match what (section 2, steps 3 and 4);
- whether the cluster must be in *mixed mode*: Cisco's guide asks it for its own phones' encryption and says
  nothing of AS-SIP endpoints. That is why the mode is read (section 2, step 2), and never changed for this
  trial;
- that *Cisco CallManager* must be restarted for the certificate to be taken;
- that a contact with `transport=tls`, without a `+sip.instance`, suits it;
- what the refusals known from forums only really mean.

Another guide's line is worth knowing: Cisco's *SIP Line Messaging Guide*, for standard third-party phones, says
they register over TCP and UDP *but not TLS*. That is why the phone must be an AS-SIP endpoint, not a
*Third-party SIP Device*.

Two pages could not be read, and nothing here rests on them: Crestron's guide for registering a device of
another make over TLS, and Cisco's list of ports.

**Not done:** calls, sound and its encryption (SRTP), the ringing of a line, several lines, a second CUCM node
when the first is down, phones reached from outside through Expressway, and anything of it in Quatrelle's window.

## 6. Sources

Read on 24 December 2026, all public:

- Cisco, *Feature Configuration Guide for Cisco Unified Communications Manager, Release 15*,
  [Configure AS-SIP Endpoints](https://www.cisco.com/c/en/us/td/docs/voice_ip_comm/cucm/admin/cucm_b_feature-configuration-guide-for-15/cucm_m_configure-as-sip-endpoints.html);
- Cisco, *Security Guide for Cisco Unified Communications Manager, Release 15*,
  [Phone Security](https://www.cisco.com/c/en/us/td/docs/voice_ip_comm/cucm/security/15_0/cucm_b_security-guide-release-15/cucm_m_phone-security_reorg.html);
- Cisco, *System Configuration Guide, Release 12.5(1)*,
  [the chapter on third-party SIP phones](https://www.cisco.com/c/en/us/td/docs/voice_ip_comm/cucm/admin/12_5_1/systemConfig/cucm_b_system-configuration-guide-1251/cucm_b_system-configuration-guide-1251_chapter_0101100.html);
- Cisco, *SIP Line Messaging Guide (Standard), Release 12.0(1)*,
  [SIP Standard Line Interface](https://www.cisco.com/c/en/us/td/docs/voice_ip_comm/cucm/sip_msg/line_std/12_0_1/cucm_b_sip-line-messaging-standard-1201/cucm_b_sip-line-messaging-standard-1201_chapter_00.html);
- Cisco, *System Error Messages, Release 8.5(1)*,
  [the alarms](https://www.cisco.com/c/en/us/td/docs/voice_ip_comm/cucm/err_msgs/8_x/ccmalarms851.html);
- the IETF's RFC 3261 (SIP), 2617 (digest), 3842 (message waiting), 6665 (events) and 8446 (TLS 1.3).
