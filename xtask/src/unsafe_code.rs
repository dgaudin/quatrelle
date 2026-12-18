// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `cargo xtask unsafe`: `unsafe` lives in `crates/shield` only.
//!
//! The workspace forbids `unsafe_code`. The one exception (the owner's decision, 2026-12-15) is
//! the `quatrelle-shield` crate: the system calls that close the process and seal secrets in
//! memory. This check keeps it that way:
//! - no Rust file of a workspace member (`crates/*`, `apps/*`, `xtask`) outside `crates/shield`
//!   contains the `unsafe` keyword (found by a small lexer, so comments, strings and names like
//!   `unsafe_code` don't count);
//! - `crates/shield` has no `pub unsafe fn`, `pub unsafe trait` or `pub unsafe extern`: its public
//!   interface is entirely safe;
//! - every member manifest has `[lints] workspace = true`, except the shield's, which has its own
//!   strict rules (`unsafe_op_in_unsafe_fn`, `undocumented_unsafe_blocks` and
//!   `multiple_unsafe_ops_per_block` at `deny`).
//!
//! `vendor/` and `fuzz/` aren't members and aren't checked. The check works before the crate exists.

use std::path::Path;

/// The one folder where `unsafe` is allowed.
const SHIELD_DIR: &str = "crates/shield";
/// The folders holding workspace members (`xtask` is one itself).
const MEMBER_DIRS: &[&str] = &["crates", "apps"];

#[derive(Debug, PartialEq)]
enum Tok {
    Ident(String),
    Punct(u8),
    /// A string, a character or a number: opaque to the checks.
    Literal,
}

/// The identifiers and punctuation of Rust source, with their lines (from 1). Comments (nested
/// ones too) and the inside of literals are skipped. Works on bytes and never panics: input that
/// isn't Rust gives some tokens, not an error.
fn lex(src: &str) -> Vec<(Tok, usize)> {
    let b = src.as_bytes();
    let (mut i, mut line) = (0usize, 1usize);
    let mut out = Vec::new();
    let at = |i: usize| b.get(i).copied();
    let is_ident = |c: u8| c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80;
    while let Some(c) = at(i) {
        match c {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b'/' if at(i + 1) == Some(b'/') => {
                while at(i).is_some_and(|c| c != b'\n') {
                    i += 1;
                }
            }
            b'/' if at(i + 1) == Some(b'*') => {
                let mut depth = 1usize;
                i += 2;
                while depth > 0 {
                    match (at(i), at(i + 1)) {
                        (None, _) => break,
                        (Some(b'/'), Some(b'*')) => {
                            depth += 1;
                            i += 2;
                        }
                        (Some(b'*'), Some(b'/')) => {
                            depth -= 1;
                            i += 2;
                        }
                        (Some(b'\n'), _) => {
                            line += 1;
                            i += 1;
                        }
                        _ => i += 1,
                    }
                }
            }
            b'"' => {
                let start = line;
                i = skip_string(b, i + 1, &mut line);
                out.push((Tok::Literal, start));
            }
            b'\'' => {
                // A character literal (`'u'`, `'\n'`, `'é'`), else a lifetime (`'a`).
                let width = |c: u8| match c {
                    0xF0.. => 4,
                    0xE0.. => 3,
                    0xC0.. => 2,
                    _ => 1,
                };
                let close = match at(i + 1) {
                    Some(b'\\') => Some(i + 2),
                    Some(n) if n != b'\'' && n != b'\n' => Some(i + 1 + width(n)).filter(|j| at(*j) == Some(b'\'')),
                    _ => None,
                };
                match close {
                    Some(mut j) => {
                        // An escape (`'\''`, `'\u{1F600}'`) runs to the next quote after the backslash's target.
                        if at(i + 1) == Some(b'\\') {
                            j = i + 3;
                            while at(j).is_some_and(|c| c != b'\'' && c != b'\n') {
                                j += 1;
                            }
                        }
                        i = j + 1;
                        out.push((Tok::Literal, line));
                    }
                    None => i += 1,
                }
            }
            c if is_ident(c) => {
                let start = i;
                while at(i).is_some_and(is_ident) {
                    i += 1;
                }
                let word = src.get(start..i).unwrap_or("");
                match (word, at(i)) {
                    // Strings with a prefix: b"…", c"…".
                    ("b" | "c", Some(b'"')) => {
                        let start_line = line;
                        i = skip_string(b, i + 1, &mut line);
                        out.push((Tok::Literal, start_line));
                    }
                    // Raw strings r"…", r#"…"#, br#"…"#, cr#"…"#, and raw identifiers r#name.
                    ("r" | "br" | "cr", Some(b'#' | b'"')) => {
                        let mut j = i;
                        while at(j) == Some(b'#') {
                            j += 1;
                        }
                        let hashes = j - i;
                        if at(j) == Some(b'"') {
                            let start_line = line;
                            i = skip_raw_string(b, j + 1, hashes, &mut line);
                            out.push((Tok::Literal, start_line));
                        } else if word == "r" && hashes == 1 && at(j).is_some_and(is_ident) {
                            // A raw identifier: its name is never the keyword.
                            let name = j;
                            while at(j).is_some_and(is_ident) {
                                j += 1;
                            }
                            out.push((Tok::Ident(format!("r#{}", src.get(name..j).unwrap_or(""))), line));
                            i = j;
                        } else {
                            out.push((Tok::Ident(word.to_string()), line));
                        }
                    }
                    _ if word.as_bytes().first().is_some_and(u8::is_ascii_digit) => out.push((Tok::Literal, line)),
                    _ => out.push((Tok::Ident(word.to_string()), line)),
                }
            }
            c if c.is_ascii_whitespace() => i += 1,
            c => {
                out.push((Tok::Punct(c), line));
                i += 1;
            }
        }
    }
    out
}

