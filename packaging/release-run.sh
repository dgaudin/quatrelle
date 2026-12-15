#!/usr/bin/env bash
# Checks that a run of release.yml built the `release` branch of this repository, and says what
# it built, for release-from-run.yml (which drafts a release from it) and sign-release.yml (which
# signs one): only that branch's builds are the ones that update themselves. A run on another
# branch (a test run on main, with the next version's number) is refused.
#
#   packaging/release-run.sh <run-id> [<tag>]   prints sha=<commit>, version=<x.y.z>, tag=v<x.y.z>
#
# With a tag, it also refuses a run that built another version. Environment: GH_TOKEN and GH_REPO
# (or GITHUB_REPOSITORY) for gh, which reads the run. Run it from a checkout that has the
# `release` branch's history as origin/release (actions/checkout with fetch-depth: 0).
# See docs/updates.md.
set -euo pipefail

refuse() {
  echo "::error::$1" >&2
  exit 1
}

run="${1:-}"
want="${2:-}"
if ! [[ "$run" =~ ^[0-9]+$ ]]; then
  echo "::error::not a run id: expected the number in the run's address" >&2
  exit 2
fi
repo="${GH_REPO:-${GITHUB_REPOSITORY:-}}"
if [ -z "$repo" ]; then
  echo "::error::GH_REPO isn't set" >&2
  exit 2
fi

# One line each (none of them can hold a line break); a missing one is an empty line.
info=$(gh api "repos/$repo/actions/runs/$run" \
  --jq '.path // "", .head_branch // "", .event // "", .head_sha // "", .head_repository.full_name // ""')
{
  read -r path || true
  read -r branch || true
  read -r event || true
  read -r sha || true
  read -r from || true
} <<<"$info"

if [ "$path" != ".github/workflows/release.yml" ]; then
  refuse "run $run is ${path:-unknown}, not a release run"
fi
if [ "$branch" != release ] || [ "$from" != "$repo" ]; then
  refuse "run $run built ${branch:-no branch} of ${from:-another repository}, not the release branch of $repo: only that branch's builds are released"
fi
case "$event" in
  push | workflow_dispatch) ;;
  *) refuse "run $run was started by ${event:-nothing known}, not by a push or by hand" ;;
esac
if ! [[ "$sha" =~ ^[0-9a-f]{40}$ ]]; then
  refuse "run $run names no commit"
fi
if ! git merge-base --is-ancestor "$sha" origin/release 2>/dev/null; then
  refuse "run $run built ${sha::9}, which isn't on the release branch"
fi

version=$(git show "$sha:Cargo.toml" \
  | awk '/^\[workspace.package\]/ { on = 1; next } /^\[/ { on = 0 } on && /^version *=/ { gsub(/"/, "", $3); print $3; exit }')
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
  refuse "the version run $run built can't be read from its Cargo.toml"
fi
if [ -n "$want" ] && [ "$want" != "v$version" ]; then
  refuse "run $run built v$version, not $want"
fi

printf 'sha=%s\nversion=%s\ntag=v%s\n' "$sha" "$version" "$version"
