# How Quatrelle updates itself

A copy of Quatrelle built by the project's release workflow (`release.yml`, on the `release`
branch) updates itself from the project's releases on GitHub. A copy built any other way (with
`cargo`, a packaging script, a test package) never changes itself.

| Copy | Updates from | How it installs |
|---|---|---|
| Windows MSI | the `.msi` | `msiexec` as Quatrelle closes; Windows asks an administrator to approve |
| Windows portable (`portable.txt` beside it) | the portable `.zip` | copied over the folder, the data kept; retried for 30 seconds while Windows holds a file |
| Linux AppImage | the `.AppImage` | renamed over the old file, if its folder is writable |
| deb, rpm, Flatpak, tar.gz, FreeBSD, web | nothing | the package manager, or File > About opens the release page |

Only releases are taken, never a pre-release (`-test.N`), and never a version older than or equal
to the one running.

## Choosing whether it updates

**File > Options > General > Update Quatrelle automatically** (on by default). Off, Quatrelle
doesn't look for updates by itself or download any. **Download** in File > About still looks,
downloads, checks and offers **Restart to update**, whatever the setting says. To skip updates for
one run, start Quatrelle with `QUATRELLE_NO_AUTO_UPDATE=1`.

## How an update installs

1. **Check.** A minute after start, then every hour, Quatrelle asks GitHub for the releases.
2. **Download** into `<data>/updates`.
3. **Verify.** The file's SHA-256 must be the one on its line of the release's `SHA256SUMS.txt`,
   that file must be signed ([below](#signed-updates)), and GitHub's own digest for the file, when
   it gives one, must say the same. A file that doesn't match is deleted.
4. **Announce.** The status bar offers **Restart to update**; closing Quatrelle installs it.
5. **Next start.** One line says Quatrelle is now at the new version, or why the installation
   didn't happen (an administrator's approval refused, a file held).

## Signed updates

The release workflow signs `SHA256SUMS.txt` with [minisign](https://jedisct1.github.io/minisign/)
and uploads `SHA256SUMS.txt.minisig` beside it. One signature covers every system's files, and its
trusted comment, `Quatrelle <tag>` (for example `Quatrelle v1.10.0`), names the release, so an
older release's signed checksums can't stand in for a newer one's. Quatrelle carries the public
key (`KEYS` in `crates/net/src/updates/signed.rs`) and reads minisign's files itself.

While `KEYS` is empty, a stable copy doesn't update itself at all: it never installs without a
signature. A release that is unsigned, signed with another key or signed for another tag isn't
downloaded, and Quatrelle says why.

### Setting it up (once), in this order

1. Make a key pair without a password, kept off any repository, with a copy in a safe place (a
   password manager): `minisign -G -W -p quatrelle.pub -s quatrelle.key`. Lost, no build that
   knows its public key takes an update again until it is installed by hand.
2. Add the secret key file's text, as it is, as the secret `QUATRELLE_UPDATE_KEY` of the
   repository's `release` environment (not a repository secret: the signing job reads the secret
   of that environment). In the environment's settings, restrict it to the `release` branch, so
   no other branch can read the key. From then on `sign-release.yml` signs each release. It runs
   only on the `release` branch, also when started by hand: to sign a draft that was made again,
   start it from the `release` branch.
3. Then put the second line of `quatrelle.pub` (`RW...`) in `KEYS`. The version built with it is
   the first that updates itself.

The secret goes first: once `KEYS` has a key, the workflow fails when the secret is missing, or
when the signature doesn't check out against a key in `KEYS` for that tag, so a release no build
would install is never left looking ready.

### What the workflow does

`.github/workflows/sign-release.yml` runs after `release.yml` drafts a release on the `release`
branch (and after `release-from-run.yml`). Its logic is `packaging/sign-sums.sh <tag>`:

1. It checks the tag (`vMAJOR.MINOR.PATCH`, with an optional `-suffix`) and reads `KEYS`.
2. It downloads `SHA256SUMS.txt` from the draft.
3. It signs it with the secret, written to a file only the runner's user can read and removed on
   exit; the secret is never printed.
4. It checks the signature as Quatrelle will, against each key in `KEYS`, requiring the trusted
   comment `Quatrelle <tag>`.
5. It uploads `SHA256SUMS.txt.minisig` (replacing an older one).

Without the secret and with `KEYS` empty, it warns and signs nothing.

### A draft made again

Checksums change when a draft is rebuilt, so an earlier signature no longer matches and Quatrelle
refuses it, saying the signature doesn't match. Sign again: **Actions > Sign a release > Run
workflow**, on the `release` branch, with the tag (for example `v1.10.0`).

### Changing the key

List the new public key beside the old one in `KEYS` for a version or two, then sign with the new
secret and drop the old key. If the private key leaks, copies that know it still trust what it
signs: build a version with a new key alone and install it by hand.

### Checking a release by hand

`minisign -Vm SHA256SUMS.txt -p quatrelle.pub`, then `sha256sum -c SHA256SUMS.txt --ignore-missing`.

## Code

- `apps/quatrelle/src/self_update.rs`: scheduling, how this copy was installed, the helper.
- `crates/net/src/updates.rs`, `updates/signed.rs`: the release list, the download, the keys and the
  signature check.
- `.github/workflows/sign-release.yml`, `packaging/sign-sums.sh`: the signing.