/// The index after the closing quote of a string whose contents start at `i`.
fn skip_string(b: &[u8], mut i: usize, line: &mut usize) -> usize {
    while let Some(&c) = b.get(i) {
        match c {
            b'\\' => {
                if b.get(i + 1) == Some(&b'\n') {
                    *line += 1;
                }
                i += 2;
            }
            b'"' => return i + 1,
            b'\n' => {
                *line += 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    b.len()
}

/// The index after the end (`"` and `hashes` `#`) of a raw string whose contents start at `i`.
fn skip_raw_string(b: &[u8], mut i: usize, hashes: usize, line: &mut usize) -> usize {
    while let Some(&c) = b.get(i) {
        if c == b'\n' {
            *line += 1;
        }
        if c == b'"' && (1..=hashes).all(|k| b.get(i + k) == Some(&b'#')) {
            return i + 1 + hashes;
        }
        i += 1;
    }
    b.len()
}

/// The lines (from 1) where the `unsafe` keyword appears in code.
fn unsafe_tokens(src: &str) -> Vec<usize> {
    lex(src).into_iter().filter(|(t, _)| matches!(t, Tok::Ident(w) if w == "unsafe")).map(|(_, l)| l).collect()
}

/// The lines of `pub unsafe fn`, `pub unsafe trait` and `pub unsafe extern`: unsafe in the public
/// interface. (`pub(crate) unsafe fn` is not public.)
fn pub_unsafe(src: &str) -> Vec<usize> {
    let toks = lex(src);
    let word = |k: usize| match toks.get(k) {
        Some((Tok::Ident(w), _)) => w.as_str(),
        _ => "",
    };
    (0..toks.len())
        .filter(|&k| word(k) == "pub" && word(k + 1) == "unsafe" && matches!(word(k + 2), "fn" | "trait" | "extern"))
        .filter_map(|k| toks.get(k).map(|t| t.1))
        .collect()
}

/// The manifests of the workspace members: `crates/*`, `apps/*` and `xtask`, as paths from the root.
fn manifests(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Some("xtask/Cargo.toml").filter(|m| root.join(m).is_file()).map(String::from).into_iter().collect();
    for dir in MEMBER_DIRS {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = format!("{dir}/{name}/Cargo.toml");
            if root.join(&rel).is_file() {
                out.push(rel);
            }
        }
    }
    out.sort();
    out
}

/// The level of a lint in a `[lints.<group>]` table: `"deny"`, or `{ level = "deny" }`.
fn level<'a>(lints: &'a toml::Value, group: &str, name: &str) -> Option<&'a str> {
    let v = lints.get(group)?.get(name)?;
    v.as_str().or_else(|| v.get("level")?.as_str())
}

