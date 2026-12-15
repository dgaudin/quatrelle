// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The release scripts that decide what is signed for the copies that update themselves
//! (`packaging/release-run.sh`, `packaging/sign-sums.sh`), run against a fake `gh` and a fake
//! `minisign` (and a git repository of their own): a run that didn't build the `release` branch,
//! a published or already signed release, and checksums of files the run didn't build are
//! refused before anything is signed. Linux only (bash, git, jq and sha256sum).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// `gh` as the scripts use it, answering from files in `$FAKE` and noting every call in
/// `$FAKE/log`.
const FAKE_GH: &str = r#"#!/usr/bin/env bash
echo "gh $*" >>"$FAKE/log"
case "$1 $2" in
  "api repos/"*)
    [ "$3" = --jq ] || exit 9
    exec jq -r "$4" "$FAKE/run.json" ;;
  "release view")
    case "$5" in
      isDraft) cat "$FAKE/isDraft" ;;
      assets) cat "$FAKE/assets" ;;
      *) exit 9 ;;
    esac ;;
  "release download") cp "$FAKE/SHA256SUMS.txt" . ;;
  "release upload") cp "$4" "$FAKE/uploaded" ;;
  *) exit 9 ;;
esac
"#;

/// `minisign`: signs by writing a file, checks by giving the trusted comment it signed with.
const FAKE_MINISIGN: &str = r#"#!/usr/bin/env bash
echo "minisign $*" >>"$FAKE/log"
if [ "$1" = -S ]; then
  while [ $# -gt 0 ]; do
    case "$1" in -x) out="$2" ;; -t) printf '%s\n' "$2" >"$FAKE/comment" ;; esac
    shift
  done
  echo signature >"$out"
else
  echo "Trusted comment: $(cat "$FAKE/comment")"
fi
"#;

struct Fake {
    dir: PathBuf,
}

