// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Each icon's line drawing on a 16-unit grid, for when its picture can't be rendered.

use egui::{Color32, Painter, Pos2, Rect, Stroke, pos2};

use super::Icon;

struct Pen<'a> {
    p: &'a Painter,
    r: Rect,
    s: Stroke,
}

impl Pen<'_> {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.r.min.x + x / 16.0 * self.r.width(), self.r.min.y + y / 16.0 * self.r.height())
    }
    fn line(&self, pts: &[(f32, f32)]) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.p.add(egui::Shape::line(v, self.s));
    }
    fn closed(&self, pts: &[(f32, f32)]) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.p.add(egui::Shape::closed_line(v, self.s));
    }
    fn filled(&self, pts: &[(f32, f32)], c: Color32) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.p.add(egui::Shape::convex_polygon(v, c, Stroke::NONE));
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.closed(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
    }
    fn circle(&self, x: f32, y: f32, rad: f32) {
        self.p.circle_stroke(self.pt(x, y), rad / 16.0 * self.r.width(), self.s);
    }
    fn dot(&self, x: f32, y: f32, rad: f32) {
        self.p.circle_filled(self.pt(x, y), rad / 16.0 * self.r.width(), self.s.color);
    }
    fn arc(&self, cx: f32, cy: f32, rad: f32, a0: f32, a1: f32) {
        let n = 14;
        let pts: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f32 / n as f32;
                (cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect();
        self.line(&pts);
    }
}

