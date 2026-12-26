// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The page setup of each print style (File › Print › Page setup), kept with the settings: its
//! paper, upright or on its side, its margins, and what's said over and under each page. A style
//! that was never changed isn't kept, and a value that isn't one is the style's own.

use std::collections::BTreeMap;

use quatrelle_print::{Mark, Paper, Setup};
use serde_json::json;

use super::*;

/// The styles, by the names their page setups are kept under: a message (or another item) by
/// itself, a list, and the calendar's (`CalStyle::code`).
pub const PRINT_STYLES: [&str; 7] = ["memo", "table", "day", "week", "month", "trifold", "list"];

/// The widest a margin goes, and the usual one, in tenths of a millimetre.
pub const MARGIN_MAX: u16 = 1_000;
const MARGIN: u16 = 200;
/// The longest text of one's own over or under a page, in characters.
pub const PAGE_TEXT_MAX: usize = 80;

/// What's said at one place over or under each page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PageMark {
    #[default]
    None,
    /// The page's number; it and how many there are.
    Page,
    PageOf,
    /// The day and the time it's printed.
    Date,
    /// Who prints it.
    Name,
    /// The document's title.
    Title,
    Text(String),
}

impl PageMark {
    /// Those with no text of their own, by the names they're kept under.
    pub const PLAIN: [(&'static str, PageMark); 6] = [
        ("none", PageMark::None),
        ("page", PageMark::Page),
        ("pageOf", PageMark::PageOf),
        ("date", PageMark::Date),
        ("name", PageMark::Name),
        ("title", PageMark::Title),
    ];

    /// As the settings and the commands have it: a name, or `{"text": "…"}`.
    pub fn to_value(&self) -> Value {
        match self {
            PageMark::Text(t) => json!({"text": t}),
            m => json!(PageMark::PLAIN.iter().find(|(_, p)| p == m).map_or("none", |(n, _)| n)),
        }
    }

    /// `v` read; `None` when it isn't one.
    pub fn of(v: &Value) -> Option<PageMark> {
        if let Some(t) = v.get("text").and_then(Value::as_str) {
            return Some(PageMark::text(t));
        }
        let name = v.as_str()?;
        PageMark::PLAIN.into_iter().find(|(n, _)| *n == name).map(|(_, m)| m)
    }

    /// A text of one's own: on one line, [`PAGE_TEXT_MAX`] characters at most; none when empty.
    pub fn text(t: &str) -> PageMark {
        let line = quatrelle_model::pim::teams::short_line(t, PAGE_TEXT_MAX);
        if line.trim().is_empty() { PageMark::None } else { PageMark::Text(line.trim().to_string()) }
    }
}

/// A style's page setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageSetup {
    /// Its paper, by its name in [`Paper::SIZES`]; none: the printer's, or the region's.
    pub paper: Option<&'static str>,
    pub landscape: bool,
    /// Top, right, bottom and left, in tenths of a millimetre.
    pub margins: [u16; 4],
    /// Over and under each page: at its left, in its middle, at its right.
    pub header: [PageMark; 3],
    pub footer: [PageMark; 3],
    /// A message's text alone, without its layout, its pictures and its colours.
    pub text: bool,
    /// The address of each link beside its words, when they don't say it.
    pub links: bool,
}

impl PageSetup {
    /// A style's, before any is chosen: a message has its page numbers; a list or a calendar who
    /// printed it and when beside them, as Outlook's do; three columns need a page on its side.
    pub fn first(style: &str) -> PageSetup {
        let trifold = style == "trifold";
        PageSetup {
            paper: None,
            landscape: trifold,
            margins: [if trifold { 100 } else { MARGIN }; 4],
            header: Default::default(),
            footer: if style == "memo" {
                [PageMark::None, PageMark::PageOf, PageMark::None]
            } else {
                [PageMark::Name, PageMark::PageOf, PageMark::Date]
            },
            text: false,
            links: false,
        }
    }

