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
    let mut spoken = Vec::new();
    engine.capture(samples, &mut spoken).unwrap();
    spoken.into_iter().map(|Spoken { number, packet, .. }| (number, packet)).collect()
}

fn engine_with(noise: Noise) -> Engine {
    let mut engine = Engine::new(SAMPLE_RATE).unwrap();
    engine.set_noise(noise).unwrap();
    engine
}

/// Ada talks for two seconds; `deliver` decides what reaches Bo.
fn talk(deliver: impl FnMut(&mut Engine, Vec<(u32, Vec<u8>)>)) -> (Engine, Engine, Vec<f32>, bool) {
    talk_with(Noise::Standard, deliver)
}

fn talk_with(
    noise: Noise,
    mut deliver: impl FnMut(&mut Engine, Vec<(u32, Vec<u8>)>),
) -> (Engine, Engine, Vec<f32>, bool) {
    let mut ada = engine_with(noise);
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
    for noise in [Noise::Off, Noise::Standard, Noise::Strong] {
        let deliver = |bo: &mut Engine, packets: Vec<(u32, Vec<u8>)>| {
            packets.into_iter().for_each(|(n, p)| bo.receive(ADA, n, p));
        };
        let (ada, _, heard, lit) = talk_with(noise, deliver);
        assert!(ada.talking());
        assert!(lit, "Ada should have been shown as speaking");
        assert!(level(&heard[SAMPLE_RATE as usize / 2..]) > 0.02, "{noise:?}: heard only {}", level(&heard));
    }
}

/// Someone types, without a word. Only strong noise cancelling keeps that from the others.
#[test]
fn typing_is_not_sent() {
    let sent = |noise: Noise| {
        let mut ada = engine_with(noise);
        let mut dice = 1u32;
        let clicks: Vec<f32> = (0..SAMPLE_RATE * 5)
            .map(|n| {
                dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let random = (dice >> 8) as f32 / (1 << 23) as f32 - 1.0;
                random * (0.001 + 0.2 * (-((n % 7919) as f32) / 60.0).exp())
            })
            .collect();
        capture(&mut ada, &clicks).len()
    };
    let (standard, strong) = (sent(Noise::Standard), sent(Noise::Strong));
    println!("of 250 packets, {standard} are sent with standard noise cancelling, and {strong} with strong");
    assert!(standard > 200 && strong == 0);
}

/// Typing 26 dB below the voice, half a second of each in turn. Gives how many of its packets were sent, and how many of
/// the voice's.
fn typing_and_talking(ada: &mut Engine) -> (usize, usize) {
    let mut dice = 1u32;
    let mut sent = (0, 0);
    for step in 0..800 {
        let talks = step / 50 % 2 == 1;
        let sound: Vec<f32> = (step * STEP..(step + 1) * STEP)
            .map(|n| {
                dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let random = (dice >> 8) as f32 / (1 << 23) as f32 - 1.0;
                let click = random * 0.05 * (-((n % 7919) as f32) / 400.0).exp();
                if talks { voice(n, SAMPLE_RATE) } else { click }
            })
            .collect();
        let packets = capture(ada, &sound).len();
        // The mic stays open for a moment after the voice.
        match step % 100 {
            _ if step < 200 => {}
            35..50 => sent.0 += packets,
            50.. => sent.1 += packets,
            _ => {}
        }
    }
    sent
}

/// The gauge: the further up it is, the more is cut.
#[test]
fn what_is_quieter_than_the_cut_is_not_sent() {
    for noise in [Noise::Off, Noise::Standard] {
        let mut ada = engine_with(noise);
        ada.set_cut(Some(-80.0));
        let (typing, talking) = typing_and_talking(&mut ada);
        assert!(typing > 20 && talking > 100, "{noise:?}, far down: {typing} of typing, {talking} of talking");
        ada.set_cut(Some(-30.0));
        let (typing, talking) = typing_and_talking(&mut ada);
        assert!(typing == 0 && talking > 100, "{noise:?}, in between: {typing} of typing, {talking} of talking");
        ada.set_cut(Some(-5.0));
        assert_eq!(typing_and_talking(&mut ada), (0, 0), "{noise:?}, far up");
        ada.set_cut(None);
        let (_, talking) = typing_and_talking(&mut ada);
        assert!(talking > 100, "{noise:?}, left to itself again: {talking} of talking");
    }
}

