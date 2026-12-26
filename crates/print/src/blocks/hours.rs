// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A day, a work week or a week on paper as the calendar shows it (upstream issue #329): the
//! hours down the left, a column for each day under its date, each event where it falls and as
//! long as it lasts, side by side with those it overlaps, and the all-day ones in a band over
//! the hours. The hours fill the room left on the page, as Outlook's daily and weekly styles
//! fill theirs (a new page when too little is left), an hour at most [`HOUR_MAX`] tall.
//!
//! An event's words are cut at whole words, with "…" where more is left
//! ([`crate::whole_words`]): two events side by side in a week read "Rende" over "r farm"
//! when wrapped as a message's text is. A first word too long for its box is cut with "…"
//! rather than left out, there being no hover on paper.

use super::*;

/// Days printed with their hours.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hours {
    pub days: Vec<HoursDay>,
    /// The hours shown: from `first` up to `last` (0 to 24), each labelled (`labels`, from
    /// `first`'s on).
    pub first: u32,
    pub last: u32,
    pub labels: Vec<String>,
    /// A second time zone's hours, before these.
    pub other: Option<OtherHours>,
}

/// What a second time zone's clocks show at each of the hours, and the names over the two columns
/// of them: this zone's, and the one the days are in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OtherHours {
    pub labels: Vec<String>,
    pub name: String,
    pub here: String,
}

/// A day's column.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HoursDay {
    /// Over its column: its lines (a week's: its weekday over its date).
    pub heading: Vec<Vec<Run>>,
    /// Its all-day events' titles, and those longer than a day.
    pub all_day: Vec<String>,
    pub events: Vec<HourEvent>,
    /// How many of its events weren't given, and what says so (`{n}` how many with those the
    /// band has no room for): `+{n} more`.
    pub hidden: usize,
    pub more: String,
}

/// An event at its time: from `start` to `end` (minutes from the day's midnight), in `lane` of
/// the `lanes` it and those it overlaps share.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HourEvent {
    pub start: u32,
    pub end: u32,
    pub lane: usize,
    pub lanes: usize,
    pub title: String,
    /// Under the title: its times and place.
    pub detail: String,
}

/// The hours' column (and a second time zone's, before it), an all-day line, most all-day lines.
const GUTTER: f32 = 34.0;
const ALL_DAY: f32 = 11.0;
const ALL_DAY_LINES: usize = 4;
/// Most and fewest points an hour is tall (an inch: a short span of hours isn't stretched; one
/// too small for a line of text goes on a page of its own).
pub(crate) const HOUR_MAX: f32 = 72.0;
const HOUR_MIN: f32 = 12.0;
/// An event's title, its times and place, an all-day event's title: their sizes.
const TITLE: f32 = 7.5;
const DETAIL: f32 = 6.5;
const ALL_DAY_TEXT: f32 = 7.0;
/// The shortest an event is drawn, and the narrowest that gets its text.
const SHORTEST: f32 = 10.0;
const NARROWEST: f32 = 12.0;
/// Most days and events a day laid out (what's past them is left out).
const MAX_DAYS: usize = 31;
const MAX_EVENTS: usize = 500;
/// Most characters of a title or a detail laid out.
const MAX_TEXT: usize = 300;
const RULE: [u8; 3] = [0xC8, 0xC8, 0xC8];
const FAINT: [u8; 3] = [0xE6, 0xE6, 0xE6];
const SHADE: [u8; 3] = [0xEE, 0xEE, 0xEE];
const EVENT: [u8; 3] = [0xE4, 0xEC, 0xF7];
const EDGE: [u8; 3] = [0x4A, 0x72, 0xB0];

fn small(text: &str, size: f32, bold: bool, color: Option<[u8; 3]>) -> Run {
    Run { text: crate::cut(text, MAX_TEXT).to_string(), size: Some(size), bold, color, ..Default::default() }
}

/// A rectangle from its top (`top`, down from the block's top at 0) `h` tall.
fn fill(x: f32, top: f32, w: f32, h: f32, color: [u8; 3]) -> Op {
    Op::Fill { x, y: top - h, w, h, color }
}

