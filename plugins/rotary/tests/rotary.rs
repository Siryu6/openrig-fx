//! OR Rotary: conformance, the rotors' speeds and ramps against their
//! time constants, the Doppler shift against the geometry, levels,
//! clicks, golden files, and the LV2 build of the same code.
#![allow(clippy::expect_used)]

use orx_plugin::Config;
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_rotary::{ROTARY, Rotary};
use orx_test::signal;
use std::f64::consts::TAU;
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;
/// The geometry and the rotors (see `rotary.rs`)
const SOUND: f64 = 343.0;
const HORN_RADIUS: f64 = 0.192;
const MIC_FAR: f64 = 1.8;
const HORN_UP: f64 = 0.22;
const HORN_DOWN: f64 = 0.33;
const DRUM_UP: f64 = 2.7;
const DRUM_DOWN: f64 = 1.5;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at(symbol: &str) -> usize {
    ROTARY.port_index(symbol).expect("port symbol")
}

fn runner(params: &[(&str, f32)], max_block: usize) -> Runner<Rotary> {
    let mut r = Runner::<Rotary>::new(Config { sample_rate: SR, max_block });
    for (s, v) in params {
        r.set_param(at(s), *v);
    }
    r.activate();
    r
}

/// Process `input` in blocks of `block`; `each` may change parameters
/// before each block (its index given)
fn render_with(
    input: &[f32],
    params: &[(&str, f32)],
    block: usize,
    mut each: impl FnMut(usize, &mut Runner<Rotary>),
) -> [Vec<f32>; 2] {
    let mut r = runner(params, block.max(1));
    let mut out = [vec![0.0; input.len()], vec![0.0; input.len()]];
    let [l, rr] = &mut out;
    for (k, ((i, ol), or)) in input.chunks(block).zip(l.chunks_mut(block)).zip(rr.chunks_mut(block)).enumerate() {
        each(k, &mut r);
        r.process(i.len(), &[i], &mut [ol, or], &mut NoStreams);
    }
    out
}

fn render(input: &[f32], params: &[(&str, f32)], block: usize) -> [Vec<f32>; 2] {
    render_with(input, params, block, |_, _| {})
}

fn guitar(len: usize) -> Vec<f32> {
    let a = signal::pluck(110.0, 0.6, 1.5, SR, len);
    let b = signal::pluck(164.8, 0.4, 1.2, SR, len);
    let c = signal::pluck(659.3, 0.25, 0.9, SR, len);
    a.iter().zip(&b).zip(&c).map(|((x, y), z)| x + y + z).collect()
}

/// Largest step between two samples
fn largest_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Speed meters (horn, drum), Hz, after running `seconds` of silence
fn speeds(r: &mut Runner<Rotary>, seconds: f64) -> (f64, f64) {
    let block = 48;
    let input = vec![0.0; block];
    let (mut l, mut rr) = (vec![0.0; block], vec![0.0; block]);
    for _ in 0..(seconds * SR) as usize / block {
        r.process(block, &[&input], &mut [&mut l, &mut rr], &mut NoStreams);
    }
    (f64::from(r.meter(at("horn_speed"))), f64::from(r.meter(at("drum_speed"))))
}

#[test]
fn conformance() {
    orx_test::conformance::check::<Rotary>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&ROTARY, dir().join("ports.lock"));
}

#[test]
fn block_size_independent() {
    let input = guitar(40_000);
    let params = [("drive", 60.0), ("cabinet", 80.0), ("distance", 30.0)];
    // The speed switch flips every 4000 samples, at the same samples
    // whatever the block size (all blocks sizes divide 4000 here)
    let flip =
        |block: usize| move |k: usize, r: &mut Runner<Rotary>| r.set_param(at("fast"), ((k * block) / 4000 % 2) as f32);
    let reference = render_with(&input, &params, 500, flip(500));
    for block in [1, 16, 125] {
        let other = render_with(&input, &params, block, flip(block));
        assert_eq!(reference, other, "blocks of {block}");
    }
}

#[test]
fn rotors_reach_the_set_speeds() {
    for (fast, slow_rate, fast_rate) in [(0.0, 0.8, 6.67), (1.0, 0.8, 6.67), (0.0, 0.5, 6.67), (1.0, 0.8, 8.0)] {
        // Start at the other speed so the rotors have to ramp
        let mut r = runner(&[("fast", 1.0 - fast), ("slow_rate", slow_rate), ("fast_rate", fast_rate)], 48);
        speeds(&mut r, 0.1);
        r.set_param(at("fast"), fast);
        let (horn, drum) = speeds(&mut r, 20.0);
        let want = f64::from(if fast > 0.5 { fast_rate } else { slow_rate });
        let ratio = if fast > 0.5 { 342.0 / 400.0 } else { 40.0 / 48.0 };
        println!("fast {fast}: horn {horn:.4} Hz (want {want}), drum {drum:.4} Hz (want {:.4})", want * ratio);
        assert!((horn - want).abs() < 1e-4, "horn {horn} Hz, want {want}");
        assert!((drum - want * ratio).abs() < 1e-4, "drum {drum} Hz, want {}", want * ratio);
    }
}

