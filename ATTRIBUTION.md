# Third-party assets

Every non-code asset in this repository has a row here (path, author, source, licence).
`cargo xtask assets` (part of `cargo xtask ci`) fails otherwise.

The interface icons are Microsoft's Fluent UI System Icons
([microsoft/fluentui-system-icons](https://github.com/microsoft/fluentui-system-icons), from the
`@fluentui/svg-icons` 1.1.292 package), MIT licence, copyright (c) 2020 Microsoft Corporation; the
licence is `assets/icons/fluent/LICENSE.txt`. Otherwise Quatrelle ships no third-party assets: the sample picture is generated in code, and the UI uses an
installed system font when one is found. The app does carry egui's built-in fonts, which come in
with the `epaint_default_fonts` crate (egui's fallbacks for text, symbols and emoji, under their
own licences, in the crate beside each font): Ubuntu Light (Ubuntu Font Licence 1.0), Hack (MIT
and the Bitstream Vera licence), Noto Emoji (SIL Open Font License 1.1), and John Slegers'
emoji-icon-font with egui's subset of it, egui-icons (MIT). Builds made with `CRAFT_FONTS_DIR` (the releases) embed
the fonts listed in [storytold/craft-fonts](https://github.com/storytold/craft-fonts)' `ATTRIBUTION.md`
(SIL Open Font License 1.1); none are in this repository, and each one's licence is shown on the
About page. What reads and draws PDFs, [hayro](https://github.com/LaurenzV/hayro) (MIT or Apache-2.0),
can carry fourteen of Foxit's fonts and Adobe's tables for Asian text: Quatrelle is built without either
(`deny.toml` refuses them), and a PDF that doesn't carry its fonts is read for search with a font of no
letters written in code. On Linux, the title bar drawn under GNOME's Wayland session (winit's
`wayland-csd-adwaita`, from [sctk-adwaita](https://github.com/PolyMeilex/sctk-adwaita), MIT)
writes the title in the desktop's title-bar font, found with `fc-match`; only when there is none
does it fall back to the Cantarell Regular that crate embeds (SIL Open Font License 1.1). The app icon files in `assets/app-icon/`
are rendered by `cargo xtask icons` from Quatrelle's own drawing in `xtask/src/icons.rs`, or from the
owner's own picture `assets/icon.png` when it is there (every size is sampled down from it).

Third-party code built from a fixed copy rather than taken from crates.io as it is published:
Dong Shin's [outlook-pst-rw](https://github.com/dongs0104/outlook-pst-rs) 1.2.14 (MIT, copyright
(c) Microsoft Corporation, its `LICENSE`), a fork of Microsoft's
[outlook-pst](https://github.com/microsoft/outlook-pst-rs) reader with a writer added, from
[dgaudin/outlook-pst-rs](https://github.com/dgaudin/outlook-pst-rs), the owner's copy of
MailCraft's `craft/rw-1.2.14` branch, with the fixes listed in its `PATCHES.md`. It is copied
unchanged into `vendor/outlook-pst-rw/` (`vendor/README.md` says from which commit and why);
`cargo xtask assets` doesn't look inside `vendor/`, so its one asset file has its row below.

| Path | Author | Source | Licence |
|---|---|---|---|
| `vendor/outlook-pst-rw/examples/Empty.pst` | Microsoft Corporation | outlook-pst-rw's empty Unicode `.pst`, built in as the template for a new data file | MIT (`vendor/outlook-pst-rw/LICENSE`) |
| `assets/icon.png` | Quatrelle's owner | The picture the app icon is rendered from, when present | Quatrelle's own |
| `docs/images/reading.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/search-dark.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/compose.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/calendar.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/table.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/people.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/tasks.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/schedule.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/security.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/talk.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/teams.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `docs/images/webex.png` | Quatrelle contributors | Screenshot of Quatrelle's own sample mailbox | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/128x128/apps/ai.storyteller.quatrelle.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/16x16/apps/ai.storyteller.quatrelle.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/24x24/apps/ai.storyteller.quatrelle.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/256x256/apps/ai.storyteller.quatrelle.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/32x32/apps/ai.storyteller.quatrelle.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/48x48/apps/ai.storyteller.quatrelle.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/512x512/apps/ai.storyteller.quatrelle.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/64x64/apps/ai.storyteller.quatrelle.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/scalable/apps/ai.storyteller.quatrelle.svg` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/quatrelle-1024.png` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `fuzz/seeds/msg_write/whole.eml` | Quatrelle contributors | Written as a fuzzing seed (a made-up message with a picture, a message attached, an invitation and a footer) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_aes128.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page of made-up words and a picture, protected without a password: AES, 128 bits) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_aes256.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page of made-up words and a picture, protected without a password: AES, 256 bits) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_rc4_128.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page of made-up words and a picture, protected without a password: RC4, 128 bits) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_rc4_40.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page of made-up words and a picture, protected without a password: RC4, 40 bits) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_bomb_aes128.pdf` | Quatrelle contributors | Written as a fuzzing seed (the same with a stream that would unpack to 2 GB: AES, 128 bits) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_bomb_aes256.pdf` | Quatrelle contributors | Written as a fuzzing seed (the same with a stream that would unpack to 2 GB: AES, 256 bits) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_bomb_rc4_128.pdf` | Quatrelle contributors | Written as a fuzzing seed (the same with a stream that would unpack to 2 GB: RC4, 128 bits) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_bomb_rc4_40.pdf` | Quatrelle contributors | Written as a fuzzing seed (the same with a stream that would unpack to 2 GB: RC4, 40 bits) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/locked_password.pdf` | Quatrelle contributors | Written as a fuzzing seed (the same, asking for a password) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/open_all.pdf` | Quatrelle contributors | Written as a fuzzing seed (the same, not protected) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/message.eml` | Quatrelle contributors | Written as a fuzzing seed (a made-up message with a text attached) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/bomb_by_reference.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page that would unpack to 2 GB, its packings named by reference; `crates/mime/src/attachments/pdf/tests.rs` writes it) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/bomb_in_letters.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page that would unpack to 2 GB, written in letters between two packings; `crates/mime/src/attachments/pdf/tests.rs` writes it) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/bomb_twice.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page packed twice that would unpack to 2 GB; `crates/mime/src/attachments/pdf/tests.rs` writes it) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/packed.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page of a few made-up words, its stream packed) | MIT OR Apache-2.0 |
| `fuzz/seeds/files_text/plain.pdf` | Quatrelle contributors | Written as a fuzzing seed (a page of a few made-up words) | MIT OR Apache-2.0 |
| `fuzz/seeds/photo/geotagged.jpg` | Quatrelle contributors | Written byte by byte as a fuzzing seed (a few header bytes, no picture) | MIT OR Apache-2.0 |
| `fuzz/seeds/photo/geotagged.png` | Quatrelle contributors | Written byte by byte as a fuzzing seed (a few header bytes, no picture) | MIT OR Apache-2.0 |
| `crates/smime/testdata/encrypted-cbc.eml` | Quatrelle contributors | Made with `openssl cms` from Quatrelle's own test certificates (S/MIME tests) | MIT OR Apache-2.0 |
| `crates/smime/testdata/encrypted-gcm.eml` | Quatrelle contributors | Made with `openssl cms` from Quatrelle's own test certificates (S/MIME tests) | MIT OR Apache-2.0 |
| `crates/smime/testdata/signed-clear.eml` | Quatrelle contributors | Made with `openssl cms` from Quatrelle's own test certificates (S/MIME tests) | MIT OR Apache-2.0 |
| `crates/smime/testdata/signed-ec.eml` | Quatrelle contributors | Made with `openssl cms` from Quatrelle's own test certificates (S/MIME tests) | MIT OR Apache-2.0 |
| `crates/smime/testdata/signed-encrypted.eml` | Quatrelle contributors | Made with `openssl cms` from Quatrelle's own test certificates (S/MIME tests) | MIT OR Apache-2.0 |
| `crates/smime/testdata/signed-opaque.eml` | Quatrelle contributors | Made with `openssl cms` from Quatrelle's own test certificates (S/MIME tests) | MIT OR Apache-2.0 |
| `crates/smime/testdata/signed-tampered.eml` | Quatrelle contributors | Made with `openssl cms` from Quatrelle's own test certificates (S/MIME tests) | MIT OR Apache-2.0 |
| `crates/smime/testdata/kem-rfc9936.der` | IETF Trust and the authors of RFC 9936 | The ML-KEM-512 example of [RFC 9936](https://www.rfc-editor.org/rfc/rfc9936) Appendix C, unchanged (S/MIME tests) | Revised BSD (IETF Trust code components) |
| `assets/app-icon/quatrelle.icns` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/app-icon/quatrelle.ico` | Quatrelle contributors | Rendered by `cargo xtask icons` (`xtask/src/icons.rs`) | MIT OR Apache-2.0 |
| `assets/dictionaries/LICENSE.txt` | Quatrelle contributors | What the dictionaries below are licensed under, and where they come from | MIT OR Apache-2.0 |
| `assets/dictionaries/MPL-2.0.txt` | Mozilla | [Mozilla Public License 2.0](https://www.mozilla.org/media/MPL/2.0/index.txt), unchanged | MPL-2.0 |
| `assets/dictionaries/en_US.aff.gz` | Kevin Atkinson / SCOWL | [SCOWL](http://wordlist.aspell.net/) (`hunspell-en-us`), gzipped unchanged | MIT-like / BSD-like / Public domain |
| `assets/dictionaries/en_US.dic.gz` | Kevin Atkinson / SCOWL | [SCOWL](http://wordlist.aspell.net/) (`hunspell-en-us`), gzipped unchanged | MIT-like / BSD-like / Public domain |
| `assets/dictionaries/fr_FR.aff.gz` | Dicollecte | [Dicollecte](https://www.dicollecte.org/) (`hunspell-fr`), gzipped unchanged | MPL-2.0 (of its MPL/LGPL/GPL triple licence) |
| `assets/dictionaries/fr_FR.dic.gz` | Dicollecte | [Dicollecte](https://www.dicollecte.org/) (`hunspell-fr`), gzipped unchanged | MPL-2.0 (of its MPL/LGPL/GPL triple licence) |
| `assets/icons/fluent/LICENSE.txt` | Microsoft Corporation | [fluentui-system-icons](https://github.com/microsoft/fluentui-system-icons/blob/main/LICENSE) (the licence of the icons beside it) | MIT |
| `assets/icons/fluent/add_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/add_square_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/alert_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/alert_off_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/archive_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_enter_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_forward_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_left_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_reply_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_reply_all_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_swap_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_sync_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_undo_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/attach_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/book_add_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/book_contacts_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_cancel_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_checkmark_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_error_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_ltr_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_question_mark_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/call_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mic_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/music_note_2_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/pause_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/play_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/poll_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/record_stop_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/chevron_down_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/chevron_left_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/chevron_right_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/clock_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/delete_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/dismiss_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/document_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/document_pdf_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/document_table_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/document_text_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/drafts_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/filter_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/flag_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/folder_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/folder_open_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/folder_zip_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/folder_arrow_right_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/emoji_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/image_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/info_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/layout_column_two_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/link_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/link_dismiss_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/link_edit_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/local_language_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/location_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_add_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_checkmark_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_clock_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_error_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_inbox_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_inbox_arrow_up_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_prohibited_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_dismiss_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_rewind_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_settings_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/sparkle_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/flash_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_read_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/note_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/open_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/people_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/person_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/person_clock_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/pin_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/print_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/search_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/select_all_on_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/send_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/settings_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/star_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/storage_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/tag_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_align_center_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_align_left_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_align_right_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_bullet_list_ltr_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_clear_formatting_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_grammar_checkmark_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_indent_decrease_ltr_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_indent_increase_ltr_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_number_list_ltr_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/warning_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/weather_moon_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/weather_sunny_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_day_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_work_week_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_month_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_today_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_week_start_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/chevron_up_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_add_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/vote_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_down_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/arrow_download_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/calendar_clock_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/lock_closed_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/ribbon_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/video_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/task_list_ltr_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/checkmark_circle_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/question_circle_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/clipboard_paste_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/comment_multiple_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/copy_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/cut_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/eye_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/font_decrease_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/font_increase_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/important_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/line_horizontal_1_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/person_available_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/signature_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/slide_text_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/text_word_count_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/people_list_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/people_team_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/conference_room_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/projection_screen_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/mail_multiple_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/folder_mail_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/people_community_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/checkmark_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/chat_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/people_chat_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/chat_empty_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/chat_multiple_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/rename_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/color_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/edit_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/subtract_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/maximize_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `assets/icons/fluent/square_multiple_20_regular.svg` | Microsoft Corporation | Fluent UI System Icons, `@fluentui/svg-icons` 1.1.292, unchanged | MIT |
| `crates/sound/tests/data/tone.mp3` | Didier Gaudin | Made for Quatrelle's tests: one second of a computed A (440 Hz), MP3, mono, 22,050 Hz, encoded with ffmpeg; nobody's voice or music | MIT OR Apache-2.0 |
| `crates/sound/tests/data/tone-stereo.mp3` | Didier Gaudin | Made for Quatrelle's tests: one second of a computed A (440 Hz), MP3, stereo, 44,100 Hz, encoded with ffmpeg; nobody's voice or music | MIT OR Apache-2.0 |
| `crates/sound/tests/data/phone.mp3` | Didier Gaudin | Made for Quatrelle's tests: one second of a computed A (440 Hz), AAC-LC in MP4 named as phones name it, mono, 22,050 Hz, encoded with ffmpeg; nobody's voice or music | MIT OR Apache-2.0 |
| `crates/sound/tests/data/phone-stereo.mp3` | Didier Gaudin | Made for Quatrelle's tests: one second of a computed A (440 Hz), AAC-LC in MP4 named as phones name it, stereo, 44,100 Hz, encoded with ffmpeg; nobody's voice or music | MIT OR Apache-2.0 |
