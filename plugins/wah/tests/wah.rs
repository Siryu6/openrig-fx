//! OR Wah: conformance, the peak's centre, Q and level against the
//! designed curves, the pedal's glide, zipper noise on a stepped pedal,
//! stability, clicks, golden files, and the LV2 build of the same code.
#![allow(clippy::expect_used)]

use orx_dsp::filter::swept::{SweptSvf, warp};
use orx_plugin::Config;
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_test::signal;
use orx_wah::{PEDAL_GLIDE_MS, VOICES, WAH, Wah};
use std::f64::consts::PI;
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at(symbol: &str) -> usize {
    WAH.port_index(symbol).expect("port symbol")
}

fn runner(params: &[(&str, f32)]) -> Runner<Wah> {
    let mut r = Runner::<Wah>::new(Config { sample_rate: SR, max_block: 512 });
    for (s, v) in params {
        r.set_param(at(s), *v);
    }
    r.activate();
    r
}

/// Process `input` in blocks of `block`, calling `each` before every block
fn render_with(
    input: &[f32],
    params: &[(&str, f32)],
    block: usize,
    mut each: impl FnMut(&mut Runner<Wah>, usize),
) -> Vec<f32> {
    let mut r = runner(params);
    let mut out = vec![0.0; input.len()];
    for (k, (i, o)) in input.chunks(block).zip(out.chunks_mut(block)).enumerate() {
        each(&mut r, k * block);
        r.process(i.len(), &[i], &mut [o], &mut NoStreams);
    }
    out
}

fn render(input: &[f32], params: &[(&str, f32)], block: usize) -> Vec<f32> {
    render_with(input, params, block, |_, _| {})
}

fn guitar(len: usize) -> Vec<f32> {
    let a = signal::pluck(110.0, 0.6, 1.5, SR, len);
    let b = signal::pluck(164.8, 0.4, 1.2, SR, len);
    a.iter().zip(&b).map(|(x, y)| x + y).collect()
}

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

/// Golden section search on a log scale for the extremum of `f` (a
/// maximum when `max`) between `lo` and `hi`
fn search(f: impl Fn(f64) -> f64, lo: f64, hi: f64, max: bool) -> f64 {
    let ratio = (5f64.sqrt() - 1.0) / 2.0;
    let sign = if max { -1.0 } else { 1.0 };
    let (mut a, mut b) = (lo.ln(), hi.ln());
    for _ in 0..80 {
        let c = b - ratio * (b - a);
        let d = a + ratio * (b - a);
        if sign * f(c.exp()) < sign * f(d.exp()) {
            b = d;
        } else {
            a = c;
        }
    }
    ((a + b) / 2.0).exp()
}

/// Frequency between `lo` and `hi` where the monotonic `f` crosses `level`
fn crossing(f: impl Fn(f64) -> f64, level: f64, mut lo: f64, mut hi: f64) -> f64 {
    let rising = f(hi) > f(lo);
    for _ in 0..80 {
        let mid = (lo * hi).sqrt();
        if (f(mid) < level) == rising {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo * hi).sqrt()
}

/// Impulse response with the pedal parked
fn impulse_response(params: &[(&str, f32)]) -> Vec<f32> {
    render(&signal::impulse(0, 1 << 15), params, 512)
}

/// The designed curves (see the crate documentation)
fn centre(p: f64, heel: f64, toe: f64) -> f64 {
    heel * (toe / heel).powf(p)
}

fn designed_q(p: f64, resonance: f64, ratio: f64) -> f64 {
    resonance * ratio.powf(0.5 - p)
}

/// Peak of a band pass `h`: its frequency, level and cookbook Q (from the
/// −3 dB edges on the bilinear transform's warped axis, where the
/// trapezoidal filter is exactly the analog one)
fn peak(h: &[f32], guess: f64) -> (f64, f64, f64) {
    let m = |f: f64| magnitude(h, f);
    let f0 = search(m, guess / 1.5, guess * 1.5, true);
    let top = m(f0);
    let edge = top / 2f64.sqrt();
    let f1 = crossing(m, edge, f0 / 8.0, f0);
    let f2 = crossing(m, edge, f0, (f0 * 8.0).min(0.45 * SR));
    let t = |f: f64| (PI * f / SR).tan();
    (f0, top, t(f0) / (t(f2) - t(f1)))
}

#[test]
fn conformance() {
    orx_test::conformance::check::<Wah>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&WAH, dir().join("ports.lock"));
}

