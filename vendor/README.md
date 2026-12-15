# Vendored crates

Third-party crates copied into this repository as they are. They keep their own licence and
authors, are built as dependencies through `[patch.crates-io]`, and are not workspace members:
`Cargo.toml` excludes `vendor`, and `cargo xtask` (sizes, authors, assets, layers, fmt, clippy,
tests) leaves them alone. Never edit them here: fix them at their source, then copy them again.

## outlook-pst-rw

`outlook-pst-rw/` is the Outlook data file (`.pst`) reader and writer, `outlook-pst-rw` 1.2.14
(library `outlook_pst`, MIT, `outlook-pst-rw/LICENSE`): Dong Shin's writer over Microsoft's
reader, with the fixes Quatrelle needs, listed in `outlook-pst-rw/PATCHES.md`.

- **Where it comes from**: `crates/pst` of
  [dgaudin/outlook-pst-rs](https://github.com/dgaudin/outlook-pst-rs) (the owner's copy of
  MailCraft's `craft/rw-1.2.14` branch), commit `e6690c5b8e7b2229fde15fbe0d34aa069df9dc29`, as
  `cargo package` makes it: the crate's files unchanged, `Cargo.toml` normalized (the source
  workspace's values written in; the original is `Cargo.toml.orig`), `.cargo_vcs_info.json` naming
  the commit, and the repository's `LICENSE` and `PATCHES.md` beside them. Its other crate,
  `compressed-rtf`, is only a dev-dependency there and is not copied.
- **Why it is here**: storytold's shared release workflow (`storytold/craft-common-actions`,
  job `git-sources`) fails before any build when `Cargo.lock` holds a git dependency outside
  `github.com/storytold/`. A path dependency in this repository passes it, and cargo-deny checks
  the copy like any other crate.
- **How to update it**: commit the new fixes in the owner's repository (its `PATCHES.md` says
  how to move to a newer release), then copy the crate again at that commit: a clone at the
  commit, `cargo package -p outlook-pst-rw --no-verify` there, the package unpacked in place of
  `vendor/outlook-pst-rw/` without its `Cargo.lock`, the repository's `LICENSE` and `PATCHES.md`
  added, and the commit above updated (the owner keeps a script that does these steps, outside
  this repository). Then `cargo xtask ci`, `cargo check --bins` in `fuzz/`, and commit the
  copy on its own. Both `Cargo.toml` and `fuzz/Cargo.toml` take this folder; `cargo xtask ci`
  checks they take the same one.

Drop the copy once a crates.io release of `outlook-pst-rw` has all of the fixes.

## picky-krb

`picky-krb/` is the Kerberos message crate under `sspi`, `picky-krb` 0.13.3 (MIT OR Apache-2.0,
`picky-krb/LICENSE-MIT` and `picky-krb/LICENSE-APACHE`), with the fixes Quatrelle needs, listed
in `picky-krb/PATCHES.md`: `KERB_AP_OPTIONS_CBT` written on four bytes, as MS-KILE says (with
the two bytes of 0.13.3, MIT Kerberos servers refuse every ticket sent with channel bindings);
and a broken `Negotiate` token read as an error, not a panic.

- **Where it comes from**: the crate `picky-krb` of
  [dgaudin/picky-rs](https://github.com/dgaudin/picky-rs) (the owner's fork of
  Devolutions/picky-rs), branch `fix/kerb-ap-options-cbt-length`, commit
  `3690a5ef8b8e058c2df7c7580da7fad96eea0400`, as `cargo package -p picky-krb --no-verify` makes it.
  The crate's files are unchanged; `Cargo.toml` is normalized (the original is `Cargo.toml.orig`),
  and `.cargo_vcs_info.json` names the commit. The branch's `PATCHES.md` sits beside them.
  Against the crates.io 0.13.3 package, only `src/constants.rs` and `src/gss_api.rs` differ.
- **Why it is here**: the same reason as `outlook-pst-rw` (no git dependency from outside
  `github.com/storytold/` in a release).
- **How to update it**: commit the fix on a branch made from the new release's tag in the fork.
  Then package it there and unpack the package in place of `vendor/picky-krb/`, without its
  `Cargo.lock`. Add the branch's `PATCHES.md`, update the commit above, run `cargo xtask ci` and
  `cargo check --bins` in `fuzz/`, and commit the copy on its own. Both `Cargo.toml` and
  `fuzz/Cargo.toml` take this folder.

Drop the copy once a crates.io release of `picky-krb` has the fixes.
