// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A line of the message on paper: the quotes it's in, its mark in a list, its words in their
//! letters and colours, its links and its pictures.

use super::*;

/// The colour of a link the message gives none, as Outlook writes them.
const LINK: [u8; 3] = [5, 99, 193];
/// What's said of a picture that isn't there.
const FAINT: [u8; 3] = [0x5F, 0x5F, 0x5F];
/// Titles, from the largest, and code, in points.
const TITLES: [f32; 4] = [17.0, 14.5, 13.0, 12.0];
const CODE: f32 = 10.0;
/// Drawn over the letter before it: how plain text says it's struck through.
const STRUCK: char = '\u{336}';
/// The longest address said beside a link, and description in place of a picture.
const MAX_ADDRESS: usize = 300;
const MAX_ALT: usize = 300;
/// Most quotes a line is drawn in.
const MAX_QUOTES: u8 = 12;
/// A line wholly bold is a title when it's no longer than this.
const TITLE: usize = 120;

impl Body<'_> {
    pub(super) fn line(&mut self, spans: &[Span], ground: [u8; 3]) -> Para {
        if spans.iter().any(|s| s.rule) {
            return Para { rule: true, quotes: opening(spans).0, ..Default::default() };
        }
        let (quotes, mut skip, mark) = opening(spans);
        let words = || spans.iter().filter(|s| !s.text.trim().is_empty() && s.image.is_none());
        let long = words().map(|s| s.text.len()).sum::<usize>();
        let title = long > 0 && (words().all(|s| s.heading > 0) || (long <= TITLE && mark == 0 && words().all(|s| s.bold || s.heading > 0)));
        // A few one after the other go with what's under them; a message all in bold isn't titles.
        self.titles = if title { self.titles + 1 } else { 0 };
        let mut runs: Vec<Run> = Vec::new();
        for (i, s) in spans.iter().enumerate() {
            if s.image.is_some() {
                runs.extend(self.picture(s, ground));
                continue;
            }
            // Past the quotes' marks.
            let at = s.text.char_indices().nth(skip).map_or(s.text.len(), |(at, _)| at);
            skip = skip.saturating_sub(s.text.chars().count());
            // (The marks that strike letters through in plain text: the line drawn does it.)
            let text = s.text.get(at..).unwrap_or_default().replace(STRUCK, "");
            if !text.is_empty() {
                runs.push(self.words(s, text, ground));
            }
            if let Some(link) = s.link.as_deref().filter(|_| self.how.links)
                && spans.get(i + 1).is_none_or(|n| n.link.as_deref() != Some(link))
                && let Some(address) = self.address(link, &said(spans, i, link))
            {
                runs.push(Run {
                    size: self.size(s),
                    color: super::colors::ink(Some(FAINT), ground),
                    ..Run { text: format!(" ({address})"), ..Default::default() }
                });
            }
        }
        Para { runs, quotes, mark, title: title && self.titles <= 3, rule: false }
    }

    fn size(&self, s: &Span) -> Option<f32> {
        match (s.size.filter(|_| !s.code), s.heading) {
            (Some(pt), _) => Some(f32::from(pt)),
            (None, 0) if s.code => Some(CODE),
            (None, 0) => None,
            (None, h) => TITLES.get(usize::from(h) - 1).or(TITLES.last()).copied(),
        }
    }

    fn words(&self, s: &Span, text: String, ground: [u8; 3]) -> Run {
        // (The page's colour is behind them all: it's left out.)
        let background = s.background.filter(|b| Some(*b) != self.page && *b != ground);
        let link = s.link.is_some();
        let color = s.color.or(link.then_some(LINK));
        Run {
            text,
            bold: s.bold || s.heading > 0,
            size: self.size(s),
            color: super::colors::ink(color, background.unwrap_or(ground)),
            strike: s.strike,
            italic: s.italic,
            underline: s.underline || link,
            background,
            family: if s.code { Some(quatrelle_print::MONOSPACE.into()) } else { s.font.as_deref().map(Into::into) },
            picture: None,
        }
    }

    /// A picture, or what stands for one that isn't there: its description, nothing for a spacer
    /// or one that only counts readers.
    fn picture(&self, s: &Span, ground: [u8; 3]) -> Option<Run> {
        let src = s.image.as_deref()?;
        if let Some(Some((image, own))) = self.pictures.get(src) {
            let asked = s.image_size.unwrap_or_default();
            // A dot that sets no size is a spacer, or counts readers: nothing to see, as in the pane.
            if asked.width.is_none() && asked.height.is_none() && own.0 <= 3.0 * PX && own.1 <= 3.0 * PX {
                return None;
            }
            let drawing = Drawing {
                image: image.clone(),
                own: *own,
                width: asked.width.map(width),
                height: asked.height.map(|h| h as f32 * PX),
                most: asked.max_width.map(|w| w as f32 * PX),
                room: asked.margin.map(|v| f32::from(v) * PX),
                place: match asked.align {
                    LineAlign::Middle => Place::Middle,
                    LineAlign::Top => Place::Top,
                    LineAlign::Baseline => Place::Bottom,
                },
            };
            return Some(Run { picture: Some(Arc::new(drawing)), ..Default::default() });
        }
        let alt = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if alt.is_empty() || mime::spacer_described(&alt) || mime::names_itself(src, &alt) || self.trackers.iter().any(|t| t == src) {
            return None;
        }
        let alt = quatrelle_print::cut(&alt, MAX_ALT);
        Some(Run { text: format!("[{alt}]"), color: super::colors::ink(Some(FAINT), ground), size: s.size.map(f32::from), ..Default::default() })
    }

    /// The address to say beside a link whose words are `said`: none when they say it.
    fn address(&self, link: &str, said: &str) -> Option<String> {
        let clean = if self.how.clean { mime::link_destination(link) } else { link.trim().to_string() };
        let plain = |s: &str| {
            let s = s.trim().to_lowercase();
            let s = s.trim_start_matches("mailto:").trim_start_matches("tel:").trim_start_matches("https://").trim_start_matches("http://");
            s.trim_start_matches("www.").trim_end_matches(['/', '.', ',']).to_string()
        };
        let address = clean.get(..7).filter(|s| s.eq_ignore_ascii_case("mailto:")).and_then(|_| clean.get(7..)).unwrap_or(&clean);
        if address.is_empty() || address.starts_with('#') || plain(address) == plain(said) {
            return None;
        }
        let shown: String = address.chars().filter(|c| !c.is_control()).take(MAX_ADDRESS).collect();
        Some(if shown.len() < address.len() { format!("{shown}…") } else { shown })
    }
}

