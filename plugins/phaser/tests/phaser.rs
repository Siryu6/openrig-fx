//! OR Phaser: conformance, the notches against their closed form, the
//! sweep's range, feedback, clicks, golden files, and the LV2 build of
//! the same code.
#![allow(clippy::expect_used)]

use orx_phaser::{MONO, Mono, STEREO, Stereo};
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_plugin::{Config, Event, EventKind, Plugin, Position};
use orx_test::signal;
use std::f64::consts::PI;
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;
/// Corners of the sweeps (see `phaser.rs`)
const MODERN_LOW: f64 = 100.0;
const MODERN_HIGH: f64 = 4_000.0;
const SCRIPT_LOW: f64 = 160.0;
const SCRIPT_HIGH: f64 = 1_600.0;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at<P: Plugin>(symbol: &str) -> usize {
    P::INFO.port_index(symbol).expect("port symbol")
}

/// Process `inputs` (one per channel) in blocks of `block`
fn render<P: Plugin>(inputs: &[Vec<f32>], params: &[(&str, f32)], block: usize, events: &[Event]) -> Vec<Vec<f32>> {
    let mut r = Runner::<P>::new(Config { sample_rate: SR, max_block: 512 });
    for (s, v) in params {
        r.set_param(at::<P>(s), *v);
    }
    r.activate();
    for e in events {
        r.push_event(*e);
    }
    let len = inputs[0].len();
    let mut outs = vec![vec![0.0; len]; P::INFO.audio_outputs()];
    let mut start = 0;
    while start < len {
        let n = block.min(len - start);
        let ins: Vec<&[f32]> = inputs.iter().map(|i| &i[start..start + n]).collect();
        let mut o: Vec<&mut [f32]> = outs.iter_mut().map(|o| &mut o[start..start + n]).collect();
        r.process(n, &ins, &mut o, &mut NoStreams);
        start += n;
    }
    outs
}

fn guitar(len: usize) -> Vec<f32> {
    let a = signal::pluck(110.0, 0.6, 1.5, SR, len);
    let b = signal::pluck(164.8, 0.4, 1.2, SR, len);
    a.iter().zip(&b).map(|(x, y)| x + y).collect()
}

/// Largest step between two samples
fn largest_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Magnitude of the response `h` at `freq`, by a direct DFT
fn magnitude(h: &[f32], freq: f64) -> f64 {
    let w = 2.0 * PI * freq / SR;
    let (mut re, mut im) = (0.0, 0.0);
    for (n, x) in h.iter().enumerate() {
        let x = f64::from(*x);
        re += x * (w * n as f64).cos();
        im -= x * (w * n as f64).sin();
    }
    re.hypot(im)
}

/// Frequency of the deepest notch of `h` between `lo` and `hi` (golden
/// section search on a log scale; the bracket must hold one notch)
fn notch(h: &[f32], lo: f64, hi: f64) -> f64 {
    let ratio = (5f64.sqrt() - 1.0) / 2.0;
    let (mut a, mut b) = (lo.ln(), hi.ln());
    for _ in 0..60 {
        let c = b - ratio * (b - a);
        let d = a + ratio * (b - a);
        if magnitude(h, c.exp()) < magnitude(h, d.exp()) {
            b = d;
        } else {
            a = c;
        }
    }
    ((a + b) / 2.0).exp()
}

/// Where the bilinear-transformed stages put the notch `k` of `n` stages
/// for a corner `fc` (the analog `fc · tan(90° · k / n)`, warped)
fn expected_notch(fc: f64, k: usize, n: usize) -> f64 {
    let g = (PI * fc / SR).tan();
    SR / PI * (g * (PI / 2.0 * k as f64 / n as f64).tan()).atan()
}

/// Impulse response at mix 50 % (dry plus wet: the notches are zeros)
fn impulse<P: Plugin>(params: &[(&str, f32)], len: usize) -> Vec<Vec<f32>> {
    let mut x = vec![0.0; len];
    x[0] = 1.0;
    let mut all = vec![("mix", 50.0), ("feedback", 0.0)];
    all.extend_from_slice(params);
    render::<P>(&vec![x; P::INFO.audio_inputs()], &all, 128, &[])
}

#[test]
fn conformance_mono() {
    orx_test::conformance::check::<Mono>();
}