#[test]
fn ramps_follow_the_time_constants() {
    let e = 1.0 - (-1.0f64).exp();
    let (slow, fast) = (0.8, 6.67);
    for inertia in [100.0f32, 200.0, 50.0] {
        let k = f64::from(inertia) * 0.01;
        for (up, horn_tau, drum_tau) in [(true, HORN_UP, DRUM_UP), (false, HORN_DOWN, DRUM_DOWN)] {
            let (from, to) = if up { (slow, fast) } else { (fast, slow) };
            let ratio_from = if up { 40.0 / 48.0 } else { 342.0 / 400.0 };
            let ratio_to = if up { 342.0 / 400.0 } else { 40.0 / 48.0 };
            for (horn, tau, f0, f1) in [(true, horn_tau, from, to), (false, drum_tau, from * ratio_from, to * ratio_to)]
            {
                let mut r = runner(&[("fast", if up { 0.0 } else { 1.0 }), ("inertia", inertia)], 48);
                speeds(&mut r, 0.001);
                r.set_param(at("fast"), if up { 1.0 } else { 0.0 });
                // The first block ran before: start counting from there
                let (h, d) = speeds(&mut r, tau * k);
                let got = if horn { h } else { d };
                let want = f0 + (f1 - f0) * e;
                println!(
                    "inertia {inertia} %, {} {}: {got:.3} Hz after {:.3} s, want {want:.3}",
                    if horn { "horn" } else { "drum" },
                    if up { "up" } else { "down" },
                    tau * k
                );
                assert!((got - want).abs() < 0.01 * (f1 - f0).abs(), "{got} Hz, want {want}");
            }
        }
    }
}

#[test]
fn brake_stops_both_rotors() {
    let mut r = runner(&[("fast", 1.0)], 48);
    speeds(&mut r, 0.1);
    r.set_param(at("brake"), 1.0);
    let (horn, drum) = speeds(&mut r, 1.0);
    assert!(horn > 0.0 && drum > 2.0, "still slowing: horn {horn} Hz, drum {drum} Hz");
    let (horn, drum) = speeds(&mut r, 30.0);
    assert_eq!((horn, drum), (0.0, 0.0));
    let angle = r.meter(at("lfo_phase"));
    speeds(&mut r, 1.0);
    assert_eq!(r.meter(at("lfo_phase")), angle, "the horn still turns");
    // Off again: back to the selected speed
    r.set_param(at("brake"), 0.0);
    let (horn, _) = speeds(&mut r, 10.0);
    assert!((horn - 6.67).abs() < 1e-4, "{horn} Hz");
}

/// Frequency the far microphone hears over one horn turn, Hz, at `k`
/// of `n` steps: the Doppler shift of the path's length, and the phase
/// of the beam's low pass turning with the horn (its corner moves with
/// the square of how much the horn faces the microphone)
fn heard(tone: f64, rate: f64, d: f64, phi: f64, n: usize) -> Vec<f64> {
    let (mx, my) = (d * phi.cos(), d * phi.sin());
    let warp = |f: f64| (std::f64::consts::PI * f / SR).tan();
    let (dull, bright) = (warp(2_500.0), warp(16_000.0));
    let path = |t: f64| {
        let (sx, sy) = (HORN_RADIUS * t.cos(), HORN_RADIUS * t.sin());
        let dist = (mx - sx).hypot(my - sy);
        let facing = 0.5 + 0.5 * (t.cos() * (mx - sx) + t.sin() * (my - sy)) / dist;
        let g = dull + (bright - dull) * facing * facing;
        (dist, -(warp(tone) / g).atan())
    };
    let w = TAU * rate;
    let h = 1e-5;
    (0..n)
        .map(|k| {
            let t = TAU * k as f64 / n as f64;
            let ((d0, p0), (d1, p1)) = (path(t - h), path(t + h));
            let (slope, turn) = ((d1 - d0) / (2.0 * h), (p1 - p0) / (2.0 * h));
            tone * (1.0 - slope * w / SOUND) + turn * w / TAU
        })
        .collect()
}