/// The words of the link that ends with span `last`.
fn said(spans: &[Span], last: usize, link: &str) -> String {
    let own = spans.get(..=last).unwrap_or_default();
    let from = own.iter().rposition(|s| s.link.as_deref() != Some(link)).map_or(0, |i| i + 1);
    own.get(from..).unwrap_or_default().iter().map(|s| s.text.as_str()).collect()
}

/// What a line starts with: how many quotes it's in, how many characters say so, and how many its
/// mark in a list takes after them (`  • `, `12. `).
fn opening(spans: &[Span]) -> (u8, usize, usize) {
    let start: String = spans.iter().take_while(|s| s.image.is_none()).flat_map(|s| s.text.chars()).take(200).collect();
    let mut rest = start.as_str();
    let mut quotes = 0u8;
    while let Some(after) = rest.strip_prefix('>') {
        quotes = quotes.saturating_add(1);
        rest = after.strip_prefix(' ').unwrap_or(after);
    }
    let skipped = start.chars().count() - rest.chars().count();
    let set_in = rest.chars().take_while(|c| *c == ' ').count();
    let item = rest.trim_start_matches(' ');
    let number = item.chars().take_while(|c| c.is_alphanumeric()).count();
    let mark = if item.starts_with("• ") || item.starts_with("◦ ") || item.starts_with("▪ ") {
        2
    } else if (1..=3).contains(&number) && item.starts_with(|c: char| c.is_ascii_digit()) && item.get(number..).is_some_and(|r| r.starts_with(". ")) {
        number + 2
    } else {
        0
    };
    (quotes.min(MAX_QUOTES), skipped, if mark > 0 { set_in + mark } else { set_in.min(40) })
}
