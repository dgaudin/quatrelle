// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the message list costs a frame over a folder of 200,000 messages (`MC_PER` for another
//! size), still and scrolled, in cards and as a table. An ignored test, run by hand:
//!
//! ```text
//! cargo test -p quatrelle-ui-egui --release --lib list_big -- --ignored --nocapture
//! ```

use std::time::{Duration, Instant};

use super::*;

/// The middle of `times`, and what 99 in 100 keep to, in milliseconds.
fn said(mut times: Vec<Duration>) -> String {
    times.sort();
    let at = |pct: usize| times.get(times.len().saturating_sub(1) * pct / 100).copied().unwrap_or_default().as_secs_f64() * 1000.0;
    format!("p50 {:.2} ms, p99 {:.2} ms", at(50), at(99))
}

/// 300 frames still, then 600 with the wheel turned a screenful each, the list under the pointer.
fn frames(ctx: &egui::Context, a: &mut MailApp, what: &str) {
    let list = egui::pos2(500.0, 400.0);
    for _ in 0..10 {
        frame(ctx, a, vec![Event::PointerMoved(list)]);
    }
    let mut run = |n: usize, wheel: f32| {
        let mut times = Vec::with_capacity(n);
        for _ in 0..n {
            let turned = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -wheel),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: Modifiers::NONE,
            };
            let events = if wheel > 0.0 { vec![turned] } else { vec![] };
            let at = Instant::now();
            frame(ctx, a, events);
            times.push(at.elapsed());
        }
        said(times)
    };
    println!("{what}: still {}; scrolled {}", run(300, 0.0), run(600, 700.0));
}

#[test]
#[ignore]
fn the_list_over_a_big_folder() {
    let per: u32 = std::env::var("MC_PER").ok().and_then(|v| v.parse().ok()).unwrap_or(200_000);
    let (mut a, dir) = app_big("list-big", 1, per);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let account = a.session.accounts[0].config.id.clone();
    let at = Instant::now();
    a.run("folder.open", json!({"account": account, "folder": "INBOX"}));
    println!("{} messages opened in {:?}", a.session.list.len(), at.elapsed());
    let at = Instant::now();
    a.session.run("view.reverseSort", &json!({"on": false})).unwrap();
    println!("the list built again in {:?}", at.elapsed());
    for layout in ["cards", "table"] {
        a.run("view.listLayout", json!({"value": layout}));
        frames(&ctx, &mut a, layout);
    }
    // The same with rules that change how rows look, and columns added.
    let rule = |k: u8| json!({"name": format!("Rule {k}"), "conditions": [{"if": "subject", "value": format!("{k}")}], "look": {"color": k, "fill": k, "italic": true}});
    a.session.run("view.formatting", &json!({"rules": (0..6).map(rule).collect::<Vec<_>>()})).unwrap();
    for column in ["to", "folder", "due"] {
        a.session.run("view.column", &json!({"name": column, "on": true})).unwrap();
    }
    for layout in ["cards", "table"] {
        a.run("view.listLayout", json!({"value": layout}));
        frames(&ctx, &mut a, &format!("{layout} with rules and columns"));
    }
    let _ = std::fs::remove_dir_all(dir);
}
