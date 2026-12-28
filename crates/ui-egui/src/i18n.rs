// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Interface languages. Strings in the code stay English and are the lookup keys; a catalog per
//! language (`*.tsv`) maps them to what the interface shows. Command ids, mail, file names, the
//! CLI and agents never see translated text. A string without a translation shows in English, so
//! catalogs can grow one entry at a time.
//!
//! The format and habits are the Crafting Apps' (WordCraft, PdfCraft): three TAB-separated
//! columns (`context`, English, translation), `\n` `\t` `\\` escapes, `{name}` placeholders kept
//! in both columns, `#` comments.
//!
//! The language follows the system's (Windows display language, macOS preferred languages,
//! `LANG`/`LC_*`; `QUATRELLE_LANGUAGE` overrides) unless one is chosen in Settings.
//!
//! # Adding a language
//! Add `xx.tsv` next to `es.tsv` (translate from the *meaning* of the English, never from another
//! product's localisation) and a row to [`LANGUAGES`]. The tests check every catalog's entries
//! and that it covers every string the interface draws.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The language setting that follows the system.
pub const AUTO: &str = "auto";

pub struct LangInfo {
    /// BCP 47, lower case (`pt-br`, `zh-hans`); also the setting's value.
    pub code: &'static str,
    /// The language's own name, for the Settings list.
    pub name: &'static str,
    source: &'static str,
    /// Needs a CJK font.
    pub cjk: bool,
    /// Written right to left (its text goes through [`crate::bidi`]).
    pub rtl: bool,
    catalog: OnceLock<HashMap<String, String>>,
}

pub static LANGUAGES: [LangInfo; 14] = [
    LangInfo { code: "en", name: "English", source: "", cjk: false, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "es", name: "Español", source: include_str!("i18n/es.tsv"), cjk: false, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "fr", name: "Français", source: include_str!("i18n/fr.tsv"), cjk: false, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "de", name: "Deutsch", source: include_str!("i18n/de.tsv"), cjk: false, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "nl", name: "Nederlands", source: include_str!("i18n/nl.tsv"), cjk: false, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "pt-br", name: "Português (Brasil)", source: include_str!("i18n/pt-br.tsv"), cjk: false, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "it", name: "Italiano", source: include_str!("i18n/it.tsv"), cjk: false, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "ru", name: "Русский", source: include_str!("i18n/ru.tsv"), cjk: false, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "ja", name: "日本語", source: include_str!("i18n/ja.tsv"), cjk: true, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "ko", name: "한국어", source: include_str!("i18n/ko.tsv"), cjk: true, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "zh-hans", name: "简体中文", source: include_str!("i18n/zh-hans.tsv"), cjk: true, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "zh-hant", name: "繁體中文", source: include_str!("i18n/zh-hant.tsv"), cjk: true, rtl: false, catalog: OnceLock::new() },
    LangInfo { code: "ar", name: "العربية", source: include_str!("i18n/ar.tsv"), cjk: false, rtl: true, catalog: OnceLock::new() },
    LangInfo { code: "he", name: "עברית", source: include_str!("i18n/he.tsv"), cjk: false, rtl: true, catalog: OnceLock::new() },
];

fn unescape(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(o) => return Err(format!("unknown escape \\{o}")),
            None => return Err("trailing backslash".into()),
        }
    }
    Ok(out)
}

/// `{name}` placeholders of a template, sorted.
pub fn placeholders(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once('{') {
        let Some((name, tail)) = after.split_once('}') else { break };
        names.push(name);
        rest = tail;
    }
    names.sort_unstable();
    names
}

/// The entries of a catalog, and the errors of the lines that were skipped.
pub fn parse(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut errors = Vec::new();
    for (i, line) in text.lines().enumerate() {
        match row(line) {
            None => {}
            Some(Err(e)) => errors.push(format!("line {}: {e}", i + 1)),
            Some(Ok((key, t))) => {
                if entries.iter().any(|(e, _)| *e == key) {
                    errors.push(format!("line {}: duplicate {key:?}", i + 1));
                } else {
                    entries.push((key, t));
                }
            }
        }
    }
    (entries, errors)
}

