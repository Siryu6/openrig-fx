//! OR Vibe: conformance, the uneven notches against the circuit's
//! closed form, the lamp's sweep, clicks, golden files, and the LV2
//! build of the same code.
#![allow(clippy::expect_used)]

use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_plugin::{Config, Event, EventKind, Plugin, Position};
use orx_test::signal;
use orx_vibe::{MONO, Mono, STEREO, Stereo};
use std::f64::consts::PI;
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;
/// The stages' capacitors and the photocell's range (see `vibe.rs`)
const CAPS: [f64; 4] = [15e-9, 220e-9, 470e-12, 4.7e-9];
const R_BRIGHT: f64 = 4_000.0;
const R_DARK: f64 = 250_000.0;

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

/// Cell conductance at rest under a steady lamp current (the lamp model
/// of `orx_dsp::modulation::Lamp`: light = (current²)², conductance =
/// light^0.8)
fn conductance(current: f64) -> f64 {
    current.powi(4).powf(0.8)
}

/// Total phase of the four stages at `freq` for a cell resistance `r`,
/// radians (each bilinear stage: −2·atan(tan(πf/fs) / tan(πfc/fs)))
fn chain_phase(freq: f64, r: f64) -> f64 {
    let t = (PI * freq / SR).tan();
    CAPS.iter()
        .map(|c| {
            let fc = (1.0 / (2.0 * PI * r * c)).min(0.49 * SR);
            -2.0 * (t / (PI * fc / SR).tan()).atan()
        })
        .sum()
}

/// Where the dry and shifted signals cancel: the chain at −180° and −540°
fn expected_notches(r: f64) -> [f64; 2] {
    [PI, 3.0 * PI].map(|target| {
        let (mut lo, mut hi) = (1.0f64, 23_900.0f64);
        for _ in 0..100 {
            let mid = (lo * hi).sqrt();
            if -chain_phase(mid, r) < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo * hi).sqrt()
    })
}

