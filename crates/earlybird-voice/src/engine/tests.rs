use std::collections::VecDeque;

use super::*;
use crate::synth::voice;

const ADA: PeerId = [1; 32];
/// Samples in the 10 ms steps the tests move in.
const STEP: usize = BLOCK;

fn step_of_voice(step: usize, rate: u32) -> Vec<f32> {
    let block = rate as usize / 100;
    (step * block..(step + 1) * block).map(|n| voice(n, rate)).collect()
}

/// What someone hears for `samples` of time, as one channel.
fn hear(engine: &mut Engine, samples: usize) -> Vec<f32> {
    let mut out = vec![0.0; samples * 2];
    engine.render(&mut out).unwrap();
    out.as_chunks::<2>().0.iter().map(|[left, right]| (left + right) / 2.0).collect()
}

fn capture(engine: &mut Engine, samples: &[f32]) -> Vec<(u32, Vec<u8>)> {
    let mut packets = Vec::new();
    engine.capture(samples, &mut packets).unwrap();
    packets
}

/// Ada talks for two seconds; `deliver` decides what reaches Bo.
fn talk(mut deliver: impl FnMut(&mut Engine, Vec<(u32, Vec<u8>)>)) -> (Engine, Engine, Vec<f32>, bool) {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    let mut bo = Engine::new(SAMPLE_RATE).unwrap();
    let mut heard = Vec::new();
    let mut lit = false;
    for step in 0..200 {
        let packets = capture(&mut ada, &step_of_voice(step, SAMPLE_RATE));
        deliver(&mut bo, packets);
        let out = hear(&mut bo, STEP);
        lit |= bo.speakers().contains(&ADA);
        heard.extend(out);
    }
    (ada, bo, heard, lit)
}

#[test]
fn what_one_says_the_other_hears() {
    let (ada, _, heard, lit) = talk(|bo, packets| packets.into_iter().for_each(|(n, p)| bo.receive(ADA, n, p)));
    assert!(ada.talking());
    assert!(lit, "Ada should have been shown as speaking");
    assert!(level(&heard[SAMPLE_RATE as usize / 2..]) > 0.02, "heard only {}", level(&heard));
}

#[test]
fn lost_and_reordered_packets_are_survived() {
    let mut held = None;
    let mut count = 0;
    let (_, _, heard, _) = talk(|bo, packets| {
        for (number, packet) in packets {
            count += 1;
            if count % 10 == 0 {
                continue;
            }
            // Swap neighbours.
            match held.take() {
                Some((earlier_number, earlier)) => {
                    bo.receive(ADA, number, packet);
                    bo.receive(ADA, earlier_number, earlier);
                }
                None => held = Some((number, packet)),
            }
        }
    });
    assert!(level(&heard[SAMPLE_RATE as usize / 2..]) > 0.02);
}

#[test]
fn rubbish_from_a_peer_is_ignored() {
    let mut bo = Engine::new(SAMPLE_RATE).unwrap();
    for n in 0..20 {
        bo.receive(ADA, n, vec![0xff; 40]);
        bo.receive(ADA, n + 1000, vec![7; MAX_PACKET + 1]);
    }
    let out = hear(&mut bo, FRAME * 25);
    assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
}

#[test]
fn quiet_is_not_sent() {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    let hiss: Vec<f32> = (0..SAMPLE_RATE).map(|n| ((n * 7919) % 101) as f32 / 101.0 * 0.002 - 0.001).collect();
    assert!(capture(&mut ada, &vec![0.0; SAMPLE_RATE as usize]).is_empty());
    assert!(capture(&mut ada, &hiss).is_empty());
    assert!(!ada.talking());
}

#[test]
fn a_muted_microphone_sends_nothing() {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    ada.set_muted(true);
    let sent: usize = (0..100).map(|step| capture(&mut ada, &step_of_voice(step, SAMPLE_RATE)).len()).sum();
    assert_eq!(sent, 0);
    ada.set_muted(false);
    let packets: Vec<_> = (100..200).flat_map(|step| capture(&mut ada, &step_of_voice(step, SAMPLE_RATE))).collect();
    assert!(!packets.is_empty());
    // Nothing said while muted is sent afterwards: 100 steps are 50 frames.
    assert!(packets.iter().all(|(number, _)| *number >= 50));
}

#[test]
fn the_deafened_hear_nothing() {
    let mut bo_deaf = false;
    let (_, _, heard, _) = talk(|bo, packets| {
        if !bo_deaf {
            bo.set_deafened(true);
            bo_deaf = true;
        }
        packets.into_iter().for_each(|(n, p)| bo.receive(ADA, n, p));
    });
    assert!(heard.iter().all(|s| *s == 0.0));
}