/// A catalog's line: `None` for a blank line or a comment; else its key (the English, after its
/// context when it has one) and its translation, or why it's skipped.
fn row(line: &str) -> Option<Result<(String, String), String>> {
    if line.trim().is_empty() || line.starts_with('#') {
        return None;
    }
    let mut cols = line.split('\t');
    let (Some(ctx), Some(src), Some(tr), None) = (cols.next(), cols.next(), cols.next(), cols.next()) else {
        return Some(Err("expected context<TAB>source<TAB>translation".into()));
    };
    Some(match (unescape(src), unescape(tr)) {
        (Ok(s), Ok(t)) if !s.is_empty() && !t.is_empty() => {
            if placeholders(&s) != placeholders(&t) {
                Err(format!("placeholders differ: {s:?}"))
            } else if s.ends_with('…') != t.ends_with('…') {
                Err(format!("trailing ellipsis differs: {s:?}"))
            } else {
                Ok((if ctx.is_empty() { s } else { format!("{ctx}{CTX}{s}") }, t))
            }
        }
        (Err(e), _) | (_, Err(e)) => Err(e),
        _ => Err("empty column".into()),
    })
}

/// The translation of `key` in a catalog's `source`, as [`parse`] reads it (its first row that
/// reads), without building the catalog. Only the rows that can hold it are read.
fn find_in(source: &str, key: &str) -> Option<String> {
    // Without a character a row escapes, its English column is `key` itself.
    let plain = !key.contains(['\n', '\t', '\\']);
    source.lines().filter(|l| !plain || l.contains(key)).find_map(|l| match row(l) {
        Some(Ok((k, t))) if k == key => Some(t),
        _ => None,
    })
}

impl LangInfo {
    fn catalog(&self) -> &HashMap<String, String> {
        self.catalog.get_or_init(|| {
            let (entries, errors) = parse(self.source);
            for e in errors {
                log::warn!("{} catalog: {e} (shown in English)", self.code);
            }
            entries.into_iter().collect()
        })
    }
}

/// A language the interface can be shown in.
#[derive(Clone, Copy)]
pub struct Lang(&'static LangInfo);

impl PartialEq for Lang {
    fn eq(&self, other: &Self) -> bool {
        self.0.code == other.0.code
    }
}

impl std::fmt::Debug for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Lang({})", self.0.code)
    }
}

impl Lang {
    pub const EN: Lang = Lang(&LANGUAGES[0]);

