//! OR Flanger: conformance, the comb against its closed forms (notches,
//! regeneration), the zero crossing of the thru-zero voicing, loop
//! stability, smoothness of the sweep, golden files, and the LV2 build of
//! the same code.
#![allow(clippy::expect_used)]

use orx_flanger::sweep::{bbd_delay, tz_offset, tz_reference};
use orx_flanger::{MONO, Mono, STEREO, Stereo};
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_plugin::{Config, Event, EventKind, Plugin, Position};
use orx_test::{metrics, signal};
use std::f64::consts::{PI, TAU};
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;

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

fn mono(input: &[f32], params: &[(&str, f32)]) -> Vec<f32> {
    render::<Mono>(&[input.to_vec()], params, 128, &[]).swap_remove(0)
}

fn guitar(len: usize) -> Vec<f32> {
    let a = signal::pluck(110.0, 0.6, 1.5, SR, len);
    let b = signal::pluck(164.8, 0.4, 1.2, SR, len);
    a.iter().zip(&b).map(|(x, y)| x + y).collect()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// Largest step between two samples
fn largest_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Complex response of the impulse response `h` at `freq`
fn response(h: &[f32], freq: f64) -> (f64, f64) {
    h.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, v)| {
        let p = TAU * freq * n as f64 / SR;
        (re + f64::from(*v) * p.cos(), im - f64::from(*v) * p.sin())
    })
}