/// The icon's line drawing.
pub(super) fn drawn(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let w = (rect.width() / 16.0 * 1.35).clamp(1.0, 2.6);
    let pen = Pen { p, r: rect, s: Stroke::new(w, color) };
    use std::f32::consts::PI;
    match icon {
        Icon::NewMail => {
            pen.line(&[(9.0, 4.0), (2.0, 4.0), (2.0, 13.0), (14.0, 13.0), (14.0, 9.0)]);
            pen.line(&[(2.0, 4.5), (8.0, 9.0), (10.0, 7.5)]);
            pen.line(&[(13.0, 1.5), (13.0, 6.5)]);
            pen.line(&[(10.5, 4.0), (15.5, 4.0)]);
        }
        Icon::Unread | Icon::Address => {
            pen.rect(2.0, 4.0, 14.0, 13.0);
            pen.line(&[(2.0, 4.5), (8.0, 9.0), (14.0, 4.5)]);
        }
        Icon::Read => {
            pen.closed(&[(2.0, 7.0), (8.0, 3.0), (14.0, 7.0), (14.0, 14.0), (2.0, 14.0)]);
            pen.line(&[(2.0, 7.0), (8.0, 11.0), (14.0, 7.0)]);
        }
        Icon::Delete => {
            pen.line(&[(2.5, 4.0), (13.5, 4.0)]);
            pen.line(&[(6.0, 4.0), (6.5, 2.0), (9.5, 2.0), (10.0, 4.0)]);
            pen.closed(&[(3.8, 4.0), (4.8, 14.0), (11.2, 14.0), (12.2, 4.0)]);
            pen.line(&[(6.8, 6.5), (7.0, 11.5)]);
            pen.line(&[(9.2, 6.5), (9.0, 11.5)]);
        }
        Icon::Archive => {
            pen.rect(1.5, 2.5, 14.5, 5.5);
            pen.line(&[(2.5, 5.5), (2.5, 13.5), (13.5, 13.5), (13.5, 5.5)]);
            pen.line(&[(6.0, 8.0), (10.0, 8.0)]);
        }
        Icon::Junk => {
            pen.closed(&[(8.0, 1.5), (13.5, 3.5), (13.0, 9.0), (8.0, 14.5), (3.0, 9.0), (2.5, 3.5)]);
            pen.line(&[(5.5, 5.5), (10.5, 10.5)]);
            pen.line(&[(10.5, 5.5), (5.5, 10.5)]);
        }
        Icon::Reply => {
            pen.line(&[(6.0, 3.0), (2.0, 7.0), (6.0, 11.0)]);
            pen.line(&[(2.0, 7.0), (9.0, 7.0)]);
            pen.arc(9.0, 11.0, 4.5, -PI / 2.0, 0.0);
            pen.line(&[(13.5, 11.0), (13.5, 13.5)]);
        }
        Icon::ReplyAll => {
            pen.line(&[(5.0, 3.5), (1.5, 7.0), (5.0, 10.5)]);
            pen.line(&[(8.5, 3.0), (4.5, 7.0), (8.5, 11.0)]);
            pen.line(&[(4.5, 7.0), (10.0, 7.0)]);
            pen.arc(10.0, 11.0, 4.0, -PI / 2.0, 0.0);
            pen.line(&[(14.0, 11.0), (14.0, 13.5)]);
        }
        Icon::Download => {
            pen.line(&[(8.0, 2.0), (8.0, 11.0)]);
            pen.line(&[(4.5, 7.5), (8.0, 11.0), (11.5, 7.5)]);
            pen.line(&[(3.5, 14.0), (12.5, 14.0)]);
        }
        Icon::Forward => {
            pen.line(&[(10.0, 3.0), (14.0, 7.0), (10.0, 11.0)]);
            pen.line(&[(14.0, 7.0), (7.0, 7.0)]);
            pen.arc(7.0, 11.0, 4.5, -PI / 2.0, -PI);
            pen.line(&[(2.5, 11.0), (2.5, 13.5)]);
        }
        Icon::Move | Icon::Folder => {
            pen.closed(&[(1.5, 3.0), (6.0, 3.0), (7.5, 4.8), (14.5, 4.8), (14.5, 13.5), (1.5, 13.5)]);
            if icon == Icon::Move {
                pen.line(&[(5.0, 9.2), (11.0, 9.2)]);
                pen.line(&[(8.8, 7.0), (11.0, 9.2), (8.8, 11.4)]);
            }
        }
        Icon::Flag => {
            pen.line(&[(3.5, 1.5), (3.5, 15.0)]);
            pen.closed(&[(3.5, 2.5), (13.0, 2.5), (10.5, 5.8), (13.0, 9.0), (3.5, 9.0)]);
        }
        Icon::Sync => {
            pen.arc(8.0, 8.0, 5.5, -PI * 0.9, -PI * 0.05);
            pen.line(&[(13.5, 3.0), (13.5, 7.7), (9.0, 7.7)]);
            pen.arc(8.0, 8.0, 5.5, PI * 0.1, PI * 0.95);
            pen.line(&[(2.5, 13.0), (2.5, 8.3), (7.0, 8.3)]);
        }
        Icon::Inbox => {
            pen.closed(&[(1.5, 9.0), (4.0, 2.5), (12.0, 2.5), (14.5, 9.0), (14.5, 13.5), (1.5, 13.5)]);
            pen.line(&[(1.5, 9.0), (5.0, 9.0), (6.0, 11.0), (10.0, 11.0), (11.0, 9.0), (14.5, 9.0)]);
        }
        Icon::Sent | Icon::Send => {
            pen.closed(&[(1.5, 7.5), (14.5, 2.0), (10.5, 14.5), (7.5, 9.0)]);
            pen.line(&[(7.5, 9.0), (14.5, 2.0)]);
        }
        Icon::Drafts => {
            pen.closed(&[(10.5, 2.0), (14.0, 5.5), (6.0, 13.5), (2.0, 14.0), (2.5, 10.0)]);
            pen.line(&[(9.0, 3.5), (12.5, 7.0)]);
        }
        Icon::Search => {
            pen.circle(6.8, 6.8, 4.6);
            pen.line(&[(10.2, 10.2), (14.5, 14.5)]);
        }
        Icon::Attach => {
            pen.line(&[(11.5, 5.0), (11.5, 11.0)]);
            pen.arc(8.75, 11.0, 2.75, 0.0, PI);
            pen.line(&[(6.0, 11.0), (6.0, 4.0)]);
            pen.arc(7.75, 4.0, 1.75, PI, 2.0 * PI);
            pen.line(&[(9.5, 4.0), (9.5, 10.5)]);
        }
        Icon::Gear => {
            pen.circle(8.0, 8.0, 2.4);
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                pen.line(&[(8.0 + 4.3 * a.cos(), 8.0 + 4.3 * a.sin()), (8.0 + 6.2 * a.cos(), 8.0 + 6.2 * a.sin())]);
            }
            pen.circle(8.0, 8.0, 4.4);
        }
        Icon::Sun => {
            pen.circle(8.0, 8.0, 3.2);
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                pen.line(&[(8.0 + 5.0 * a.cos(), 8.0 + 5.0 * a.sin()), (8.0 + 6.8 * a.cos(), 8.0 + 6.8 * a.sin())]);
            }
        }
        Icon::Moon => {
            pen.arc(8.0, 8.0, 6.0, PI * 0.35, PI * 1.85);
            pen.arc(10.6, 5.6, 4.6, PI * 0.62, PI * 1.55);
        }
        Icon::Close => {
            pen.line(&[(3.5, 3.5), (12.5, 12.5)]);
            pen.line(&[(12.5, 3.5), (3.5, 12.5)]);
        }
        Icon::ChevronDown => pen.line(&[(4.0, 6.0), (8.0, 10.0), (12.0, 6.0)]),
        Icon::ChevronUp => pen.line(&[(4.0, 10.0), (8.0, 6.0), (12.0, 10.0)]),
        Icon::ChevronRight => pen.line(&[(6.0, 4.0), (10.0, 8.0), (6.0, 12.0)]),
        Icon::ChevronLeft => pen.line(&[(10.0, 4.0), (6.0, 8.0), (10.0, 12.0)]),
        Icon::Star => {
            let pts: Vec<(f32, f32)> = (0..10)
                .map(|i| {
                    let a = -PI / 2.0 + i as f32 * PI / 5.0;
                    let rad = if i % 2 == 0 { 6.6 } else { 2.9 };
                    (8.0 + rad * a.cos(), 8.4 + rad * a.sin())
                })
                .collect();
            pen.closed(&pts);
        }
        Icon::Image => {
            pen.rect(1.5, 2.5, 14.5, 13.5);
            pen.circle(5.5, 6.0, 1.3);
            pen.line(&[(1.5, 12.0), (6.0, 8.0), (9.0, 10.5), (11.0, 9.0), (14.5, 12.0)]);
        }
        Icon::File => {
            pen.closed(&[(3.0, 1.5), (10.0, 1.5), (13.0, 4.5), (13.0, 14.5), (3.0, 14.5)]);
            pen.line(&[(10.0, 1.5), (10.0, 4.5), (13.0, 4.5)]);
        }
        Icon::Plus => {
            pen.line(&[(8.0, 2.5), (8.0, 13.5)]);
            pen.line(&[(2.5, 8.0), (13.5, 8.0)]);
        }
        Icon::Expand => {
            pen.rect(2.0, 2.0, 14.0, 14.0);
            pen.line(&[(8.0, 5.0), (8.0, 11.0)]);
            pen.line(&[(5.0, 8.0), (11.0, 8.0)]);
        }
        Icon::Layout => {
            pen.rect(1.5, 2.5, 14.5, 13.5);
            pen.line(&[(6.0, 2.5), (6.0, 13.5)]);
            pen.line(&[(6.0, 8.0), (14.5, 8.0)]);
        }
        Icon::Person => {
            pen.circle(8.0, 5.0, 3.0);
            pen.arc(8.0, 15.0, 6.0, PI, 2.0 * PI);
        }
        Icon::Pin => {
            pen.closed(&[(5.5, 2.0), (10.5, 2.0), (10.0, 6.5), (12.5, 9.0), (3.5, 9.0), (6.0, 6.5)]);
            pen.line(&[(8.0, 9.0), (8.0, 14.5)]);
        }
        Icon::Clock => {
            pen.circle(8.0, 8.5, 6.0);
            pen.line(&[(8.0, 5.0), (8.0, 8.5), (10.5, 10.0)]);
        }
        Icon::ListBullet => {
            for y in [4.0, 8.0, 12.0] {
                pen.dot(2.8, y, 1.1);
                pen.line(&[(6.0, y), (14.5, y)]);
            }
        }
        Icon::ListNumber => {
            pen.line(&[(2.0, 2.8), (3.2, 2.0), (3.2, 5.6)]);
            pen.line(&[(1.8, 7.8), (3.0, 7.0), (4.2, 7.8), (1.8, 10.2), (4.4, 10.2)]);
            pen.line(&[(1.8, 12.2), (4.2, 12.2), (3.0, 13.4), (4.2, 14.6), (1.8, 14.8)]);
            for y in [4.0, 9.0, 13.5] {
                pen.line(&[(6.5, y), (14.5, y)]);
            }
        }
        Icon::AlignLeft | Icon::AlignCenter | Icon::AlignRight => {
            for (i, y) in [3.0f32, 6.3, 9.6, 12.9].iter().enumerate() {
                let w = if i % 2 == 0 { 12.5 } else { 8.0 };
                let x0 = match icon {
                    Icon::AlignLeft => 1.8,
                    Icon::AlignCenter => 8.0 - w / 2.0,
                    _ => 14.2 - w,
                };
                pen.line(&[(x0, *y), (x0 + w, *y)]);
            }
        }
        Icon::IndentMore | Icon::IndentLess => {
            for y in [2.5, 13.5] {
                pen.line(&[(1.8, y), (14.5, y)]);
            }
            for y in [6.2, 9.8] {
                pen.line(&[(7.0, y), (14.5, y)]);
            }
            if icon == Icon::IndentMore {
                pen.line(&[(1.8, 5.5), (4.6, 8.0), (1.8, 10.5)]);
            } else {
                pen.line(&[(4.6, 5.5), (1.8, 8.0), (4.6, 10.5)]);
            }
        }
        Icon::Link => {
            pen.line(&[(7.0, 9.0), (9.0, 7.0)]);
            pen.closed(&[(5.6, 7.6), (3.0, 10.2), (3.0, 12.4), (3.6, 13.0), (5.8, 13.0), (8.4, 10.4)]);
            pen.closed(&[(7.6, 5.6), (10.2, 3.0), (12.4, 3.0), (13.0, 3.6), (13.0, 5.8), (10.4, 8.4)]);
        }
        Icon::ClearFormat => {
            pen.line(&[(3.0, 3.0), (11.5, 3.0)]);
            pen.line(&[(7.2, 3.0), (5.0, 13.0)]);
            pen.line(&[(9.5, 9.0), (14.0, 13.5)]);
            pen.line(&[(14.0, 9.0), (9.5, 13.5)]);
        }
        Icon::Note => {
            pen.closed(&[(2.5, 2.5), (13.5, 2.5), (13.5, 10.0), (10.0, 13.5), (2.5, 13.5)]);
            pen.line(&[(13.5, 10.0), (10.0, 10.0), (10.0, 13.5)]);
            pen.line(&[(5.0, 6.0), (11.0, 6.0)]);
            pen.line(&[(5.0, 9.0), (8.5, 9.0)]);
        }
        Icon::AddressBook => {
            pen.rect(3.0, 1.5, 13.5, 14.5);
            pen.line(&[(1.5, 4.5), (4.5, 4.5)]);
            pen.line(&[(1.5, 8.0), (4.5, 8.0)]);
            pen.line(&[(1.5, 11.5), (4.5, 11.5)]);
            pen.circle(8.5, 6.5, 1.8);
            pen.line(&[(5.8, 11.8), (6.6, 10.0), (10.4, 10.0), (11.2, 11.8)]);
        }
        Icon::PopOut => {
            pen.line(&[(7.0, 2.5), (2.5, 2.5), (2.5, 13.5), (13.5, 13.5), (13.5, 9.0)]);
            pen.line(&[(7.5, 8.5), (13.5, 2.5)]);
            pen.line(&[(9.5, 2.5), (13.5, 2.5), (13.5, 6.5)]);
        }
        Icon::Lock => {
            // The shackle, then the body.
            pen.line(&[(5.0, 7.0), (5.0, 4.8), (5.6, 3.0), (8.0, 1.8), (10.4, 3.0), (11.0, 4.8), (11.0, 7.0)]);
            pen.closed(&[(3.0, 7.0), (13.0, 7.0), (13.0, 14.5), (3.0, 14.5)]);
            pen.line(&[(8.0, 9.8), (8.0, 11.8)]);
        }
        Icon::Tasks => {
            // Three ticked lines.
            for y in [3.5, 8.0, 12.5] {
                pen.line(&[(1.5, y), (2.7, y + 1.2), (4.8, y - 1.2)]);
                pen.line(&[(7.0, y), (14.5, y)]);
            }
        }
        Icon::Complete => {
            pen.circle(8.0, 8.0, 6.5);
            pen.line(&[(5.0, 8.2), (7.2, 10.4), (11.2, 6.0)]);
        }
        Icon::Question => {
            pen.circle(8.0, 8.0, 6.5);
            pen.line(&[(6.0, 6.3), (6.4, 5.2), (8.0, 4.7), (9.6, 5.4), (9.8, 6.8), (8.0, 8.2), (8.0, 9.4)]);
            pen.line(&[(8.0, 11.0), (8.0, 11.3)]);
        }
        Icon::Done => {
            // A tick, its short stroke down to the left of its foot.
            pen.line(&[(2.5, 8.6), (6.2, 12.3), (13.5, 3.7)]);
        }
        Icon::Video => {
            // The camera's body, then its lens.
            pen.closed(&[(1.5, 4.5), (10.5, 4.5), (10.5, 11.5), (1.5, 11.5)]);
            pen.closed(&[(10.5, 7.0), (14.5, 4.5), (14.5, 11.5), (10.5, 9.0)]);
        }
        Icon::Poll => {
            // Three bars standing, the middle one the tallest.
            pen.closed(&[(1.5, 9.0), (4.5, 9.0), (4.5, 14.5), (1.5, 14.5)]);
            pen.closed(&[(6.5, 1.5), (9.5, 1.5), (9.5, 14.5), (6.5, 14.5)]);
            pen.closed(&[(11.5, 5.0), (14.5, 5.0), (14.5, 14.5), (11.5, 14.5)]);
        }
        Icon::Silent => {
            // A bell, its clapper under it, and a line across.
            pen.line(&[(3.0, 11.5), (4.0, 10.5), (4.0, 6.5), (4.6, 4.6), (6.0, 3.4), (8.0, 3.0)]);
            pen.line(&[(13.0, 11.5), (12.0, 10.5), (12.0, 6.5), (11.4, 4.6), (10.0, 3.4), (8.0, 3.0)]);
            pen.line(&[(3.0, 11.5), (13.0, 11.5)]);
            pen.line(&[(6.6, 13.5), (7.4, 14.4), (8.6, 14.4), (9.4, 13.5)]);
            pen.line(&[(1.5, 1.5), (14.5, 14.5)]);
        }
        Icon::Threads => {
            // A speech bubble with its tail, and the edge of another behind it.
            pen.closed(&[(1.5, 5.0), (11.5, 5.0), (11.5, 12.0), (6.5, 12.0), (4.0, 14.5), (4.0, 12.0), (1.5, 12.0)]);
            pen.line(&[(4.0, 2.5), (14.5, 2.5), (14.5, 9.5)]);
        }
        Icon::Mic => {
            // The capsule, the arc under it and the stand.
            pen.closed(&[(5.8, 1.5), (10.2, 1.5), (10.2, 9.5), (5.8, 9.5)]);
            pen.arc(8.0, 8.0, 4.8, 0.0, PI);
            pen.line(&[(8.0, 12.8), (8.0, 15.0)]);
        }
        Icon::Play => pen.closed(&[(4.0, 2.0), (13.5, 8.0), (4.0, 14.0)]),
        Icon::Pause => {
            pen.closed(&[(3.0, 2.0), (6.0, 2.0), (6.0, 14.0), (3.0, 14.0)]);
            pen.closed(&[(10.0, 2.0), (13.0, 2.0), (13.0, 14.0), (10.0, 14.0)]);
        }
        Icon::RecordStop => {
            pen.circle(8.0, 8.0, 6.5);
            pen.closed(&[(5.5, 5.5), (10.5, 5.5), (10.5, 10.5), (5.5, 10.5)]);
        }
        Icon::Seal => {
            // A rosette (a circle with notches round it) and a tick inside.
            let pts: Vec<(f32, f32)> = (0..24)
                .map(|i| {
                    let a = i as f32 * PI / 12.0;
                    let r = if i % 2 == 0 { 6.8 } else { 5.8 };
                    (8.0 + r * a.cos(), 8.0 + r * a.sin())
                })
                .collect();
            pen.closed(&pts);
            pen.line(&[(5.4, 8.2), (7.2, 10.0), (10.8, 6.2)]);
        }
        Icon::Steps => {
            pen.line(&[(3.0, 4.0), (7.0, 8.0), (3.0, 12.0)]);
            pen.line(&[(8.5, 4.0), (12.5, 8.0), (8.5, 12.0)]);
        }
        Icon::PopIn => {
            pen.line(&[(7.0, 2.5), (2.5, 2.5), (2.5, 13.5), (13.5, 13.5), (13.5, 9.0)]);
            pen.line(&[(7.5, 8.5), (13.5, 2.5)]);
            pen.line(&[(7.5, 4.5), (7.5, 8.5), (11.5, 8.5)]);
        }
        Icon::Undo => {
            pen.arc(8.0, 9.0, 5.0, PI, 2.0 * PI + 0.6);
            pen.line(&[(1.0, 6.5), (3.0, 9.0), (5.5, 7.0)]);
        }
        Icon::Back => {
            pen.circle(8.0, 8.0, 6.8);
            pen.line(&[(8.0, 4.5), (4.5, 8.0), (8.0, 11.5)]);
            pen.line(&[(4.5, 8.0), (11.5, 8.0)]);
        }
        Icon::Info => {
            pen.circle(8.0, 8.0, 6.5);
            pen.line(&[(8.0, 7.0), (8.0, 11.5)]);
            pen.line(&[(8.0, 4.4), (8.0, 4.9)]);
        }
        Icon::Away | Icon::AutoReply => {
            // A door, and an arrow leaving through it.
            pen.line(&[(8.5, 5.0), (8.5, 1.5), (1.5, 1.5), (1.5, 14.5), (8.5, 14.5), (8.5, 11.0)]);
            pen.line(&[(5.0, 8.0), (14.5, 8.0)]);
            pen.line(&[(11.5, 5.0), (14.5, 8.0), (11.5, 11.0)]);
        }
        Icon::Storage => {
            // A stack of discs: flat ellipses joined at the sides.
            let ellipse = |cy: f32, a0: f32, a1: f32| -> Vec<(f32, f32)> {
                (0..=16).map(|i| a0 + (a1 - a0) * i as f32 / 16.0).map(|a| (8.0 + 5.5 * a.cos(), cy + 2.0 * a.sin())).collect()
            };
            pen.closed(&ellipse(3.5, 0.0, 2.0 * PI));
            pen.line(&[(2.5, 3.5), (2.5, 12.5)]);
            pen.line(&[(13.5, 3.5), (13.5, 12.5)]);
            pen.line(&ellipse(8.0, 0.0, PI));
            pen.line(&ellipse(12.5, 0.0, PI));
        }
        Icon::CalendarDay | Icon::CalendarWeek | Icon::CalendarWorkWeek | Icon::Vote => drawn(p, rect, Icon::ListBullet, color),
        Icon::CalendarMonth | Icon::CalendarToday | Icon::CalendarAdd => drawn(p, rect, Icon::Calendar, color),
        Icon::Calendar => {
            pen.rect(1.5, 3.0, 14.5, 14.5);
            pen.line(&[(1.5, 6.5), (14.5, 6.5)]);
            pen.line(&[(5.0, 1.5), (5.0, 4.5)]);
            pen.line(&[(11.0, 1.5), (11.0, 4.5)]);
            for (x, y) in [(5.0, 9.5), (8.0, 9.5), (11.0, 9.5), (5.0, 12.0), (8.0, 12.0)] {
                pen.line(&[(x - 0.6, y), (x + 0.6, y)]);
            }
        }
        Icon::People => {
            pen.circle(6.0, 5.5, 2.6);
            pen.arc(6.0, 14.5, 5.0, PI, 2.0 * PI);
            pen.arc(11.5, 6.0, 2.2, -PI * 0.6, PI * 0.6);
            pen.arc(11.5, 14.5, 4.0, -PI * 0.5, 0.0);
        }
        Icon::Phone => {
            pen.closed(&[
                (3.0, 2.0),
                (6.0, 2.0),
                (7.0, 5.5),
                (5.0, 7.0),
                (9.0, 11.0),
                (10.5, 9.0),
                (14.0, 10.0),
                (14.0, 13.0),
                (12.0, 14.5),
                (2.0, 4.0),
            ]);
        }
        Icon::Location => {
            pen.circle(8.0, 6.0, 2.0);
            pen.line(&[(3.6, 8.0), (8.0, 15.0), (12.4, 8.0)]);
            pen.arc(8.0, 6.0, 4.8, PI * 0.82, PI * 2.18);
        }
        Icon::Funnel => {
            pen.closed(&[(1.5, 2.5), (14.5, 2.5), (9.5, 8.5), (9.5, 14.0), (6.5, 12.5), (6.5, 8.5)]);
        }
        Icon::Print => {
            pen.rect(4.0, 1.5, 12.0, 5.5);
            pen.closed(&[(1.5, 5.5), (14.5, 5.5), (14.5, 11.5), (12.0, 11.5), (12.0, 9.5), (4.0, 9.5), (4.0, 11.5), (1.5, 11.5)]);
            pen.rect(4.0, 9.5, 12.0, 14.5);
        }
        Icon::Tag => {
            pen.closed(&[(1.5, 2.5), (8.0, 2.5), (14.5, 9.0), (9.0, 14.5), (1.5, 8.0)]);
            pen.circle(5.0, 6.0, 1.2);
        }
        Icon::Outbox => {
            pen.line(&[(1.5, 9.0), (4.0, 4.5), (5.5, 4.5)]);
            pen.line(&[(10.5, 4.5), (12.0, 4.5), (14.5, 9.0)]);
            pen.closed(&[(1.5, 9.0), (5.0, 9.0), (6.0, 11.0), (10.0, 11.0), (11.0, 9.0), (14.5, 9.0), (14.5, 13.5), (1.5, 13.5)]);
            pen.line(&[(8.0, 8.5), (8.0, 1.5)]);
            pen.line(&[(5.5, 4.0), (8.0, 1.5), (10.5, 4.0)]);
        }
        Icon::Warning => {
            pen.closed(&[(8.0, 1.5), (15.0, 14.0), (1.0, 14.0)]);
            pen.line(&[(8.0, 6.0), (8.0, 9.8)]);
            pen.filled(&[(7.3, 11.4), (8.7, 11.4), (8.7, 12.6), (7.3, 12.6)], color);
        }
        Icon::Reminder | Icon::ReminderOff => {
            // A bell, its clapper under it; struck through when silenced.
            pen.line(&[(3.0, 11.5), (4.0, 10.5), (4.0, 6.5), (4.6, 4.6), (6.0, 3.4), (8.0, 3.0)]);
            pen.line(&[(13.0, 11.5), (12.0, 10.5), (12.0, 6.5), (11.4, 4.6), (10.0, 3.4), (8.0, 3.0)]);
            pen.line(&[(3.0, 11.5), (13.0, 11.5)]);
            pen.line(&[(8.0, 2.0), (8.0, 3.0)]);
            pen.line(&[(6.6, 13.5), (7.4, 14.4), (8.6, 14.4), (9.4, 13.5)]);
            if icon == Icon::ReminderOff {
                pen.line(&[(2.0, 2.0), (14.0, 14.0)]);
            }
        }
        Icon::SpellCheck => {
            // Lines of text, and a tick in a circle beside the last one.
            pen.line(&[(1.5, 4.0), (14.5, 4.0)]);
            pen.line(&[(1.5, 7.5), (14.5, 7.5)]);
            pen.line(&[(1.5, 11.0), (7.5, 11.0)]);
            pen.circle(11.5, 11.5, 4.0);
            pen.line(&[(9.5, 11.5), (11.0, 13.0), (13.5, 10.0)]);
        }
        Icon::Language => {
            // A capital A, with a smaller letter's hook and a bar beside it.
            pen.line(&[(1.5, 14.0), (6.0, 4.0), (10.5, 14.0)]);
            pen.line(&[(3.3, 10.0), (8.7, 10.0)]);
            pen.line(&[(12.0, 3.0), (12.0, 9.0), (14.5, 9.0)]);
            pen.line(&[(11.0, 5.5), (14.5, 5.5)]);
        }
        Icon::Paste => {
            // A clipboard with a sheet on it.
            pen.rect(3.0, 3.0, 13.0, 15.0);
            pen.rect(6.0, 1.5, 10.0, 4.5);
            pen.line(&[(5.5, 8.0), (10.5, 8.0)]);
            pen.line(&[(5.5, 11.0), (10.5, 11.0)]);
        }
        Icon::Cut => {
            // Scissors: two rings and the blades crossing.
            pen.circle(4.5, 12.5, 2.3);
            pen.circle(11.5, 12.5, 2.3);
            pen.line(&[(6.0, 10.8), (12.0, 2.0)]);
            pen.line(&[(10.0, 10.8), (4.0, 2.0)]);
        }
        Icon::Copy => {
            // Two sheets, one over the other.
            pen.rect(5.5, 5.0, 14.0, 15.0);
            pen.line(&[(5.5, 2.0), (2.0, 2.0), (2.0, 11.5)]);
            pen.line(&[(2.0, 2.0), (10.5, 2.0), (10.5, 5.0)]);
        }
        Icon::Signature => {
            // A pen stroke, and the line it's signed on.
            pen.line(&[(2.0, 11.0), (4.0, 7.0), (6.0, 11.0), (8.0, 5.0), (10.0, 11.0), (12.0, 8.0), (14.0, 10.0)]);
            pen.line(&[(2.0, 14.0), (14.0, 14.0)]);
        }
        Icon::Template => {
            // A page with its corner turned, and lines of text on it.
            pen.line(&[(10.5, 2.0), (4.0, 2.0), (4.0, 14.5), (12.5, 14.5), (12.5, 4.0), (10.5, 2.0), (10.5, 4.0), (12.5, 4.0)]);
            pen.line(&[(6.0, 8.0), (10.5, 8.0)]);
            pen.line(&[(6.0, 10.0), (10.5, 10.0)]);
            pen.line(&[(6.0, 12.0), (9.0, 12.0)]);
        }
        Icon::Important => {
            // An exclamation mark.
            pen.line(&[(8.0, 2.5), (8.0, 10.5)]);
            pen.dot(8.0, 13.5, 1.1);
        }
        Icon::LowImportance => {
            // An arrow pointing down.
            pen.line(&[(8.0, 2.5), (8.0, 13.5)]);
            pen.line(&[(3.5, 9.0), (8.0, 13.5), (12.5, 9.0)]);
        }
        Icon::Rule => {
            // A line across.
            pen.line(&[(2.0, 8.0), (14.0, 8.0)]);
        }
        Icon::FontGrow => {
            // A capital A and a small arrow up.
            pen.line(&[(1.5, 13.5), (5.5, 3.5), (9.5, 13.5)]);
            pen.line(&[(3.1, 9.5), (7.9, 9.5)]);
            pen.line(&[(13.0, 3.0), (13.0, 9.0)]);
            pen.line(&[(11.0, 5.0), (13.0, 3.0), (15.0, 5.0)]);
        }
        Icon::FontShrink => {
            // A capital A and a small arrow down.
            pen.line(&[(1.5, 13.5), (5.5, 3.5), (9.5, 13.5)]);
            pen.line(&[(3.1, 9.5), (7.9, 9.5)]);
            pen.line(&[(13.0, 3.0), (13.0, 9.0)]);
            pen.line(&[(11.0, 7.0), (13.0, 9.0), (15.0, 7.0)]);
        }
        Icon::WordCount => {
            // Lines of text, and "123" as marks under them.
            pen.line(&[(2.0, 3.0), (14.0, 3.0)]);
            pen.line(&[(2.0, 6.5), (14.0, 6.5)]);
            pen.line(&[(2.0, 10.0), (8.0, 10.0)]);
            pen.dot(9.5, 13.5, 1.0);
            pen.dot(12.0, 13.5, 1.0);
            pen.dot(14.5, 13.5, 1.0);
        }
        Icon::DelayDelivery => {
            // A calendar with a clock over its corner.
            pen.rect(2.0, 3.5, 11.0, 13.5);
            pen.line(&[(2.0, 6.5), (11.0, 6.5)]);
            pen.circle(12.0, 11.5, 3.2);
            pen.line(&[(12.0, 9.8), (12.0, 11.5), (13.4, 12.4)]);
        }
        Icon::Bcc => {
            // An eye.
            pen.line(&[(1.5, 8.0), (4.0, 5.0), (8.0, 3.8), (12.0, 5.0), (14.5, 8.0), (12.0, 11.0), (8.0, 12.2), (4.0, 11.0), (1.5, 8.0)]);
            pen.circle(8.0, 8.0, 2.2);
        }
        Icon::CheckNames => {
            // A person, and a tick beside them.
            pen.circle(6.5, 5.0, 2.6);
            pen.line(&[(1.5, 14.0), (2.0, 11.0), (4.5, 9.0), (8.5, 9.0), (10.0, 10.0)]);
            pen.line(&[(10.5, 12.5), (12.0, 14.0), (15.0, 10.5)]);
        }
        Icon::Emoji => {
            // A smiling face.
            pen.circle(8.0, 8.0, 6.5);
            pen.dot(5.8, 6.3, 0.9);
            pen.dot(10.2, 6.3, 0.9);
            pen.arc(8.0, 8.4, 3.4, 0.35, std::f32::consts::PI - 0.35);
        }
        Icon::DistributionList => {
            // A person, and the lines of a list beside them.
            pen.circle(5.0, 5.0, 2.4);
            pen.arc(5.0, 14.0, 4.5, PI, 2.0 * PI);
            pen.line(&[(10.5, 5.5), (15.0, 5.5)]);
            pen.line(&[(10.5, 9.0), (15.0, 9.0)]);
            pen.line(&[(10.5, 12.5), (15.0, 12.5)]);
        }
        Icon::ContactGroup => {
            // Three people side by side, the middle one ahead.
            pen.circle(8.0, 5.0, 2.2);
            pen.arc(8.0, 14.5, 4.2, PI, 2.0 * PI);
            pen.circle(3.2, 6.5, 1.6);
            pen.arc(3.2, 13.0, 2.6, PI, PI * 1.6);
            pen.circle(12.8, 6.5, 1.6);
            pen.arc(12.8, 13.0, 2.6, PI * 1.4, 2.0 * PI);
        }
        Icon::Room => {
            // A door, its handle, and the floor.
            pen.closed(&[(4.5, 2.5), (11.5, 1.5), (11.5, 14.5), (4.5, 13.5)]);
            pen.dot(9.5, 8.0, 0.8);
            pen.line(&[(2.0, 14.5), (14.0, 14.5)]);
        }
        Icon::Equipment => {
            // A projection screen on its stand.
            pen.line(&[(1.5, 3.0), (14.5, 3.0)]);
            pen.rect(2.5, 3.0, 13.5, 10.5);
            pen.line(&[(8.0, 10.5), (8.0, 14.0)]);
            pen.line(&[(5.5, 14.0), (10.5, 14.0)]);
        }
        Icon::SharedMailbox => {
            // Two envelopes, one behind the other.
            pen.line(&[(4.0, 3.5), (4.0, 2.5), (15.0, 2.5), (15.0, 10.5), (14.0, 10.5)]);
            pen.rect(1.5, 5.0, 12.5, 13.5);
            pen.line(&[(1.5, 5.5), (7.0, 9.5), (12.5, 5.5)]);
        }
        Icon::PublicFolder => {
            // A folder with an envelope over its corner.
            pen.line(&[(7.0, 13.5), (1.5, 13.5), (1.5, 3.0), (6.0, 3.0), (7.5, 4.8), (14.5, 4.8), (14.5, 8.0)]);
            pen.rect(8.5, 9.5, 15.0, 14.5);
            pen.line(&[(8.5, 10.0), (11.75, 12.2), (15.0, 10.0)]);
        }
        Icon::Group365 => {
            // A community: one person ahead, two behind.
            pen.circle(8.0, 4.0, 2.0);
            pen.circle(3.5, 7.5, 1.7);
            pen.circle(12.5, 7.5, 1.7);
            pen.arc(8.0, 15.0, 4.5, PI, 2.0 * PI);
            pen.line(&[(1.0, 13.0), (1.5, 11.0), (3.5, 10.0), (5.0, 10.5)]);
            pen.line(&[(15.0, 13.0), (14.5, 11.0), (12.5, 10.0), (11.0, 10.5)]);
        }
        Icon::Ignore => {
            // An envelope with a cross over its corner.
            pen.line(&[(8.0, 4.0), (1.5, 4.0), (1.5, 13.5), (14.5, 13.5), (14.5, 9.0)]);
            pen.line(&[(1.5, 4.5), (7.0, 8.5), (8.5, 7.5)]);
            pen.line(&[(10.5, 1.5), (14.5, 5.5)]);
            pen.line(&[(14.5, 1.5), (10.5, 5.5)]);
        }
        Icon::MailRules => {
            // An envelope with a cog over its corner.
            pen.line(&[(8.0, 4.0), (1.5, 4.0), (1.5, 13.5), (14.5, 13.5), (14.5, 9.0)]);
            pen.line(&[(1.5, 4.5), (7.0, 8.5), (8.5, 7.5)]);
            pen.circle(12.5, 3.5, 2.5);
            pen.circle(12.5, 3.5, 0.8);
        }
        Icon::Sparkle => {
            // A four-pointed star, a small one beside it.
            pen.closed(&[(7.0, 2.0), (8.5, 6.5), (13.0, 8.0), (8.5, 9.5), (7.0, 14.0), (5.5, 9.5), (1.0, 8.0), (5.5, 6.5)]);
            pen.line(&[(12.5, 1.5), (12.5, 4.5)]);
            pen.line(&[(11.0, 3.0), (14.0, 3.0)]);
        }
        Icon::Conversations => {
            // A round bubble with its tail at the bottom left, two lines of text in it.
            pen.arc(8.0, 7.5, 6.0, PI * 0.75, PI * 2.75);
            pen.line(&[(3.8, 11.7), (2.0, 14.5), (5.6, 13.4)]);
            pen.line(&[(5.5, 6.5), (10.5, 6.5)]);
            pen.line(&[(5.5, 9.0), (8.5, 9.0)]);
        }
        Icon::Teams => {
            // Two people, and a bubble before the second.
            pen.circle(5.5, 4.5, 2.5);
            pen.line(&[(1.5, 13.0), (1.5, 10.5), (3.0, 9.0), (7.5, 9.0)]);
            pen.circle(11.5, 5.0, 1.8);
            pen.arc(11.0, 11.5, 3.5, PI * 0.75, PI * 2.75);
            pen.line(&[(8.6, 14.0), (8.0, 15.5), (10.0, 14.9)]);
        }
        Icon::Talk => {
            // A round bubble and, behind it to the right, the edge of a second one.
            pen.arc(6.5, 7.5, 5.0, PI * 0.75, PI * 2.75);
            pen.line(&[(3.0, 11.0), (1.5, 13.5), (4.5, 12.6)]);
            pen.line(&[(10.5, 3.2), (11.5, 2.5), (14.5, 5.5), (14.5, 11.0), (12.5, 13.5), (13.5, 14.8), (10.5, 13.2)]);
        }
        Icon::Webex => {
            // A round bubble with its tail at the bottom left, nothing in it.
            pen.arc(8.0, 7.5, 6.0, PI * 0.75, PI * 2.75);
            pen.line(&[(3.8, 11.7), (2.0, 14.5), (5.6, 13.4)]);
        }
        Icon::Rename => {
            // A text cursor, its serifs, between a box's two halves.
            pen.line(&[(6.5, 1.5), (9.5, 1.5)]);
            pen.line(&[(8.0, 1.5), (8.0, 14.5)]);
            pen.line(&[(6.5, 14.5), (9.5, 14.5)]);
            pen.line(&[(6.0, 4.0), (2.5, 4.0), (1.5, 5.0), (1.5, 11.0), (2.5, 12.0), (6.0, 12.0)]);
            pen.line(&[(10.0, 4.0), (13.5, 4.0), (14.5, 5.0), (14.5, 11.0), (13.5, 12.0), (10.0, 12.0)]);
        }
        Icon::Color => {
            // A palette with its thumb hole, and three dabs of paint.
            pen.arc(8.0, 8.0, 6.5, PI * 0.35, PI * 2.05);
            pen.line(&[(13.6, 11.2), (11.0, 10.5), (10.0, 12.0), (10.5, 14.2)]);
            pen.circle(5.0, 6.5, 0.9);
            pen.circle(8.0, 4.5, 0.9);
            pen.circle(11.0, 6.5, 0.9);
        }
        Icon::Edit => {
            // A pencil leaning right: its body, the band at its top, its point at the bottom left.
            pen.line(&[(10.5, 2.5), (13.5, 5.5), (5.0, 14.0), (1.5, 14.5), (2.0, 11.0), (10.5, 2.5)]);
            pen.line(&[(9.0, 4.0), (12.0, 7.0)]);
        }
        Icon::SelectAll => {
            // A rounded square with a tick, and an offset outline behind at the bottom right.
            pen.closed(&[(4.4, 2.4), (11.6, 2.4), (13.6, 4.4), (13.6, 11.6), (11.6, 13.6), (4.4, 13.6), (2.4, 11.6), (2.4, 4.4)]);
            pen.line(&[(5.6, 7.8), (7.6, 9.8), (11.0, 5.4)]);
            pen.line(&[(4.6, 13.9), (10.0, 13.9), (13.9, 10.0), (13.9, 6.4)]);
        }
        Icon::Replace => {
            // An arrow to the right over one to the left.
            pen.line(&[(3.0, 5.5), (13.0, 5.5)]);
            pen.line(&[(10.5, 3.0), (13.0, 5.5), (10.5, 8.0)]);
            pen.line(&[(13.0, 10.5), (3.0, 10.5)]);
            pen.line(&[(5.5, 8.0), (3.0, 10.5), (5.5, 13.0)]);
        }
        Icon::LinkEdit => {
            // A chain link, and a small pencil (as Icon::Edit's) at the bottom right.
            pen.line(&[(5.5, 7.5), (7.0, 6.0)]);
            pen.closed(&[(4.4, 6.2), (2.5, 8.1), (2.5, 9.8), (3.0, 10.3), (4.7, 10.3), (6.6, 8.4)]);
            pen.closed(&[(6.2, 4.4), (8.1, 2.5), (9.8, 2.5), (10.3, 3.0), (10.3, 4.7), (8.4, 6.6)]);
            pen.line(&[(11.0, 8.8), (13.2, 11.0), (9.6, 14.6), (7.4, 14.6), (7.8, 12.4), (11.0, 8.8)]);
            pen.line(&[(10.2, 9.6), (12.4, 11.8)]);
        }
        Icon::LinkDismiss => {
            // A chain link, and a cross at its top right.
            pen.line(&[(7.0, 9.0), (9.0, 7.0)]);
            pen.closed(&[(5.6, 7.6), (3.0, 10.2), (3.0, 12.4), (3.6, 13.0), (5.8, 13.0), (8.4, 10.4)]);
            pen.closed(&[(7.6, 5.6), (10.2, 3.0), (12.4, 3.0), (13.0, 3.6), (13.0, 5.8), (10.4, 8.4)]);
            pen.line(&[(11.5, 10.5), (14.5, 13.5)]);
            pen.line(&[(14.5, 10.5), (11.5, 13.5)]);
        }
        Icon::BookAdd => {
            // An open book, and a plus at its top right corner.
            pen.line(&[(3.0, 4.0), (8.0, 2.5), (13.0, 4.0), (13.0, 13.0), (8.0, 11.5), (3.0, 13.0), (3.0, 4.0)]);
            pen.line(&[(8.0, 2.5), (8.0, 11.5)]);
            pen.line(&[(13.5, 1.5), (13.5, 5.5)]);
            pen.line(&[(11.5, 3.5), (15.5, 3.5)]);
        }
        Icon::NotDelivered => {
            // An envelope, and an alert sign at its top right.
            pen.line(&[(9.0, 4.0), (1.5, 4.0), (1.5, 13.5), (14.5, 13.5), (14.5, 10.0)]);
            pen.line(&[(1.5, 4.5), (8.0, 9.0), (10.0, 7.8)]);
            pen.circle(12.5, 4.0, 3.2);
            pen.line(&[(12.5, 2.6), (12.5, 4.4)]);
            pen.dot(12.5, 5.6, 0.5);
        }
        Icon::Delayed => {
            // An envelope, and a clock at its top right.
            pen.line(&[(9.0, 4.0), (1.5, 4.0), (1.5, 13.5), (14.5, 13.5), (14.5, 10.0)]);
            pen.line(&[(1.5, 4.5), (8.0, 9.0), (10.0, 7.8)]);
            pen.circle(12.5, 4.0, 3.2);
            pen.line(&[(12.5, 2.4), (12.5, 4.0), (13.8, 4.0)]);
        }
        Icon::Delivered => {
            // An envelope, and a check mark at its top right.
            pen.line(&[(9.0, 4.0), (1.5, 4.0), (1.5, 13.5), (14.5, 13.5), (14.5, 10.0)]);
            pen.line(&[(1.5, 4.5), (8.0, 9.0), (10.0, 7.8)]);
            pen.circle(12.5, 4.0, 3.2);
            pen.line(&[(11.0, 4.2), (12.1, 5.2), (14.0, 3.0)]);
        }
        Icon::Recall => {
            // An envelope, and a rewind arrow at its top right.
            pen.line(&[(9.0, 4.0), (1.5, 4.0), (1.5, 13.5), (14.5, 13.5), (14.5, 10.0)]);
            pen.line(&[(1.5, 4.5), (8.0, 9.0), (10.0, 7.8)]);
            pen.line(&[(15.0, 2.0), (11.5, 4.0), (15.0, 6.0), (15.0, 2.0)]);
            pen.line(&[(11.5, 2.0), (8.5, 4.0), (11.5, 6.0), (11.5, 2.0)]);
        }
        Icon::MeetingAccepted => {
            // A calendar, and a check mark at its bottom right.
            pen.line(&[(8.0, 14.5), (2.0, 14.5), (2.0, 3.0), (14.0, 3.0), (14.0, 8.0)]);
            pen.line(&[(2.0, 6.5), (14.0, 6.5)]);
            pen.circle(11.5, 11.5, 3.5);
            pen.line(&[(9.8, 11.6), (11.1, 12.9), (13.3, 10.3)]);
        }
        Icon::MeetingTentative => {
            // A calendar, and a question mark at its bottom right.
            pen.line(&[(8.0, 14.5), (2.0, 14.5), (2.0, 3.0), (14.0, 3.0), (14.0, 8.0)]);
            pen.line(&[(2.0, 6.5), (14.0, 6.5)]);
            pen.circle(11.5, 11.5, 3.5);
            pen.arc(11.5, 10.6, 1.0, -PI, 0.5 * PI);
            pen.line(&[(11.5, 11.6), (11.5, 12.2)]);
            pen.dot(11.5, 13.2, 0.4);
        }
        Icon::MeetingDeclined => {
            // A calendar, and a cross at its bottom right.
            pen.line(&[(8.0, 14.5), (2.0, 14.5), (2.0, 3.0), (14.0, 3.0), (14.0, 8.0)]);
            pen.line(&[(2.0, 6.5), (14.0, 6.5)]);
            pen.circle(11.5, 11.5, 3.5);
            pen.line(&[(10.2, 10.2), (12.8, 12.8)]);
            pen.line(&[(12.8, 10.2), (10.2, 12.8)]);
        }
        Icon::MeetingCanceled => {
            // A calendar, and an alert sign at its bottom right.
            pen.line(&[(8.0, 14.5), (2.0, 14.5), (2.0, 3.0), (14.0, 3.0), (14.0, 8.0)]);
            pen.line(&[(2.0, 6.5), (14.0, 6.5)]);
            pen.circle(11.5, 11.5, 3.5);
            pen.line(&[(11.5, 9.8), (11.5, 11.8)]);
            pen.dot(11.5, 13.0, 0.5);
        }
        Icon::Minimize => pen.line(&[(3.0, 8.0), (13.0, 8.0)]),
        Icon::Maximize => pen.rect(3.0, 3.0, 13.0, 13.0),
        Icon::Restore => {
            // A square in front, and the corner of the one behind it.
            pen.rect(3.0, 5.0, 11.0, 13.0);
            pen.line(&[(5.0, 5.0), (5.0, 3.0), (13.0, 3.0), (13.0, 11.0), (11.0, 11.0)]);
        }
        Icon::FilePdf | Icon::FileText | Icon::FileSheet => {
            // A page, with lines (a table's cells for a spreadsheet, a band for a PDF).
            pen.closed(&[(3.0, 1.5), (10.0, 1.5), (13.0, 4.5), (13.0, 14.5), (3.0, 14.5)]);
            match icon {
                Icon::FilePdf => pen.rect(5.0, 8.5, 11.0, 12.0),
                Icon::FileSheet => {
                    pen.rect(5.0, 7.0, 11.0, 12.0);
                    pen.line(&[(8.0, 7.0), (8.0, 12.0)]);
                    pen.line(&[(5.0, 9.5), (11.0, 9.5)]);
                }
                _ => [7.0, 9.5, 12.0].into_iter().for_each(|y| pen.line(&[(5.0, y), (11.0, y)])),
            }
        }
        Icon::FileSlides => {
            pen.rect(1.5, 3.0, 14.5, 13.0);
            pen.line(&[(4.0, 6.5), (12.0, 6.5)]);
            pen.line(&[(4.0, 9.5), (9.0, 9.5)]);
        }
        Icon::FileArchive => {
            pen.closed(&[(1.5, 3.0), (6.0, 3.0), (7.5, 4.8), (14.5, 4.8), (14.5, 13.5), (1.5, 13.5)]);
            pen.line(&[(10.5, 4.8), (10.5, 9.5)]);
            pen.rect(9.5, 9.5, 11.5, 12.0);
        }
        Icon::FileSound => {
            pen.line(&[(6.0, 12.5), (6.0, 3.5), (12.5, 2.0), (12.5, 11.0)]);
            pen.circle(4.3, 12.5, 1.7);
            pen.circle(10.8, 11.0, 1.7);
        }
        Icon::FolderOpen => {
            pen.line(&[(13.0, 7.0), (13.0, 4.8), (7.5, 4.8), (6.0, 3.0), (1.5, 3.0), (1.5, 13.0)]);
            pen.closed(&[(4.0, 7.0), (15.0, 7.0), (12.5, 13.5), (1.5, 13.5)]);
        }
    }
}