#[test]
fn conformance_stereo() {
    orx_test::conformance::check::<Stereo>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&MONO, dir().join("ports-mono.lock"));
    orx_test::ports_lock::check(&STEREO, dir().join("ports-stereo.lock"));
}

#[test]
fn notches_are_where_the_stages_put_them() {
    // Depth 0 holds the corner in the middle of the sweep: the geometric
    // mean for Modern, the arithmetic one for Script
    let modern = (MODERN_LOW * MODERN_HIGH).sqrt();
    let script = (SCRIPT_LOW + SCRIPT_HIGH) / 2.0;
    let mut worst = 0.0f64;
    for (mode, stages, fc) in
        [(0.0, 4, script), (1.0, 4, modern), (1.0, 6, modern), (1.0, 8, modern), (1.0, 12, modern)]
    {
        let h = &impulse::<Mono>(&[("mode", mode), ("stages", stages as f32), ("depth", 0.0)], 16_384)[0];
        for k in (1..stages).step_by(2) {
            let f = expected_notch(fc, k, stages);
            let found = notch(h, f * 0.93, f * 1.07);
            let err = (found / f - 1.0).abs();
            let depth = 20.0 * magnitude(h, found).log10();
            println!("mode {mode}, {stages} stages, notch {k}: {f:.1} Hz expected, {found:.1} Hz, {depth:.0} dB");
            assert!(err < 1e-3, "mode {mode}, {stages} stages, notch {k}: {found} Hz, expected {f} Hz");
            assert!(depth < -60.0, "notch at {found} Hz only {depth} dB deep");
            worst = worst.max(err);
        }
    }
    println!("largest notch error: {:.2e}", worst);
}

#[test]
fn stages_set_the_number_of_notches() {
    // Between 40 Hz and 15 kHz, at depth 0: two notches per four stages
    for stages in [4usize, 6, 8, 12] {
        let h = &impulse::<Mono>(&[("mode", 1.0), ("stages", stages as f32), ("depth", 0.0)], 16_384)[0];
        let grid: Vec<f64> = (0..600).map(|i| 40.0 * (15_000.0f64 / 40.0).powf(i as f64 / 599.0)).collect();
        let m: Vec<f64> = grid.iter().map(|f| magnitude(h, *f)).collect();
        let minima = m.windows(3).filter(|w| w[1] < w[0] && w[1] < w[2] && w[1] < 0.1).count();
        assert_eq!(minima, stages / 2, "{stages} stages");
    }
}

/// The first notch of a 4-stage chain, measured from an impulse sent at
/// LFO phase `phase` of a 0.05 Hz sweep at full depth, near `guess`
fn notch_at_phase(mode: f32, phase: f64, channel: usize, spread: f32, guess: f64) -> f64 {
    let rate = 0.05;
    let start = (phase / rate * SR) as usize;
    let len = start + 16_384;
    let mut x = vec![0.0; len];
    x[start] = 1.0;
    let params = [
        ("mode", mode),
        ("stages", 4.0),
        ("depth", 100.0),
        ("rate", rate as f32),
        ("mix", 50.0),
        ("feedback", 0.0),
        ("spread", spread),
    ];
    let out = if spread < 0.0 {
        render::<Mono>(&[x], &params[..6], 512, &[])
    } else {
        render::<Stereo>(&[x.clone(), x], &params, 512, &[])
    };
    let h = &out[channel][start..];
    notch(h, guess * 0.8, guess * 1.25)
}

#[test]
fn sweep_covers_its_range() {
    // At the triangle's top (phase 0.25) and bottom (0.75); the LFO moves
    // by 0.004 turns while the impulse rings, hence the 2 % tolerance
    for (mode, low, high) in [(1.0, MODERN_LOW, MODERN_HIGH), (0.0, SCRIPT_LOW, SCRIPT_HIGH)] {
        for (phase, fc) in [(0.25, high), (0.75, low)] {
            let f = expected_notch(fc, 1, 4);
            let found = notch_at_phase(mode, phase, 0, -1.0, f);
            println!("mode {mode}, phase {phase}: notch {found:.1} Hz, expected {f:.1} Hz");
            assert!((found / f - 1.0).abs() < 0.02, "mode {mode}, phase {phase}: {found} Hz, expected {f} Hz");
        }
    }
}

