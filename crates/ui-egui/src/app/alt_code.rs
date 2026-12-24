// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Alt+numpad character codes on Windows (issue #23): hold Alt, type a code on the numeric
//! keypad, let go of Alt, and its character is typed (`0201` → É), in any text. Windows types
//! the character as Alt is let go, in its keyboard layout's code pages, and the window library
//! hands it on (storytold/winit W36; before it the character was dropped, and Quatrelle typed one
//! itself from code-page tables of its own, which would now type it twice). What's done here is
//! keep the code's digits from being anything else: with Alt held they'd be keys of their own.

/// A code another key ended, while Alt is still held.
const INTERRUPTED: &str = "-";

/// A window's code: the digits typed so far with Alt held, and the digit keys down now (one bit
/// each), whose repeats add nothing.
#[derive(Clone, Default)]
struct Typed {
    code: String,
    held: u16,
}

/// Where a window's [`Typed`] is kept.
fn typed(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique("alt-code").with(viewport)
}

/// Run on a window's input before egui reads it: digits typed with Alt alone held are taken out
/// and collected, and the code ends as Alt is let go (Windows types its character then). egui
/// doesn't tell the keypad's digits from the top row's, so those compose a code too (with Alt
/// alone they do nothing else). Any other key, or the window losing focus, drops a half-typed code.
pub fn alt_codes(ctx: &egui::Context, raw: &mut egui::RawInput) {
    use egui::Key;
    let id = typed(raw.viewport_id);
    let Typed { mut code, mut held } = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let alt_only = |m: &egui::Modifiers| m.alt && !m.ctrl && !m.shift && !m.command && !m.mac_cmd;
    let digit = |k: Key| match k {
        Key::Num0 => Some(0u8),
        Key::Num1 => Some(1),
        Key::Num2 => Some(2),
        Key::Num3 => Some(3),
        Key::Num4 => Some(4),
        Key::Num5 => Some(5),
        Key::Num6 => Some(6),
        Key::Num7 => Some(7),
        Key::Num8 => Some(8),
        Key::Num9 => Some(9),
        _ => None,
    };
    let bit = |d: u8| 1u16.checked_shl(u32::from(d)).unwrap_or(0);
    let mut out = Vec::with_capacity(raw.events.len());
    // A digit taken out just before: the text egui-winit sends right after its key is its own.
    let mut took_digit = false;
    let events = std::mem::take(&mut raw.events);
    for e in events {
        let after_digit = std::mem::take(&mut took_digit);
        match &e {
            egui::Event::Key { key, pressed, repeat, modifiers, .. } if alt_only(modifiers) && digit(*key).is_some() => {
                took_digit = *pressed;
                // Alt let go after it is the character's, not the ribbon's letters'.
                super::keys::key_tips::alt_used(ctx, raw.viewport_id);
                let Some(d) = digit(*key) else { continue };
                // A held digit's repeat adds nothing (as on Windows): egui-winit sends it as
                // another press, so a press counts only after its key was let go. Codes past
                // seven digits name nothing, so collecting stops.
                let again = held & bit(d) != 0;
                if *pressed {
                    held |= bit(d);
                } else {
                    held &= !bit(d);
                }
                if *pressed && !again && !*repeat && code.len() < 8 && code != INTERRUPTED {
                    code.push(char::from(b'0'.saturating_add(d)));
                }
            }
            // A digit let go after Alt: it's down no more.
            egui::Event::Key { key, pressed: false, .. } if digit(*key).is_some() => {
                if let Some(d) = digit(*key) {
                    held &= !bit(d);
                }
                out.push(e);
            }
            // Its digits' text, where a platform sends it with Alt held: never typed as digits,
            // also after another key ended the code.
            egui::Event::Text(t)
                if (after_digit || (!code.is_empty() && code != INTERRUPTED)) && !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) => {}
            // Alt let go: the code is done, its character Windows' to type (it comes next, as
            // text; typed here as well, it came twice).
            egui::Event::ModifiersChanged(m) if !m.alt && !code.is_empty() => {
                code.clear();
                out.push(e);
            }
            // Another key with Alt held ends the code unfinished, and nothing more is typed
            // until Alt is let go (as on Windows); without Alt, there's nothing to end.
            egui::Event::Key { pressed: true, modifiers, .. } => {
                code = if modifiers.alt { INTERRUPTED.to_string() } else { String::new() };
                out.push(e);
            }
            egui::Event::WindowFocused(false) => {
                code.clear();
                held = 0;
                out.push(e);
            }
            _ => out.push(e),
        }
    }
    raw.events = out;
    ctx.data_mut(|d| d.insert_temp(id, Typed { code, held }));
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers};

    /// One window's input through the Alt codes.
    fn through(ctx: &egui::Context, events: Vec<Event>) -> Vec<Event> {
        let mut raw = egui::RawInput { events, ..Default::default() };
        super::alt_codes(ctx, &mut raw);
        raw.events
    }

    fn key(k: Key, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key { key: k, physical_key: Some(k), pressed, repeat: false, modifiers }
    }

    /// Alt held, each digit pressed (with the text a platform may send with it) and let go, Alt
    /// let go, then the character Windows types as the window library hands it on
    /// (storytold/winit W36): `typed`, none for a code Windows types nothing for.
    fn code(digits: &str, typed: Option<&str>, with_text: bool) -> Vec<Event> {
        let mut v = vec![Event::ModifiersChanged(Modifiers::ALT)];
        for d in digits.chars() {
            let Some(k) = Key::from_name(&d.to_string()) else { continue };
            v.push(key(k, true, Modifiers::ALT));
            if with_text {
                v.push(Event::Text(d.to_string()));
            }
            v.push(key(k, false, Modifiers::ALT));
        }
        v.push(Event::ModifiersChanged(Modifiers::NONE));
        v.extend(typed.map(|t| Event::Text(t.to_string())));
        v
    }

    fn texts(events: &[Event]) -> String {
        events.iter().filter_map(|e| if let Event::Text(t) = e { Some(t.as_str()) } else { None }).collect()
    }

    /// Each code's character comes once, as Windows types it (typed here as well, it came
    /// twice); the digits never reach the text as digits, nor as keys, even when sent as text.
    #[test]
    fn a_code_types_its_character_once_and_not_its_digits() {
        let ctx = egui::Context::default();
        for (digits, want) in [("0201", "É"), ("0200", "È"), ("0199", "Ç"), ("0128", "€"), ("130", "é"), ("0048", "0")] {
            for with_text in [false, true] {
                let out = through(&ctx, code(digits, Some(want), with_text));
                assert_eq!(texts(&out), want, "Alt+{digits}");
                assert!(!out.iter().any(|e| matches!(e, Event::Key { key: Key::Num0 | Key::Num1 | Key::Num2, .. })), "Alt+{digits}: {out:?}");
            }
        }
    }

    /// A digit held down: egui-winit sends its repeats as more presses, with `repeat: false` and
    /// their text, also in later frames; none of them reaches the text.
    #[test]
    fn a_held_digits_repeats_type_nothing() {
        let ctx = egui::Context::default();
        let two = |pressed| key(Key::Num2, pressed, Modifiers::ALT);
        let mut held = vec![Event::ModifiersChanged(Modifiers::ALT), key(Key::Num0, true, Modifiers::ALT), key(Key::Num0, false, Modifiers::ALT)];
        for _ in 0..3 {
            held.extend([two(true), Event::Text("2".into())]);
        }
        let out = through(&ctx, held);
        assert_eq!(texts(&out), "", "{out:?}");
        // More repeats in the next frame, then the 2 let go, the 0 and the 1, Alt let go.
        let mut rest = vec![two(true), Event::Text("2".into()), two(false)];
        rest.extend(code("01", Some("É"), true).into_iter().skip(1));
        assert_eq!(texts(&through(&ctx, rest)), "É");
        assert_eq!(texts(&through(&ctx, code("0233", Some("é"), true))), "é");
    }

    /// A code Windows types nothing for (0, a control character, one too long) types nothing:
    /// its digits are taken out all the same.
    #[test]
    fn a_code_naming_nothing_types_nothing() {
        let ctx = egui::Context::default();
        for digits in ["0", "0000", "0009", "0127", "99999999", "123456789012"] {
            let out = through(&ctx, code(digits, None, true));
            assert_eq!(texts(&out), "", "Alt+{digits}");
        }
    }

    /// AltGr on a layout that has it (French AZERTY): winit clears both Ctrl and Alt while the
    /// right Alt is held (`get_agnostic_mods`), so AltGr+0 (@) and AltGr+2 (~) arrive with no
    /// modifier at all, and go through as they came, around a code typed with the left Alt.
    #[test]
    fn altgr_on_azerty_is_left_alone() {
        let ctx = egui::Context::default();
        let none = Modifiers::NONE;
        let at = vec![key(Key::Num0, true, none), Event::Text("@".into()), key(Key::Num0, false, none)];
        let tilde = vec![key(Key::Num2, true, none), Event::Text("~".into()), key(Key::Num2, false, none)];
        assert_eq!(through(&ctx, at.clone()), at);
        assert_eq!(texts(&through(&ctx, [at.clone(), code("0201", Some("É"), true), tilde.clone()].concat())), "@É~");
        assert_eq!(through(&ctx, tilde.clone()), tilde);
    }

    /// Alt alone, and Alt with a letter (a menu's key), go on as they came; Ctrl+Alt (AltGr's
    /// stand-in with the left keys, or on a layout without AltGr) is never a code, its digits
    /// and their text go through.
    #[test]
    fn alt_with_letters_and_altgr_are_left_alone() {
        let ctx = egui::Context::default();
        let alone = vec![Event::ModifiersChanged(Modifiers::ALT), Event::ModifiersChanged(Modifiers::NONE)];
        assert_eq!(through(&ctx, alone.clone()), alone);
        let alt_f = vec![
            Event::ModifiersChanged(Modifiers::ALT),
            key(Key::F, true, Modifiers::ALT),
            key(Key::F, false, Modifiers::ALT),
            Event::ModifiersChanged(Modifiers::NONE),
        ];
        assert_eq!(through(&ctx, alt_f.clone()), alt_f);
        let altgr = Modifiers::ALT | Modifiers::CTRL;
        let at = vec![
            Event::ModifiersChanged(altgr),
            key(Key::Num0, true, altgr),
            Event::Text("@".into()),
            key(Key::Num0, false, altgr),
            key(Key::Num2, true, altgr),
            Event::Text("~".into()),
            key(Key::Num2, false, altgr),
            Event::ModifiersChanged(Modifiers::NONE),
        ];
        assert_eq!(through(&ctx, at.clone()), at);
    }

    /// Another key ends the code: the digits that come after, even sent as text, type nothing
    /// until Alt is let go (Windows types nothing for it either).
    #[test]
    fn an_interrupted_code_types_nothing() {
        let ctx = egui::Context::default();
        let mut cut = code("0201", None, true);
        // After Alt+0, Alt+Tab.
        cut.insert(4, key(Key::Tab, true, Modifiers::ALT));
        let out = through(&ctx, cut);
        assert_eq!(texts(&out), "", "{out:?}");
        assert!(out.iter().any(|e| matches!(e, Event::Key { key: Key::Tab, .. })));
        // The next code, Alt held again, is read afresh.
        assert_eq!(texts(&through(&ctx, code("0199", Some("Ç"), true))), "Ç");
    }

    /// Alt+Tab in the middle of a code: winit sends the window's modifiers let go and then its
    /// focus lost, together (`lose_active_focus`), and Windows types nothing in the window left.
    /// Nothing is typed here either, and the next code, back in the window, is read afresh.
    #[test]
    fn leaving_the_window_mid_code_types_nothing() {
        let ctx = egui::Context::default();
        for digits in ["13", "65", "0201"] {
            let mut left = code(digits, None, true);
            left.push(Event::WindowFocused(false));
            let out = through(&ctx, left);
            assert_eq!(texts(&out), "", "Alt+{digits} then Alt+Tab: {out:?}");
            assert!(matches!(out.as_slice(), [.., Event::ModifiersChanged(m), Event::WindowFocused(false)] if !m.alt), "{out:?}");
            let back = [vec![Event::WindowFocused(true)], code("0199", Some("Ç"), true)].concat();
            assert_eq!(texts(&through(&ctx, back)), "Ç");
        }
        // The code begun in one frame and the window left in the next.
        let mut begun = code("02", None, false);
        begun.pop();
        through(&ctx, begun);
        assert_eq!(texts(&through(&ctx, vec![Event::ModifiersChanged(Modifiers::NONE), Event::WindowFocused(false)])), "");
    }

    /// Each window has its own code: one typed half in the main window (its digits still taken
    /// out in the next frame) and one whole in a message's window don't mix.
    #[test]
    fn each_window_has_its_own_code() {
        let ctx = egui::Context::default();
        let message = egui::ViewportId::from_hash_of("message-window");
        let in_window = |viewport, events| {
            let mut raw = egui::RawInput { viewport_id: viewport, events, ..Default::default() };
            super::alt_codes(&ctx, &mut raw);
            texts(&raw.events)
        };
        let mut whole = code("0201", Some("É"), true);
        let rest = whole.split_off(7);
        assert_eq!(in_window(egui::ViewportId::ROOT, whole), "");
        assert_eq!(in_window(message, code("0199", Some("Ç"), false)), "Ç");
        assert_eq!(in_window(egui::ViewportId::ROOT, rest), "É");
    }
}