    /// As the settings and the commands have it (margins in millimetres).
    pub fn to_value(&self) -> Value {
        let mm = |m: u16| f64::from(m) / 10.0;
        let [top, right, bottom, left] = self.margins;
        let marks = |m: &[PageMark; 3]| Value::Array(m.iter().map(PageMark::to_value).collect());
        json!({
            "paper": self.paper,
            "landscape": self.landscape,
            "margins": {"top": mm(top), "right": mm(right), "bottom": mm(bottom), "left": mm(left)},
            "header": marks(&self.header),
            "footer": marks(&self.footer),
            "text": self.text,
            "links": self.links,
        })
    }

    /// What `v` says changed in it; the first thing in `v` that isn't what it should be, by name.
    pub fn change(&mut self, v: &Value) -> Result<(), &'static str> {
        match v.get("paper") {
            None => {}
            Some(Value::Null) => self.paper = None,
            Some(p) => self.paper = Some(p.as_str().and_then(Paper::named).and_then(Paper::code).ok_or("paper")?),
        }
        for (k, slot) in [("landscape", &mut self.landscape), ("text", &mut self.text), ("links", &mut self.links)] {
            if let Some(on) = v.get(k) {
                *slot = on.as_bool().ok_or(k)?;
            }
        }
        if let Some(m) = v.get("margins") {
            let read = |x: &Value| x.as_f64().filter(|x| (0.0..=f64::from(MARGIN_MAX) / 10.0).contains(x)).map(|x| (x * 10.0).round() as u16);
            if m.is_number() {
                self.margins = [read(m).ok_or("margins")?; 4];
            } else {
                m.as_object().ok_or("margins")?;
                for (k, slot) in ["top", "right", "bottom", "left"].into_iter().zip(&mut self.margins) {
                    if let Some(x) = m.get(k) {
                        *slot = read(x).ok_or("margins")?;
                    }
                }
            }
        }
        for (k, marks) in [("header", &mut self.header), ("footer", &mut self.footer)] {
            if let Some(m) = v.get(k) {
                let read: Option<Vec<PageMark>> = m.as_array().and_then(|a| a.iter().take(4).map(PageMark::of).collect());
                *marks = read.and_then(|r| <[PageMark; 3]>::try_from(r).ok()).ok_or(k)?;
            }
        }
        Ok(())
    }
}

/// The page setups changed, by style ([`PRINT_STYLES`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageSetups(BTreeMap<&'static str, PageSetup>);

impl PageSetups {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The setup of `style`: the one chosen, or its own.
    pub fn of(&self, style: &str) -> PageSetup {
        self.0.get(style).cloned().unwrap_or_else(|| PageSetup::first(style))
    }

    /// `style`'s set to `setup`, kept only when it isn't the style's own; false for no such style.
    pub fn set(&mut self, style: &str, setup: PageSetup) -> bool {
        let Some(style) = PRINT_STYLES.into_iter().find(|s| *s == style) else { return false };
        if setup == PageSetup::first(style) {
            self.0.remove(style);
        } else {
            self.0.insert(style, setup);
        }
        true
    }
}

impl Serialize for PageSetups {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.0.iter().map(|(k, v)| (*k, v.to_value())))
    }
}

/// The page setups as the settings file has them: what this version doesn't know, or what isn't
/// what it should be, is the style's own, the rest read.
pub(super) fn checked<'de, D: serde::Deserializer<'de>>(d: D) -> Result<PageSetups, D::Error> {
    let read = Value::deserialize(d)?;
    let mut all = PageSetups::default();
    for style in PRINT_STYLES {
        let Some(kept) = read.get(style).and_then(Value::as_object) else { continue };
        let mut setup = PageSetup::first(style);
        for (k, v) in kept {
            let mut one = setup.clone();
            if one.change(&json!({k.as_str(): v})).is_ok() {
                setup = one;
            }
        }
        all.set(style, setup);
    }
    Ok(all)
}

impl Session {
    /// The page setup a document of `style`, titled `title`, is laid out with: the one kept for the
    /// style, on the printer's paper (or the region's) when it names none.
    pub fn print_setup(&self, style: &str, title: &str) -> Setup {
        self.page_marks().setup(&self.prefs.print_setups.of(style), title)
    }

    /// What a page setup says of its own (the time, who prints), to be taken to another thread.
    pub fn page_marks(&self) -> PageMarks {
        PageMarks { paper: self.print_paper, date: self.mail_words.time(self.clock.now, &self.clock), name: self.printed_by() }
    }