impl Fake {
    fn new(name: &str) -> Option<Fake> {
        let tools = ["bash", "git", "jq", "sha256sum"];
        if let Some(missing) = tools.iter().find(|t| Command::new(t).arg("--version").output().is_err()) {
            eprintln!("skipped: no {missing}");
            return None;
        }
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("xtask-release-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::create_dir_all(dir.join("built")).unwrap();
        fs::create_dir_all(dir.join("repo")).unwrap();
        for (tool, text) in [("gh", FAKE_GH), ("minisign", FAKE_MINISIGN)] {
            let path = dir.join("bin").join(tool);
            fs::write(&path, text).unwrap();
            assert!(Command::new("chmod").arg("+x").arg(&path).status().unwrap().success());
        }
        fs::write(dir.join("log"), "").unwrap();
        fs::write(dir.join("no-keys.rs"), "").unwrap();
        Some(Fake { dir })
    }

    fn put(&self, file: &str, text: &str) {
        fs::write(self.dir.join(file), text).unwrap();
    }

    fn log(&self) -> String {
        fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }

    /// A script of `packaging/`, run in `cwd` with the fakes first on the path.
    fn run(&self, script: &str, args: &[&str], cwd: &Path) -> Output {
        let path = format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
        Command::new("bash")
            .arg(root().join("packaging").join(script))
            .args(args)
            .current_dir(cwd)
            .env("PATH", path)
            .env("FAKE", &self.dir)
            .env("GH_REPO", "owner/quatrelle")
            .env("RUNNER_TEMP", &self.dir)
            .env("GITHUB_STEP_SUMMARY", self.dir.join("summary"))
            .env("QUATRELLE_UPDATE_KEY", "untrusted comment: a test key\nRWQ")
            .env("QUATRELLE_SIGNED_RS", self.dir.join("no-keys.rs"))
            .output()
            .unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(self.dir.join("repo"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// A commit of the release branch at `version` (origin/release), and one off it.
    fn repo(&self, version: &str) -> (String, String) {
        self.git(&["init", "-q", "-b", "release"]);
        let cargo = |v: &str| format!("[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"{v}\"\n");
        fs::write(self.dir.join("repo/Cargo.toml"), cargo(version)).unwrap();
        self.git(&["add", "Cargo.toml"]);
        self.git(&["commit", "-q", "-m", "release"]);
        let on = self.git(&["rev-parse", "HEAD"]);
        self.git(&["update-ref", "refs/remotes/origin/release", &on]);
        self.git(&["checkout", "-q", "-b", "main"]);
        fs::write(self.dir.join("repo/Cargo.toml"), cargo("1.11.0")).unwrap();
        self.git(&["commit", "-q", "-am", "next"]);
        let off = self.git(&["rev-parse", "HEAD"]);
        (on, off)
    }

    fn run_json(&self, path: &str, branch: &str, event: &str, sha: &str) {
        let v = serde_json::json!({"path": path, "head_branch": branch, "event": event, "head_sha": sha,
            "head_repository": {"full_name": "owner/quatrelle"}});
        self.put("run.json", &v.to_string());
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

const RELEASE: &str = ".github/workflows/release.yml";

#[test]
fn only_a_run_that_built_the_release_branch_is_taken() {
    let Some(f) = Fake::new("run") else { return };
    let (on, off) = f.repo("1.10.0");
    let repo = f.dir.join("repo");
    // A test run on main (the next version's number): refused, as are another workflow's runs, a
    // pull request's and a commit the release branch doesn't have.
    for (path, branch, event, sha, why) in [
        (RELEASE, "main", "workflow_dispatch", off.as_str(), "not the release branch"),
        (".github/workflows/release-wip.yml", "release", "push", on.as_str(), "not a release run"),
        (RELEASE, "release", "pull_request", on.as_str(), "started by pull_request"),
        (RELEASE, "release", "push", off.as_str(), "isn't on the release branch"),
    ] {
        f.run_json(path, branch, event, sha);
        let out = f.run("release-run.sh", &["42"], &repo);
        assert!(!out.status.success(), "{path} {branch} {event}: {}", said(&out));
        assert!(said(&out).contains(why), "{why}: {}", said(&out));
        assert!(!String::from_utf8_lossy(&out.stdout).contains("sha="), "nothing said of it");
    }
    // The release branch's: its commit and version, and refused for another tag.
    f.run_json(RELEASE, "release", "push", &on);
    let out = f.run("release-run.sh", &["42", "v1.10.0"], &repo);
    assert!(out.status.success(), "{}", said(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("sha={on}\nversion=1.10.0\ntag=v1.10.0\n"));
    let out = f.run("release-run.sh", &["42", "v1.11.0"], &repo);
    assert!(!out.status.success() && said(&out).contains("built v1.10.0, not v1.11.0"), "{}", said(&out));
    // Not a run's number.
    assert!(!f.run("release-run.sh", &["42; true"], &repo).status.success());
}

#[test]
fn only_a_draft_holding_what_the_run_built_is_signed() {
    let Some(f) = Fake::new("sign") else { return };
    let built = f.dir.join("built");
    fs::write(built.join("quatrelle-1.10.0-windows-x64.msi"), "the msi as built").unwrap();
    fs::write(built.join("quatrelle-1.10.0-linux-x86_64.AppImage"), "the appimage as built").unwrap();
    let sum = |text: &str| {
        let p = f.dir.join("x");
        fs::write(&p, text).unwrap();
        let out = Command::new("sha256sum").arg(&p).output().unwrap();
        String::from_utf8_lossy(&out.stdout).split(' ').next().unwrap_or_default().to_string()
    };
    let sums = format!(
        "{}  quatrelle-1.10.0-linux-x86_64.AppImage\n{}  quatrelle-1.10.0-windows-x64.msi\n",
        sum("the appimage as built"),
        sum("the msi as built")
    );
    let built_arg = built.to_string_lossy().to_string();
    let sign = |f: &Fake| {
        f.put("log", "");
        let _ = fs::remove_file(f.dir.join("uploaded"));
        let work = f.dir.join("repo");
        f.run("sign-sums.sh", &["v1.10.0", &built_arg], &work)
    };
    let refused = |f: &Fake, out: &Output, why: &str| {
        assert!(!out.status.success(), "{why}: {}", said(out));
        assert!(said(out).contains(why), "{why}: {}", said(out));
        assert!(!f.log().contains("minisign"), "{why}: nothing signed\n{}", f.log());
        assert!(!f.dir.join("uploaded").exists(), "{why}: nothing uploaded");
    };
    f.put("assets", "quatrelle-1.10.0-windows-x64.msi\nSHA256SUMS.txt\n");
    f.put("SHA256SUMS.txt", &sums);
    // Published already (a release signed again after it went out): refused.
    f.put("isDraft", "false\n");
    refused(&f, &sign(&f), "is published already");
    // A draft signed already: refused, until its signature is deleted.
    f.put("isDraft", "true\n");
    f.put("assets", "quatrelle-1.10.0-windows-x64.msi\nSHA256SUMS.txt\nSHA256SUMS.txt.minisig\n");
    refused(&f, &sign(&f), "is signed already");
    f.put("assets", "quatrelle-1.10.0-windows-x64.msi\nSHA256SUMS.txt\n");
    // An installer swapped in the draft, its checksum with it: not the file the run built.
    let swapped = sums.replace(&sum("the msi as built"), &sum("another msi"));
    f.put("SHA256SUMS.txt", &swapped);
    refused(&f, &sign(&f), "isn't the file the release run built");
    // A file the run didn't build at all, or a name that isn't a file's.
    f.put("SHA256SUMS.txt", &format!("{sums}{}  quatrelle-1.10.0-windows-x86.msi\n", sum("x")));
    refused(&f, &sign(&f), "isn't among the packages the release run built");
    f.put("SHA256SUMS.txt", &format!("{sums}{}  ../../etc/passwd\n", sum("x")));
    refused(&f, &sign(&f), "isn't a file's checksum");
    f.put("SHA256SUMS.txt", "");
    refused(&f, &sign(&f), "lists no package");
    // The draft as built: signed for its tag, uploaded, and its checksums in the summary.
    f.put("SHA256SUMS.txt", &sums);
    let out = sign(&f);
    assert!(out.status.success(), "{}", said(&out));
    assert!(f.log().contains("minisign -S") && f.log().contains("Quatrelle v1.10.0"), "{}", f.log());
    assert!(f.log().contains("gh release upload v1.10.0 SHA256SUMS.txt.minisig"), "{}", f.log());
    assert!(fs::read_to_string(f.dir.join("summary")).unwrap_or_default().contains("windows-x64.msi"));
}

/// The lines of the job `name` under `jobs:` (its own line left out).
fn job<'a>(workflow: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("  {name}:");
    let mut lines = workflow.lines().skip_while(|l| *l != head);
    assert!(lines.next().is_some(), "no job {name}");
    lines.take_while(|l| l.is_empty() || l.starts_with("   ")).collect()
}

/// The shell of the step `step` in `lines` (its `run: |` block).
fn step_shell(lines: &[&str], step: &str) -> Option<String> {
    let at = lines.iter().position(|l| l.trim() == format!("- name: {step}"))?;
    let run = at + lines.get(at..)?.iter().position(|l| l.trim() == "run: |")?;
    let indent = lines.get(run)?.len() - lines.get(run)?.trim_start().len();
    let body: Vec<&str> =
        lines.get(run + 1..)?.iter().take_while(|l| l.is_empty() || l.len() - l.trim_start().len() > indent).copied().collect();
    Some(body.join("\n"))
}

/// Started from another branch than `release` (the default one is offered first), a workflow
/// that signs fails before it drafts or signs anything, never skips its signing and looks done: a
/// release published unsigned updates no copy.
#[test]
fn signing_from_another_branch_fails_never_skips() {
    if Command::new("bash").arg("--version").output().is_err() {
        eprintln!("skipped: no bash");
        return;
    }
    let read = |path: &str| fs::read_to_string(root().join(path)).unwrap();
    let from_run = read(".github/workflows/release-from-run.yml");
    let sign = read(".github/workflows/sign-release.yml");
    let check = "From the release branch";
    // release-from-run.yml: checked before the draft is made.
    let draft = job(&from_run, "draft");
    let first = draft.iter().position(|l| l.trim() == format!("- name: {check}"));
    let made = draft.iter().position(|l| l.trim() == "- name: Checksums and the draft");
    assert!(first.is_some() && first < made, "release-from-run.yml's draft job checks its branch first");
    // sign-release.yml: the signing job needs the job that checks.
    assert!(job(&sign, "sign").iter().any(|l| l.trim() == "needs: branch"), "sign-release.yml's signing needs the check");
    let shells = [step_shell(&draft, check), step_shell(&job(&sign, "branch"), check)];
    for shell in shells {
        let shell = shell.expect("the check's shell");
        let run = |r: &str| Command::new("bash").args(["-euo", "pipefail", "-c", &shell]).env("GITHUB_REF", r).output().unwrap();
        for other in ["refs/heads/main", "refs/heads/Release", "refs/heads/release-x", "refs/tags/v1.10.0"] {
            let out = run(other);
            assert!(!out.status.success() && said(&out).contains("::error::"), "{other}: {}", said(&out));
        }
        assert!(run("refs/heads/release").status.success());
    }
}