/// What is wrong with the manifest at `rel` (text `text`), if anything.
fn manifest_problems(rel: &str, text: &str) -> Vec<String> {
    let Ok(doc) = text.parse::<toml::Table>() else { return vec![format!("{rel}: not valid TOML")] };
    let lints = doc.get("lints");
    let inherits = lints.and_then(|l| l.get("workspace")).and_then(toml::Value::as_bool) == Some(true);
    if rel != format!("{SHIELD_DIR}/Cargo.toml") {
        if inherits {
            return Vec::new();
        }
        return vec![format!("{rel}: no `[lints] workspace = true` (the workspace forbids unsafe code)")];
    }
    let mut bad = Vec::new();
    if inherits {
        bad.push(format!("{rel}: `[lints] workspace = true` would forbid the unsafe code the shield exists for; it has its own lints"));
    }
    for (group, name) in [("rust", "unsafe_op_in_unsafe_fn"), ("clippy", "undocumented_unsafe_blocks"), ("clippy", "multiple_unsafe_ops_per_block")] {
        let found = lints.and_then(|l| level(l, group, name));
        if found != Some("deny") {
            bad.push(format!("{rel}: `[lints.{group}] {name} = \"deny\"` is missing"));
        }
    }
    bad
}

/// What breaks the rules, as lines to print: `files` are Rust files (paths from `root`), the
/// manifests are found under `root`.
fn offenders(root: &Path, files: &[String]) -> Vec<String> {
    let mut bad = Vec::new();
    let shield_prefix = format!("{SHIELD_DIR}/");
    for f in files {
        let member = f.starts_with("crates/") || f.starts_with("apps/") || f.starts_with("xtask/");
        if !member {
            continue;
        }
        // Listed but deleted from the working tree: not there to check.
        let Ok(bytes) = std::fs::read(root.join(f)) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        if f.starts_with(&shield_prefix) {
            for l in pub_unsafe(&text) {
                bad.push(format!("{f}:{l}: unsafe in the public interface (the shield's interface is entirely safe)"));
            }
        } else {
            for l in unsafe_tokens(&text) {
                bad.push(format!("{f}:{l}: `unsafe` outside {SHIELD_DIR}"));
            }
        }
    }
    for rel in manifests(root) {
        match std::fs::read_to_string(root.join(&rel)) {
            Ok(text) => bad.extend(manifest_problems(&rel, &text)),
            Err(e) => bad.push(format!("{rel}: {e}")),
        }
    }
    bad
}

