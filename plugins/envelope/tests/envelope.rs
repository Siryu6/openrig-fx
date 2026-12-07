//! OR Envelope Filter: conformance, the follower's attack and release
//! times, the filter's centre and Q against the envelope, level,
//! stability at the highest resonance, block size, clicks, golden files,
//! and the LV2 build of the same code.
#![allow(clippy::expect_used)]

use orx_envelope::{BP_LEVEL, ENVELOPE_FILTER, EnvelopeFilter, LP_LEVEL, RIPPLE_MS, position};
use orx_plugin::Config;
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_test::signal;
use std::f64::consts::PI;
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at(symbol: &str) -> usize {
    ENVELOPE_FILTER.port_index(symbol).expect("port symbol")
}

fn runner(params: &[(&str, f32)]) -> Runner<EnvelopeFilter> {
    let mut r = Runner::<EnvelopeFilter>::new(Config { sample_rate: SR, max_block: 512 });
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
    mut each: impl FnMut(&mut Runner<EnvelopeFilter>, usize),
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

/// Plucked notes, a new one every half second, louder and softer
fn guitar(len: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; len];
    for (k, (freq, amp)) in [(110.0, 0.6), (146.8, 0.3), (164.8, 0.5), (220.0, 0.2)].iter().cycle().enumerate() {
        let start = k * 24_000;
        if start >= len {
            break;
        }
        let note = signal::pluck(*freq, *amp, 0.8, SR, len - start);
        for (o, x) in out[start..].iter_mut().zip(note) {
            *o += x;
        }
    }
    out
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

/// Golden section search on a log scale for the maximum of `f`
fn search(f: impl Fn(f64) -> f64, lo: f64, hi: f64) -> f64 {
    let ratio = (5f64.sqrt() - 1.0) / 2.0;
    let (mut a, mut b) = (lo.ln(), hi.ln());
    for _ in 0..80 {
        let c = b - ratio * (b - a);
        let d = a + ratio * (b - a);
        if f(c.exp()) > f(d.exp()) {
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

/// Peak of a band pass `h`: frequency, level and cookbook Q (from the
/// −3 dB edges on the bilinear transform's warped axis)
fn peak(h: &[f32], guess: f64) -> (f64, f64, f64) {
    let m = |f: f64| magnitude(h, f);
    let f0 = search(m, guess / 1.5, guess * 1.5);
    let top = m(f0);
    let edge = top / 2f64.sqrt();
    let f1 = crossing(m, edge, f0 / 8.0, f0);
    let f2 = crossing(m, edge, f0, (f0 * 8.0).min(0.45 * SR));
    let t = |f: f64| (PI * f / SR).tan();
    (f0, top, t(f0) / (t(f2) - t(f1)))
}

#[test]
fn conformance() {
    orx_test::conformance::check::<EnvelopeFilter>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&ENVELOPE_FILTER, dir().join("ports.lock"));
}

/// Envelope read back from the sweep meter, one sample at a time, while
/// the input steps from `from` to `to`
fn envelope_after_step(params: &[(&str, f32)], from: f32, to: f32, len: usize) -> Vec<f64> {
    let mut r = runner(params);
    let mut out = [0.0f32; 1];
    for _ in 0..(SR as usize * 12) {
        r.process(1, &[&[from]], &mut [&mut out], &mut NoStreams);
    }
    (0..len)
        .map(|_| {
            r.process(1, &[&[to]], &mut [&mut out], &mut NoStreams);
            -(1.0 - f64::from(r.meter(at("sweep")))).ln()
        })
        .collect()
}

/// Time a step response of two one-pole lags in series (time constants
/// `a` and `b`) takes to cover the share `share` of the step
fn cascade_crossing(a: f64, b: f64, share: f64) -> f64 {
    let step = |t: f64| 1.0 - (a * (-t / a).exp() - b * (-t / b).exp()) / (a - b);
    let (mut lo, mut hi) = (0.0, 20.0 * (a + b));
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        if step(mid) < share {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

#[test]
fn follower_attack_and_release_match_the_settings() {
    // A steady input stepped up then down: the envelope covers 1 − 1/e of
    // the step in the attack (or release) time, plus the 3 ms ripple lag
    // after it (the response of two lags in series)
    let level = 0.5f32;
    for (attack, release) in [(1.0f32, 20.0f32), (8.0, 200.0), (30.0, 700.0), (100.0, 2000.0)] {
        let params = [("sensitivity", 0.0), ("attack", attack), ("release", release)];
        let share = 1.0 - (-1.0f64).exp();
        for (time, from, to) in [(attack, 0.0, level), (release, level, 0.0)] {
            let len = (f64::from(time) * 1e-3 * SR * 8.0) as usize + 4800;
            let env = envelope_after_step(&params, from, to, len);
            let target = f64::from(from) + share * f64::from(to - from);
            let n = env
                .iter()
                .position(|&e| if to > from { e >= target } else { e <= target })
                .expect("the envelope crosses");
            let found = n as f64 / SR * 1e3;
            let expected = cascade_crossing(f64::from(time), f64::from(RIPPLE_MS), share);
            println!("{time} ms: 63 % after {found:.2} ms, expected {expected:.2} ms");
            assert!((found - expected).abs() < (0.01 * expected).max(2e3 / SR), "{found} ms, expected {expected} ms");
        }
    }
}

/// Frequency of the filter for an envelope `e`, as designed
fn designed_centre(e: f64, low: f64, high: f64, down: bool) -> f64 {
    let p = f64::from(position(e as f32));
    let p = if down { 1.0 - p } else { p };
    low * (high / low).powf(p)
}

#[test]
fn centre_and_q_follow_the_envelope() {
    // A steady level holds the envelope (and the filter) still; a small
    // click on top of it then reads the band pass's response there
    let len = 1 << 15;
    for down in [false, true] {
        for (low, high, q) in [(200.0f64, 2500.0f64, 5.0f64), (80.0, 1200.0, 3.0), (400.0, 6000.0, 9.0)] {
            for level in [0.05f32, 0.3, 1.0, 3.0] {
                let params = [
                    ("type", 1.0),
                    ("direction", if down { 1.0 } else { 0.0 }),
                    ("sensitivity", 0.0),
                    ("attack", 100.0),
                    ("release", 2000.0),
                    ("low", low as f32),
                    ("high", high as f32),
                    ("resonance", q as f32),
                ];
                // Twice the level, so the f32 rounding of the filter's
                // state, which holds the level, stays small against the
                // response; with the slowest attack and release it moves
                // the envelope by 4e-4 of itself at most
                let settle = 192_000;
                let click = 2.0 * level;
                let mut input = vec![level; settle + len];
                input[settle] += click;
                let out = render(&input, &params, 512);
                let steady = render(&vec![level; settle + len], &params, 512);
                let h: Vec<f32> = out[settle..].iter().zip(&steady[settle..]).map(|(y, s)| (y - s) / click).collect();
                let f = designed_centre(f64::from(level), low, high, down);
                let (found, top, found_q) = peak(&h, f);
                let top_db = 20.0 * top.log10();
                let level_db = 20.0 * (f64::from(BP_LEVEL) * q.sqrt()).log10();
                println!(
                    "down {down}, {low}-{high} Hz, Q {q}, level {level}: centre {found:.1} Hz ({f:.1}), Q {found_q:.3}, peak {top_db:.2} dB ({level_db:.2})"
                );
                assert!((found / f - 1.0).abs() < 2e-3, "centre {found} Hz, designed {f} Hz");
                assert!((found_q / q - 1.0).abs() < 2e-3, "Q {found_q}, set {q}");
                assert!((top_db - level_db).abs() < 0.05, "peak {top_db} dB, designed {level_db} dB");
            }
        }
    }
}

#[test]
fn silence_parks_the_filter_at_the_start_of_its_sweep() {
    for (direction, expected) in [(0.0, 0.0), (1.0, 1.0)] {
        let mut r = runner(&[("direction", direction)]);
        let input = [0.0f32; 256];
        let mut out = [0.0f32; 256];
        for _ in 0..20 {
            r.process(256, &[&input], &mut [&mut out], &mut NoStreams);
        }
        assert!((r.meter(at("sweep")) - expected).abs() < 1e-6);
    }
}

#[test]
fn playing_sweeps_the_filter() {
    // Each pick takes the sweep up, the fade brings it back
    let input = guitar(96_000);
    let mut r = runner(&[]);
    let mut out = vec![0.0f32; 64];
    let mut sweep = Vec::new();
    for chunk in input.chunks(64) {
        r.process(chunk.len(), &[chunk], &mut [&mut out[..chunk.len()]], &mut NoStreams);
        sweep.push(r.meter(at("sweep")));
    }
    let (lo, hi) = sweep[100..].iter().fold((1.0f32, 0.0f32), |(a, b), &s| (a.min(s), b.max(s)));
    println!("sweep between {lo:.2} and {hi:.2}");
    assert!(hi > 0.7 && lo < 0.3, "{lo} to {hi}");
}

#[test]
fn level_stays_near_the_dry_signal() {
    // Played notes through every preset and both types at the defaults:
    // the effect sits within a few dB of the dry signal
    let input = guitar(96_000);
    let dry = orx_test::metrics::rms(&input);
    let mut cases: Vec<(&str, Vec<(&str, f32)>)> =
        ENVELOPE_FILTER.presets.iter().map(|p| (p.id, p.values.to_vec())).collect();
    cases.push(("low pass", vec![("type", 0.0)]));
    cases.push(("band pass", vec![("type", 1.0)]));
    cases.push(("low pass Q 12", vec![("type", 0.0), ("resonance", 12.0)]));
    cases.push(("band pass Q 12", vec![("type", 1.0), ("resonance", 12.0)]));
    for (name, params) in cases {
        let out = render(&input, &params, 128);
        let db = 20.0 * (orx_test::metrics::rms(&out) / dry).log10();
        println!("{name}: {db:.1} dB");
        assert!((-5.0..=2.0).contains(&db), "{name}: {db} dB");
    }
}

#[test]
fn stable_at_the_highest_resonance_and_fastest_envelope() {
    // Q 12, the fastest attack and release and the highest sensitivity:
    // the envelope follows the waveform itself and sweeps the filter at
    // audio rate over the widest range
    let len = 96_000;
    let noise = signal::noise(7, 1.0, len);
    let square: Vec<f32> = (0..len).map(|n| if (n / 80) % 2 == 0 { 1.0 } else { -1.0 }).collect();
    let bursts: Vec<f32> = noise.iter().enumerate().map(|(n, x)| if (n / 300) % 2 == 0 { *x } else { 0.0 }).collect();
    for input in [noise, square, bursts] {
        for kind in [0.0, 1.0] {
            for direction in [0.0, 1.0] {
                let params = [
                    ("type", kind),
                    ("direction", direction),
                    ("resonance", 12.0),
                    ("sensitivity", 40.0),
                    ("attack", 1.0),
                    ("release", 20.0),
                    ("low", 50.0),
                    ("high", 8000.0),
                    ("output", 12.0),
                ];
                let out = render(&input, &params, 64);
                let peak = orx_test::metrics::peak(&out);
                println!("type {kind}, direction {direction}: peak {peak:.2}");
                // At most what a steady tone at the centre gets: the low
                // pass's or band pass's peak, times 4 for the +12 dB output
                let bound = 4.0 * (LP_LEVEL * 12f32.powf(0.75)).max(BP_LEVEL * 12f32.sqrt());
                assert!(peak.is_finite() && peak < bound, "peak {peak}, bound {bound}");
            }
        }
    }
}

#[test]
fn block_size_independent_under_automation() {
    let input = guitar(20_000);
    let automate = |r: &mut Runner<EnvelopeFilter>, n: usize| {
        r.set_param(at("type"), ((n / 5000) % 2) as f32);
        r.set_param(at("direction"), ((n / 7000) % 2) as f32);
        r.set_param(at("resonance"), 2.0 + ((n / 3000) % 4) as f32 * 2.0);
        r.set_param(at("attack"), 2.0 + ((n / 2000) % 3) as f32 * 10.0);
        r.set_param(at("sensitivity"), ((n / 4000) % 3) as f32 * 12.0);
    };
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
    let out = render_with(&input, &[], 128, |r, n| {
        let high = (n / 1280) % 2 == 1;
        let pick = |a: f32, b: f32| if high { b } else { a };
        for (s, v) in [
            ("type", pick(0.0, 1.0)),
            ("direction", pick(0.0, 1.0)),
            ("resonance", pick(2.0, 10.0)),
            ("low", pick(150.0, 400.0)),
            ("high", pick(1500.0, 4000.0)),
            ("sensitivity", pick(6.0, 30.0)),
            ("attack", pick(1.0, 50.0)),
            ("release", pick(30.0, 1000.0)),
            ("mix", pick(40.0, 100.0)),
            ("output", pick(-6.0, 0.0)),
        ] {
            r.set_param(at(s), v);
        }
    });
    let top = orx_test::metrics::peak(&out[4800..]);
    let sine_step = (std::f32::consts::TAU * 220.0 / SR as f32) * top;
    let step = largest_step(&out[4800..]);
    println!("largest step {step}, a 220 Hz sine at the peak level {sine_step}");
    assert!(step < 1.3 * sine_step, "step {step}, sine {sine_step}");
}

#[test]
fn mix_zero_is_the_dry_signal() {
    let input = guitar(9600);
    let out = render(&input, &[("mix", 0.0), ("resonance", 12.0)], 128);
    let worst = input.iter().zip(&out).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-6, "{worst}");
}

fn golden(name: &str, params: &[(&str, f32)]) {
    let out = render(&guitar(48_000), params, 128);
    orx_test::golden::check(dir().join("tests/golden").join(format!("{name}.wav")), &[&out], SR as u32, 2e-5);
}

#[test]
fn golden_presets() {
    for preset in ENVELOPE_FILTER.presets {
        golden(preset.id, preset.values);
    }
}

#[test]
fn lv2_build_matches_the_runner() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<EnvelopeFilter>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of EnvelopeFilter, described by ENVELOPE_FILTER
    let mut p = unsafe { host.instantiate(&d.raw, &ENVELOPE_FILTER, true) }.unwrap();
    let params = [("type", 1.0), ("resonance", 6.0)];
    for (s, v) in params {
        p.set(at(s), v);
    }
    p.activate();
    let input = guitar(256 * 40);
    let mut out = Vec::new();
    for (k, chunk) in input.chunks(256).enumerate() {
        p.set(at("direction"), (k / 20) as f32);
        p.input(0).copy_from_slice(chunk);
        orx_test::rt::no_alloc(|| p.run(256));
        out.extend_from_slice(p.output(0));
    }
    let reference = render_with(&input, &params, 256, |r, n| {
        r.set_param(at("direction"), (n / 256 / 20) as f32);
    });
    assert_eq!(out, reference);
}