/// Whoever moves the gauge goes by what it shows, so that has to be just what decides.
#[test]
fn the_gauge_shows_what_gets_through() {
    for cut in [None, Some(-45.0), Some(-25.0)] {
        let mut ada = engine_with(Noise::Standard);
        ada.set_cut(cut);
        let (mut agreed, mut through) = (0, 0);
        for step in (0..1000).step_by(2) {
            let quieter = 1.0 / (1 + step / 100 % 5 * 3) as f32;
            let mut sound = [step_of_voice(step, SAMPLE_RATE), step_of_voice(step + 1, SAMPLE_RATE)].concat();
            sound.iter_mut().for_each(|sample| *sample *= quieter);
            // Only what opens the mic: it stays open by itself for a while after that.
            ada.open_for = 0;
            let sent = !capture(&mut ada, &sound).is_empty();
            agreed += usize::from(sent == (ada.take_loudest() > ada.cut()));
            through += usize::from(sent);
        }
        assert!((20..480).contains(&through), "{cut:?}: {through} of 500 got through");
        assert_eq!(agreed, 500, "{cut:?}");
        assert!(cut.is_none_or(|cut| (ada.cut() - cut).abs() < 0.01));
        assert_eq!(ada.take_loudest(), SILENCE, "it was asked for just now");
    }
}

/// Each second of a call with another kind of noise cancelling sounds like the one before.
#[test]
fn noise_cancelling_can_change_in_a_call() {
    let (mut ada, mut bo) = (engine_with(Noise::Strong), engine_with(Noise::Strong));
    let mut heard = Vec::new();
    for step in 0..900 {
        if step >= 300 && step % 100 == 0 {
            let noise = [Noise::Off, Noise::Strong, Noise::Standard, Noise::Strong][step / 100 % 4];
            ada.set_noise(noise).unwrap();
        }
        capture(&mut ada, &step_of_voice(step, SAMPLE_RATE)).into_iter().for_each(|(n, p)| bo.receive(ADA, n, p));
        heard.extend(hear(&mut bo, STEP));
    }
    let usual = level(&heard[STEP * 200..STEP * 300]);
    for (n, second) in heard.chunks(STEP * 100).enumerate().skip(3) {
        let change = level(second) / usual;
        assert!((0.4..2.5).contains(&change), "second {n} is {change} times as loud");
        assert!(peak(second) < 1.0, "second {n} blasts");
    }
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

/// A faulty driver may hand us what is not a number. That must not be the last that is heard of Ada in this call.
#[test]
fn rubbish_from_a_microphone_is_soon_over() {
    for noise in [Noise::Off, Noise::Standard, Noise::Strong] {
        let [with, without] = [true, false].map(|rubbish| {
            let (mut ada, mut bo) = (engine_with(noise), Engine::new(SAMPLE_RATE).unwrap());
            let mut heard = Vec::new();
            for step in 0..200 {
                let mut sound = step_of_voice(step, SAMPLE_RATE);
                if rubbish && step == 50 {
                    sound[..3].copy_from_slice(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY]);
                }
                capture(&mut ada, &sound).into_iter().for_each(|(n, p)| bo.receive(ADA, n, p));
                heard.extend(hear(&mut bo, STEP));
            }
            assert!(heard.iter().all(|sample| sample.abs() < 1.0));
            level(&heard[STEP * 100..])
        });
        assert!(with > without * 0.9 && without > 0.02, "{noise:?}: {with} with rubbish, {without} without");
    }
}