#[test]
fn centre_q_and_level_follow_the_designed_curves() {
    let v = VOICES[0];
    for (heel, toe, resonance) in [(350.0, 2200.0, 4.0), (150.0, 1200.0, 2.5), (600.0, 4000.0, 9.0)] {
        for pedal in [0.0, 25.0, 50.0, 80.0, 100.0] {
            let params = [
                ("voicing", 0.0),
                ("pedal", pedal),
                ("heel", heel as f32),
                ("toe", toe as f32),
                ("resonance", resonance as f32),
            ];
            let h = impulse_response(&params);
            let p = f64::from(pedal) / 100.0;
            let f = centre(p, heel, toe);
            let q = designed_q(p, resonance, f64::from(v.q_ratio));
            let level_db = f64::from(v.level_db) + 10.0 * q.log10() + f64::from(v.tilt_db) * (p - 0.5);
            let (found, top, found_q) = peak(&h, f);
            let top_db = 20.0 * top.log10();
            println!(
                "{heel}-{toe} Hz, pedal {pedal} %: centre {found:.1} Hz ({f:.1}), Q {found_q:.3} ({q:.3}), peak {top_db:.2} dB ({level_db:.2})"
            );
            assert!((found / f - 1.0).abs() < 1e-3, "centre {found} Hz, designed {f} Hz");
            assert!((found_q / q - 1.0).abs() < 1e-3, "Q {found_q}, designed {q}");
            assert!((top_db - level_db).abs() < 0.02, "peak {top_db} dB, designed {level_db} dB");
        }
    }
}

#[test]
fn q_range_of_each_voicing() {
    // Default resonance 4: the classic pedal's 8 at the heel to 2 at the
    // toe; Modern stays within 4.9 to 3.3
    for (voicing, heel_q, toe_q) in [(0.0, 8.0, 2.0), (1.0, 4.0 * 1.5f64.sqrt(), 4.0 / 1.5f64.sqrt())] {
        for (pedal, expected) in [(0.0, heel_q), (100.0, toe_q)] {
            let h = impulse_response(&[("voicing", voicing), ("pedal", pedal)]);
            let f = centre(f64::from(pedal) / 100.0, 350.0, 2200.0);
            let (_, _, q) = peak(&h, f);
            println!("voicing {voicing}, pedal {pedal} %: Q {q:.2}");
            // Modern's low pass under the peak widens the measured -3 dB
            // band a little
            let tolerance = if voicing == 0.0 { 1e-3 } else { 0.12 };
            assert!((q / expected - 1.0).abs() < tolerance, "Q {q}, expected {expected}");
        }
    }
}

#[test]
fn modern_keeps_the_bass() {
    for pedal in [0.0, 50.0, 100.0] {
        let vintage = impulse_response(&[("voicing", 0.0), ("pedal", pedal)]);
        let modern = impulse_response(&[("voicing", 1.0), ("pedal", pedal)]);
        let (v, m) = (magnitude(&vintage, 82.0), magnitude(&modern, 82.0));
        println!("pedal {pedal} %: 82 Hz at {:.1} dB vintage, {:.1} dB modern", 20.0 * v.log10(), 20.0 * m.log10());
        // At least the low pass under the peak (the peak's skirt adds to
        // it with the pedal near the heel)
        assert!(20.0 * m.log10() > 20.0 * f64::from(VOICES[1].bass).log10() - 0.5);
        assert!(m > 1.5 * v);
    }
}

#[test]
fn level_stays_even_along_the_sweep() {
    // On a played chord the level changes by a few dB from heel to toe,
    // as the pedal's does, and both voicings sit near the dry level
    let input = guitar(96_000);
    let dry = orx_test::metrics::rms(&input);
    for voicing in [0.0, 1.0] {
        let levels: Vec<f32> = [0.0, 25.0, 50.0, 75.0, 100.0]
            .iter()
            .map(|&pedal| {
                let out = render(&input, &[("voicing", voicing), ("pedal", pedal)], 128);
                20.0 * (orx_test::metrics::rms(&out) / dry).log10()
            })
            .collect();
        println!("voicing {voicing}: {levels:.1?} dB");
        assert!(levels.iter().all(|l| (-6.0..=2.0).contains(l)), "{levels:?}");
    }
}