    pub fn code(self) -> &'static str {
        self.0.code
    }
    pub fn name(self) -> &'static str {
        self.0.name
    }
    pub fn cjk(self) -> bool {
        self.0.cjk
    }
    pub fn rtl(self) -> bool {
        self.0.rtl
    }
    /// Puts the day before the month's name (`3 oct.`) in `<Mon> <day>`.
    fn day_first_month_names(self) -> bool {
        matches!(self.0.code, "fr" | "es" | "it" | "pt-br" | "nl" | "ru" | "he" | "ar" | "de")
    }
    /// A numeric date in the order and with the separators the language writes it with.
    fn write_date(self, y: &str, m: &str, d: &str) -> String {
        match self.0.code {
            "fr" | "es" | "it" | "pt-br" | "ar" => format!("{d}/{m}/{y}"),
            "de" | "ru" | "he" => format!("{d}.{m}.{y}"),
            "nl" => format!("{d}-{m}-{y}"),
            "ja" | "zh-hans" | "zh-hant" => format!("{y}/{m}/{d}"),
            "ko" => format!("{y}. {m}. {d}."),
            _ => format!("{y}-{m}-{d}"),
        }
    }
    /// Writes a decimal comma (`3,4`) rather than a point.
    pub fn decimal_comma(self) -> bool {
        matches!(self.0.code, "es" | "fr" | "de" | "nl" | "pt-br" | "it" | "ru")
    }
    /// What sets thousands apart in a number: a point where the decimal is a comma (a narrow
    /// space in French, a space in Russian), a comma elsewhere.
    pub fn thousands(self) -> char {
        match self.0.code {
            "fr" => '\u{202F}',
            "ru" => '\u{00A0}',
            _ if self.decimal_comma() => '.',
            _ => ',',
        }
    }
    pub fn all() -> impl Iterator<Item = Lang> {
        LANGUAGES.iter().map(Lang)
    }
    /// The languages as the Language list shows them: English first, then those written in
    /// Latin letters in the order of their own names with accents set aside (Español between
    /// Deutsch and Français), then the other scripts.
    pub fn for_picker() -> Vec<Lang> {
        let mut all: Vec<Lang> = Self::all().collect();
        all.sort_by_cached_key(|l| {
            // Latin letters, accented ones too, end before U+0250.
            let latin = l.name().chars().all(|c| !c.is_alphabetic() || (c as u32) < 0x250);
            (l.code() != "en", !latin, quatrelle_engine::model::search::fold_word(l.name()).into_owned(), l.name().to_string())
        });
        all
    }
    pub fn from_code(code: &str) -> Option<Lang> {
        LANGUAGES.iter().find(|l| l.code.eq_ignore_ascii_case(code)).map(Lang)
    }
    /// The setting (`auto` or a code) as a language.
    pub fn from_pref(pref: &str) -> Lang {
        Lang::from_code(pref).unwrap_or_else(system_lang)
    }
}

/// The language for a locale tag (`pt_BR.UTF-8`, `zh-Hans-CN`, `ja-JP`), if there's a catalog.
pub fn lang_from_tag(tag: &str) -> Option<Lang> {
    let base = tag.split(['.', '@']).next().unwrap_or("").replace('_', "-").to_ascii_lowercase();
    let parts: Vec<&str> = base.split('-').filter(|p| !p.is_empty()).collect();
    let primary = *parts.first()?;
    if matches!(primary, "c" | "posix") {
        return Some(Lang::EN);
    }
    if primary == "zh" {
        // The script decides; without one, the region (Taiwan, Hong Kong, Macau write Traditional).
        let traditional = parts.iter().any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo")) && !parts.contains(&"hans");
        return Lang::from_code(if traditional { "zh-hant" } else { "zh-hans" });
    }
    // Hebrew's old code.
    if primary == "iw" {
        return Lang::from_code("he");
    }
    if primary == "pt" {
        return parts.contains(&"br").then(|| Lang::from_code("pt-br")).flatten();
    }
    Lang::from_code(primary)
}

/// The system's language when there's a catalog for it; English otherwise (and in tests).
pub fn system_lang() -> Lang {
    if cfg!(test) {
        return Lang::EN;
    }
    static SYSTEM: OnceLock<Lang> = OnceLock::new();
    *SYSTEM.get_or_init(|| {
        // The fork's old variable is still read: a start script keeps working.
        let chosen = std::env::var("QUATRELLE_LANGUAGE").ok().or_else(|| std::env::var(quatrelle_engine::store::legacy::OLD_LANGUAGE_VAR).ok());
        if let Some(l) = chosen.and_then(|v| lang_from_tag(&v)) {
            return l;
        }
        sys_locale::get_locales().take(16).find_map(|t| lang_from_tag(&t)).unwrap_or(Lang::EN)
    })
}

thread_local! {
    static CURRENT: Cell<Lang> = const { Cell::new(Lang::EN) };
}

/// Set the language the interface is drawn in (each frame, from the setting).
pub fn set_current(lang: Lang) {
    CURRENT.set(lang);
}

pub fn current() -> Lang {
    CURRENT.get()
}

/// `s` in the current language (as written: egui orders right-to-left text when it draws it).
pub fn t(s: &str) -> &str {
    tr(current(), s)
}