#[test]
fn quiet_is_not_sent() {
    let hiss: Vec<f32> = (0..SAMPLE_RATE).map(|n| ((n * 7919) % 101) as f32 / 101.0 * 0.002 - 0.001).collect();
    for noise in [Noise::Standard, Noise::Strong] {
        let mut ada = engine_with(noise);
        assert!(capture(&mut ada, &vec![0.0; SAMPLE_RATE as usize]).is_empty());
        assert!(capture(&mut ada, &hiss).is_empty());
        assert!(!ada.talking());
    }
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
fn packets_of_echo(noise: Noise, cancel: bool, bo_talks: bool) -> usize {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    let mut bo = engine_with(noise);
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
    eprintln!("{noise:?}, mic level {:.4}, cancel {cancel}, talking {bo_talks}: {sent} packets", level(&reached_mic));
    sent
}

#[test]
fn echo_from_speakers_is_taken_out() {
    for noise in [Noise::Standard, Noise::Strong] {
        let (with, without) = (packets_of_echo(noise, true, false), packets_of_echo(noise, false, false));
        assert!(without > 100, "the test echo was too quiet to matter: {without}");
        assert!(with * 4 < without, "{noise:?}: {with} packets of echo got through, against {without} uncancelled");
    }
}

#[test]
fn talking_over_someone_still_gets_through() {
    for noise in [Noise::Standard, Noise::Strong] {
        // 200 frames of 20 ms.
        let sent = packets_of_echo(noise, true, true);
        assert!(sent > 150, "{noise:?}: only {sent} of 200 packets got through while both talked");
    }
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

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |most, sample| most.max(sample.abs()))
}

/// A decoder that has just heard a second of `encoder`'s version of a voice, how loud it was, and the packet after.
fn mid_sentence(mut encoder: Encoder) -> (Decoder, f32, Vec<u8>) {
    let mut decoder = Decoder::voice().unwrap();
    let mut loudest = 0.0f32;
    let mut frames = (0..52).map(|n| {
        let sound: Vec<f32> = (n * FRAME..(n + 1) * FRAME).map(|n| voice(n, SAMPLE_RATE) * 0.3).collect();
        encoder.encode(&sound).unwrap()
    });
    for packet in frames.by_ref().take(50) {
        let mut out = [0.0; FRAME];
        decoder.decode(Some(&packet), false, &mut out).unwrap();
        loudest = loudest.max(peak(&out));
    }
    (decoder, loudest, frames.nth(1).unwrap())
}

/// The blast of noise in version 0.1.0: filling a gap must never be louder than the voice around it.
#[test]
fn a_gap_is_never_filled_with_a_blast() {
    for (name, encoder) in [("our light voice", Encoder::light_voice()), ("our voice", Encoder::voice())] {
        let (mut decoder, loudest, next) = mid_sentence(encoder.unwrap());
        assert!(loudest < 0.5, "{name}: the voice itself is at {loudest}");
        for (step, packet, recover) in
            [("filled in", None, false), ("rebuilt", Some(&next[..]), true), ("after it", Some(&next[..]), false)]
        {
            let mut out = [0.0; FRAME];
            decoder.decode(packet, recover, &mut out).unwrap();
            assert!(peak(&out) <= loudest * 1.5, "{name}, {step}: {} after a voice at {loudest}", peak(&out));
        }
    }
}

/// The same through a whole call: someone says something, stops, and starts again.
#[test]
fn stopping_and_starting_makes_no_blast() {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    let mut bo = Engine::new(SAMPLE_RATE).unwrap();
    let (mut said, mut heard) = (0.0f32, 0.0f32);
    let mut direct = Decoder::voice().unwrap();
    for step in 0..600 {
        // Two seconds of talking, one of silence, by turns.
        let talking = step % 300 < 200;
        let sound: Vec<f32> =
            step_of_voice(step, SAMPLE_RATE).iter().map(|s| if talking { s * 0.1 } else { 0.0 }).collect();
        for (number, packet) in capture(&mut ada, &sound) {
            let mut out = [0.0; FRAME];
            direct.decode(Some(&packet), false, &mut out).unwrap();
            said = said.max(peak(&out));
            bo.receive(ADA, number, packet);
        }
        heard = heard.max(peak(&hear(&mut bo, STEP)));
    }
    assert!((0.05..0.8).contains(&said), "the packets hold a voice at {said}");
    assert!(heard <= said * 1.1, "heard {heard}, but only {said} was said");
}

