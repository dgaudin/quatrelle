// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The print page in a window of its own, beside the form it prints.

use super::*;
use crate::app::{at_zoom, forget_open, guarded_window};

impl MailApp {
    /// The print page in a window of its own, beside the form it prints.
    pub(crate) fn print_window(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let Some(mut page) = self.ui.print_page.take_if(|p| p.at == Place::Apart) else { return };
        let id = egui::ViewportId::from_hash_of("print-window");
        let zoom = ctx.zoom_factor();
        let mut builder = crate::os_window().with_title(crate::window_title(tl!("Print"))).with_min_inner_size(at_zoom([420.0, 360.0], zoom));
        if first_frame(ctx, id) {
            builder = match self.ui.places.get("print") {
                Some(p) => p.apply(builder, zoom),
                None => builder.with_inner_size(at_zoom([940.0, 740.0], zoom)),
            };
        }
        let mut caught = None;
        let (session, places, t) = (&self.session, &mut self.ui.places, self.ui.tokens);
        let close = ctx.show_viewport_immediate(id, builder, |ui, _| {
            guarded_window(&mut caught, &ui.ctx().clone(), || {
                let mut place = places.get("print").copied();
                after_open(ui, place);
                WindowPlace::note(&mut place, ui);
                if let Some(p) = place {
                    places.insert("print".into(), p);
                }
                crate::panes::print::show(ui, session, &mut page, &t, acts);
                ui.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape))
            })
        });
        page.closing |= close.unwrap_or(false);
        if page.closing {
            forget_open(ctx, id);
        }
        self.ui.print_page = Some(page);
        self.window_drawn(ctx, caught);
    }
}