/// The English of an interface text shown in the current language, for what needs Latin letters of
/// it (the ribbon's). Of several with the one translation, always the same one.
pub(crate) fn english_of(shown: &str) -> Option<String> {
    thread_local! {
        // Turned round once a language: asked for a ribbon's every button, at every frame.
        static BACK: std::cell::RefCell<(&'static str, HashMap<&'static str, &'static str>)> = std::cell::RefCell::new(("", HashMap::new()));
    }
    let lang = current();
    BACK.with_borrow_mut(|(code, back)| {
        if *code != lang.code() {
            back.clear();
            for (key, t) in lang.0.catalog() {
                let english = key.rsplit_once(CTX).map_or(key.as_str(), |(_, s)| s);
                back.entry(t.as_str()).and_modify(|e| *e = english.min(e)).or_insert(english);
            }
            *code = lang.code();
        }
        back.get(shown).map(|s| s.to_string())
    })
}

/// A category's name as shown: one of the five Quatrelle starts with, while it's still called
/// that, in the language shown (they stayed English in every language); any other as it's named.
pub fn category(name: &str) -> &str {
    const BUILT_IN: [&str; 5] = ["Important", "Work", "Personal", "To do", "Later"];
    if BUILT_IN.contains(&name) { t(name) } else { name }
}

/// A calendar's name as shown: one called "Calendar" (this computer's, or a server's first, as
/// most servers name it) in the language shown.
pub fn calendar(name: &str) -> &str {
    if name == "Calendar" { t(name) } else { name }
}

/// A template in the current language with its `{name}` values filled in, ready to draw (see
/// `tf!`).
pub fn tfmt(template: &str, args: &[(&str, &str)]) -> String {
    fmt(tr(current(), template), args)
}

/// A notice from the engine in the current language: its wording from the catalogs, an error's
/// text and a date in it translated as far as their wording is Quatrelle's, any other value (a
/// name, a number, a subject) put in as it is. A notice given whole is read as an error's text,
/// which a fixed wording also is.
pub fn notice(n: &quatrelle_engine::Notice) -> String {
    if n.template.is_empty() {
        return error(&n.text);
    }
    let values: Vec<(&str, String)> = n
        .values
        .iter()
        .map(|(k, v)| {
            (
                *k,
                match *k {
                    "error" => error(v),
                    "when" | "until" => date(v),
                    _ => v.clone(),
                },
            )
        })
        .collect();
    let values: Vec<(&str, &str)> = values.iter().map(|(k, v)| (*k, v.as_str())).collect();
    tfmt(n.template, &values)
}

/// An error's text in the current language as far as its wording is Quatrelle's: a whole
/// message the catalogs know, or a known wording before `: ` (`the server refused: {error}`,
/// `sign-in failed: {error}`) with what follows read the same way. A server's or the system's
/// own words stay as they came.
pub fn error(s: &str) -> String {
    let catalog = current().0.catalog();
    let mut around: Vec<&str> = Vec::new();
    let mut rest = s;
    let inner = loop {
        // This computer's session that couldn't sign an account in: named by the network side,
        // said here with what to do.
        if let Some(line) = crate::dialogs::session_note(rest) {
            break line;
        }
        if let Some(whole) = catalog.get(rest) {
            break whole.as_str();
        }
        // About one rule (`rule {name}: {error}`): said with its name, whatever that holds.
        if around.is_empty()
            && let Some((name, why)) = about_a_rule(rest, catalog)
        {
            return fmt(t("The rule “{name}”: {error}"), &[("name", name), ("error", &error(why))]);
        }
        let Some((head, tail)) = rest.split_once(": ") else { break rest };
        // A server's text can say "x: y: z" as often as it likes: only so many wordings are
        // looked for.
        match catalog.get(&format!("{head}: {{error}}")) {
            Some(t) if around.len() < 8 => {
                around.push(t);
                rest = tail;
            }
            _ => break rest,
        }
    };
    around.iter().rev().fold(inner.to_string(), |acc, t| fmt(t, &[("error", &acc)]))
}

/// The rule an error is about and what it says of it, when what it says is known: its name may
/// hold a `: ` of its own.
fn about_a_rule<'a>(said: &'a str, catalog: &std::collections::HashMap<String, String>) -> Option<(&'a str, &'a str)> {
    let rest = said.strip_prefix("rule ")?;
    let known = |why: &str| {
        let head = why.split_once(": ").map(|(h, _)| format!("{h}: {{error}}"));
        !why.starts_with("rule ") && (catalog.contains_key(why) || head.is_some_and(|h| catalog.contains_key(&h)))
    };
    rest.match_indices(": ").take(8).filter_map(|(i, _)| Some((rest.get(..i)?, rest.get(i + 2..)?))).find(|(_, why)| known(why))
}