pub fn run(root: &Path) -> Result<(), String> {
    let files = crate::own_files(root, &["*.rs"])?;
    let bad = offenders(root, &files);
    if bad.is_empty() {
        println!("unsafe: no unsafe code outside {SHIELD_DIR}, and every manifest keeps the workspace lints");
        return Ok(());
    }
    let mut s = format!("{} unsafe-code problem(s):\n", bad.len());
    for b in &bad {
        s.push_str(&format!("  {b}\n"));
    }
    s.push_str(&format!("`unsafe` is allowed in {SHIELD_DIR} only, behind a safe interface. See CLAUDE.md › Never crash."));
    Err(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_in_comments_strings_chars_or_names() {
        let src = "// unsafe\n/* unsafe /* nested unsafe */ still unsafe */\nlet a = \"unsafe { }\";\n\
                   let b = r#\"unsafe \" unsafe\"#;\nlet c = b\"unsafe\";\nlet d = 'u';\nfn f<'a>(x: &'a str) {}\n\
                   #![forbid(unsafe_code)]\nlet r#unsafe = 1;\nlet e = '\\'';\nlet g = \"a\\\"unsafe\";\n";
        assert_eq!(unsafe_tokens(src), Vec::<usize>::new());
    }

    #[test]
    fn a_lifetime_is_not_a_character() {
        assert_eq!(unsafe_tokens("fn f<'a>(x: &'a u8) { unsafe {} }"), vec![1]);
        assert_eq!(unsafe_tokens("let c = 'é'; unsafe {}"), vec![1]);
    }

    #[test]
    fn every_form_of_unsafe_is_seen() {
        let src = "unsafe {}\nunsafe fn f() {}\nunsafe impl Send for X {}\nunsafe extern \"C\" {}\n#[unsafe(no_mangle)]\nfn g() {}\n";
        assert_eq!(unsafe_tokens(src), vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn lines_are_counted_through_strings_and_comments() {
        assert_eq!(unsafe_tokens("/* a\nb */\nlet s = \"x\ny\";\nlet r = r\"p\nq\";\nunsafe {}"), vec![7]);
    }

    #[test]
    fn junk_never_panics() {
        for src in ["", "\"", "'", "r#\"", "/*", "r##", "b'", "\u{e9}", "'\\", "'\u{1F600}", "r#", "\\"] {
            let _ = unsafe_tokens(src);
            let _ = pub_unsafe(src);
        }
    }

    fn tree(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("quatrelle-xtask-unsafe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in files {
            let p = dir.join(path);
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(p, text);
        }
        dir
    }

    const LINTS: &str = "[package]\nname = \"x\"\n\n[lints]\nworkspace = true\n";
    const SHIELD: &str = "[package]\nname = \"quatrelle-shield\"\n\n[lints.rust]\nunsafe_op_in_unsafe_fn = \"deny\"\n\n\
                          [lints.clippy]\nundocumented_unsafe_blocks = \"deny\"\nmultiple_unsafe_ops_per_block = { level = \"deny\" }\n";

    fn check(name: &str, files: &[(&str, &str)]) -> Vec<String> {
        let dir = tree(name, files);
        let rs: Vec<String> = files.iter().filter(|(p, _)| p.ends_with(".rs")).map(|(p, _)| p.to_string()).collect();
        let bad = offenders(&dir, &rs);
        let _ = std::fs::remove_dir_all(&dir);
        bad
    }

    #[test]
    fn unsafe_outside_the_shield_is_reported_and_inside_it_is_not() {
        let outside = check("out", &[("crates/x/Cargo.toml", LINTS), ("crates/x/src/lib.rs", "fn f() {\n    unsafe {}\n}\n")]);
        assert_eq!(outside.len(), 1, "{outside:?}");
        assert!(outside[0].starts_with("crates/x/src/lib.rs:2:"), "{outside:?}");
        let inside = check("in", &[("crates/shield/Cargo.toml", SHIELD), ("crates/shield/src/lib.rs", "fn f() {\n    unsafe {}\n}\n")]);
        assert!(inside.is_empty(), "{inside:?}");
    }

    #[test]
    fn what_is_not_a_member_is_left_alone() {
        let bad = check("left", &[("fuzz/fuzz_targets/a.rs", "unsafe {}"), ("vendor/v/src/lib.rs", "unsafe {}")]);
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn the_shield_has_no_unsafe_in_its_public_interface() {
        let src = "pub unsafe fn a() {}\npub unsafe trait T {}\npub(crate) unsafe fn ok() {}\nunsafe fn private() {}\n\
                   pub unsafe extern \"C\" fn b() {}\n// pub unsafe fn in_a_comment() {}\n";
        assert_eq!(pub_unsafe(src), vec![1, 2, 5]);
        let bad = check("pub", &[("crates/shield/Cargo.toml", SHIELD), ("crates/shield/src/lib.rs", src)]);
        assert_eq!(bad.len(), 3, "{bad:?}");
    }

    #[test]
    fn a_member_manifest_keeps_the_workspace_lints() {
        let bad = check(
            "lints",
            &[
                ("crates/x/Cargo.toml", "[package]\nname = \"x\"\n"),
                ("crates/y/Cargo.toml", LINTS),
                ("apps/z/Cargo.toml", "[lints]\nworkspace = false\n"),
            ],
        );
        assert_eq!(bad.len(), 2, "{bad:?}");
        assert!(bad.iter().all(|b| b.contains("workspace = true")), "{bad:?}");
    }

    #[test]
    fn the_shield_manifest_has_its_own_strict_lints() {
        assert!(manifest_problems("crates/shield/Cargo.toml", SHIELD).is_empty());
        let inherits = manifest_problems("crates/shield/Cargo.toml", LINTS);
        assert_eq!(inherits.len(), 4, "inherits and lacks the three: {inherits:?}");
        for lacking in ["unsafe_op_in_unsafe_fn", "undocumented_unsafe_blocks", "multiple_unsafe_ops_per_block"] {
            let text = SHIELD.replace(&format!("{lacking} = "), &format!("{lacking}_x = "));
            let bad = manifest_problems("crates/shield/Cargo.toml", &text);
            assert_eq!(bad.len(), 1, "{lacking}: {bad:?}");
            assert!(bad[0].contains(lacking), "{bad:?}");
        }
        let warn = manifest_problems("crates/shield/Cargo.toml", &SHIELD.replace("\"deny\"", "\"warn\""));
        assert_eq!(warn.len(), 3, "{warn:?}");
        assert_eq!(manifest_problems("crates/x/Cargo.toml", "= broken").len(), 1);
    }

    #[test]
    fn the_real_repository_passes() {
        assert_eq!(run(&crate::root()), Ok(()));
    }
}
