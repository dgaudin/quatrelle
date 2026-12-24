// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Workspace tooling: `cargo xtask <command>`.
//!
//! Pure Rust (std, serde_json, png, icu_normalizer). External tools (`cargo`, `git`) run through
//! `std::process::Command`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod authors;
mod fold;
mod git_sources;
mod ico;
mod icons;
#[cfg(test)]
#[cfg(target_os = "linux")]
mod release_scripts;
mod sizes;
mod unsafe_code;
mod version;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::Value;

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  ci       fmt --check, sizes, authors, unsafe, fold --check, git-sources, clippy -D warnings, tests, forks
           pinned alike, layers, assets, wasm (stops at the first failure)
  gates    what of ci takes seconds: all of it but clippy, the tests and wasm, for a run that does those
           side by side
  layers   enforce the crate layering (docs/architecture.md)
  assets   check that every asset file is attributed in ATTRIBUTION.md
  sizes    files stay under 1000 lines and folders under 16 Rust files (xtask/sizes.txt holds
           what was over then, which may shrink but never grow); `sizes --update` lowers it
  authors  every Rust file starts with the SPDX licence line and its copyright line(s)
  unsafe   `unsafe` only in crates/shield (public interface safe, strict lints); every other
           member keeps `[lints] workspace = true`
  git-sources
           what storytold's shared release checks before building, in Cargo.lock and
           fuzz/Cargo.lock: git dependencies from github.com/storytold only, lock files in step
           with the manifests, no cargo config that replaces, patches or overrides a source
  fold    write search's fold table (crates/model/src/search/fold_table.rs); `fold --check`
           fails when the one committed differs
  wasm     cargo check --target wasm32-unknown-unknown for the portable crates and the web app
  icons    render the app icon into assets/app-icon/ (PNGs, SVG, .ico, .icns)
  ico      pack PNGs into a Windows .ico: ico <out.ico> <in.png>…
  version  print the workspace version; `version set X.Y.Z[-pre]` changes it (release builds)
";

/// Crate layers. A crate may depend only on crates in lower layers.
const LAYERS: &[(&str, u8)] = &[
    ("quatrelle-model", 0),
    ("quatrelle-mime", 1),
    ("quatrelle-store", 1),
    ("quatrelle-print", 1),
    ("quatrelle-smime", 1),
    ("quatrelle-pgp", 1),
    ("quatrelle-spell", 1),
    ("quatrelle-jmap", 2),
    ("quatrelle-keys", 2),
    ("quatrelle-shield", 1),
    ("quatrelle-sound", 1),
    ("quatrelle-net", 3),
    ("quatrelle-engine", 4),
    ("quatrelle-ui-egui", 6),
];

/// Third-party crates built from a fixed copy rather than as crates.io publishes them, taken in
/// `[patch.crates-io]` from a fork pinned by revision or from their copy in [`VENDOR`]. Each
/// copy's `PATCHES.md` lists its fixes, and its own tests prove them.
const FORKED: &[&str] = &["outlook-pst-rw", "picky-krb"];

/// Third-party code copied into the repository as it is (`vendor/README.md`): built as a
/// dependency, never a workspace member, and outside the repository's own rules (sizes, authors,
/// attribution, fmt, clippy).
pub const VENDOR: &str = "vendor";