/// Frequency of `x` around `tone` at each sample, Hz: the phase of `x`
/// shifted down by `tone`, averaged over ten of its periods, and its
/// slope over the same span
fn frequency(x: &[f32], tone: f64) -> Vec<f64> {
    let span = (10.0 * SR / tone).round() as usize;
    let w = TAU * tone / SR;
    let (re, im): (Vec<f64>, Vec<f64>) = x
        .iter()
        .enumerate()
        .map(|(n, v)| (f64::from(*v) * (w * n as f64).cos(), -f64::from(*v) * (w * n as f64).sin()))
        .unzip();
    let mean = |v: &[f64]| v.windows(span).map(|s| s.iter().sum::<f64>()).collect::<Vec<_>>();
    let (re, im) = (mean(&re), mean(&im));
    // Unwrapped phase, then its slope over the same span
    let mut phase = Vec::with_capacity(re.len());
    let mut last = 0.0f64;
    for (a, b) in re.iter().zip(&im) {
        let p = b.atan2(*a);
        let step = (p - last.rem_euclid(TAU) + 3.0 * std::f64::consts::PI).rem_euclid(TAU) - std::f64::consts::PI;
        last += step;
        phase.push(last);
    }
    phase.windows(span + 1).map(|p| tone + (p[span] - p[0]) * SR / (TAU * span as f64)).collect()
}

#[test]
fn doppler_shift_matches_the_geometry() {
    // A tone well above the crossover, the drum turned down, no
    // reflections, the microphones far: the horn alone
    let rate = 6.67;
    for tone in [3_000.0, 6_000.0] {
        let len = 4 * SR as usize;
        let input = signal::sine(tone, 0.1, SR, len);
        let params = [("fast", 1.0), ("cabinet", 0.0), ("distance", 100.0), ("balance", 12.0), ("spread", 120.0)];
        let [l, _] = render(&input, &params, 128);
        let freqs = frequency(&l[SR as usize..], tone);
        let max = freqs.iter().copied().fold(f64::MIN, f64::max);
        let min = freqs.iter().copied().fold(f64::MAX, f64::min);
        let want = heard(tone, rate, MIC_FAR, 60f64.to_radians(), 7200);
        let want_max = want.iter().copied().fold(f64::MIN, f64::max);
        let want_min = want.iter().copied().fold(f64::MAX, f64::min);
        let far_field = HORN_RADIUS * TAU * rate / SOUND;
        println!(
            "{tone} Hz: {min:.1} to {max:.1} Hz, want {want_min:.1} to {want_max:.1} (far field Doppler alone ±{:.1} Hz)",
            far_field * tone
        );
        let swing = (max - min) / (want_max - want_min);
        assert!((swing - 1.0).abs() < 0.03, "swing {swing} of the geometry's");
        assert!((max - want_max).abs() < 0.03 * (want_max - want_min), "top {max}, want {want_max}");

        // The swing turns at the horn's speed: time between rises
        // through the centre frequency
        let centre = 0.5 * (max + min);
        let rises: Vec<usize> =
            freqs.windows(2).enumerate().filter(|(_, w)| w[0] <= centre && w[1] > centre).map(|(n, _)| n).collect();
        let (first, last) = (rises[0], rises[rises.len() - 1]);
        let measured = (rises.len() - 1) as f64 * SR / (last - first) as f64;
        println!("rotation from the audio: {measured:.3} Hz over {} turns", rises.len() - 1);
        assert!((measured / rate - 1.0).abs() < 2e-3, "{measured} Hz");
    }
}

#[test]
fn level_holds_across_settings() {
    // Sustained partials over the guitar's range, for whole turns of
    // both rotors at the slow speed (7.5 s: 6 of the horn, 5 of the drum)
    let partials: Vec<(f64, f32)> = [110.0, 220.0, 330.0, 660.0, 1_320.0, 2_640.0]
        .iter()
        .enumerate()
        .map(|(k, f)| (*f, 0.3 / (k + 1) as f32))
        .collect();
    let input = signal::chord(&partials, SR, 7 * SR as usize + SR as usize / 2);
    let reference = orx_test::metrics::rms(&input);
    let settings: &[&[(&str, f32)]] = &[
        &[],
        &[("fast", 1.0)],
        &[("cabinet", 0.0)],
        &[("cabinet", 100.0)],
        &[("distance", 0.0)],
        &[("distance", 100.0)],
        &[("spread", 0.0)],
        &[("spread", 180.0)],
        &[("brake", 1.0)],
        &[("drive", 40.0)],
        &[("drive", 100.0)],
    ];
    let levels: Vec<(f32, f32)> = settings
        .iter()
        .map(|s| {
            let [l, r] = render(&input, s, 128);
            let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
            let db = |x: &[f32]| orx_test::metrics::db(orx_test::metrics::rms(x) / reference);
            let (mono, side) = (db(&mono), 0.5 * (db(&l) + db(&r)));
            println!("{s:?}: {mono:+.2} dB mono, {side:+.2} dB per side");
            (mono, side)
        })
        .collect();
    // Each side about the input's level, the mono sum a little under it
    // (the two microphones hear the horn differently); no setting
    // moves either far
    let (mono0, side0) = levels[0];
    assert!(side0.abs() < 1.0 && (-3.0..0.0).contains(&mono0), "default: {mono0} dB mono, {side0} dB a side");
    for (s, (mono, side)) in settings.iter().zip(&levels) {
        // Still rotors are as loud as the way they stopped: a little more
        // room for the brake
        let room = if s.iter().any(|(p, _)| *p == "brake") { 3.0 } else { 1.0 };
        assert!((mono - mono0).abs() < room && (side - side0).abs() < room, "{s:?}: {mono} dB mono, {side} dB a side");
    }
}

