//! A made-up voice, for running without a microphone.

use std::f32::consts::TAU;

/// Sample `n` at `rate`: short buzzy "syllables" whose pitch wanders, with gaps
/// between them. Noise suppression leaves this alone, unlike a steady tone.
pub(crate) fn voice(n: usize, rate: u32) -> f32 {
    let t = n as f64 / f64::from(rate);
    let syllable = (t * 4.0) as u32;
    let within = (t * 4.0).fract() as f32;
    if within > 0.72 {
        return 0.0;
    }
    let envelope = (within / 0.72 * TAU / 2.0).sin();
    let pitch = 110.0 + f64::from((syllable * 37) % 90);
    let phase = (t * pitch).fract() as f32 * TAU;
    let buzz: f32 = (1..=12).map(|h| (phase * h as f32).sin() / h as f32).sum();
    buzz * envelope * 0.2
}