#[test]
fn stereo_spread_shifts_the_right_sweep() {
    // At 180° the right channel is at the bottom when the left is at the top
    let (top, bottom) = (expected_notch(MODERN_HIGH, 1, 4), expected_notch(MODERN_LOW, 1, 4));
    let (left, right) = (notch_at_phase(1.0, 0.25, 0, 180.0, top), notch_at_phase(1.0, 0.25, 1, 180.0, bottom));
    assert!((left / top - 1.0).abs() < 0.02, "left {left} Hz, expected {top} Hz");
    assert!((right / bottom - 1.0).abs() < 0.02, "right {right} Hz, expected {bottom} Hz");
}

#[test]
fn every_voicing_is_block_size_independent() {
    let input = guitar(20_000);
    for (mode, stages) in [(0.0, 4.0), (1.0, 4.0), (1.0, 6.0), (1.0, 12.0)] {
        let params =
            [("mode", mode), ("stages", stages), ("depth", 90.0), ("rate", 3.0), ("feedback", 70.0), ("spread", 120.0)];
        let stereo = [input.clone(), input.iter().map(|x| -x).collect()];
        let reference = render::<Stereo>(&stereo, &params, 512, &[]);
        for block in [1, 13, 128] {
            let other = render::<Stereo>(&stereo, &params, block, &[]);
            for (a, b) in reference.iter().zip(&other) {
                assert_eq!(a, b, "mode {mode}, {stages} stages, blocks of {block}");
            }
        }
    }
}

#[test]
fn zero_mix_is_transparent() {
    let input = guitar(24_000);
    for mode in [0.0, 1.0] {
        let params = [("mode", mode), ("mix", 0.0), ("feedback", 85.0), ("depth", 100.0)];
        let out = render::<Mono>(std::slice::from_ref(&input), &params, 128, &[]);
        assert_eq!(out[0], input, "mode {mode}");
    }
    let stereo = [input.clone(), signal::noise(3, 0.5, 24_000)];
    let out = render::<Stereo>(&stereo, &[("mix", 0.0)], 128, &[]);
    assert_eq!(out[0], stereo[0]);
    assert_eq!(out[1], stereo[1]);
}

#[test]
fn wet_only_keeps_the_level() {
    // All-pass stages: a steady tone comes out at its own level
    for (mode, stages) in [(0.0, 4.0), (1.0, 4.0), (1.0, 12.0)] {
        for freq in [110.0, 880.0, 5_000.0] {
            let input = signal::sine(freq, 0.5, SR, 48_000);
            let params = [("mode", mode), ("stages", stages), ("depth", 0.0), ("mix", 100.0), ("feedback", 0.0)];
            let out = &render::<Mono>(&[input], &params, 128, &[])[0];
            let level = orx_test::metrics::tone_amplitude(&out[24_000..], freq, SR) / 0.5;
            assert!((level - 1.0).abs() < 1e-3, "mode {mode}, {stages} stages, {freq} Hz: {level}");
        }
    }
}

#[test]
fn feedback_raises_the_peaks_not_the_bass() {
    // Four stages at depth 0: the peak between the two notches sits near
    // the corner, where the chain is back in phase
    let fc = (MODERN_LOW * MODERN_HIGH).sqrt();
    let gain_at = |fb: f32, f: f64| {
        let mut x = vec![0.0; 32_768];
        x[0] = 1.0;
        let params = [("mode", 1.0), ("stages", 4.0), ("depth", 0.0), ("mix", 50.0), ("feedback", fb)];
        let h = &render::<Mono>(&[x], &params, 128, &[])[0];
        20.0 * magnitude(h, f).log10()
    };
    let peak = |fb: f32| (0..200).map(|i| gain_at(fb, fc * (0.7 + 0.003 * f64::from(i)))).fold(f64::MIN, f64::max);
    let (flat, resonant) = (peak(0.0), peak(85.0));
    let bass = [20.0, 40.0, 80.0].map(|f| gain_at(85.0, f));
    println!("peak near {fc:.0} Hz: {flat:+.2} dB without feedback, {resonant:+.2} dB at 85 %; bass {bass:?} dB");
    assert!(flat.abs() < 0.1, "peak without feedback {flat} dB");
    assert!(resonant > 10.0, "peak at 85 % {resonant} dB");
    // Without the high pass in the loop the lows would rise by 11.7 dB
    // (0.5 · (1 + 1/(1 − 0.85)))
    for b in bass {
        assert!(b.abs() < 2.0, "bass at 85 %: {b} dB");
    }
}