/// The repository's own files matching `pathspec` (tracked or new, not ignored), [`VENDOR`] left
/// out: the one listing the assets, sizes and authors checks read. Listed NUL-separated, so a
/// name with non-ASCII letters isn't quoted (and left out of every check); a listing that fails
/// is an error, never an empty list that passes (as WordCraft's xtask).
pub fn own_files(root: &Path, pathspec: &[&str]) -> Result<Vec<String>, String> {
    let exclude = format!(":(exclude){VENDOR}/");
    let out = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--"])
        .args(pathspec)
        .arg(&exclude)
        .output()
        .map_err(|e| format!("git ls-files: {e}"))?;
    if !out.status.success() {
        return Err(format!("git ls-files failed ({}): {}", out.status, String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(nul_separated(&out.stdout))
}

/// The paths in `git ls-files -z` output.
fn nul_separated(stdout: &[u8]) -> Vec<String> {
    stdout.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).into_owned()).collect()
}

/// Crates that never build for the web (sockets, threads, TLS).
const NATIVE_ONLY: &[&str] = &["quatrelle-keys", "quatrelle-net", "quatrelle-shield", "quatrelle-sound"];

/// External crates that belong to one layer only.
const RESTRICTED: &[(&str, &[&str])] = &[
    // UI toolkits: only the UI crate and the apps.
    ("egui", &["quatrelle-ui-egui"]),
    ("eframe", &[]),
    ("winit", &[]),
    ("rfd", &[]),
    // The network layer is wired up by the apps only: the engine stays sans-I/O.
    ("quatrelle-net", &[]),
    // Network stacks: only the network layer.
    ("lettre", &["quatrelle-net"]),
    ("rustls", &["quatrelle-net"]),
    ("imap-proto", &["quatrelle-net"]),
    ("tungstenite", &["quatrelle-net"]),
    // System calls: only the shield, the one crate allowed `unsafe`; the shield is the net layer's alone
    // (the applications aren't checked).
    ("libc", &["quatrelle-shield"]),
    ("windows-sys", &["quatrelle-shield"]),
    ("quatrelle-shield", &["quatrelle-net"]),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
}

fn cargo() -> Command {
    let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.current_dir(root());
    c
}

fn run(mut cmd: Command, what: &str) -> Result<(), String> {
    eprintln!("$ {what}");
    let status = cmd.status().map_err(|e| format!("{what}: failed to start: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{what}: exited with {status}")) }
}

fn metadata() -> Result<Value, String> {
    let out = cargo().args(["metadata", "--format-version", "1", "--no-deps"]).output().map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata failed:\n{}", String::from_utf8_lossy(&out.stderr)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))
}

fn layer(name: &str) -> Option<u8> {
    LAYERS.iter().find(|(n, _)| *n == name).map(|(_, l)| *l)
}

/// Layering violations in `(crate, [(dependency, is_dev)])` form.
fn violations(crates: &[(String, Vec<(String, bool)>)]) -> Vec<String> {
    let mut out = Vec::new();
    for (name, deps) in crates {
        let Some(own) = layer(name) else { continue };
        for (dep, dev) in deps {
            if *dev {
                continue;
            }
            if let Some(l) = layer(dep)
                && l >= own
            {
                out.push(format!("{name} (L{own}) depends on {dep} (L{l})"));
            }
            if let Some((_, allowed)) = RESTRICTED.iter().find(|(c, _)| c == dep)
                && !allowed.contains(&name.as_str())
            {
                out.push(format!("{name} depends on {dep}, which only {allowed:?} may use"));
            }
        }
    }
    out
}

fn cmd_layers() -> Result<(), String> {
    let meta = metadata()?;
    // A vendored crate as a member would be held to the repository's fmt, clippy and tests.
    let vendor = root().join(VENDOR);
    let members_in_vendor: Vec<&str> = meta["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["manifest_path"].as_str().is_some_and(|m| Path::new(m).starts_with(&vendor)))
        .filter_map(|p| p["name"].as_str())
        .collect();
    if !members_in_vendor.is_empty() {
        return Err(format!("{VENDOR}/ crates are workspace members (exclude them in Cargo.toml): {}", members_in_vendor.join(", ")));
    }
    let crates: Vec<(String, Vec<(String, bool)>)> = meta["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let deps = p["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|d| (d["name"].as_str().unwrap_or("").to_string(), d["kind"].as_str() == Some("dev")))
                .collect();
            (p["name"].as_str().unwrap_or("").to_string(), deps)
        })
        .collect();
    for (name, deps) in &crates {
        let ws: Vec<&str> = deps.iter().filter(|(d, dev)| !dev && d.starts_with("quatrelle-")).map(|(d, _)| d.as_str()).collect();
        let l = layer(name).map_or("app".to_string(), |l| format!("L{l}"));
        println!("{name:<20} {l:<4} {}", ws.join(", "));
    }
    let v = violations(&crates);
    if v.is_empty() {
        println!("OK: no layering violations");
        Ok(())
    } else {
        Err(format!("{} layering violation(s):\n  {}", v.len(), v.join("\n  ")))
    }
}