#[test]
fn mics_together_are_mono_and_apart_are_stereo() {
    let input = guitar(48_000);
    let [l, r] = render(&input, &[("spread", 0.0)], 128);
    assert_eq!(l, r);
    let [l, r] = render(&input, &[("spread", 120.0)], 128);
    let null = orx_test::metrics::null_db(&l, &r);
    println!("left against right: {null:.1} dB");
    assert!(null > -20.0, "{null} dB");
}

#[test]
fn speed_switch_does_not_click() {
    let len = 6 * SR as usize;
    let input = signal::chord(&[(220.0, 0.3), (1_800.0, 0.2)], SR, len);
    let run = |switch: Option<f32>| {
        let [l, r] = render_with(&input, &[], 128, |k, p| {
            p.set_param(at("fast"), switch.unwrap_or((k / 150 % 2) as f32));
        });
        largest_step(&l[4_800..]).max(largest_step(&r[4_800..]))
    };
    let steady = run(Some(0.0)).max(run(Some(1.0)));
    let switched = run(None);
    println!("largest step: {steady} steady, {switched} switching");
    assert!(switched < 1.05 * steady, "step {switched}, steady {steady}");
}

#[test]
fn parameter_jumps_do_not_click() {
    let len = 3 * SR as usize;
    let input = signal::chord(&[(220.0, 0.3), (1_800.0, 0.2)], SR, len);
    let step = |o: &[Vec<f32>; 2]| largest_step(&o[0][4_800..]).max(largest_step(&o[1][4_800..]));
    for (symbol, low, high) in [
        ("drive", 0.0, 100.0),
        ("balance", -12.0, 12.0),
        ("spread", 0.0, 180.0),
        ("distance", 0.0, 100.0),
        ("cabinet", 0.0, 100.0),
        ("output", -12.0, 6.0),
        ("inertia", 25.0, 400.0),
        ("slow_rate", 0.3, 2.0),
        ("fast_rate", 4.0, 9.0),
    ] {
        let steady = step(&render(&input, &[(symbol, low)], 128)).max(step(&render(&input, &[(symbol, high)], 128)));
        let out = render_with(&input, &[(symbol, low)], 128, |k, r| {
            r.set_param(at(symbol), if k / 40 % 2 == 1 { high } else { low });
        });
        let jumping = step(&out);
        println!("{symbol}: largest step {steady:.4} steady, {jumping:.4} jumping");
        assert!(jumping < 1.1 * steady, "{symbol}: step {jumping}, steady {steady}");
    }
}

#[test]
fn golden_presets() {
    let input = guitar(2 * SR as usize);
    for preset in ROTARY.presets {
        let out = render(&input, preset.values, 128);
        let channels: Vec<&[f32]> = out.iter().map(|c| c.as_slice()).collect();
        let path = dir().join("tests/golden").join(format!("{}.wav", preset.id));
        orx_test::golden::check(path, &channels, SR as u32, 2e-5);
    }
}

#[test]
fn lv2_build_matches_the_runner() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Rotary>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of Rotary, described by ROTARY
    let mut p = unsafe { host.instantiate(&d.raw, &ROTARY, true) }.unwrap();
    let params = [("fast", 1.0), ("drive", 50.0), ("cabinet", 70.0)];
    for (s, v) in params {
        p.set(at(s), v);
    }
    p.activate();
    let input = guitar(256 * 40);
    let mut out = [Vec::new(), Vec::new()];
    for chunk in input.chunks(256) {
        p.input(0).copy_from_slice(chunk);
        orx_test::rt::no_alloc(|| p.run(256));
        for (k, o) in out.iter_mut().enumerate() {
            o.extend_from_slice(p.output(k));
        }
    }
    let reference = render(&input, &params, 256);
    assert_eq!(out[0], reference[0]);
    assert_eq!(out[1], reference[1]);
}