#[test]
fn pedal_glides_on_the_designed_s_curve() {
    // A step of the pedal: the sweep meter follows two 6 ms lags in series
    let mut r = runner(&[("pedal", 0.0)]);
    let input = [0.0f32; 1];
    let mut out = [0.0f32; 1];
    r.process(1, &[&input], &mut [&mut out], &mut NoStreams);
    r.set_param(at("pedal"), 100.0);
    let tau = f64::from(PEDAL_GLIDE_MS) * 1e-3 * SR;
    let mut worst = 0.0f64;
    for n in 1..=2400 {
        r.process(1, &[&input], &mut [&mut out], &mut NoStreams);
        let t = f64::from(n) / tau;
        let expected = 1.0 - (1.0 + t) * (-t).exp();
        worst = worst.max((f64::from(r.meter(at("sweep"))) - expected).abs());
    }
    println!("sweep meter within {worst:.2e} of the S-curve");
    assert!(worst < 5e-3, "{worst}");
}

/// Energy of `x` above 6 kHz, dB relative to its RMS (fourth-order high
/// pass)
fn treble_db(x: &[f32]) -> f32 {
    use orx_dsp::filter::Shape;
    use orx_dsp::filter::svf::{Svf, SvfCoeffs};
    let c = SvfCoeffs::new(Shape::Highpass, SR, 6000.0, 0.707, 0.0);
    let (mut a, mut b) = (Svf::new(c), Svf::new(c));
    let hp: Vec<f32> = x.iter().map(|&s| b.process(a.process(s))).collect();
    20.0 * (orx_test::metrics::rms(&hp[4800..]) / orx_test::metrics::rms(&x[4800..])).log10()
}

#[test]
fn a_midi_pedal_sweeps_without_zipper_noise() {
    // A 300 Hz tone and the pedal rocked heel to toe and back over 2 s as
    // a MIDI CC sends it: 128 values, one every 7.8 ms. The wah only moves
    // the tone's level and phase, so anything above 6 kHz is zipper noise.
    let len = 96_000;
    let input = signal::sine(300.0, 0.5, SR, len);
    let cc = |n: usize| {
        let t = n as f64 / len as f64;
        let tri = 1.0 - (2.0 * t - 1.0).abs();
        (tri * 127.0).round() / 127.0
    };
    let stepped = render_with(&input, &[("voicing", 0.0), ("resonance", 8.0)], 1, |r, n| {
        r.set_param(at("pedal"), (cc(n) * 100.0) as f32);
    });
    // The same pedal moving smoothly
    let smooth = render_with(&input, &[("voicing", 0.0), ("resonance", 8.0)], 1, |r, n| {
        let t = n as f64 / len as f64;
        r.set_param(at("pedal"), ((1.0 - (2.0 * t - 1.0).abs()) * 100.0) as f32);
    });
    // The steps applied as they come, without the glide
    let v = VOICES[0];
    let mut f = SweptSvf::default();
    let raw: Vec<f32> = input
        .iter()
        .enumerate()
        .map(|(n, &x)| {
            let p = cc(n) as f32;
            let freq = 350.0 * (2200.0f32 / 350.0).powf(p);
            let q = 8.0 * v.q_ratio.powf(0.5 - p);
            let b = f.process(x, warp(freq / SR as f32), 1.0 / q);
            b.band * 10f32.powf(v.level_db / 20.0) / q.sqrt()
        })
        .collect();
    let (s, m, r) = (treble_db(&stepped), treble_db(&smooth), treble_db(&raw));
    println!("above 6 kHz: {s:.1} dB stepped, {m:.1} dB smooth, {r:.1} dB steps without the glide");
    assert!(s < m + 3.0, "stepped pedal {s} dB, smooth {m} dB");
    assert!(s < r - 20.0, "glide only {} dB better than raw steps", r - s);
}

#[test]
fn stable_at_the_highest_resonance_under_a_rocking_pedal() {
    // Resonance 12 (Q 24 at the heel in Vintage), the pedal slammed heel to
    // toe every 64 samples, loud noise and a full-scale square in
    let len = 96_000;
    let noise = signal::noise(7, 1.0, len);
    let square: Vec<f32> = (0..len).map(|n| if (n / 80) % 2 == 0 { 1.0 } else { -1.0 }).collect();
    for input in [noise, square] {
        for voicing in [0.0, 1.0] {
            let out = render_with(&input, &[("voicing", voicing), ("resonance", 12.0), ("toe", 5000.0)], 64, |r, n| {
                r.set_param(at("pedal"), if (n / 64) % 2 == 0 { 0.0 } else { 100.0 });
            });
            let peak = orx_test::metrics::peak(&out);
            println!("voicing {voicing}: peak {peak:.2}");
            // A steady tone at the centre would come out at most at the
            // peak level, 6.5 dB + 10·log10(24) dB = 29 dB
            assert!(peak.is_finite() && peak < 28.0, "peak {peak}");
        }
    }
}

