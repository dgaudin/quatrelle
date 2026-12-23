// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sample's pictures of people: drawn here in code (nobody's photo), at the size a directory
//! gives them (240 pixels), so a round picture can be looked at without a server.

use super::*;
use crate::Session;

/// The side of a sample picture, as Exchange's `HR240x240`.
const SIDE: u32 = 240;

/// Who has a picture, and the colours of theirs: the wall behind, the hair, the skin, the jumper.
const PEOPLE: [(&str, [[f32; 3]; 4]); 3] = [
    ("zoe@studio.example", [[158.0, 196.0, 214.0], [58.0, 36.0, 30.0], [226.0, 178.0, 146.0], [196.0, 72.0, 64.0]]),
    ("sam@studio.example", [[222.0, 206.0, 170.0], [28.0, 24.0, 26.0], [140.0, 92.0, 66.0], [44.0, 96.0, 110.0]]),
    ("jun@studio.example", [[190.0, 208.0, 176.0], [40.0, 38.0, 44.0], [236.0, 196.0, 160.0], [70.0, 78.0, 130.0]]),
];

/// The pictures of the sample's colleagues given to the session, as their directory would answer:
/// the message list, a message's header and People show them.
pub fn give_photos(s: &mut Session) {
    for (email, colours) in PEOPLE {
        s.apply(quatrelle_model::Event::Photo {
            email: email.into(),
            contact: None,
            media: "image/png".into(),
            data: portrait(&colours),
            error: None,
        });
    }
}

/// The picture of the colleague at `email`, for those who have one.
pub(super) fn photo_of(email: &str) -> Option<Vec<u8>> {
    PEOPLE.iter().find(|(e, _)| *e == email).map(|(_, colours)| portrait(colours))
}

/// One of the sample's pictures of people, as a PNG of 240 pixels.
pub fn sample_photo_png() -> Vec<u8> {
    portrait(&PEOPLE[0].1)
}

/// Someone drawn in a few shapes: a wall lit from the left, a striped jumper, a neck, a head and
/// fine strands of hair (what a picture badly shrunk turns to grain).
fn portrait([wall, hair, skin, jumper]: &[[f32; 3]; 4]) -> Vec<u8> {
    let side = SIDE as f32;
    let inside = |x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0;
    let colour = |x: f32, y: f32| -> [f32; 3] {
        let lit = |c: &[f32; 3], by: f32| c.map(|v| v * by);
        // Eyes and a mouth, on the face.
        let feature = inside(x, y, 0.43, 0.44, 0.018, 0.022) || inside(x, y, 0.57, 0.44, 0.018, 0.022) || inside(x, y, 0.5, 0.565, 0.05, 0.012);
        let strands = 0.85 + 0.35 * ((x - 0.5) * 260.0 + (y * 9.0).sin() * 3.0).sin().abs();
        if feature {
            lit(hair, 1.0)
        } else if inside(x, y, 0.5, 0.47, 0.165, 0.215) && y > 0.33 + 0.25 * (x - 0.42).powi(2) {
            lit(skin, 1.08 - 0.35 * (x - 0.35).max(0.0))
        } else if inside(x, y, 0.5, 0.40, 0.215, 0.235) {
            lit(hair, strands)
        } else if inside(x, y, 0.5, 1.05, 0.40, 0.33) && !inside(x, y, 0.5, 0.72, 0.10, 0.07) {
            lit(jumper, if (y * 60.0).fract() < 0.35 { 1.25 } else { 0.95 })
        } else if (x - 0.5).abs() < 0.075 && y > 0.6 {
            lit(skin, 0.88)
        } else {
            lit(wall, 1.08 - 0.3 * x)
        }
    };
    // Each pixel is the middle of nine points, as a camera's is: no steps in the picture itself.
    png_of(SIDE, SIDE, |px, py| {
        let mut sum = [0.0f32; 3];
        for k in 0..9u32 {
            let (dx, dy) = ((k % 3) as f32 / 3.0 + 1.0 / 6.0, (k / 3) as f32 / 3.0 + 1.0 / 6.0);
            let c = colour((px as f32 + dx) / side, (py as f32 + dy) / side);
            sum.iter_mut().zip(c).for_each(|(s, v)| *s += v.clamp(0.0, 255.0));
        }
        sum.map(|v| (v / 9.0).round() as u8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample's colleagues have a picture, small enough for a card.
    #[test]
    fn the_samples_colleagues_have_a_picture() {
        let mut s = Session::open(None, quatrelle_model::dates::Clock::new(1_791_979_200, 0));
        give_photos(&mut s);
        for (email, _) in PEOPLE {
            let photo = s.person_photo(email).and_then(|p| p.bytes(quatrelle_model::vcard::MAX_PHOTO));
            assert!(photo.is_some_and(|b| b.starts_with(b"\x89PNG")), "{email}");
        }
    }
}
