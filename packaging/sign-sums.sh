#!/usr/bin/env bash
# Signs a release's SHA256SUMS.txt with the project's minisign key and uploads the signature.
#
#   packaging/sign-sums.sh <tag> <built>    e.g. v1.10.0 "$RUNNER_TEMP/built"
#
# <built> holds the packages the release run built (its release-* artifacts, which a token that
# may write to releases can't change): every file SHA256SUMS.txt lists must be one of them, as
# built, so what is signed is what the `release` branch built, not whatever the release holds by
# then. Only a draft is signed, and only once: a published release's copies may have installed
# it already, and a draft signed already keeps its signature until it is deleted by hand.
# Environment: GH_TOKEN (gh, with write access to the release's contents); QUATRELLE_UPDATE_KEY (the
# minisign secret key file's text; a repository secret in .github/workflows/sign-release.yml);
# RUNNER_TEMP (scratch folder, default /tmp); QUATRELLE_SIGNED_RS (the file holding KEYS, default
# crates/net/src/updates/signed.rs). Never run it with `set -x`: the key passes through here.
# See docs/updates.md.
set -euo pipefail

tag="${1:-}"
built="${2:-}"
if ! [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
  echo "::error::not a release tag: expected something like v1.10.0" >&2
  exit 2
fi
if [ -z "$built" ] || ! [ -d "$built" ]; then
  echo "::error::no folder of the packages the release run built" >&2
  exit 2
fi
built=$(cd "$built" && pwd)

refuse() {
  echo "::error::$1" >&2
  exit 1
}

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

# A draft, not signed yet.
draft=$(gh release view "$tag" --json isDraft --jq .isDraft)
if [ "$draft" != true ]; then
  refuse "$tag is published already: it isn't signed again (copies may have installed it)"
fi
if gh release view "$tag" --json assets --jq '.assets[].name' | grep -qxF SHA256SUMS.txt.minisig; then
  refuse "$tag is signed already: delete SHA256SUMS.txt.minisig from the draft to sign it again"
fi

gh release download "$tag" --pattern SHA256SUMS.txt --clobber

# Every file it lists is one the run built, as built.
listed=0
# The list is only read here (each name is compared with it, never written): SC2094 is a false alarm.
# shellcheck disable=SC2094
while IFS= read -r line || [ -n "$line" ]; do
  if ! [[ "$line" =~ ^([0-9a-f]{64})\ [\ *]([A-Za-z0-9._+-]+)$ ]]; then
    refuse "SHA256SUMS.txt of $tag has a line that isn't a file's checksum"
  fi
  sum="${BASH_REMATCH[1]}"
  name="${BASH_REMATCH[2]}"
  # The list itself, when it was listed while it was being written: no package.
  [ "$name" = SHA256SUMS.txt ] && continue
  if [ ! -f "$built/$name" ] || [ -L "$built/$name" ]; then
    refuse "$name, in the checksums of $tag, isn't among the packages the release run built"
  fi
  got=$(sha256sum -- "$built/$name")
  if [ "${got%% *}" != "$sum" ]; then
    refuse "$name, in the checksums of $tag, isn't the file the release run built"
  fi
  listed=$((listed + 1))
done <SHA256SUMS.txt
if [ "$listed" -eq 0 ]; then
  refuse "SHA256SUMS.txt of $tag lists no package"
fi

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

gh release upload "$tag" SHA256SUMS.txt.minisig
echo "Signed the checksums of $tag."
{
  echo "Signed the checksums of **$tag**, each file checked against the one the release run built:"
  echo
  sed 's/^/    /' SHA256SUMS.txt
} >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