/// `text` in a size, bold or not and a colour, on at most `lines` lines `width` wide, cut at
/// whole words with "…" where more is left; where not even its first word fits, as much of it
/// as does with "…" ("Ren…").
fn words(faces: &[Face<'_>], text: &str, (size, bold, color): (f32, bool, Option<[u8; 3]>), width: f32, lines: usize) -> Vec<Vec<Run>> {
    let face = faces.get(usize::from(bold)).or_else(|| faces.first());
    let fits = |s: &str| face.is_some_and(|f| f.text_width(s, size) <= width - 0.01);
    crate::whole_words(crate::cut(text, MAX_TEXT), lines, true, fits).iter().map(|l| vec![small(l, size, bold, color)]).collect()
}

/// How many lines of text of `size` fit in `room`.
fn lines_in(room: f32, size: f32) -> usize {
    let n = ((room - 0.01) / line_height(size)).floor();
    if n.is_finite() && n > 0.0 { (n as usize).min(1000) } else { 0 }
}

/// `lines` in a box `width` wide at `x`, from `top` down, as many as fit in `height` (the first
/// always), each wrapped (`nowrap`: cut where it's full).
fn boxed(faces: &[Face<'_>], ops: &mut Vec<Op>, lines: &[Vec<Run>], (x, width): (f32, f32), (top, height): (f32, f32), nowrap: bool) {
    let mut down = 0.0f32;
    for line in wrap_runs(faces, lines, width.max(1.0), nowrap) {
        if down > 0.0 && down + line.height() > height + 0.01 {
            break;
        }
        draw_line(faces, ops, &line, (x, width), top - down, false);
        down += line.height();
    }
}

/// `h` laid on the pages, all on one: the room left on this one, or a new one's.
pub(super) fn lay(pages: &mut Pages, faces: &[Face<'_>], h: &Hours) {
    let days: Vec<&HoursDay> = h.days.iter().take(MAX_DAYS).collect();
    let n = days.len().max(1);
    let (first, last) = (h.first.min(23), h.last.clamp(h.first.min(23) + 1, 24));
    let span = last - first;
    let width = pages.width();
    let gutter = if h.other.is_some() { 2.0 * GUTTER } else { GUTTER };
    let col = ((width - gutter) / n as f32).max(1.0);
    // The dates over the days: as tall as the tallest.
    let headings: Vec<Vec<Laid>> = days.iter().map(|d| wrap_runs(faces, &d.heading, (col - 6.0).max(1.0), true)).collect();
    let heading = headings.iter().map(|l| l.iter().map(Laid::height).sum::<f32>()).fold(0.0f32, f32::max) + 6.0;
    // The all-day band: each day's titles, the last line saying what's left out.
    let band: Vec<(Vec<&String>, usize)> = days
        .iter()
        .map(|d| {
            let wanted = d.all_day.len() + usize::from(d.hidden > 0);
            let shown = if wanted > ALL_DAY_LINES { ALL_DAY_LINES - 1 } else { d.all_day.len() };
            (d.all_day.iter().take(shown).collect(), d.all_day.len() - shown + d.hidden)
        })
        .collect();
    let lines = band.iter().map(|(titles, left)| titles.len() + usize::from(*left > 0)).max().unwrap_or(0);
    let band_h = ALL_DAY * lines as f32 + if lines > 0 { 2.0 } else { 0.0 };
    let above = heading + band_h + 4.0;
    if pages.room() < above + HOUR_MIN * span as f32 && pages.y < pages.top() && !pages.next_page() {
        return;
    }
    if pages.full {
        return;
    }
    let hour = ((pages.room() - above) / span as f32).min(HOUR_MAX);
    if hour < 1.0 {
        return;
    }
    let mut ops = Vec::new();
    for (i, (d, laid)) in days.iter().zip(&headings).enumerate() {
        let cx = pages.left() + gutter + col * i as f32;
        ops.push(fill(cx, 0.0, col, heading, SHADE));
        let mut top = -3.0;
        for line in laid {
            draw_line(faces, &mut ops, line, (cx + 3.0, col - 6.0), top, false);
            top -= line.height();
        }
        let (titles, left) = &band[i];
        for (k, title) in titles.iter().enumerate() {
            let ly = -heading - 1.0 - ALL_DAY * k as f32;
            ops.push(fill(cx + 1.0, ly, col - 2.0, ALL_DAY - 1.0, EVENT));
            let shown = words(faces, title, (ALL_DAY_TEXT, false, None), col - 6.0, 1);
            boxed(faces, &mut ops, &shown, (cx + 3.0, col - 6.0), (ly - 1.0, ALL_DAY - 1.0), true);
        }
        if *left > 0 {
            let ly = -heading - 1.0 - ALL_DAY * titles.len() as f32;
            let said = d.more.replace("{n}", &left.to_string());
            boxed(faces, &mut ops, &[vec![small(&said, ALL_DAY_TEXT, false, Some(DIM))]], (cx + 3.0, col - 6.0), (ly - 1.0, ALL_DAY - 1.0), true);
        }
    }
    let grid = -heading - band_h;
    // The two zones' names over their hours.
    if let Some(o) = &h.other {
        for (name, x) in [(&o.name, pages.left()), (&o.here, pages.left() + GUTTER)] {
            let said = words(faces, name, (DETAIL, true, Some(DIM)), GUTTER - 4.0, 1);
            boxed(faces, &mut ops, &said, (x, GUTTER - 4.0), (-heading + line_height(DETAIL) + 1.0, ALL_DAY), true);
        }
    }
    let bottom = grid - hour * span as f32;
    let (left, right) = (pages.left() + gutter, pages.left() + gutter + col * n as f32);
    // Each hour: its line across the days, a fainter one at the half hour, its label beside it.
    for k in 0..=span {
        let ly = grid - hour * k as f32;
        ops.push(Op::Line { x1: left, y1: ly, x2: right, y2: ly, width: 0.5, color: RULE });
        if k < span {
            let half = ly - hour / 2.0;
            ops.push(Op::Line { x1: left, y1: half, x2: right, y2: half, width: 0.3, color: FAINT });
            let labels = h.other.as_ref().map(|o| (&o.labels, pages.left())).into_iter().chain([(&h.labels, left - GUTTER)]);
            for (labels, x) in labels {
                if let Some(label) = usize::try_from(k).ok().and_then(|k| labels.get(k)) {
                    boxed(faces, &mut ops, &[vec![small(label, 7.0, false, Some(DIM))]], (x, GUTTER - 4.0), (ly - 1.0, hour), true);
                }
            }
        }
    }
    // The days' sides.
    for i in 0..=n {
        let x = left + col * i as f32;
        ops.push(Op::Line { x1: x, y1: 0.0, x2: x, y2: bottom, width: 0.5, color: RULE });
    }
    // The events, where they fall.
    let (from, to) = (first * 60, last * 60);
    for (i, d) in days.iter().enumerate() {
        let cx = left + col * i as f32;
        for e in d.events.iter().take(MAX_EVENTS) {
            let (s, f) = (e.start.clamp(from, to), e.end.clamp(from, to));
            // Wholly outside the hours shown: not drawn (the engine shows the hours events fall in).
            if f <= s && !(from..to).contains(&e.start) {
                continue;
            }
            let lanes = e.lanes.max(1);
            let w = (col - 3.0) / lanes as f32;
            let ex = cx + 1.5 + w * e.lane.min(lanes - 1) as f32;
            let ey = grid - (s - from) as f32 / 60.0 * hour;
            let eh = ((f - s) as f32 / 60.0 * hour).max(SHORTEST).min(ey - bottom);
            ops.push(fill(ex, ey, (w - 1.0).max(0.5), eh, EVENT));
            ops.push(fill(ex, ey, 2.0f32.min(w), eh, EDGE));
            if w >= NARROWEST {
                // Its title on the lines it has room for, its times and place on those left.
                let mut text = words(faces, &e.title, (TITLE, true, None), w - 6.0, lines_in(eh - 1.0, TITLE).max(1));
                let left = lines_in(eh - 1.0 - line_height(TITLE) * text.len() as f32, DETAIL);
                text.extend(words(faces, &e.detail, (DETAIL, false, Some(DIM)), w - 6.0, left));
                boxed(faces, &mut ops, &text, (ex + 3.5, w - 6.0), (ey - 0.5, eh - 1.0), true);
            }
        }
    }
    let top = pages.y;
    ops.into_iter().for_each(|op| pages.push(op.shifted(top)));
    pages.y -= heading + band_h + hour * span as f32 + 4.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::MARGIN;

    fn on(paper: crate::Paper) -> Pages {
        Pages::new(crate::Setup::on(paper).room())
    }

    fn day(events: Vec<HourEvent>) -> HoursDay {
        HoursDay {
            heading: vec![vec![Run { text: "Thu 2026-10-15".into(), ..Default::default() }]],
            all_day: vec!["Poster".into()],
            events,
            ..Default::default()
        }
    }

    fn event(title: &str, (start, end): (u32, u32), (lane, lanes): (usize, usize)) -> HourEvent {
        HourEvent { start, end, lane, lanes, title: title.into(), detail: String::new() }
    }

    /// The fills of a colour laid, as (x, top, w, h), tops down from the first one's page top.
    fn boxes(pages: &Pages, color: [u8; 3]) -> Vec<(f32, f32, f32, f32)> {
        let top = pages.top();
        pages
            .list
            .iter()
            .flatten()
            .filter_map(|o| match o {
                Op::Fill { x, y, w, h, color: c } if *c == color => Some((*x, top - (*y + *h), *w, *h)),
                _ => None,
            })
            .collect()
    }

    fn text_x(pages: &Pages, text: &str) -> f32 {
        pages
            .list
            .iter()
            .flatten()
            .find_map(|o| matches!(o, Op::Text { text: t, .. } if t == text).then(|| if let Op::Text { x, .. } = o { *x } else { 0.0 }))
            .unwrap_or(-1.0)
    }

    /// A day printed as the view shows it (it was a box of its events, no hours): each event
    /// where it falls, as long as it lasts, two that overlap side by side; the all-day one in a
    /// band over the hours; the hours at the left.
    #[test]
    fn events_at_their_hours() {
        let faces = crate::writer::faces(None, &[]).0;
        let days = vec![day(vec![event("Farm", (9 * 60, 13 * 60), (0, 2)), event("Mix", (11 * 60, 12 * 60), (1, 2))])];
        let hours = Hours { days, first: 8, last: 18, labels: (8..18).map(|h| format!("{h:02}:00")).collect(), other: None };
        let mut pages = on(crate::Paper::A4);
        lay(&mut pages, &faces, &hours);
        assert_eq!(pages.list.len(), 1);
        let events = boxes(&pages, EVENT);
        // The all-day one first (in its band), then the two at their hours.
        assert_eq!(events.len(), 3, "{events:?}");
        let (band, farm, mix) = (events[0], events[1], events[2]);
        let hour = farm.3 / 4.0;
        assert!(hour > 40.0 && hour < HOUR_MAX, "ten hours fill the page: {hour}");
        assert!((pages.y - pages.bottom()).abs() < 0.01, "to its bottom: {}", pages.y);
        assert!((mix.1 - (farm.1 + 2.0 * hour)).abs() < 0.01 && (mix.3 - hour).abs() < 0.01, "9 to 13, 11 to 12: {farm:?} {mix:?}");
        assert!(mix.0 > farm.0 + farm.2 - 0.01 && (mix.2 - farm.2).abs() < 0.01, "side by side, as wide: {farm:?} {mix:?}");
        assert!(band.1 < farm.1 - hour, "the band over the hours: {band:?}");
        assert!(text_x(&pages, "09:00") < farm.0 && text_x(&pages, "09:00") >= MARGIN, "the hours at the left");
        assert!(text_x(&pages, "Farm") > farm.0 && text_x(&pages, "Mix") > mix.0, "each title in its box");
        // Two hours aren't stretched past an inch each.
        let short = Hours { days: hours.days.clone(), first: 9, last: 11, labels: vec!["09:00".into(), "10:00".into()], other: None };
        let mut pages = on(crate::Paper::A4);
        lay(&mut pages, &faces, &short);
        let farm = boxes(&pages, EVENT)[1];
        assert!((farm.3 - 2.0 * HOUR_MAX).abs() < 0.01, "9 to 11 shown of 9 to 13: {farm:?}");
    }

    /// A second time zone's hours stand before those here, each beside the hour it's the same
    /// instant as, both under their names; the days start after them.
    #[test]
    fn a_second_time_zones_hours() {
        let faces = crate::writer::faces(None, &[]).0;
        let days = vec![day(vec![event("Farm", (9 * 60, 13 * 60), (0, 1))])];
        let other = OtherHours { labels: (8..18).map(|h| format!("{:02}:30", h + 4)).collect(), name: "Delhi".into(), here: "Paris".into() };
        let hours = Hours { days, first: 8, last: 18, labels: (8..18).map(|h| format!("{h:02}:00")).collect(), other: Some(other) };
        let mut pages = on(crate::Paper::A4);
        lay(&mut pages, &faces, &hours);
        let y = |t: &str| pages.list[0].iter().find_map(|o| if let Op::Text { text, y, .. } = o { (text == t).then_some(*y) } else { None });
        assert!(text_x(&pages, "12:30") < text_x(&pages, "08:00") && text_x(&pages, "08:00") < text_x(&pages, "Farm"));
        assert_eq!(y("12:30"), y("08:00"), "beside each other");
        assert_eq!((text_x(&pages, "Delhi"), text_x(&pages, "Paris")), (text_x(&pages, "12:30"), text_x(&pages, "08:00")));
        assert!(y("Delhi") > y("12:30") && y("Paris").is_some_and(|y| y < pages.top()), "over them");
    }

    /// An event too narrow for a word of its title (two side by side in a week) printed a piece of
    /// it on a line and the rest under it, "Rende" over "r farm": it's cut at whole words, with
    /// "…" where more is left. Where not even its first word fits, as much of it as does with
    /// "…", never a blank box: paper has no hover.
    #[test]
    fn a_narrow_events_title_is_cut_at_whole_words() {
        let faces = crate::writer::faces(None, &[]).0;
        let titles = |pages: &Pages| -> Vec<String> {
            pages
                .list
                .iter()
                .flatten()
                .filter_map(|o| match o {
                    Op::Text { font: 1, size, text, .. } if (size - TITLE).abs() < 0.01 => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        for room in (10..=60).step_by(5) {
            for minutes in [15, 30, 60] {
                let render = HourEvent { detail: "09:00 – 10:00".into(), ..event("Render farm", (9 * 60, 9 * 60 + minutes), (0, 2)) };
                let hours = Hours { days: vec![day(vec![render, event("", (9 * 60, 10 * 60), (1, 2))])], first: 8, last: 18, ..Default::default() };
                // Each lane `room` wide for its words.
                let col = 2.0 * (room as f32 + 6.0) + 3.0;
                let mut pages =
                    on(crate::Paper { width: 2.0 * MARGIN + GUTTER + col, height: crate::Paper::A4.height.max(2.0 * MARGIN + GUTTER + col) });
                lay(&mut pages, &faces, &hours);
                let shown = titles(&pages);
                assert!(!shown.is_empty(), "{room} pt, {minutes} min: something of it");
                for t in &shown {
                    let whole = ["Render", "farm", "Render…", "Render farm"].contains(&t.as_str());
                    let cut = t.strip_suffix('…').is_some_and(|w| "Render".starts_with(w));
                    assert!(whole || cut, "{room} pt, {minutes} min: {shown:?}");
                }
            }
        }
    }

    /// All day long, a span too long for the page, and more events than the band holds: the
    /// hours shrink to the page, the band says what's left out, nothing is drawn past the page.
    #[test]
    fn a_full_day_fits_its_page() {
        let faces = crate::writer::faces(None, &[]).0;
        let mut d = day((0..24).map(|h| event(&format!("Slot {h}"), (h * 60, h * 60 + 60), (0, 1))).collect());
        d.all_day = (0..6).map(|i| format!("Away {i}")).collect();
        d.hidden = 2;
        d.more = "+{n} more".into();
        let hours = Hours { days: vec![d.clone(), d], first: 0, last: 24, labels: (0..24).map(|h| format!("{h:02}:00")).collect(), other: None };
        let mut pages = on(crate::Paper::LETTER);
        pages.y -= 100.0;
        lay(&mut pages, &faces, &hours);
        assert_eq!(pages.list.len(), 1, "on the room left");
        assert!(pages.y >= pages.bottom() - 0.01, "{}", pages.y);
        let said: Vec<&Op> = pages.list.iter().flatten().filter(|o| matches!(o, Op::Text { text, .. } if text == "+5 more")).collect();
        assert_eq!(said.len(), 2, "three titles and +5 more in each day's band");
        for o in pages.list.iter().flatten() {
            if let Op::Fill { x, y, w, .. } = o {
                assert!(*y >= pages.bottom() - 0.01 && *x >= MARGIN - 0.01 && x + w <= crate::Paper::LETTER.width - MARGIN + 0.01, "{o:?}");
            }
        }
        // Too little room left: on a page of its own.
        let mut pages = on(crate::Paper::A4);
        pages.y = pages.bottom() + 100.0;
        lay(&mut pages, &faces, &hours);
        assert_eq!(pages.list.len(), 2);
    }
}