#[test]
fn block_size_independent_under_pedal_automation() {
    let input = guitar(20_000);
    let automate = |r: &mut Runner<Wah>, n: usize| {
        r.set_param(at("pedal"), ((n / 700) % 11) as f32 * 10.0);
        r.set_param(at("voicing"), ((n / 5000) % 2) as f32);
        r.set_param(at("resonance"), 2.0 + ((n / 3000) % 4) as f32 * 2.0);
    };
    // Changes land on multiples of 1 (every block size below divides the
    // automation periods, so all see the same values at the same frames)
    let reference = render_with(&input, &[], 1, automate);
    for block in [4, 20, 100] {
        let other = render_with(&input, &[], block, automate);
        assert_eq!(reference, other, "blocks of {block}");
    }
}

#[test]
fn parameter_jumps_do_not_click() {
    let len = 96_000;
    let input = signal::sine(220.0, 0.5, SR, len);
    let run = |jumps: bool| {
        render_with(&input, &[("pedal", 50.0)], 128, |r, n| {
            let high = jumps && (n / 1280) % 2 == 1;
            let pick = |a: f32, b: f32| if high { b } else { a };
            for (s, v) in [
                ("voicing", pick(0.0, 1.0)),
                ("resonance", pick(2.0, 10.0)),
                ("heel", pick(250.0, 500.0)),
                ("toe", pick(1500.0, 3000.0)),
                ("output", pick(-6.0, 0.0)),
            ] {
                r.set_param(at(s), v);
            }
        })
    };
    // The largest output of the jumping run, as a step of a sine at its
    // frequency, against the largest step it takes
    let out = run(true);
    let top = orx_test::metrics::peak(&out[4800..]);
    let sine_step = (std::f32::consts::TAU * 220.0 / SR as f32) * top;
    let step = largest_step(&out[4800..]);
    println!("largest step {step}, a 220 Hz sine at the peak level {sine_step}");
    assert!(step < 1.3 * sine_step, "step {step}, sine {sine_step}");
}

#[test]
fn pedal_jumps_do_not_click() {
    // The pedal slammed heel to toe on a steady tone: the glide turns it
    // into a sweep, with no step larger than the tone's own
    let len = 48_000;
    let input = signal::sine(500.0, 0.5, SR, len);
    let out = render_with(&input, &[], 128, |r, n| {
        r.set_param(at("pedal"), if (n / 4800) % 2 == 0 { 0.0 } else { 100.0 });
    });
    let top = orx_test::metrics::peak(&out[4800..]);
    let sine_step = (std::f32::consts::TAU * 500.0 / SR as f32) * top;
    let step = largest_step(&out[4800..]);
    println!("largest step {step}, a 500 Hz sine at the peak level {sine_step}");
    assert!(step < 1.3 * sine_step, "step {step}, sine {sine_step}");
}

fn golden(name: &str, params: &[(&str, f32)]) {
    let out = render(&guitar(48_000), params, 128);
    orx_test::golden::check(dir().join("tests/golden").join(format!("{name}.wav")), &[&out], SR as u32, 2e-5);
}

#[test]
fn golden_presets() {
    for preset in WAH.presets {
        golden(preset.id, preset.values);
    }
}

#[test]
fn lv2_build_matches_the_runner() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Wah>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of Wah, described by WAH
    let mut p = unsafe { host.instantiate(&d.raw, &WAH, true) }.unwrap();
    let params = [("voicing", 0.0), ("resonance", 6.0)];
    for (s, v) in params {
        p.set(at(s), v);
    }
    p.activate();
    let input = guitar(256 * 40);
    let mut out = Vec::new();
    for (k, chunk) in input.chunks(256).enumerate() {
        p.set(at("pedal"), (k % 10) as f32 * 10.0);
        p.input(0).copy_from_slice(chunk);
        orx_test::rt::no_alloc(|| p.run(256));
        out.extend_from_slice(p.output(0));
    }
    let reference = render_with(&input, &params, 256, |r, n| {
        r.set_param(at("pedal"), ((n / 256) % 10) as f32 * 10.0);
    });
    assert_eq!(out, reference);
}