const ASSET_EXT: &[&str] =
    &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "icns", "svg", "pdf", "ttf", "otf", "woff", "woff2", "mp3", "wav", "mp4", "eml"];

fn cmd_assets() -> Result<(), String> {
    assets(&root())
}

fn assets(root: &Path) -> Result<(), String> {
    let files = own_files(root, &[])?;
    let md = std::fs::read_to_string(root.join("ATTRIBUTION.md")).map_err(|e| format!("ATTRIBUTION.md: {e}"))?;
    let missing: Vec<String> = files
        .iter()
        .filter(|f| {
            let ext = Path::new(f).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
            ASSET_EXT.contains(&ext.as_str()) || f.starts_with("assets/")
        })
        .filter(|f| !md.contains(&format!("`{f}`")))
        .cloned()
        .collect();
    if missing.is_empty() {
        println!("assets: every asset file is attributed");
        Ok(())
    } else {
        Err(format!("{} asset file(s) lack an ATTRIBUTION.md row:\n  {}", missing.len(), missing.join("\n  ")))
    }
}

fn cmd_wasm() -> Result<(), String> {
    let mut c = cargo();
    c.args(["check", "--target", "wasm32-unknown-unknown"]);
    for (name, _) in LAYERS.iter().filter(|(n, _)| !NATIVE_ONLY.contains(n)) {
        c.args(["-p", name]);
    }
    // The browser app itself.
    c.args(["-p", "quatrelle-web"]);
    run(c, "cargo check --target wasm32-unknown-unknown (portable crates)")
}

/// Each forked crate is what both workspaces build, at the same revision: the main one and the
/// fuzzing one (a fix missing from the fuzz build would leave the weekly run fuzzing the code it
/// replaced).
fn patched(root: &Path) -> Result<(), String> {
    let read = |manifest: &str| std::fs::read_to_string(root.join(manifest)).map_err(|e| format!("{manifest}: {e}"));
    let (main, fuzz) = (read("Cargo.toml")?, read("fuzz/Cargo.toml")?);
    let wrong: Vec<String> = FORKED
        .iter()
        .filter_map(|name| match (pin(&main, "", name), pin(&fuzz, "fuzz", name)) {
            (Some(a), Some(b)) if a == b => None,
            (a, b) => Some(format!("{name}: {a:?} in Cargo.toml, {b:?} in fuzz/Cargo.toml")),
        })
        .collect();
    if wrong.is_empty() {
        println!("forks: pinned alike in both workspaces");
        Ok(())
    } else {
        Err(format!("forked crates not pinned alike in [patch.crates-io]:\n  {}", wrong.join("\n  ")))
    }
}