#[test]
fn microphones_at_other_rates_work() {
    for rate in [16_000, 44_100, 96_000] {
        let mut ada = Engine::new(rate).unwrap();
        let sent: usize = (0..100).map(|step| capture(&mut ada, &step_of_voice(step, rate)).len()).sum();
        assert!(sent > 20, "{rate} Hz sent {sent} packets");
    }
    assert!(Engine::new(22_050).is_err());
}

/// Bo plays Ada's voice through speakers and it comes back into Bo's
/// microphone, quieter and 40 ms later, while Bo may be talking too. Returns how
/// many packets Bo sends back once the canceller has had two seconds to learn.
fn packets_of_echo(cancel: bool, bo_talks: bool) -> usize {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    let mut bo = Engine::new(SAMPLE_RATE).unwrap();
    let mut room: VecDeque<f32> = vec![0.0; STEP * 4].into();
    let mut sent = 0;
    let mut reached_mic = Vec::new();
    for step in 0..600 {
        let said = step_of_voice(step, SAMPLE_RATE);
        let speaker = if cancel {
            capture(&mut ada, &said).into_iter().for_each(|(n, p)| bo.receive(ADA, n, p));
            hear(&mut bo, STEP)
        } else {
            // The same sound reaches the microphone, but the engine is not
            // told it is playing it.
            said
        };
        room.extend(speaker);
        let mut echo: Vec<f32> = room.drain(..STEP).map(|s| s * 0.3).collect();
        if bo_talks {
            // A second voice, out of step with the first.
            let other = (step * STEP..(step + 1) * STEP).map(|n| voice(n + SAMPLE_RATE as usize * 7 / 8, SAMPLE_RATE));
            echo.iter_mut().zip(other).for_each(|(heard, own)| *heard += own * 0.6);
        }
        let packets = capture(&mut bo, &echo);
        if step >= 200 {
            sent += packets.len();
            reached_mic.extend(echo);
        }
    }
    // Well above the gate, so only cancelling it can keep it from being sent.
    assert!(level(&reached_mic) > GATE_LEVEL * 3.0, "echo level {}", level(&reached_mic));
    eprintln!("mic level {:.4}, cancel {cancel}, talking {bo_talks}: {sent} packets", level(&reached_mic));
    sent
}

#[test]
fn echo_from_speakers_is_taken_out() {
    let (with, without) = (packets_of_echo(true, false), packets_of_echo(false, false));
    assert!(without > 100, "the test echo was too quiet to matter: {without}");
    assert!(with * 4 < without, "{with} packets of echo got through, against {without} uncancelled");
}

#[test]
fn talking_over_someone_still_gets_through() {
    // 200 frames of 20 ms.
    let sent = packets_of_echo(true, true);
    assert!(sent > 150, "only {sent} of 200 packets got through while both talked");
}

#[test]
fn losing_the_microphone_stops_the_talking() {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    let mut step = 0;
    while !ada.talking() {
        capture(&mut ada, &step_of_voice(step, SAMPLE_RATE));
        step += 1;
        assert!(step < 100, "never started talking");
    }
    ada.stop_capture();
    assert!(!ada.talking());
}

/// A tone on the left only, as a screen's sound would carry stereo.
fn left_tone(frame: usize) -> Vec<f32> {
    (frame * FRAME..(frame + 1) * FRAME)
        .flat_map(|n| [(n as f32 * 440.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.3, 0.0])
        .collect()
}

#[test]
fn a_shared_screens_sound_plays_in_stereo() {
    let mut encoder = crate::codec::Encoder::music().unwrap();
    let mut bo = Engine::new(SAMPLE_RATE).unwrap();
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for frame in 0..50 {
        bo.receive_screen_sound(frame as u32, encoder.encode(&left_tone(frame)).unwrap());
        let mut out = [0.0; FRAME * 2];
        bo.render(&mut out).unwrap();
        left.extend(out.as_chunks::<2>().0.iter().map(|pair| pair[0]));
        right.extend(out.as_chunks::<2>().0.iter().map(|pair| pair[1]));
    }
    let settled = SAMPLE_RATE as usize / 2..;
    assert!(level(&left[settled.clone()]) > 0.15, "left {}", level(&left));
    assert!(level(&right[settled.clone()]) < 0.02, "right {}", level(&right));
    assert!(bo.speakers().is_empty(), "a screen is not a person speaking");
    bo.set_deafened(true);
    bo.receive_screen_sound(50, encoder.encode(&left_tone(50)).unwrap());
    let quiet = hear(&mut bo, FRAME * 3);
    assert!(quiet[FRAME * 2..].iter().all(|s| *s == 0.0));
}
