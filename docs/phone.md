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
   Security › Certificate Management*, the **CallManager** certificate, *Download .PEM File*. Compare its
   fingerprint with the one step 1 printed, then:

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
   secret**: it never leaves this computer, and is deleted after the trial. No file is ever written over.

4. **The registration**, once section 2 is done:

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

Use **a test user, a test phone and a test line**, with nobody's number on it. Menus are those of Cisco
Unified CM Administration, release 15, in Cisco's own guides (section 6), unless said otherwise. The
steps marked † are not in Cisco's AS-SIP guide: they are our reading.

1. **The digest user.** *User Management › End User › Add New*: a User ID (`quatrelle-test`), a Last Name,
   and **Digest Credentials**, a password made for this trial. One user goes with one third-party phone
   only: such a phone sends no MAC address, and is known by its user.
2. **The port.** *System › Cisco Unified CM*, the node: **SIP Phone Secure Port**, 5061 unless it was
   changed. After a change: *Save*, *Apply Config*, and in *Cisco Unified Serviceability › Tools › Control
   Center – Feature Services* restart *Cisco CallManager* and *Cisco CTL Provider*. A restart interrupts
   phones: not needed when 5061 is already there.
3. **The certificate.** † *Cisco Unified OS Administration › Security › Certificate Management › Upload
   Certificate*: `quatrelle-phone.pem`, with the purpose **CallManager-trust**, then restart *Cisco
   CallManager* on the node when phones can be interrupted. Cisco's security guide has a certificate loaded
   for phones of its preferred vendors; it doesn't say so of AS-SIP endpoints.
4. **The security profile.** *System › Security › Phone Security Profile › Add New*, *Third-party AS-SIP
   Endpoint*, *SIP*:
   - *Name*: † exactly the certificate's name (`quatrelle-phone.studio.example`). The security guide asks
     this of preferred vendors' phones: the profile's name must match the certificate's DNS name exactly.
   - *Device Security Mode*: **Encrypted**.
   - **Enable Digest Authentication**: checked.
5. **The SIP profile.** *Device › Device Settings › SIP Profile*: a copy of the standard one, with
   **Assured Services SIP conformance** checked (required for third-party AS-SIP phones).
6. **The phone.** *Device › Phone › Add New › Third-Party AS-SIP Endpoint*:
   - *MAC Address*: any that no other phone has, for example `02AABBCCDDEE`.
   - *Device Pool*, *Phone Button Template*, *Owner User ID*, *Device Trust Mode*: as for your other phones.
   - *Device Security Profile* and *SIP Profile*: those of steps 4 and 5.
   - *Digest User*: the user of step 1.
   - *Require DTMF Reception* and *Early Offer support for voice and video calls*: they matter to calls, not
     to this check.
7. **The line.** On the phone, *Add a new DN*: the test number (`2001`). *Save*, *Apply Config*.
8. **The user's phone.** Back in *End User*, *Device Association*: the phone just made.
9. **The firewall.** TCP from the computer to the node's SIP Phone Secure Port. An inspection of TLS on the
   way would be seen as another certificate, and refused.

**After the trial**, delete the phone, its line, its profiles and the user; delete `quatrelle-phone.pem` from
the CUCM's trusted certificates, and the folder with the key from the computer.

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
| `port 5061: closed` or `no answer` | the port, the *Cisco CallManager* service, the firewall |
| `server recognised: no` | the certificate given with `--trust`: this node's own, downloaded again if it was renewed |
| `no encryption in common` | the *TLS Ciphers* enterprise parameter: Quatrelle takes the ECDHE ones with AES GCM, not `TLS_RSA_WITH_AES_128_CBC_SHA` |
| `refused by the server (TLS alert: …)`, or `closed by the server without a word`, once Quatrelle's certificate was shown | steps 3 and 4 of section 2 |
| `the password was refused: 401` | the digest credentials, the user's name, the phone's *Digest User* |
| `404`, `Unable to find device/user in database` | the phone's *Digest User*, and the line |
| `503`, `device type mismatch` | the phone's type |
| `403` | the phone's security profile |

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
- **A call** that rings the test line during the check is answered *busy* by Quatrelle: the line's other
  phones go on ringing.
- **The lines printed** are made to be sent back as they are. They never have the password nor anything of the
  digest. The line, the user, the MAC address, the servers' names, the IP addresses and the certificates'
  names are words in their place (`<line>`, `<user>`, `<server>`…), in the CUCM's own words too; read them all
  the same before sending them. Fingerprints and dates of the certificates stay. `--names` shows everything,
  for the person at the screen.

## 5. What a real CUCM must still confirm

This was built from Cisco's public guides, and tried against a server of the tests' own and against Asterisk
18 (TLS, a certificate required, digest): **never yet against a CUCM**. What is supposed of it is in
`crates/net/src/protocols/phone/assumed.rs`, and nowhere else. To be confirmed:

- that a *Third-party AS-SIP Endpoint* set to *Encrypted* registers with a self-signed certificate, where that
  certificate is to be loaded, and which name of it must match what (section 2, steps 3 and 4);
- whether the cluster must be in *mixed mode*: Cisco's guide asks it for its own phones' encryption and says
  nothing of AS-SIP endpoints. In doubt, `utils ctl` on the CUCM's command line tells its mode;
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