/// Each fuzz target has its dictionary: the weekly run passes `-dict=dicts/<target>.dict` to every
/// one, and libFuzzer stops at once when the file is missing (the run then fails, every week).
fn fuzz_dicts(root: &Path) -> Result<(), String> {
    let manifest = std::fs::read_to_string(root.join("fuzz/Cargo.toml")).map_err(|e| format!("fuzz/Cargo.toml: {e}"))?;
    let has = |name: &str| std::fs::metadata(root.join(format!("fuzz/dicts/{name}.dict"))).is_ok_and(|m| m.len() > 0);
    let missing = undictionaried(&manifest, has);
    if !missing.is_empty() {
        return Err(format!("fuzz targets without fuzz/dicts/<target>.dict: {}", missing.join(", ")));
    }
    // libFuzzer stops at the first line of a dictionary it can't read, and the weekly run fails.
    let mut unread = Vec::new();
    let dir = root.join("fuzz/dicts");
    let mut files: Vec<_> = std::fs::read_dir(&dir).map_err(|e| format!("fuzz/dicts: {e}"))?.flatten().map(|e| e.path()).collect();
    files.sort();
    for path in files.iter().filter(|p| p.extension().is_some_and(|x| x == "dict")) {
        let text = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        for (n, line) in text.split(|&b| b == b'\n').enumerate() {
            if !dict_line_read(line) {
                let name = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                unread.push(format!("fuzz/dicts/{name}:{}", n + 1));
            }
        }
    }
    if unread.is_empty() {
        println!("fuzz: every target has its dictionary, and libFuzzer reads them");
        Ok(())
    } else {
        Err(format!(
            "dictionary lines libFuzzer refuses (a comment after the entry, a bad escape, a byte outside printable ASCII): {}",
            unread.join(", ")
        ))
    }
}

/// Whether libFuzzer reads this line of a dictionary (`ParseDictionaryFile`): a blank line or a
/// `#` line is skipped; an entry is `name="value"` or `"value"`, ending at its closing quote (a
/// comment after it makes the line unreadable), not empty, in printable ASCII or spaces, with
/// the escapes `\\`, `\"` and `\xAB` only.
fn dict_line_read(line: &[u8]) -> bool {
    let line = line.trim_ascii();
    if line.is_empty() || line.first() == Some(&b'#') {
        return true;
    }
    let (Some(open), Some(b'"')) = (line.iter().position(|&b| b == b'"'), line.last()) else {
        return false;
    };
    let Some(value) = line.get(open + 1..line.len() - 1).filter(|v| !v.is_empty()) else {
        return false;
    };
    let mut i = 0;
    while let Some(&b) = value.get(i) {
        if !(b == b' ' || b.is_ascii_graphic() || b.is_ascii_whitespace()) {
            return false;
        }
        i += match (b, value.get(i + 1)) {
            (b'\\', Some(b'\\' | b'"')) => 2,
            (b'\\', Some(b'x')) if value.get(i + 2..i + 4).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) => 4,
            (b'\\', _) => return false,
            _ => 1,
        };
    }
    true
}

/// The targets of a fuzz manifest (its `bin = [ { name = "…", … }, … ]` lines) that `has` says
/// have no dictionary.
fn undictionaried(manifest: &str, has: impl Fn(&str) -> bool) -> Vec<String> {
    manifest
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("{ name = \"")?.split('"').next())
        .filter(|name| !has(name))
        .map(str::to_string)
        .collect()
}

/// Where the `[patch.crates-io]` of the manifest in folder `dir` (from the repository root)
/// takes `name` from: `<git>@<rev>` for a fork, `path:<folder>` (from the root) for a copy.
fn pin(manifest: &str, dir: &str, name: &str) -> Option<String> {
    // The section itself, at the start of a line (a comment may name it too).
    let patch = manifest.split("\n[patch.crates-io]").nth(1).map(|p| p.split("\n[").next().unwrap_or(p))?;
    let line = patch.lines().find(|l| l.trim_start().starts_with(&format!("{name} ")))?;
    let field = |key: &str| line.split(&format!("{key} = \"")).nth(1).and_then(|v| v.split('"').next());
    if let Some(path) = field("path") {
        return from_root(dir, path).map(|p| format!("path:{p}"));
    }
    Some(format!("{}@{}", field("git")?, field("rev")?))
}