#[test]
fn full_feedback_stays_bounded() {
    // The most resonant setting, swept fast, white noise in
    let input = signal::noise(5, 0.5, 96_000);
    for stages in [4.0, 6.0, 8.0, 12.0] {
        let params =
            [("mode", 1.0), ("stages", stages), ("feedback", 85.0), ("depth", 100.0), ("rate", 10.0), ("mix", 100.0)];
        let out = &render::<Mono>(std::slice::from_ref(&input), &params, 128, &[])[0];
        let peak = orx_test::metrics::peak(out);
        assert!(peak.is_finite() && peak < 8.0, "{stages} stages: peak {peak}");
        let tail = orx_test::metrics::rms(&out[48_000..]);
        assert!(tail < 2.0, "{stages} stages: rms {tail}");
    }
}

#[test]
fn lfo_rate_is_exact() {
    // After 10 s the phase meter reads the fractional part of rate × 10
    let len = 480_000;
    for rate in [0.05f32, 0.5, 3.7, 10.0] {
        let mut r = Runner::<Mono>::new(Config { sample_rate: SR, max_block: 512 });
        r.set_param(at::<Mono>("rate"), rate);
        r.activate();
        let input = vec![0.0; 512];
        let mut out = vec![0.0; 512];
        for _ in 0..len / 480 {
            r.process(480, &[&input[..480]], &mut [&mut out[..480]], &mut NoStreams);
        }
        let expected = (f64::from(rate) * 10.0).fract();
        let phase = f64::from(r.meter(at::<Mono>("lfo_phase")));
        let err = (phase - expected + 0.5).rem_euclid(1.0) - 0.5;
        println!("rate {rate} Hz: phase error after 10 s {err:.2e} turns");
        assert!(err.abs() < 1e-5, "rate {rate}: phase {phase}, expected {expected}");
    }
}

#[test]
fn sync_follows_the_tempo() {
    // 120 BPM, one cycle per quarter note: 2 Hz, so whole cycles in 1 s
    let event = Event {
        frame: 0,
        kind: EventKind::Position(Position { bpm: Some(120.0), speed: Some(1.0), ..Position::default() }),
    };
    let mut r = Runner::<Mono>::new(Config { sample_rate: SR, max_block: 128 });
    r.set_param(at::<Mono>("sync"), 4.0);
    r.activate();
    r.push_event(event);
    let input = vec![0.0; 128];
    let mut out = vec![0.0; 128];
    for _ in 0..48_000 / 128 {
        r.process(128, &[&input], &mut [&mut out], &mut NoStreams);
    }
    let phase = r.meter(at::<Mono>("lfo_phase"));
    assert!(phase.min(1.0 - phase) < 1e-5, "phase after 2 cycles: {phase}");
}

/// A sine through the phaser, `voice(k)` giving mode and stages of block `k`
fn run_voices(voice: impl Fn(usize) -> (f32, f32)) -> Vec<f32> {
    let len = 48_000;
    let input = signal::sine(220.0, 0.5, SR, len);
    let mut r = Runner::<Mono>::new(Config { sample_rate: SR, max_block: 128 });
    r.set_param(at::<Mono>("depth"), 60.0);
    r.set_param(at::<Mono>("rate"), 0.5);
    r.set_param(at::<Mono>("feedback"), 50.0);
    r.activate();
    let mut out = vec![0.0; len];
    for (k, (i, o)) in input.chunks(128).zip(out.chunks_mut(128)).enumerate() {
        let (mode, stages) = voice(k);
        r.set_param(at::<Mono>("mode"), mode);
        r.set_param(at::<Mono>("stages"), stages);
        r.process(i.len(), &[i], &mut [o], &mut NoStreams);
    }
    out
}

