# picky-krb for Quatrelle

This branch, `fix/kerb-ap-options-cbt-length`, is [picky-krb](https://crates.io/crates/picky-krb)
0.13.3 (the tag `picky-krb-v0.13.3`, commit `8c91b76`, of
[Devolutions/picky-rs](https://github.com/Devolutions/picky-rs), MIT OR Apache-2.0,
`picky-krb/LICENSE-MIT` and `picky-krb/LICENSE-APACHE`), with the fixes below.
[Quatrelle](https://github.com/dgaudin/quatrelle) builds it from a copy of this branch's
`cargo package` in its `vendor/` folder, through `[patch.crates-io]` (in its `Cargo.toml` and
`fuzz/Cargo.toml`).

Only `picky-krb` changes, and each fix is proved by the tests beside it
(`cargo test -p picky-krb`).

## Fixes

1. **`KERB_AP_OPTIONS_CBT` is four bytes** (`picky-krb/src/constants.rs`). sspi puts it as the
   `ad-data` of an `AD-AUTH-DATA-AP-OPTIONS` element in the authenticator whenever channel
   bindings are given. MS-KILE 3.2.5.8 makes it a 32-bit little-endian integer
   (`00 40 00 00`), but it was two bytes (`40 00`). MIT krb5's acceptor (`check_cbt`,
   `src/lib/gssapi/krb5/accept_sec_context.c`) refuses any other length with
   `KRB5KRB_AP_ERR_MSG_TYPE`: every such AP-REQ was refused by an MIT server
   ("Invalid message type"). Test: `constants::tests::kerb_ap_options_cbt_is_a_32_bit_little_endian_integer`.
2. **`ApplicationTag0` never panics on a broken inner value** (`picky-krb/src/gss_api.rs`). Its
   `Deserialize` unwrapped the inner value's result, so a token whose outer tag reads but whose
   content isn't the expected SEQUENCE panicked (`called Result::unwrap() on an Err value:
   InvalidData`). The token comes from the server (a `Negotiate` challenge): it is an error now,
   given back through the deserializer. Found by fuzzing. Test:
   `gss_api::application_tag0_tests::a_broken_inner_value_is_an_error_not_a_panic`.

To move to a newer release: fetch the upstream tags (`git fetch upstream --tags`), make
`fix/<version>` from the release's tag, pick the fixes the release doesn't have, then copy
the package again into Quatrelle's `vendor/picky-krb/`. Drop the copy once a release has them all.