/// `path`, relative to the folder `dir`, as a path from the repository root (`None` above it).
fn from_root(dir: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in dir.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// What of [`cmd_ci`] builds nothing to speak of.
fn cmd_gates() -> Result<(), String> {
    formatted()?;
    patched(&root())?;
    fuzz_dicts(&root())?;
    cmd_layers()?;
    cmd_assets()
}

/// How the files are written: their format, their sizes, their authors, and the few rules read from them.
fn formatted() -> Result<(), String> {
    let mut fmt = cargo();
    fmt.args(["fmt", "--all", "--", "--check"]);
    run(fmt, "cargo fmt --check")?;
    sizes::run(&root(), &[])?;
    authors::run(&root())?;
    unsafe_code::run(&root())?;
    fold::run(&root(), &["--check"])?;
    git_sources::run(&root())
}

fn cmd_ci() -> Result<(), String> {
    formatted()?;
    let mut clippy = cargo();
    clippy.args(["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
    run(clippy, "cargo clippy -D warnings")?;
    let mut test = cargo();
    test.args(["test", "--workspace"]);
    run(test, "cargo test")?;
    patched(&root())?;
    fuzz_dicts(&root())?;
    cmd_layers()?;
    cmd_assets()?;
    cmd_wasm()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("ci") => cmd_ci(),
        Some("gates") => cmd_gates(),
        Some("layers") => cmd_layers(),
        Some("assets") => cmd_assets(),
        Some("sizes") => sizes::run(&root(), &args.iter().skip(1).map(String::as_str).collect::<Vec<_>>()),
        Some("authors") => authors::run(&root()),
        Some("unsafe") => unsafe_code::run(&root()),
        Some("git-sources") => git_sources::run(&root()),
        Some("fold") => fold::run(&root(), &args.iter().skip(1).map(String::as_str).collect::<Vec<_>>()),
        Some("wasm") => cmd_wasm(),
        Some("icons") => icons::run(&root()),
        Some("ico") => ico::run(&args.iter().skip(1).map(String::as_str).collect::<Vec<_>>()),
        Some("version") => version::run(&root(), &args.iter().skip(1).map(String::as_str).collect::<Vec<_>>()),
        _ => {
            print!("{USAGE}");
            Ok(())
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_upward_and_restricted_dependencies() {
        let crates = vec![
            ("quatrelle-engine".to_string(), vec![("quatrelle-net".to_string(), false), ("quatrelle-model".to_string(), false)]),
            ("quatrelle-model".to_string(), vec![("egui".to_string(), false)]),
            ("quatrelle-store".to_string(), vec![("quatrelle-engine".to_string(), true)]),
        ];
        let v = violations(&crates);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].contains("quatrelle-net"));
        assert!(v[1].contains("egui"));
    }

    #[test]
    fn forked_crates_are_pinned_alike() {
        let ok = "# [patch.crates-io] below\n[patch.crates-io]\negui = { git = \"x\" }\noutlook-pst-rw = { git = \"https://f.git\", rev = \"1a\" }\n";
        assert_eq!(pin(ok, "", "outlook-pst-rw").as_deref(), Some("https://f.git@1a"));
        assert_eq!(pin(&ok.replace("1a", "2b"), "", "outlook-pst-rw").as_deref(), Some("https://f.git@2b"), "another revision");
        assert_eq!(pin(&ok.replace(", rev = \"1a\"", ""), "", "outlook-pst-rw"), None, "a branch's head isn't a pin");
        let elsewhere = "[dependencies]\noutlook-pst-rw = { git = \"https://f.git\", rev = \"1a\" }\n[patch.crates-io]\negui = \"1\"\n";
        assert_eq!(pin(elsewhere, "", "outlook-pst-rw"), None, "only [patch.crates-io] counts");
        assert!(patched(&root()).is_ok(), "{:?}", patched(&root()));
    }

    #[test]
    fn every_fuzz_target_has_its_dictionary() {
        let manifest =
            "bin = [\n    { name = \"a\", path = \"a.rs\" }, # one\n    { name = \"b\", path = \"b.rs\" },\n]\n# { name = \"c\" } in a comment\n";
        assert_eq!(undictionaried(manifest, |n| n == "a"), ["b"]);
        assert!(undictionaried(manifest, |_| true).is_empty());
        assert!(fuzz_dicts(&root()).is_ok(), "{:?}", fuzz_dicts(&root()));
    }

    #[test]
    fn a_dictionary_line_is_read_as_libfuzzer_reads_it() {
        for ok in ["", "   ", "# a comment", r#""\x6a""#, r#"kw="a b""#, r#""\\ and \"""#, r#""{\"value\":[""#] {
            assert!(dict_line_read(ok.as_bytes()), "{ok}");
        }
        // The lines that stopped the weekly run, and what else libFuzzer refuses.
        for bad in [r#""\x6a" # AS-REQ"#, r#""\x0g""#, r#""\q""#, r#""""#, "\"\u{e9}\"", r#""\x6""#, "no quotes"] {
            assert!(!dict_line_read(bad.as_bytes()), "{bad}");
        }
    }

    #[test]
    fn vendored_copies_are_found_from_the_root() {
        let main = "[workspace]\n[patch.crates-io]\noutlook-pst-rw = { path = \"vendor/outlook-pst-rw\" }\n";
        let fuzz = "[workspace]\n[patch.crates-io]\noutlook-pst-rw = { path = \"../vendor/outlook-pst-rw\" }\n";
        assert_eq!(pin(main, "", "outlook-pst-rw").as_deref(), Some("path:vendor/outlook-pst-rw"));
        assert_eq!(pin(fuzz, "fuzz", "outlook-pst-rw"), pin(main, "", "outlook-pst-rw"), "the same folder from fuzz/");
        assert_ne!(pin(main, "fuzz", "outlook-pst-rw"), pin(main, "", "outlook-pst-rw"), "fuzz/vendor is another folder");
        assert_eq!(pin(&fuzz.replace("../", "../../"), "fuzz", "outlook-pst-rw"), None, "above the repository");
        assert_eq!(from_root("fuzz", "./../vendor//x").as_deref(), Some("vendor/x"));
    }

    #[test]
    fn own_files_leave_vendor_out() {
        let rs = own_files(&root(), &["*.rs"]).unwrap_or_default();
        assert!(rs.iter().any(|f| f == "xtask/src/main.rs"), "the repository's own files are listed");
        assert!(!rs.iter().any(|f| f.starts_with("vendor/")), "vendored files aren't");
    }

    /// Names are read whole, non-ASCII ones too (git quotes them otherwise, and the quoted name
    /// matched no file); a listing that fails fails the check instead of passing with nothing
    /// checked. The temporary folder may sit inside another checkout (a home folder kept in
    /// git): a `.git` file naming a missing folder makes git fail there all the same.
    #[test]
    fn file_listings_are_whole_and_never_silently_empty() {
        assert_eq!(nul_separated(b"assets/\xc3\xa9 b.png\0docs/x.svg\0"), vec!["assets/é b.png".to_string(), "docs/x.svg".into()]);
        assert!(nul_separated(b"").is_empty());
        let dir = std::env::temp_dir().join(format!("quatrelle-xtask-listing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("assets/é b.png"), b"").unwrap();
        std::fs::write(dir.join("ATTRIBUTION.md"), "").unwrap();
        std::fs::write(dir.join(".git"), "gitdir: no-such-folder\n").unwrap();
        let (broken, checked) = (own_files(&dir, &[]), assets(&dir));
        std::fs::remove_file(dir.join(".git")).unwrap();
        let init = Command::new("git").current_dir(&dir).args(["init", "-q"]).status();
        let listed = own_files(&dir, &[]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(broken.is_err_and(|e| e.starts_with("git ls-files failed")));
        assert!(checked.is_err(), "no listing, no pass");
        assert!(init.is_ok_and(|s| s.success()));
        let listed = listed.unwrap();
        assert!(listed.iter().any(|f| f == "assets/é b.png"), "{listed:?}");
    }
}