fn resistance(g: f64) -> f64 {
    1.0 / (g / R_BRIGHT + 1.0 / R_DARK)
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
fn notches_are_where_the_staggered_stages_put_them() {
    // Intensity 0 holds the lamp at half current: a steady cell
    let mut x = vec![0.0; 1 << 16];
    x[0] = 1.0;
    let h = &render::<Mono>(&[x], &[("mode", 0.0), ("intensity", 0.0)], 128, &[])[0];
    let r = resistance(conductance(0.5));
    let corners = CAPS.map(|c| 1.0 / (2.0 * PI * r * c));
    println!("cell {r:.0} ohms, stage corners {corners:.1?} Hz");
    for f in expected_notches(r) {
        let found = notch(h, f * 0.9, f * 1.1);
        let depth = 20.0 * magnitude(h, found).log10();
        println!("notch: {f:.1} Hz expected, {found:.1} Hz, {depth:.0} dB");
        assert!((found / f - 1.0).abs() < 1e-3, "{found} Hz, expected {f} Hz");
        assert!(depth < -60.0, "notch at {found} Hz only {depth} dB deep");
    }
    // Uneven: a phaser's two notches of four equal stages are 5.8 times
    // apart; the staggered capacitors set them much further apart
    let [a, b] = expected_notches(r);
    println!("notch ratio {:.1}", b / a);
    assert!(b / a > 10.0, "notches {a} Hz and {b} Hz");
}

/// The first notch, from an impulse sent at oscillator phase `phase` of a
/// 0.2 Hz sweep at full intensity, near `guess`
fn notch_at_phase(phase: f64, guess: f64) -> f64 {
    let rate = 0.2;
    let start = (phase / rate * SR) as usize;
    let len = start + (1 << 16);
    let mut x = vec![0.0; len];
    x[start] = 1.0;
    let params = [("mode", 0.0), ("intensity", 100.0), ("speed", rate as f32)];
    let out = render::<Mono>(&[x], &params, 512, &[]);
    notch(&out[0][start..], guess * 0.8, guess * 1.25)
}

#[test]
fn lamp_sweeps_the_cell_from_bright_to_dark() {
    // Slow enough for the lamp to follow: full light at the top of the
    // oscillator (phase 0.25), dark at the bottom (0.75)
    for (phase, g) in [(0.25, 1.0), (0.75, 0.0)] {
        let [f, _] = expected_notches(resistance(g));
        let found = notch_at_phase(phase, f);
        println!("phase {phase}: first notch {found:.1} Hz, expected {f:.1} Hz");
        assert!((found / f - 1.0).abs() < 0.03, "phase {phase}: {found} Hz, expected {f} Hz");
    }
}

#[test]
fn every_mode_is_block_size_independent() {
    let input = guitar(20_000);
    for mode in [0.0, 1.0] {
        let params = [("mode", mode), ("intensity", 90.0), ("speed", 5.0)];
        let stereo = [input.clone(), input.iter().map(|x| -x).collect()];
        let reference = render::<Stereo>(&stereo, &params, 512, &[]);
        for block in [1, 13, 128] {
            let other = render::<Stereo>(&stereo, &params, block, &[]);
            for (a, b) in reference.iter().zip(&other) {
                assert_eq!(a, b, "mode {mode}, blocks of {block}");
            }
        }
    }
}

#[test]
fn stereo_channels_share_the_lamp() {
    let input = guitar(24_000);
    let out = render::<Stereo>(&[input.clone(), input.clone()], &[("intensity", 100.0), ("speed", 3.0)], 128, &[]);
    assert_eq!(out[0], out[1]);
    let mono = render::<Mono>(&[input], &[("intensity", 100.0), ("speed", 3.0)], 128, &[]);
    assert_eq!(out[0], mono[0]);
}

#[test]
fn vibrato_keeps_the_level() {
    // All-pass stages: a steady tone comes out at its own level
    for freq in [110.0, 880.0, 5_000.0] {
        let input = signal::sine(freq, 0.5, SR, 48_000);
        let out = &render::<Mono>(&[input], &[("mode", 1.0), ("intensity", 0.0)], 128, &[])[0];
        let level = orx_test::metrics::tone_amplitude(&out[24_000..], freq, SR) / 0.5;
        assert!((level - 1.0).abs() < 1e-3, "{freq} Hz: {level}");
    }
}

#[test]
fn lfo_rate_is_exact() {
    // After 10 s the phase meter reads the fractional part of rate × 10
    let len = 480_000;
    for rate in [0.2f32, 1.5, 3.7, 12.0] {
        let mut r = Runner::<Mono>::new(Config { sample_rate: SR, max_block: 512 });
        r.set_param(at::<Mono>("speed"), rate);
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

#[test]
fn mode_changes_do_not_click() {
    let len = 48_000;
    let input = signal::sine(220.0, 0.5, SR, len);
    let run = |switch: Option<f32>| {
        let mut r = Runner::<Mono>::new(Config { sample_rate: SR, max_block: 128 });
        r.set_param(at::<Mono>("intensity"), 60.0);
        r.set_param(at::<Mono>("speed"), 1.0);
        r.activate();
        let mut out = vec![0.0; len];
        for (k, (i, o)) in input.chunks(128).zip(out.chunks_mut(128)).enumerate() {
            r.set_param(at::<Mono>("mode"), switch.unwrap_or((k / 20 % 2) as f32));
            r.process(i.len(), &[i], &mut [o], &mut NoStreams);
        }
        out
    };
    let steady = largest_step(&run(Some(0.0))[4_800..]).max(largest_step(&run(Some(1.0))[4_800..]));
    let switched = largest_step(&run(None)[4_800..]);
    println!("largest step: {steady} steady, {switched} switching modes");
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
        for (s, v) in [("intensity", pick(0.0, 100.0)), ("speed", pick(0.2, 6.0)), ("output", pick(-12.0, 0.0))] {
            r.set_param(at::<Stereo>(s), v);
        }
        r.process(i.len(), &[i, i], &mut [ol, or], &mut NoStreams);
    }
    // All-pass stages and a mix of at most two unit signals; the sweep
    // bends the pitch a little
    let sine_step = (std::f32::consts::TAU * 220.0 / SR as f32) * 0.5;
    for o in &out {
        let step = largest_step(o);
        println!("largest step {step}, sine {sine_step}");
        assert!(step < 1.5 * sine_step, "step {step}, sine {sine_step}");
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
    for preset in STEREO.presets.iter().filter(|p| p.id == "classic-throb" || p.id == "deep-vibrato") {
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
    let params = [("mode", 0.0), ("intensity", 90.0), ("speed", 4.0)];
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