    /// Who prints: the name of the first account that has one, else its address.
    fn printed_by(&self) -> String {
        let named = self.accounts.iter().find(|a| !a.config.name.trim().is_empty());
        let said = named.map(|a| a.config.name.clone()).or_else(|| self.accounts.first().map(|a| a.config.email.clone()));
        quatrelle_model::pim::teams::short_line(&said.unwrap_or_default(), PAGE_TEXT_MAX)
    }
}

/// What a page setup says that isn't in it: the system's paper, the time, who prints.
#[derive(Clone, Debug)]
pub struct PageMarks {
    paper: Paper,
    date: String,
    name: String,
}

impl PageMarks {
    /// `setup` as a document titled `title` is laid out with it.
    pub fn setup(&self, setup: &PageSetup, title: &str) -> Setup {
        let points = |m: u16| f32::from(m) * 72.0 / 254.0;
        let said = |m: &PageMark| match m {
            PageMark::None => Mark::None,
            PageMark::Page => Mark::Page,
            PageMark::PageOf => Mark::PageOf,
            PageMark::Date => Mark::Text(self.date.clone()),
            PageMark::Name => Mark::Text(self.name.clone()),
            PageMark::Title => Mark::Text(quatrelle_print::cut(title.trim(), PAGE_TEXT_MAX).to_string()),
            PageMark::Text(t) => Mark::Text(t.clone()),
        };
        Setup {
            paper: setup.paper.and_then(Paper::named).unwrap_or(self.paper),
            landscape: setup.landscape,
            margins: setup.margins.map(points),
            header: setup.header.each_ref().map(said),
            footer: setup.footer.each_ref().map(said),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(v: Value) -> PageSetups {
        checked(v).unwrap()
    }

    #[test]
    fn a_setup_is_kept_as_it_was_chosen() {
        let mut setups = PageSetups::default();
        let mut s = setups.of("memo");
        s.change(&json!({"paper": "letter", "landscape": true, "margins": {"left": 12.7}, "text": true, "header": ["name", {"text": " Draft\nfor Zoe "}, "date"]}))
            .unwrap();
        assert_eq!((s.margins, s.text, s.links), ([200, 200, 200, 127], true, false));
        assert_eq!(s.header, [PageMark::Name, PageMark::Text("Draft for Zoe".into()), PageMark::Date]);
        assert!(setups.set("memo", s.clone()));
        let back = read(serde_json::to_value(&setups).unwrap());
        assert_eq!(back, setups);
        assert_eq!(back.of("memo"), s);
        assert_eq!(back.of("table"), PageSetup::first("table"), "the others are their own");
        // Back to its own: nothing kept.
        assert!(setups.set("memo", PageSetup::first("memo")) && setups.is_empty());
        assert!(!setups.set("poster", s), "no such style");
        assert!(PageSetup::first("trifold").landscape && !PageSetup::first("day").landscape);
    }

    /// A settings file edited by hand, damaged, or of another version: what's right in it is read,
    /// the rest is the style's own.
    #[test]
    fn what_is_wrong_in_the_settings_is_left_out() {
        let kept = json!({
            "memo": {"paper": "a9", "landscape": "yes", "margins": {"top": 1e9, "left": 5}, "footer": ["page"], "header": ["page", "none", {"text": "x".repeat(5000)}]},
            "table": 5, "poster": {"landscape": true}, "week": {"margins": -3}, "day": {"margins": 5.04, "text": 1, "links": true},
        });
        let s = read(kept);
        let memo = s.of("memo");
        assert_eq!((memo.paper, memo.landscape, memo.margins), (None, false, [200; 4]));
        assert_eq!(memo.footer, PageSetup::first("memo").footer);
        assert!(matches!(&memo.header[2], PageMark::Text(t) if t.chars().count() == PAGE_TEXT_MAX));
        assert_eq!((s.of("table"), s.of("week")), (PageSetup::first("table"), PageSetup::first("week")));
        assert_eq!((s.of("day").margins, s.of("day").text, s.of("day").links), ([50; 4], false, true));
        for odd in [json!(null), json!([1, 2]), json!("memo"), json!({"memo": [[]]})] {
            assert!(read(odd).is_empty());
        }
    }
}