/// Separates a context from the English in catalog keys.
const CTX: char = '\u{4}';

/// `s` where its context tells words that are the same in English apart (`folder`: the
/// Archive folder, not the Archive command); the plain translation without one.
pub fn tc<'a>(ctx: &str, s: &'a str) -> &'a str {
    #[cfg(test)]
    if pseudo::on() {
        return pseudo::mark(s);
    }
    current().0.catalog().get(&format!("{ctx}{CTX}{s}")).map_or_else(|| t(s), String::as_str)
}

/// A folder's name as shown: the name its server gives a special folder as it is (Exchange
/// names them in the mailbox's language, as Outlook shows them), any other translated.
pub fn folder(f: &quatrelle_engine::model::Folder) -> String {
    match f.server_name() {
        Some(n) => n.to_string(),
        None => tc("folder", &f.display_name()).to_string(),
    }
}

/// The words of the copies kept in Sync Issues › Conflicts, in `lang` (they go into the
/// message).
pub fn conflict_words(lang: Lang) -> quatrelle_engine::ConflictWords {
    let before = CURRENT.replace(lang);
    let words = quatrelle_engine::ConflictWords {
        subject: tl!("{item} — deleted on the server ({account})").to_string(),
        body: tl!(
            "{item} was deleted on the server while it was being changed here.\n\nAccount: {account}\nIn: {place}\nWhen: {when}\n\nThe server's version was kept, so the change made here was dropped. The attachment holds the version that was here: open it to put it back."
        )
        .to_string(),
        tasks: tl!("Tasks").to_string(),
        kept_subject: tl!("{item} — the server kept its version ({account})").to_string(),
        kept_body: tl!(
            "The server kept its own version of {item}: it changed there while it was being changed here, or the server refused the change.\n\nAccount: {account}\nIn: {place}\nWhen: {when}\n\nThe change made here was set aside. The attachment holds the version that was here: open it to put it back."
        )
        .to_string(),
        note_subject: tl!("{item} — your message wasn't sent ({account})").to_string(),
        note_body: tl!(
            "The server refused your answer to {item}, so your message to its organizer wasn't sent.\n\nAccount: {account}\nIn: {place}\nWhen: {when}\n\nYour message:\n\n{note}"
        )
        .to_string(),
    };
    CURRENT.set(before);
    words
}

/// The words a reply quotes its original's header with in `lang`, as written (they go into
/// the message): `From:`, `Sent:`… and the date written out as the calendar writes it.
pub fn quote_words(lang: Lang) -> quatrelle_engine::mime::QuoteWords {
    const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let before = CURRENT.replace(lang);
    let words = quatrelle_engine::mime::QuoteWords {
        from: tl!("From:").to_string(),
        sent: tl!("Sent:").to_string(),
        to: tl!("To:").to_string(),
        cc: tl!("Cc:").to_string(),
        subject: tl!("Subject:").to_string(),
        weekdays: WEEKDAYS.map(|d| t(d).to_string()),
        months: crate::panes::calendar::MONTHS.map(|m| tc("month", m).to_string()),
        date: tr(lang, "{weekday}, {day} {month} {year}").to_string(),
    };
    CURRENT.set(before);
    words
}