fn ms(samples: f64) -> f32 {
    (samples / SR * 1000.0) as f32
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
fn every_mode_is_block_size_independent() {
    let input = guitar(20_000);
    for (mode, shape, feedback) in [(0.0, 0.0, 80.0), (0.0, 1.0, -60.0), (1.0, 0.0, 50.0), (1.0, 1.0, -90.0)] {
        let params = [
            ("mode", mode),
            ("shape", shape),
            ("feedback", feedback),
            ("depth", 90.0),
            ("rate", 3.0),
            ("manual", 0.4),
            ("spread", 120.0),
        ];
        let stereo = [input.clone(), input.iter().map(|x| -x).collect()];
        let reference = render::<Stereo>(&stereo, &params, 512, &[]);
        for block in [1, 13, 128] {
            let other = render::<Stereo>(&stereo, &params, block, &[]);
            for (a, b) in reference.iter().zip(&other) {
                assert_eq!(a, b, "mode {mode}, shape {shape}, feedback {feedback}, blocks of {block}");
            }
        }
    }
}

#[test]
fn zero_mix_is_the_dry_signal_at_the_reported_latency() {
    let input = guitar(24_000);
    // BBD: bit-transparent, no latency
    let out = mono(&input, &[("mode", 0.0), ("mix", 0.0), ("feedback", 90.0), ("depth", 100.0)]);
    assert_eq!(out, input);
    // Thru-zero: the input exactly, delayed by the latency it reports
    let reference = tz_reference(SR);
    let mut r = Runner::<Mono>::new(Config { sample_rate: SR, max_block: 128 });
    r.set_param(at::<Mono>("mode"), 1.0);
    r.set_param(at::<Mono>("mix"), 0.0);
    r.activate();
    let mut out = vec![0.0; input.len()];
    for (i, o) in input.chunks(128).zip(out.chunks_mut(128)) {
        r.process(i.len(), &[i], &mut [o], &mut NoStreams);
    }
    assert_eq!(r.latency() as usize, reference);
    assert_eq!(Mono::max_latency(&Config { sample_rate: SR, max_block: 128 }) as usize, reference);
    println!("thru-zero latency: {reference} samples ({:.2} ms)", ms(reference as f64));
    assert_eq!(&out[reference..], &input[..input.len() - reference]);
    assert!(out[..reference].iter().all(|x| *x == 0.0));
}

#[test]
fn thru_zero_comb_matches_the_closed_form() {
    // Frozen LFO (depth 0): the inverted copy τ = Manual behind the dry
    // signal, mixed half and half: |H| = |sin(π f τ)|, notches at k/τ
    let manual = 1.13f32;
    let tau = f64::from(manual) * 0.001 * SR;
    let h = mono(&signal::impulse(0, 4_096), &[("mode", 1.0), ("depth", 0.0), ("manual", manual), ("feedback", 0.0)]);
    let mut worst = 0.0f64;
    for k in 1..800 {
        let f = k as f64 * 20.0;
        let (re, im) = response(&h, f);
        let expected = (PI * f * tau / SR).sin().abs();
        worst = worst.max(((re * re + im * im).sqrt() - expected).abs());
    }
    let mut deepest = f64::MIN;
    for k in 1..=18 {
        let notch = k as f64 * SR / tau;
        let (re, im) = response(&h, notch);
        deepest = deepest.max(db((re * re + im * im).sqrt()));
    }
    println!("thru-zero comb: largest error {worst:.1e} to 16 kHz, notches k/τ below {deepest:.1} dB");
    assert!(worst < 5e-3, "largest error {worst}");
    assert!(deepest < -45.0, "shallowest notch {deepest} dB");
}

#[test]
fn bbd_notches_sit_at_odd_multiples_of_half_the_inverse_delay() {
    // Frozen LFO, regeneration off: the BBD copy added to the dry signal
    // nulls at (k + ½)/d, d = Manual (the filters' delay taken off the
    // line). Each notch is found by probing around it with steady tones.
    let manual = 1.13f32;
    let d = f64::from(manual) * 0.001;
    let params = [("mode", 0.0), ("depth", 0.0), ("manual", manual), ("feedback", 0.0)];
    let level = |f: f64| {
        let out = mono(&signal::sine(f, 0.25, SR, 9_600), &params);
        f64::from(metrics::tone_amplitude(&out[4_800..], f, SR) / 0.25)
    };
    for k in 0..4 {
        let expected = (k as f64 + 0.5) / d;
        let (mut best, mut best_level) = (expected, f64::MAX);
        for j in -15..=15 {
            let f = expected * (1.0 + j as f64 * 0.001);
            let l = level(f);
            if l < best_level {
                (best, best_level) = (f, l);
            }
        }
        let peak = level((k as f64 + 1.0) / d);
        let error = best / expected - 1.0;
        println!(
            "BBD notch {k}: {best:.1} Hz for {expected:.1} ({:+.2} %), {:.1} dB, peak after it {:+.1} dB",
            error * 100.0,
            db(best_level),
            db(peak)
        );
        assert!(error.abs() < 0.006, "notch {k} at {best} Hz, expected {expected}");
        assert!(db(best_level) < -28.0, "notch {k}: {} dB", db(best_level));
        assert!(db(peak).abs() < 1.0, "peak {k}: {} dB", db(peak));
    }
}

#[test]
fn regeneration_matches_the_closed_form() {
    // Thru-zero, frozen: the copy runs through a feedback comb on its own
    // line, H = ½·z^−D − ½·g·z^−L / (1 − fb·z^−L), L = D + τ and
    // g = √(1 − fb²) the input's compensation
    let manual = 2.0f32;
    let reference = tz_reference(SR) as f64;
    let tau = f64::from(manual) * 0.001 * SR;
    let lag = reference + tau;
    for fb in [0.9f64, -0.9] {
        let params = [("mode", 1.0), ("depth", 0.0), ("manual", manual), ("feedback", (fb * 100.0) as f32)];
        let h = mono(&signal::impulse(0, 96_000), &params);
        let g = (1.0 - fb * fb).sqrt();
        let mut worst = 0.0f64;
        for k in 1..400 {
            let f = k as f64 * 25.0;
            let (re, im) = response(&h, f);
            let w = TAU * f / SR;
            // 1 − fb·e^(−jωL)
            let (dr, di) = (1.0 - fb * (w * lag).cos(), fb * (w * lag).sin());
            // g·e^(−jωL) / (1 − fb·e^(−jωL))
            let (nr, ni) = (g * (w * lag).cos(), -g * (w * lag).sin());
            let den = dr * dr + di * di;
            let (cr, ci) = ((nr * dr + ni * di) / den, (ni * dr - nr * di) / den);
            let (er, ei) = (0.5 * (w * reference).cos() - 0.5 * cr, -0.5 * (w * reference).sin() - 0.5 * ci);
            let size = (er * er + ei * ei).sqrt().max(1.0);
            worst = worst.max(((re - er).powi(2) + (im - ei).powi(2)).sqrt() / size);
        }
        println!("regeneration {fb:+}: largest relative error {worst:.1e}");
        assert!(worst < 2e-2, "regeneration {fb}: error {worst}");
    }
}

#[test]
fn thru_zero_cancels_where_the_copy_meets_the_dry_signal() {
    // Full depth at 1 Hz: τ = −Manual·tri(φ), zero at φ = 0 and ½. A
    // 220 Hz tone (no other null within ±Manual = 3 ms) vanishes there.
    let input = signal::sine(220.0, 0.5, SR, 72_000);
    let params = [("mode", 1.0), ("depth", 100.0), ("rate", 1.0), ("manual", 3.0), ("feedback", 0.0)];
    let out = mono(&input, &params);
    let latency = tz_reference(SR);
    // Level in 2 ms windows, against the input's, by the frame the LFO
    // was at
    let window = 96;
    let levels: Vec<(usize, f64)> = (latency..out.len() - window)
        .step_by(24)
        .map(|n| (n + window / 2, db(f64::from(metrics::rms(&out[n..n + window])) / (0.5 / 2f64.sqrt()))))
        .collect();
    let around = |t: usize, half: usize| levels.iter().filter(move |(n, _)| n.abs_diff(t) <= half);
    let (at, lowest) =
        around(24_000, 2_400).fold((0, f64::MAX), |(bn, bl), (n, l)| if *l < bl { (*n, *l) } else { (bn, bl) });
    let elsewhere = levels
        .iter()
        .filter(|(n, _)| (0..=3).all(|k| n.abs_diff(k * 24_000) > 2_400))
        .fold(f64::MIN, |m, (_, l)| m.max(*l));
    let quietest_elsewhere = levels
        .iter()
        .filter(|(n, _)| (0..=3).all(|k| n.abs_diff(k * 24_000) > 2_400))
        .fold(f64::MAX, |m, (_, l)| m.min(*l));
    println!(
        "thru-zero: {lowest:.1} dB at frame {at} (zero crossing at 24000), {quietest_elsewhere:.1} to {elsewhere:.1} dB elsewhere"
    );
    assert!(lowest < -40.0, "deepest {lowest} dB");
    assert!(at.abs_diff(24_000) <= 96, "deepest at {at}");
    assert!(quietest_elsewhere > -20.0, "quietest elsewhere {quietest_elsewhere} dB");
}

#[test]
fn thru_zero_copy_leads_the_dry_signal_at_the_top_of_the_sweep() {
    // Wet only at the slowest rate: a click at φ = ¼ (τ = −Manual) comes
    // out Manual before the latency, one at φ ≈ 0 at the latency
    let rate = 0.05;
    let manual = 2.5f32;
    let len = 260_000;
    let quarter = (0.25 / rate * SR) as usize;
    let mut clicks = vec![0.0; len];
    clicks[quarter] = 1.0;
    clicks[48] = 1.0;
    let params =
        [("mode", 1.0), ("mix", 100.0), ("depth", 100.0), ("rate", rate as f32), ("manual", manual), ("feedback", 0.0)];
    let out = mono(&clicks, &params);
    let latency = tz_reference(SR) as f64;
    let centroid = |from: usize| {
        let (mut sum, mut weight) = (0.0, 0.0);
        for k in 0..2 * latency as usize {
            let e = f64::from(out[from + k]).powi(2);
            sum += e * k as f64;
            weight += e;
        }
        sum / weight
    };
    let lead = latency - centroid(quarter);
    let start = centroid(48) - latency;
    println!("thru-zero: copy {lead:.2} samples ahead at the top, {start:+.2} at the start");
    let expected = f64::from(manual) * 0.001 * SR;
    assert!((lead - expected).abs() < 0.5, "lead {lead}, expected {expected}");
    // Near φ = 0 the copy is a tiny offset away: τ = −Manual·4·rate·t
    let tau0 = -expected * 4.0 * rate * (48.0 + latency) / SR;
    assert!((start - tau0).abs() < 0.2, "start {start}, expected {tau0}");
    assert!(out.iter().all(|x| x.is_finite()));
    // The sweep's closed form is the one the plugin uses
    assert_eq!(tz_offset(1.0, 1.0, 1.0), -1.0);
    assert!((bbd_delay(1.0, 1.0, 1.0) - 10.0).abs() < 1e-5);
}

#[test]
fn stereo_spread_mirrors_the_sweep() {
    // Thru-zero wet only, full depth, 180°: the right copy is the left
    // one mirrored about the dry signal, so their delays sum to twice the
    // latency
    let len = 4 * 48_000;
    let spacing = 2_400;
    let mut clicks = vec![0.0; len];
    for n in (spacing..len - spacing).step_by(spacing) {
        clicks[n] = 1.0;
    }
    let params = [
        ("mode", 1.0),
        ("mix", 100.0),
        ("depth", 100.0),
        ("rate", 0.7),
        ("manual", 3.0),
        ("feedback", 0.0),
        ("spread", 180.0),
    ];
    let out = render::<Stereo>(&[clicks.clone(), clicks], &params, 128, &[]);
    let latency = tz_reference(SR) as f64;
    let centroid = |y: &[f32], n: usize| {
        let (mut sum, mut weight) = (0.0, 0.0);
        for k in 0..2 * latency as usize + 8 {
            let e = f64::from(y[n + k]).powi(2);
            sum += e * k as f64;
            weight += e;
        }
        sum / weight
    };
    let mut swing = (f64::MAX, f64::MIN);
    for n in (spacing..len - spacing).step_by(spacing) {
        let (l, r) = (centroid(&out[0], n), centroid(&out[1], n));
        swing = (swing.0.min(l), swing.1.max(l));
        // Each read head meets its click at a slightly different time,
        // the delays moving by up to 400 samples a second meanwhile
        assert!((l + r - 2.0 * latency).abs() < 3.0, "{l} + {r}");
    }
    assert!(swing.1 - swing.0 > 1.8 * 144.0, "swing {swing:?}");
}

#[test]
fn feedback_stays_bounded_at_full_regeneration() {
    // Loud noise then silence, at both ends of the range, short and long
    // delays, a fast sweep: bounded, finite, and the tail dies away
    let mut input = signal::noise(5, 1.0, 48_000);
    input.extend(signal::sine(1_000.0, 1.0, SR, 24_000));
    input.extend(vec![0.0; 96_000]);
    for mode in [0.0, 1.0] {
        for fb in [95.0, -95.0] {
            for manual in [0.15, 5.0] {
                let params = [("mode", mode), ("feedback", fb), ("manual", manual), ("depth", 100.0), ("rate", 3.0)];
                let out = mono(&input, &params);
                let peak = metrics::peak(&out);
                let first = metrics::rms(&out[72_000..84_000]);
                let last = metrics::rms(&out[156_000..168_000]);
                println!(
                    "mode {mode}, regen {fb:+}, manual {manual} ms: peak {peak:.2}, tail {:.1} then {:.1} dB",
                    db(f64::from(first)),
                    db(f64::from(last))
                );
                assert!(out.iter().all(|x| x.is_finite()));
                assert!(peak < 3.0, "peak {peak}");
                assert!(db(f64::from(last)) < db(f64::from(first)) - 10.0 || last < 1e-6, "{first} then {last}");
            }
        }
    }
}

#[test]
fn sweep_is_smooth_across_samples() {
    // A 12 kHz tone through the copy alone while the delay slides across
    // dozens of samples: its level stays put (a 4-point interpolator
    // would pulse by about a decibel each time it crosses a sample). On
    // the thru-zero line, full band: on the BBD one the compander's
    // ripple mistracks with the delay, as on the real chips, and covers
    // what the interpolator does (the reader is the same).
    let freq = 12_000.0;
    let input = signal::sine(freq, 0.5, SR, 96_000);
    let params = [("mode", 1.0), ("mix", 100.0), ("depth", 100.0), ("rate", 0.05), ("manual", 1.0), ("feedback", 0.0)];
    let out = mono(&input, &params);
    let levels: Vec<f64> =
        out[24_000..].chunks(480).map(|w| db(f64::from(metrics::tone_amplitude(w, freq, SR)) / 0.5)).collect();
    let (lo, hi) = levels.iter().fold((f64::MAX, f64::MIN), |(lo, hi), l| (lo.min(*l), hi.max(*l)));
    println!("12 kHz level from {lo:.3} to {hi:.3} dB while sweeping");
    assert!(hi - lo < 0.15, "{lo} to {hi} dB");
}

#[test]
fn lfo_rate_is_exact() {
    // After 10 s the phase meter reads the fractional part of rate × 10
    let len = 480_000;
    for rate in [0.05f32, 0.25, 3.7, 10.0] {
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
fn bbd_is_darker_than_thru_zero() {
    // The copy alone, white noise in: above 10 kHz the BBD line's filters
    // take it well down, the tape-style line keeps it
    let highs = |mode: f32| {
        let out = mono(&signal::noise(11, 0.3, 48_000), &[("mode", mode), ("mix", 100.0), ("depth", 0.0)]);
        let tail = &out[24_000..];
        let (mut sum, mut count) = (0.0, 0);
        for f in (10_500..20_000).step_by(500) {
            sum += f64::from(metrics::tone_amplitude(tail, f64::from(f), SR)).powi(2);
            count += 1;
        }
        db((sum / f64::from(count)).sqrt())
    };
    let (bbd, tz) = (highs(0.0), highs(1.0));
    println!("above 10 kHz: BBD {bbd:.1} dB, thru-zero {tz:.1} dB");
    assert!(tz - bbd > 10.0, "BBD {bbd} dB, thru-zero {tz} dB");
}

/// Largest step of a 110 Hz tone through the flanger while `change`
/// sets parameters before each block `k`
fn steps(base: &[(&str, f32)], change: impl Fn(usize, &mut dyn FnMut(&str, f32))) -> f32 {
    let len = 72_000;
    let input = signal::sine(110.0, 0.5, SR, len);
    let mut r = Runner::<Stereo>::new(Config { sample_rate: SR, max_block: 128 });
    for (s, v) in base {
        r.set_param(at::<Stereo>(s), *v);
    }
    r.activate();
    let mut out = [vec![0.0; len], vec![0.0; len]];
    let [l, rr] = &mut out;
    for (k, ((i, ol), or)) in input.chunks(128).zip(l.chunks_mut(128)).zip(rr.chunks_mut(128)).enumerate() {
        change(k, &mut |s, v| r.set_param(at::<Stereo>(s), v));
        r.process(i.len(), &[i, i], &mut [ol, or], &mut NoStreams);
    }
    out.iter().map(|o| largest_step(&o[12_000..])).fold(0.0, f32::max)
}

#[test]
fn parameter_jumps_do_not_click() {
    // Every control jumps between two settings every 10 blocks; the output
    // never steps further than when it sits at either setting or midway
    let base = [("depth", 60.0), ("rate", 0.5), ("feedback", 50.0), ("manual", 1.0)];
    for mode in [0.0, 1.0] {
        for (symbol, a, b) in [
            ("depth", 0.0, 100.0),
            ("manual", 0.15, 5.0),
            ("feedback", -95.0, 95.0),
            ("mix", 0.0, 100.0),
            ("rate", 0.05, 10.0),
            ("shape", 0.0, 1.0),
            ("spread", 0.0, 180.0),
            ("output", -12.0, 0.0),
        ] {
            let pick = |k: usize| if k / 10 % 2 == 1 { b } else { a };
            let steady_a = steps(&base, |_, set| {
                set("mode", mode);
                set(symbol, a);
            });
            let steady_b = steps(&base, |_, set| {
                set("mode", mode);
                set(symbol, b);
            });
            let switching = steps(&base, |k, set| {
                set("mode", mode);
                set(symbol, pick(k));
            });
            // Midway (regeneration off, half mix…) may be the loudest
            let steady_mid = steps(&base, |_, set| {
                set("mode", mode);
                set(symbol, 0.5 * (a + b));
            });
            let steady = steady_a.max(steady_b).max(steady_mid);
            println!("mode {mode}, {symbol}: largest step {switching:.5} switching, {steady:.5} steady");
            assert!(switching < 1.1 * steady, "mode {mode}, {symbol}: step {switching}, steady {steady}");
        }
    }
}

#[test]
fn mode_changes_do_not_click() {
    let base = [("depth", 40.0), ("rate", 0.5), ("feedback", 40.0), ("manual", 1.0)];
    let steady_a = steps(&base, |_, set| set("mode", 0.0));
    let steady_b = steps(&base, |_, set| set("mode", 1.0));
    let switching = steps(&base, |k, set| set("mode", (k / 20 % 2) as f32));
    let steady = steady_a.max(steady_b);
    println!("largest step: {steady} steady, {switching} switching modes");
    assert!(switching < 1.1 * steady, "step {switching}, steady {steady}");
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
    for preset in STEREO.presets.iter().filter(|p| p.id == "classic-jet" || p.id == "thru-zero") {
        golden::<Stereo>(&format!("stereo-{}", preset.id), preset.values);
    }
}

#[test]
fn lv2_build_matches_the_runner() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Stereo>();
    let host = Host::new(SR, 256);
    for mode in [0.0, 1.0] {
        // SAFETY: the descriptor of Stereo, described by STEREO
        let mut p = unsafe { host.instantiate(&d.raw, &STEREO, true) }.unwrap();
        let params = [("mode", mode), ("depth", 70.0), ("feedback", -60.0), ("shape", 1.0), ("spread", 120.0)];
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
        assert_eq!(out[0], reference[0], "mode {mode}");
        assert_eq!(out[1], reference[1], "mode {mode}");
        let latency = p.get(at::<Stereo>("latency"));
        let expected = if mode == 1.0 { tz_reference(SR) as f32 } else { 0.0 };
        assert_eq!(latency, expected, "mode {mode}");
    }
}
