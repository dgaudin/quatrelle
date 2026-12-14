#!/usr/bin/env bash
# Signs a release's SHA256SUMS.txt with the project's minisign key and uploads the signature.
#
#   packaging/sign-sums.sh <tag>        e.g. v1.10.0
#
# Environment: GH_TOKEN (gh, with write access to the release's contents); QUATRELLE_UPDATE_KEY (the
# minisign secret key file's text; a repository secret in .github/workflows/sign-release.yml);
# RUNNER_TEMP (scratch folder, default /tmp); QUATRELLE_SIGNED_RS (the file holding KEYS, default
# crates/net/src/updates/signed.rs). Never run it with `set -x`: the key passes through here.
# See docs/updates.md.
set -euo pipefail

tag="${1:-}"
if ! [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
  echo "::error::not a release tag: expected something like v1.10.0" >&2
  exit 2
fi

root=$(cd "$(dirname "$0")/.." && pwd)
signed_rs="${QUATRELLE_SIGNED_RS:-$root/crates/net/src/updates/signed.rs}"
secret="${QUATRELLE_UPDATE_KEY:-}"

# The public keys the builds trust: the RW... strings inside KEYS.
keys=$(awk '/^pub const KEYS/ { on = 1 } on { print } on && /\];/ { exit }' "$signed_rs" \
  | grep -o 'RW[A-Za-z0-9+/]\{54\}' || true)

work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/sign-sums.XXXXXX")
keyfile="$work/update.key"
trap 'rm -rf "$work"' EXIT
cd "$work"

gh release download "$tag" --pattern SHA256SUMS.txt --clobber

if [ -z "$secret" ]; then
  if [ -n "$keys" ]; then
    echo "::error::Quatrelle is built with an update key but QUATRELLE_UPDATE_KEY isn't set: those builds wouldn't install $tag" >&2
    exit 1
  fi
  echo "::warning::No QUATRELLE_UPDATE_KEY and no key built in: the checksums of $tag aren't signed"
  exit 0
fi

command -v minisign >/dev/null || { echo "::error::minisign isn't installed" >&2; exit 1; }
(umask 077 && printf '%s\n' "$secret" >"$keyfile")
minisign -S -s "$keyfile" -m SHA256SUMS.txt -x SHA256SUMS.txt.minisig -t "Quatrelle $tag" </dev/null >/dev/null
rm -f "$keyfile"

# Read back as the builds will: with a key they are built with, naming this release.
if [ -n "$keys" ]; then
  ok=
  for k in $keys; do
    if out=$(minisign -Vm SHA256SUMS.txt -x SHA256SUMS.txt.minisig -P "$k" 2>&1) \
      && printf '%s\n' "$out" | grep -qxF "Trusted comment: Quatrelle $tag"; then
      ok=1
      break
    fi
  done
  if [ -z "$ok" ]; then
    echo "::error::The signature doesn't check out against any key Quatrelle is built with: QUATRELLE_UPDATE_KEY isn't the secret half of one" >&2
    exit 1
  fi
else
  echo "::warning::No key is built in yet: the signature was made but not checked against one"
fi

gh release upload "$tag" SHA256SUMS.txt.minisig --clobber
echo "Signed the checksums of $tag."