/// The names a contact's fields have in a mail merge, in `lang`: as they're written in the message.
pub fn merge_names(lang: Lang) -> quatrelle_engine::model::merge::Names {
    use quatrelle_engine::model::merge::Detail;
    let before = CURRENT.replace(lang);
    let name = |d: Detail| match d {
        Detail::FirstName => tl!("First name"),
        Detail::LastName => tl!("Last name"),
        Detail::FullName => tl!("Full name"),
        Detail::Company => tl!("Company"),
        Detail::JobTitle => tl!("Job title"),
        Detail::Email => tl!("Email address"),
        Detail::Phone => tl!("Phone"),
        Detail::City => tl!("City"),
    };
    let names = Detail::ALL.into_iter().map(|d| (d, name(d).to_string())).collect();
    CURRENT.set(before);
    names
}

/// The words of the block of Nextcloud links in `lang`, as written (they go into the message),
/// and the name of the folder big files are put up in.
pub fn link_words(lang: Lang) -> quatrelle_engine::mime::LinkWords {
    let before = CURRENT.replace(lang);
    let words = quatrelle_engine::mime::LinkWords {
        title: tl!("Files shared as links:").to_string(),
        editable: tl!("can be edited").to_string(),
        protected: tl!("protected by a password").to_string(),
        expires: tl!("link ends on {date}").to_string(),
        date: tl!("{day}/{month}/{year}").to_string(),
        folder: tl!("Sent attachments").to_string(),
        kb: tl!("KB").to_string(),
        mb: tl!("MB").to_string(),
    };
    CURRENT.set(before);
    words
}

/// `s` in `lang` (unchanged without a translation).
pub fn tr(lang: Lang, s: &str) -> &str {
    #[cfg(test)]
    if pseudo::on() {
        return pseudo::mark(s);
    }
    lang.0.catalog().get(s).map_or(s, String::as_str)
}

/// `s` and its translation in each catalog, each once, `s` first: to find text Quatrelle wrote in
/// whichever language the interface had then (a Webex room's block in an appointment's notes).
/// Read from a catalog already built, or from its source, which isn't built for it: a session
/// keeps only the catalogs it shows. Never marked by the tests' pseudo-language.
pub fn in_every_language(s: &str) -> Vec<String> {
    let mut all = vec![s.to_string()];
    for lang in &LANGUAGES {
        let found = match lang.catalog.get() {
            Some(built) => built.get(s).cloned(),
            None => find_in(lang.source, s),
        };
        if let Some(t) = found
            && !all.contains(&t)
        {
            all.push(t);
        }
    }
    all
}

/// Fill `{name}` placeholders in one pass (values are never read as templates).
///
/// Where right-to-left and left-to-right text meet (a Hebrew or Arabic template, or such a
/// value), each value is isolated (FSI … PDI, UAX #9): a server's "550 5.1.1 <bob@x.example>"
/// in an Arabic sentence kept its own order instead of being drawn as "bob@x.example>…< 5.1.1
/// 550". Text with no right-to-left letters is left as it is.
pub fn fmt(template: &str, args: &[(&str, &str)]) -> String {
    let rtl_template = crate::bidi::has_rtl(template);
    let isolated: Vec<(&str, std::borrow::Cow<str>)> = args
        .iter()
        .map(|(k, v)| {
            (*k, if !v.is_empty() && (rtl_template || crate::bidi::has_rtl(v)) { format!("\u{2068}{v}\u{2069}").into() } else { (*v).into() })
        })
        .collect();
    let values: Vec<(&str, &str)> = isolated.iter().map(|(k, v)| (*k, v.as_ref())).collect();
    quatrelle_engine::fill(template, &values)
}

