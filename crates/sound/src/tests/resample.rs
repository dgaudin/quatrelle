// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Rates and channels changed: the A stays an A, for as long, whatever the pieces it comes in.

use super::*;

fn convert(samples: &[f32], from: u32, to: u32, piece: usize) -> Vec<f32> {
    let mut resampler = Resampler::new(from, to, 1).unwrap();
    let mut out: Vec<f32> = samples.chunks(piece).flat_map(|p| resampler.push(p)).collect();
    out.extend(resampler.finish());
    out
}

#[test]
fn an_a_stays_an_a() {
    for (from, to) in
        [(48_000, 16_000), (44_100, 16_000), (22_050, 48_000), (16_000, 48_000), (8_000, 44_100), (16_000, 16_000), (96_000, 8_000), (12_345, 48_000)]
    {
        let out = convert(&tone(from, 1_000), from, to, 777);
        assert_eq!(out.len(), to as usize, "{from} → {to}");
        // Its ends apart, where the sound comes out of silence.
        assert_an_a(&out[to as usize / 10..to as usize * 9 / 10], to, 0.5);
    }
}

#[test]
fn what_the_lower_rate_cannot_hold_is_cut_not_folded_back() {
    // 15,560 Hz at 48 kHz, kept as it is, would be heard at 440 Hz at 16 kHz.
    let high: Vec<f32> = (0..48_000).map(|n| (f64::from(n) * 15_560.0 * std::f64::consts::TAU / 48_000.0).sin() as f32 * 0.5).collect();
    let out = convert(&high, 48_000, 16_000, 4_800);
    assert!(strength(&out[1_600..14_400], 16_000, 440.0) < 0.001);
}

#[test]
fn the_pieces_it_comes_in_change_nothing() {
    let sound = tone(44_100, 200);
    let whole = convert(&sound, 44_100, 16_000, sound.len());
    for piece in [1, 7, 441] {
        assert_eq!(convert(&sound, 44_100, 16_000, piece), whole, "{piece}");
    }
}

#[test]
fn a_faster_sound_is_a_shorter_one() {
    // Played at 1.5: said to come from 1.5 times its rate.
    let out = convert(&tone(16_000, 3_000), 24_000, 48_000, 3_200);
    assert_eq!(out.len(), 96_000);
    assert!(strength(&out[9_600..86_400], 48_000, 660.0) > 0.45);
}

#[test]
fn a_resampler_takes_only_what_it_can_do_and_gives_only_what_can_be_played() {
    for (from, to, channels) in [(7_999, 48_000, 1), (48_000, 384_001, 1), (0, 0, 1), (48_000, 16_000, 0), (48_000, 16_000, 65)] {
        assert!(Resampler::new(from, to, channels).is_none(), "{from} {to} {channels}");
    }
    let mut resampler = Resampler::new(384_000, 8_000, 2).unwrap();
    let bad = [f32::NAN, f32::INFINITY, 1e38, -1e38].repeat(20_001);
    let mut out = resampler.push(&bad[..bad.len() - 1]);
    out.extend(resampler.finish());
    assert!(!out.is_empty() && out.len().is_multiple_of(2) && out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    // Ready for another sound, and nothing gives nothing.
    assert!(resampler.push(&[]).is_empty() && resampler.finish().is_empty());
}

#[test]
fn channels_are_made_to_fit() {
    assert_eq!(remix(&[0.5, -0.5], 1, 2), [0.5, 0.5, -0.5, -0.5]);
    assert_eq!(remix(&[0.5, -0.5, 1.0, 0.0], 2, 1), [0.0, 0.5]);
    assert_eq!(remix(&[0.5, -0.5], 2, 4), [0.5, -0.5, 0.0, 0.0]);
    assert_eq!(remix(&[1.0, 0.0, 1.0, 1.0], 4, 2), [1.0, 0.5]);
    assert_eq!(remix(&[1.0, 0.5], 2, 2), [1.0, 0.5]);
    assert!(remix(&[1.0], 0, 2).is_empty() && remix(&[1.0], 1, 0).is_empty() && remix(&[1.0], 2, 1).is_empty());
}

proptest! {
    /// Any two rates: the right length, whatever comes in.
    #[test]
    fn any_rates(from in 8_000u32..200_000, to in 8_000u32..200_000, count in 0usize..3_000) {
        let out = convert(&vec![0.5; count], from, to, 1_000);
        prop_assert_eq!(out.len() as u64, (count as u64 * u64::from(to)).div_ceil(from.into()));
    }
}