/// How far `heard` is from `said`, in decibels: the size of the sound against the size of the mistake in it.
fn closeness(said: &[f32], heard: &[f32]) -> f32 {
    let mistake: Vec<f32> = said.iter().zip(heard).map(|(said, heard)| heard - said).collect();
    20.0 * (level(&said[..mistake.len()]) / level(&mistake)).log10()
}

#[test]
fn a_voice_is_heard_as_it_was_said() {
    let said: Vec<f32> = (0..FRAME * 100).map(|n| voice(n, SAMPLE_RATE) * 0.3).collect();
    let through = |mut encoder: Encoder| {
        let mut decoder = Decoder::voice().unwrap();
        let mut heard = Vec::new();
        for frame in said.as_chunks::<FRAME>().0 {
            let mut out = [0.0; FRAME];
            decoder.decode(Some(&encoder.encode(frame).unwrap()), false, &mut out).unwrap();
            heard.extend(out);
        }
        // Opus is 6.5 ms late.
        closeness(&said, &heard[312..])
    };
    let (light, full) = (through(Encoder::light_voice().unwrap()), through(Encoder::voice().unwrap()));
    println!("light: {light:.1} dB, full: {full:.1} dB");
    assert!(full > 30.0 && full > light + 15.0, "{full} dB, against {light} dB for the light one");
}

/// How strong one pitch is in a sound.
fn strength(samples: &[f32], pitch: f32) -> f32 {
    let turn = |n: usize| (n as f64 * f64::from(pitch) / f64::from(SAMPLE_RATE)).fract() as f32 * std::f32::consts::TAU;
    let (across, up) = samples
        .iter()
        .enumerate()
        .fold((0.0, 0.0), |(across, up), (n, sample)| (across + sample * turn(n).cos(), up + sample * turn(n).sin()));
    across.hypot(up) * 2.0 / samples.len() as f32
}

/// The hiss of an "s" reaches 18 kHz. It comes with a voice, as noise suppression takes out steady tones.
#[test]
fn the_highest_sounds_of_a_voice_are_heard() {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    let mut bo = Engine::new(SAMPLE_RATE).unwrap();
    let (mut said, mut heard) = (Vec::new(), Vec::new());
    for step in 0..300 {
        let mut sound = step_of_voice(step, SAMPLE_RATE);
        for (n, sample) in sound.iter_mut().enumerate() {
            let hiss = (((step * STEP + n) as f64 * 17_500.0 / f64::from(SAMPLE_RATE)).fract() as f32
                * std::f32::consts::TAU)
                .sin();
            *sample = *sample * 0.3 + if *sample == 0.0 { 0.0 } else { hiss * 0.03 };
        }
        capture(&mut ada, &sound).into_iter().for_each(|(n, p)| bo.receive(ADA, n, p));
        said.extend(sound);
        heard.extend(hear(&mut bo, STEP));
    }
    // Over a second, as the pieces of tone would cancel out. The volume control makes everything louder alike.
    let second = SAMPLE_RATE as usize * 2..;
    let kept = |samples: &[f32]| {
        samples[second.clone()].chunks(FRAME).map(|piece| strength(piece, 17_500.0)).sum::<f32>()
            / level(&samples[second.clone()])
    };
    let share = kept(&heard) / kept(&said);
    assert!(share > 0.5, "only {share} of it was left");
}

/// Whatever the sound, a packet must fit the network's, or it is never sent.
#[test]
fn packets_are_never_too_large_to_send() {
    let mut dice = 1u32;
    let mut noise = || {
        dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (dice >> 8) as f32 / (1 << 23) as f32 - 1.0
    };
    let mut largest = 0;
    for (channels, mut encoder) in [(1, Encoder::voice().unwrap()), (2, Encoder::music().unwrap())] {
        for frame in 0..100 {
            // Noise is the hardest to pack, and its sudden start the hardest moment of all.
            let sound: Vec<f32> = (0..FRAME * channels).map(|_| if frame % 10 < 5 { 0.0 } else { noise() }).collect();
            largest = largest.max(encoder.encode(&sound).unwrap().len());
        }
    }
    println!("largest packet: {largest} bytes");
    // The same as in the network's test of what gets through, in earlybird-net/tests/sync.rs.
    assert!(largest <= 1_000, "{largest} bytes");
}