#[test]
fn mode_and_stage_changes_do_not_click() {
    let voices = [(1.0, 4.0), (1.0, 12.0), (0.0, 12.0), (1.0, 6.0), (1.0, 8.0), (0.0, 4.0)];
    let steady = voices.iter().map(|v| largest_step(&run_voices(|_| *v)[4_800..])).fold(0.0, f32::max);
    let switched = largest_step(&run_voices(|k| voices[k / 15 % voices.len()])[4_800..]);
    println!("largest step: {steady} steady, {switched} switching voices");
    assert!(switched < 1.05 * steady, "step {switched}, steady {steady}");
}

#[test]
fn parameter_jumps_do_not_click() {
    let len = 96_000;
    let input = signal::sine(220.0, 0.5, SR, len);
    let mut r = Runner::<Stereo>::new(Config { sample_rate: SR, max_block: 128 });
    r.activate();
    let mut out = [vec![0.0; len], vec![0.0; len]];
    let [l, rr] = &mut out;
    for (k, ((i, ol), or)) in input.chunks(128).zip(l.chunks_mut(128)).zip(rr.chunks_mut(128)).enumerate() {
        let high = k / 10 % 2 == 1;
        let pick = |a: f32, b: f32| if high { b } else { a };
        for (s, v) in [
            ("depth", pick(0.0, 100.0)),
            ("mix", pick(0.0, 100.0)),
            ("feedback", pick(0.0, 60.0)),
            ("rate", pick(0.1, 2.0)),
            ("spread", pick(0.0, 180.0)),
            ("output", pick(-12.0, 0.0)),
        ] {
            r.set_param(at::<Stereo>(s), v);
        }
        r.process(i.len(), &[i, i], &mut [ol, or], &mut NoStreams);
    }
    // Feedback at 60 % lifts a peak by 1/(1 − 0.6) at most, and the sweep
    // bends the pitch a little
    let sine_step = (std::f32::consts::TAU * 220.0 / SR as f32) * 0.5;
    for o in &out {
        let step = largest_step(o);
        println!("largest step {step}, sine {sine_step}");
        assert!(step < 2.5 * sine_step, "step {step}, sine {sine_step}");
    }
}

fn golden<P: Plugin>(name: &str, params: &[(&str, f32)]) {
    let input = guitar(48_000);
    let inputs: Vec<Vec<f32>> = (0..P::INFO.audio_inputs())
        .map(|c| if c == 0 { input.clone() } else { input.iter().map(|x| x * 0.8).collect() })
        .collect();
    let out = render::<P>(&inputs, params, 128, &[]);
    let channels: Vec<&[f32]> = out.iter().map(|c| c.as_slice()).collect();
    orx_test::golden::check(dir().join("tests/golden").join(format!("{name}.wav")), &channels, SR as u32, 2e-5);
}

#[test]
fn golden_presets() {
    for preset in MONO.presets {
        golden::<Mono>(&format!("mono-{}", preset.id), preset.values);
    }
    for preset in STEREO.presets.iter().filter(|p| p.id == "modern-swoosh" || p.id == "wide-twelve") {
        golden::<Stereo>(&format!("stereo-{}", preset.id), preset.values);
    }
}

#[test]
fn lv2_build_matches_the_runner() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Stereo>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of Stereo, described by STEREO
    let mut p = unsafe { host.instantiate(&d.raw, &STEREO, true) }.unwrap();
    let params =
        [("mode", 1.0), ("stages", 8.0), ("depth", 70.0), ("feedback", 60.0), ("mix", 60.0), ("spread", 120.0)];
    for (s, v) in params {
        p.set(at::<Stereo>(s), v);
    }
    p.activate();
    let input = guitar(256 * 40);
    let mut out = [Vec::new(), Vec::new()];
    for chunk in input.chunks(256) {
        p.input(0).copy_from_slice(chunk);
        p.input(1).iter_mut().zip(chunk).for_each(|(b, x)| *b = -x);
        p.push_position(0, 100.0, 1.0);
        orx_test::rt::no_alloc(|| p.run(256));
        for (k, o) in out.iter_mut().enumerate() {
            o.extend_from_slice(p.output(k));
        }
    }
    let stereo = [input.clone(), input.iter().map(|x| -x).collect()];
    let reference = render::<Stereo>(&stereo, &params, 256, &[]);
    assert_eq!(out[0], reference[0]);
    assert_eq!(out[1], reference[1]);
}
