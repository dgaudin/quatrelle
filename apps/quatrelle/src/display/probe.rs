// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether a Wayland compositor scales its screens, read once at start.
//!
//! A window on XWayland is drawn at scale 1 and stretched by the compositor on a scaled screen,
//! which blurs its text (issue #4). The probe connects to the compositor, reads each `wl_output`
//! (integer scale, current mode, transform) and its `xdg-output` logical size, and says whether
//! any screen is scaled. It is bounded: at most [`MAX_OUTPUTS`] screens are read, on a thread of
//! its own that the start waits [`WAIT`] for; with no answer, an error or no compositor, the
//! caller keeps what it did before.

use std::sync::mpsc;
use std::time::Duration;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_output::{self, Transform, WlOutput};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};

/// Screens read at most; the others are ignored.
pub const MAX_OUTPUTS: usize = 16;
/// How long the start waits for the probe.
pub const WAIT: Duration = Duration::from_millis(500);

/// What one screen says about itself.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Output {
    /// `wl_output.scale` (1 when the compositor never said).
    pub scale: i32,
    /// The current mode's size in pixels, as the screen's panel has it.
    pub mode: Option<(i32, i32)>,
    /// The screen is turned by 90 or 270 degrees: its mode's width and height are swapped.
    pub rotated: bool,
    /// `zxdg_output_v1.logical_size`, when the compositor has that protocol.
    pub logical: Option<(i32, i32)>,
}

/// Whether any of the first [`MAX_OUTPUTS`] screens is scaled: an integer scale above 1, or a
/// logical size that differs from the mode (rotation allowed for) by more than a pixel of rounding.
pub fn is_scaled(outputs: &[Output]) -> bool {
    outputs.iter().take(MAX_OUTPUTS).any(|o| {
        if o.scale > 1 {
            return true;
        }
        let (Some((mw, mh)), Some((lw, lh))) = (o.mode, o.logical) else { return false };
        let (mw, mh) = if o.rotated { (mh, mw) } else { (mw, mh) };
        mw.abs_diff(lw) > 1 || mh.abs_diff(lh) > 1
    })
}

/// The screens as the compositor describes them; `None` with no compositor, an error or no answer
/// within [`WAIT`] (the thread is then left to end by itself).
pub fn read_outputs() -> Option<Vec<Output>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("wayland-probe".into())
        .spawn(move || {
            // Third-party code on hostile-ish input: a panic is "no answer".
            let read = std::panic::catch_unwind(read_now).ok().flatten();
            let _ = tx.send(read);
        })
        .ok()?;
    rx.recv_timeout(WAIT).ok().flatten()
}

/// Whether the screens are scaled; `false` when they can't be read.
pub fn screens_scaled() -> bool {
    read_outputs().is_some_and(|o| is_scaled(&o))
}

struct State {
    outputs: Vec<Output>,
}

fn read_now() -> Option<Vec<Output>> {
    let conn = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
    let qh = queue.handle();
    let mut state = State { outputs: Vec::new() };
    let wanted: Vec<(u32, u32)> = globals
        .contents()
        .with_list(|list| list.iter().filter(|g| g.interface == "wl_output").take(MAX_OUTPUTS).map(|g| (g.name, g.version)).collect());
    let manager: Option<ZxdgOutputManagerV1> = globals.bind(&qh, 1..=3, ()).ok();
    for (i, (name, version)) in wanted.iter().enumerate() {
        state.outputs.push(Output { scale: 1, ..Output::default() });
        let output: WlOutput = globals.registry().bind(*name, (*version).min(4), &qh, i);
        if let Some(m) = &manager {
            m.get_xdg_output(&output, &qh, i);
        }
    }
    // One trip for the outputs' events, one more for what the xdg-outputs answer to them.
    queue.roundtrip(&mut state).ok()?;
    queue.roundtrip(&mut state).ok()?;
    Some(state.outputs)
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZxdgOutputManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZxdgOutputManagerV1,
        _: <ZxdgOutputManagerV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlOutput, usize> for State {
    fn event(state: &mut Self, _: &WlOutput, event: wl_output::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let Some(out) = state.outputs.get_mut(*index) else { return };
        match event {
            wl_output::Event::Scale { factor } => out.scale = factor,
            wl_output::Event::Geometry { transform, .. } => {
                out.rotated = matches!(transform, WEnum::Value(Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270));
            }
            wl_output::Event::Mode { flags, width, height, .. } => {
                if matches!(flags, WEnum::Value(f) if f.contains(wl_output::Mode::Current)) {
                    out.mode = Some((width, height));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, usize> for State {
    fn event(state: &mut Self, _: &ZxdgOutputV1, event: zxdg_output_v1::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let (Some(out), zxdg_output_v1::Event::LogicalSize { width, height }) = (state.outputs.get_mut(*index), event) {
            out.logical = Some((width, height));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(scale: i32, mode: Option<(i32, i32)>, rotated: bool, logical: Option<(i32, i32)>) -> Output {
        Output { scale, mode, rotated, logical }
    }

    #[test]
    fn an_unscaled_screen_is_not_scaled() {
        assert!(!is_scaled(&[out(1, Some((1920, 1080)), false, Some((1920, 1080)))]));
        assert!(!is_scaled(&[]));
    }

    #[test]
    fn an_integer_scale_above_one_is_scaled() {
        assert!(is_scaled(&[out(2, Some((3840, 2160)), false, Some((1920, 1080)))]));
        assert!(is_scaled(&[out(2, None, false, None)]));
    }

    #[test]
    fn a_fractional_scale_shows_in_the_logical_size() {
        assert!(is_scaled(&[out(1, Some((2560, 1440)), false, Some((1707, 960)))]));
        // A pixel of rounding is not a scale.
        assert!(!is_scaled(&[out(1, Some((1920, 1080)), false, Some((1921, 1079)))]));
    }

    #[test]
    fn a_turned_screen_is_not_scaled_by_it() {
        assert!(!is_scaled(&[out(1, Some((1920, 1080)), true, Some((1080, 1920)))]));
        assert!(is_scaled(&[out(1, Some((2560, 1440)), true, Some((960, 1707)))]));
        // Turned without the swap being allowed for would look scaled.
        assert!(is_scaled(&[out(1, Some((1920, 1080)), false, Some((1080, 1920)))]));
    }

    #[test]
    fn without_a_logical_size_only_the_integer_scale_counts() {
        assert!(!is_scaled(&[out(1, Some((2560, 1440)), false, None)]));
        assert!(!is_scaled(&[out(1, None, false, Some((1707, 960)))]));
    }

    #[test]
    fn only_the_first_sixteen_screens_are_read() {
        let plain = out(1, Some((1920, 1080)), false, Some((1920, 1080)));
        let scaled = out(2, None, false, None);
        let mut sixteen = vec![plain.clone(); MAX_OUTPUTS];
        sixteen.push(scaled.clone());
        assert!(!is_scaled(&sixteen), "the 17th is not read");
        sixteen[MAX_OUTPUTS - 1] = scaled;
        assert!(is_scaled(&sixteen), "the 16th is");
    }

    /// Against the running compositor, if any: `cargo test -p quatrelle probe_the_session -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a Wayland session"]
    fn probe_the_session() {
        let outputs = read_outputs();
        eprintln!("{outputs:?} -> scaled: {}", outputs.as_deref().is_some_and(is_scaled));
    }
}