#[test]
fn the_moment_before_a_word_is_sent_too() {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    assert!(capture(&mut ada, &vec![0.0; FRAME * 10]).is_empty());
    let mut packets = Vec::new();
    let mut step = 0;
    while packets.is_empty() {
        packets = capture(&mut ada, &step_of_voice(step, SAMPLE_RATE));
        step += 1;
        assert!(step < 100, "never started talking");
    }
    let numbers: Vec<_> = packets.iter().map(|(number, _)| *number).collect();
    let opened = ada.number - 1;
    assert_eq!(numbers, [opened - 2, opened - 1, opened]);
}

/// Muting in the middle of a word, or a connection that drops: the sound stops, but without a click.
#[test]
fn someone_cut_off_fades_out() {
    let mut encoder = Encoder::voice().unwrap();
    let mut bo = Engine::new(SAMPLE_RATE).unwrap();
    let mut heard = Vec::new();
    // A steady hum, so that any jump is ours.
    let hum = |n: usize| (n as f32 * 150.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.4;
    for frame in 0..40 {
        if !(20..30).contains(&frame) {
            let sound: Vec<f32> = (frame * FRAME..(frame + 1) * FRAME).map(hum).collect();
            bo.receive(ADA, frame as u32, encoder.encode(&sound).unwrap());
        }
        heard.extend(hear(&mut bo, FRAME));
    }
    let jump = heard.windows(2).fold(0.0f32, |most, pair| most.max((pair[1] - pair[0]).abs()));
    assert!(heard.windows(FRAME).any(|quiet| quiet.iter().all(|s| *s == 0.0)), "it never went quiet");
    // The hum moves by 0.008 from one sample to the next.
    assert!(jump < 0.016, "jumped by {jump}");
}

/// What `listener` hears of three seconds of Ada, who is asked for a light voice from one second to two. `pick` decides
/// which packets arrive.
fn through_a_change(mut pick: impl FnMut(Spoken) -> Option<Vec<u8>>) -> Vec<f32> {
    let mut ada = Engine::new(SAMPLE_RATE).unwrap();
    let mut bo = Engine::new(SAMPLE_RATE).unwrap();
    let mut heard = Vec::new();
    for step in 0..300 {
        ada.set_light((100..200).contains(&step)).unwrap();
        let mut spoken = Vec::new();
        ada.capture(&step_of_voice(step, SAMPLE_RATE), &mut spoken).unwrap();
        for one in spoken {
            let number = one.number;
            if let Some(packet) = pick(one) {
                bo.receive(ADA, number, packet);
            }
        }
        heard.extend(hear(&mut bo, STEP));
    }
    heard
}

#[test]
fn changing_to_a_light_voice_and_back_is_not_heard() {
    let full = through_a_change(|spoken| Some(spoken.packet));
    let (mut light, mut bytes) = (0, (0, 0));
    let changed = through_a_change(|spoken| match spoken.light {
        Some(packet) => {
            light += 1;
            bytes = (bytes.0 + spoken.packet.len(), bytes.1 + packet.len());
            Some(packet)
        }
        None => Some(spoken.packet),
    });
    println!("{light} light packets, {} bytes instead of {}", bytes.1, bytes.0);
    assert!((35..=45).contains(&light), "{light} light packets in a second, the first few of which are not used");
    assert!(bytes.1 * 4 < bytes.0, "{} bytes instead of {}", bytes.1, bytes.0);
    // As loud as ever in every 20 ms, with no jump that was not there before.
    for (n, (full, changed)) in full.chunks(FRAME).zip(changed.chunks(FRAME)).enumerate() {
        let (full, changed) = (level(full), level(changed));
        assert!((changed - full).abs() < 0.03 + full * 0.5, "frame {n}: {changed} instead of {full}");
    }
    let jump = |heard: &[f32]| heard.windows(2).fold(0.0f32, |most, pair| most.max((pair[1] - pair[0]).abs()));
    assert!(jump(&changed) < jump(&full) * 1.3, "jumps by {} instead of {}", jump(&changed), jump(&full));
}

/// One packet in ten is lost, never two in a row.
#[test]
fn a_light_voice_gets_over_lost_packets() {
    let said: Vec<f32> = (0..FRAME * 200).map(|n| voice(n, SAMPLE_RATE) * 0.3).collect();
    let through = |lose: bool, rebuild: bool| {
        let (mut encoder, mut decoder) = (Encoder::light_voice().unwrap(), Decoder::voice().unwrap());
        let packets: Vec<_> = said.as_chunks::<FRAME>().0.iter().map(|f| encoder.encode(f).unwrap()).collect();
        let mut heard = Vec::new();
        for (n, packet) in packets.iter().enumerate() {
            let mut out = [0.0; FRAME];
            match lose && n % 10 == 5 {
                true if rebuild => decoder.decode(Some(&packets[n + 1]), true, &mut out).unwrap(),
                true => decoder.decode(None, false, &mut out).unwrap(),
                false => decoder.decode(Some(packet), false, &mut out).unwrap(),
            }
            heard.extend(out);
        }
        heard
    };
    let whole = through(false, false);
    let (guessed, rebuilt) = (through(true, false), through(true, true));
    let lost = |heard: &[f32]| {
        let frames = whole.chunks(FRAME).zip(heard.chunks(FRAME)).enumerate().filter(|(n, _)| n % 10 == 5);
        let (whole, heard): (Vec<_>, Vec<_>) = frames.map(|(_, pair)| pair).unzip();
        closeness(&whole.concat(), &heard.concat())
    };
    let (guessed, rebuilt) = (lost(&guessed), lost(&rebuilt));
    println!("lost pieces, against what was sent: guessed {guessed:.1} dB, rebuilt {rebuilt:.1} dB");
    assert!(rebuilt > guessed + 3.0 && rebuilt > 3.0, "rebuilt {rebuilt} dB, guessed {guessed} dB");
}

#[test]
fn each_person_has_a_volume_here() {
    let mut encoder = Encoder::voice().unwrap();
    let hum = |n: usize| (n as f32 * 150.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.2;
    let packets: Vec<_> = (0..60)
        .map(|frame| encoder.encode(&(frame * FRAME..(frame + 1) * FRAME).map(hum).collect::<Vec<_>>()).unwrap())
        .collect();
    let hear_at = |before: f32, after: f32| {
        let mut bo = Engine::new(SAMPLE_RATE).unwrap();
        let mut heard = Vec::new();
        for (frame, packet) in packets.iter().enumerate() {
            let volume = if frame < 30 { before } else { after };
            bo.set_volumes(Volumes { voices: HashMap::from([(ADA, volume)]), screen: 1.0 });
            bo.receive(ADA, frame as u32, packet.clone());
            heard.push(hear(&mut bo, FRAME));
            assert!(frame < 10 || bo.speakers().contains(&ADA), "a quiet Ada still shows as speaking");
        }
        (level(&heard[10..28].concat()), level(&heard[45..].concat()), heard.concat())
    };
    let (normal, ..) = hear_at(1.0, 1.0);
    let (half, double, heard) = hear_at(0.5, 2.0);
    assert!((half / normal - 0.5).abs() < 0.02 && (double / normal - 2.0).abs() < 0.1, "{half}, {double} of {normal}");
    let jump = heard.windows(2).skip(FRAME * 10).fold(0.0f32, |most, w| most.max((w[1] - w[0]).abs()));
    assert!(jump < 0.4 * 150.0 * std::f32::consts::TAU / SAMPLE_RATE as f32 * 1.5, "clicks: {jump}");
    let (_, silent, _) = hear_at(1.0, 0.0);
    assert_eq!(silent, 0.0);
}