/// A reason said on its own (a tooltip) as a sentence starts: its first letter a capital (the
/// engine's reasons begin in lower case, to follow « … : » in an error).
pub fn sentence(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// A date or time from `dates` with its English day and month names translated.
pub fn date(s: &str) -> String {
    const NAMES: [&str; 26] = [
        "Mon",
        "Tue",
        "Wed",
        "Thu",
        "Fri",
        "Sat",
        "Sun",
        "Jan",
        "Feb",
        "Mar",
        "Apr",
        "May",
        "Jun",
        "Jul",
        "Aug",
        "Sep",
        "Oct",
        "Nov",
        "Dec",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let lang = current();
    if lang == Lang::EN {
        return s.to_string();
    }
    let day_first = lang.day_first_month_names();
    let words: Vec<&str> = s.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while let Some(&w) = words.get(i) {
        i += 1;
        if day_first
            && MONTHS.contains(&w)
            && let Some(&day) = words.get(i)
            && (1..=2).contains(&day.len())
            && day.bytes().all(|b| b.is_ascii_digit())
        {
            // `Oct 3` reads `3 oct.` (`3. Okt.` in German): the day, then the month's name.
            i += 1;
            let dot = if lang.code() == "de" { "." } else { "" };
            out.push(format!("{day}{dot} {}", tr(lang, w)));
        } else if NAMES.contains(&w) {
            out.push(tr(lang, w).to_string());
        } else {
            out.push(w.to_string());
        }
    }
    numeric_dates(&out.join(" "), lang)
}

/// The English month abbreviations `dates` writes.
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Each `YYYY-MM-DD` in `s` (a real month and day, no digit next to it) in the order and with the
/// separators `lang` writes a numeric date with; anything else is left as it is.
fn numeric_dates(s: &str, lang: Lang) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if let Some(window) = s.get(i..i + 10)
            && let Some((y, m, d)) = iso_date(window)
            && !i.checked_sub(1).and_then(|p| b.get(p)).is_some_and(u8::is_ascii_digit)
            && !b.get(i + 10).is_some_and(u8::is_ascii_digit)
        {
            out.push_str(&lang.write_date(y, m, d));
            i += 10;
            continue;
        }
        // Copy one whole character (`i` always sits on a boundary).
        let len = s.get(i..).and_then(|rest| rest.chars().next()).map_or(1, char::len_utf8);
        if let Some(piece) = s.get(i..i + len) {
            out.push_str(piece);
        }
        i += len;
    }
    out
}

/// `(year, month, day)` of exactly `YYYY-MM-DD` with a month 1-12 and a day 1-31.
fn iso_date(w: &str) -> Option<(&str, &str, &str)> {
    let (y, m, d) = (w.get(0..4)?, w.get(5..7)?, w.get(8..10)?);
    let digits = |x: &str| x.bytes().all(|c| c.is_ascii_digit());
    let ok = digits(y) && digits(m) && digits(d) && w.get(4..5) == Some("-") && w.get(7..8) == Some("-");
    let month: u32 = m.parse().ok()?;
    let day: u32 = d.parse().ok()?;
    (ok && (1..=12).contains(&month) && (1..=31).contains(&day)).then_some((y, m, d))
}

#[cfg(test)]
pub(crate) mod pseudo {
    //! A test-only pseudo-language: every looked-up string is recorded and comes back wrapped in
    //! `⟦…⟧`, so the coverage test can list what the interface draws.
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeSet, HashMap};

    thread_local! {
        static ON: Cell<bool> = const { Cell::new(false) };
        static CACHE: RefCell<HashMap<String, &'static str>> = RefCell::new(HashMap::new());
        static SEEN: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    }

    pub fn on() -> bool {
        ON.get()
    }
    pub fn set(on: bool) {
        ON.set(on);
    }
    pub fn seen() -> BTreeSet<String> {
        SEEN.with_borrow(Clone::clone)
    }
    pub fn mark(s: &str) -> &'static str {
        SEEN.with_borrow_mut(|l| l.insert(s.to_string()));
        CACHE.with_borrow_mut(|c| *c.entry(s.to_string()).or_insert_with(|| Box::leak(format!("⟦{s}⟧").into_boxed_str())))
    }
}

mod first_day;
mod mail;
pub use mail::mail_words;

#[cfg(test)]
mod error_tests;
#[cfg(test)]
mod tests;
