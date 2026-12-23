# Reporting a security problem

Quatrelle handles your mail, your passwords and files sent by strangers. If you find a way to make it
leak, lose or obey what it shouldn't, please tell us privately first.

## How

On GitHub: [**Report a vulnerability**](https://github.com/dgaudin/quatrelle/security/advisories/new) (the
repository's *Security* tab). Only the maintainer sees what you write, until it is fixed and published.
English or French, as you like.

It helps to say:

- the version (File › About), the system, and the kind of account;
- what an attacker needs (a mail opened, a server under their control, an account on the computer…) and
  what they get;
- how to see it, with a made-up message or file if you can. Never send someone's real mail, nor a
  password, not even yours.

Please don't open a public issue for it, and don't try it on servers or accounts that aren't yours.

## What happens next

Quatrelle is maintained by one person, with the help of an AI. You will get an answer within a week, usually
sooner; a serious problem is fixed before anything else. The fix comes in a new release, and its notes say
what was wrong. You are named in them if you want to be.

## Which versions

The [latest release](https://github.com/dgaudin/quatrelle/releases/latest) only. There are no separate fixes
for older ones.

## What is already guarded

What Quatrelle takes for hostile, and what it does about it, is part of its rules
([CLAUDE.md](CLAUDE.md), "Privacy and security"): what comes from the network is bounded and tried with
hostile data (the targets in [fuzz](fuzz/README.md) run every week), passwords stay in the system's keychain
and sealed in memory, and `unsafe` code lives in one small crate. The checksums of every release are signed
([how to check them](docs/updates.md)).

---

*En français :* pour signaler une faille de sécurité, passez par
[ce formulaire privé](https://github.com/dgaudin/quatrelle/security/advisories/new) plutôt que par une issue
publique. Vous pouvez écrire en français.
