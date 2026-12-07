//! OR Chorus: conformance, exact nulls, the sweep against its closed
//! form, the BBD voicing's measurements, golden files, and the LV2 build
//! of the same code.
#![allow(clippy::expect_used)]

use orx_chorus::{MONO, Mono, STEREO, Stereo};
use orx_dsp::filter::Shape;
use orx_dsp::filter::svf::{Svf, SvfCoeffs};
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_plugin::{Config, Event, EventKind, Plugin, Position};
use orx_test::{metrics, signal};
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;
/// Centre delay and full-depth excursion, samples at 48 kHz
const CENTER: f64 = 336.0;
const SWEEP: f64 = 144.0;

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

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// Largest step between two samples
fn largest_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Triangle of the LFO, phase in turns
fn tri(phase: f64) -> f64 {
    let p = phase.rem_euclid(1.0);
    if p < 0.25 {
        4.0 * p
    } else if p < 0.75 {
        2.0 - 4.0 * p
    } else {
        4.0 * p - 4.0
    }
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
    for (mode, noise) in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0)] {
        let params = [("mode", mode), ("noise", noise), ("depth", 90.0), ("rate", 3.0), ("spread", 120.0)];
        let stereo = [input.clone(), input.iter().map(|x| -x).collect()];
        let reference = render::<Stereo>(&stereo, &params, 512, &[]);
        for block in [1, 13, 128] {
            let other = render::<Stereo>(&stereo, &params, block, &[]);
            for (a, b) in reference.iter().zip(&other) {
                assert_eq!(a, b, "mode {mode}, noise {noise}, blocks of {block}");
            }
        }
    }
}

#[test]
fn zero_mix_is_transparent() {
    let input = guitar(24_000);
    for mode in [0.0, 1.0] {
        let params = [("mode", mode), ("mix", 0.0), ("noise", 1.0), ("depth", 100.0)];
        let out = render::<Mono>(std::slice::from_ref(&input), &params, 128, &[]);
        assert_eq!(out[0], input, "mode {mode}");
    }
    let stereo = [input.clone(), signal::noise(3, 0.5, 24_000)];
    let out = render::<Stereo>(&stereo, &[("mix", 0.0)], 128, &[]);
    assert_eq!(out[0], stereo[0]);
    assert_eq!(out[1], stereo[1]);
}

#[test]
fn clean_wet_is_the_filtered_delay() {
    // Depth 0, wet only: the input 7 ms later through the tone low pass
    let input = guitar(48_000);
    let params = [("mode", 1.0), ("depth", 0.0), ("mix", 100.0), ("tone", 75.0)];
    let out = render::<Mono>(std::slice::from_ref(&input), &params, 128, &[]);
    let mut lp = Svf::new(SvfCoeffs::new(Shape::Lowpass, SR, 1000.0 * 16f64.powf(0.75), 0.5f64.sqrt(), 0.0));
    let delay = CENTER as usize;
    let reference: Vec<f32> =
        (0..input.len()).map(|i| lp.process(if i >= delay { input[i - delay] } else { 0.0 })).collect();
    let null = metrics::null_db(&reference, &out[0]);
    assert!(null < -110.0, "null depth {null} dB");
}

/// Delay of each click of a click train through a wet-only clean chorus,
/// against the time the click went in: (input frame, delay in samples)
fn click_delays<P: Plugin>(params: &[(&str, f32)], channel: usize) -> Vec<(usize, f64)> {
    let len = 4 * 48_000;
    let spacing = 2_400;
    let mut clicks = vec![0.0; len];
    for n in (spacing..len - spacing).step_by(spacing) {
        clicks[n] = 1.0;
    }
    let inputs = vec![clicks; P::INFO.audio_inputs()];
    let mut all = vec![("mode", 1.0), ("mix", 100.0), ("tone", 100.0)];
    all.extend_from_slice(params);
    let out = render::<P>(&inputs, &all, 128, &[]);
    let y = &out[channel];
    (spacing..len - spacing)
        .step_by(spacing)
        .map(|n| {
            // Energy centroid of the response, in the window the sweep allows
            let (mut sum, mut weight) = (0.0, 0.0);
            for k in 150..650 {
                let e = f64::from(y[n + k]).powi(2);
                sum += e * k as f64;
                weight += e;
            }
            (n, sum / weight)
        })
        .collect()
}

#[test]
fn delay_follows_the_triangle() {
    // Rate 1.3 Hz, full depth: each click comes out at the delay the read
    // head had when it reached it, d = c + A·tri(f·(n + d)/fs)
    let rate = 1.3;
    let mut worst = 0.0f64;
    for (n, measured) in click_delays::<Mono>(&[("depth", 100.0), ("rate", rate as f32)], 0) {
        let mut d = CENTER;
        for _ in 0..20 {
            d = CENTER + SWEEP * tri(rate * (n as f64 + d) / SR);
        }
        worst = worst.max((measured - d).abs());
    }
    println!("largest delay error: {worst:.3} samples");
    // The tone filter's group delay at 16 kHz is about 0.7 samples
    assert!(worst < 1.2, "largest delay error {worst} samples");
}

#[test]
fn stereo_spread_mirrors_the_sweep() {
    // At 180°, the right delay is the left one mirrored about the centre
    let params = [("depth", 100.0), ("rate", 0.9), ("spread", 180.0)];
    let left = click_delays::<Stereo>(&params, 0);
    let right = click_delays::<Stereo>(&params, 1);
    let swing = left.iter().map(|(_, d)| *d).fold(0.0f64, f64::max) - left.iter().map(|(_, d)| *d).fold(1e9, f64::min);
    assert!(swing > 1.8 * SWEEP, "swing {swing}");
    for ((_, l), (_, r)) in left.iter().zip(&right) {
        // Each read head meets its click at a slightly different time:
        // the sum stays within a few samples of twice the centre
        assert!((l + r - 2.0 * (CENTER + 0.68)).abs() < 4.0, "{l} + {r}");
    }
}

#[test]
fn lfo_rate_is_exact() {
    // After 10 s the phase meter reads the fractional part of rate × 10
    let len = 480_000;
    for rate in [0.05f32, 0.8, 3.7, 10.0] {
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

/// Level above 10 kHz of the wet signal of `mode`, white noise in, dB
fn highs(mode: f32) -> f64 {
    let input = signal::noise(11, 0.3, 48_000);
    let params = [("mode", mode), ("mix", 100.0), ("depth", 0.0), ("tone", 100.0)];
    let out = &render::<Mono>(&[input], &params, 128, &[])[0];
    let mut hp = Svf::new(SvfCoeffs::new(Shape::Highpass, SR, 10_000.0, 0.5f64.sqrt(), 0.0));
    let high: Vec<f32> = out[24_000..].iter().map(|x| hp.process(*x)).collect();
    db(rms(&high))
}

#[test]
fn bbd_is_darker_than_clean() {
    let (bbd, clean) = (highs(0.0), highs(1.0));
    println!("above 10 kHz: BBD {bbd:.1} dB, clean {clean:.1} dB");
    assert!(clean - bbd > 15.0, "BBD {bbd} dB, clean {clean} dB");
}

#[test]
fn bbd_compander_keeps_the_level() {
    // A steady tone comes out of the companded line at its own level
    for amp in [0.05f32, 0.3, 0.8] {
        let input = signal::sine(440.0, amp, SR, 48_000);
        let params = [("mode", 0.0), ("mix", 100.0), ("depth", 0.0), ("tone", 100.0)];
        let out = &render::<Mono>(&[input], &params, 128, &[])[0];
        let level = db(f64::from(metrics::tone_amplitude(&out[24_000..], 440.0, SR)) / f64::from(amp));
        println!("BBD at {amp}: {level:+.2} dB");
        assert!(level.abs() < 0.5, "{amp}: {level} dB");
    }
}

#[test]
fn bbd_hiss_rides_under_the_signal() {
    // Off: silence stays exact silence. On: the hiss is pushed down by the
    // expander when nothing plays and rises under a played note
    let silence = vec![0.0; 48_000];
    let params = |noise: f32| [("mode", 0.0), ("mix", 100.0), ("noise", noise)];
    let quiet_off = render::<Mono>(std::slice::from_ref(&silence), &params(0.0), 128, &[]);
    assert!(quiet_off[0].iter().all(|x| *x == 0.0));
    let quiet_on = render::<Mono>(std::slice::from_ref(&silence), &params(1.0), 128, &[]);
    let idle = db(rms(&quiet_on[0][24_000..]));

    let tone = signal::sine(330.0, 0.3, SR, 48_000);
    let off = render::<Mono>(std::slice::from_ref(&tone), &params(0.0), 128, &[]);
    let on = render::<Mono>(std::slice::from_ref(&tone), &params(1.0), 128, &[]);
    let hiss: Vec<f32> = on[0].iter().zip(&off[0]).map(|(a, b)| a - b).collect();
    let playing = db(rms(&hiss[24_000..]));
    println!("hiss: {idle:.1} dBFS idle, {playing:.1} dBFS under a -10 dBFS note");
    assert!(idle < -95.0, "idle hiss {idle} dBFS");
    assert!((-85.0..-55.0).contains(&playing), "hiss under a note {playing} dBFS");
}

#[test]
fn mode_changes_do_not_click() {
    let len = 48_000;
    let input = signal::sine(220.0, 0.5, SR, len);
    let run = |switch: bool| {
        let mut r = Runner::<Mono>::new(Config { sample_rate: SR, max_block: 128 });
        r.set_param(at::<Mono>("depth"), 40.0);
        r.set_param(at::<Mono>("rate"), 0.5);
        r.activate();
        let mut out = vec![0.0; len];
        for (k, (i, o)) in input.chunks(128).zip(out.chunks_mut(128)).enumerate() {
            if switch {
                r.set_param(at::<Mono>("mode"), (k / 20 % 2) as f32);
            }
            r.process(i.len(), &[i], &mut [o], &mut NoStreams);
        }
        out
    };
    let (steady, switched) = (largest_step(&run(false)[4_800..]), largest_step(&run(true)[4_800..]));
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
        for (s, v) in [
            ("depth", pick(0.0, 100.0)),
            ("mix", pick(0.0, 100.0)),
            ("tone", pick(0.0, 100.0)),
            ("rate", pick(0.1, 8.0)),
            ("spread", pick(0.0, 180.0)),
            ("output", pick(-12.0, 0.0)),
            ("noise", pick(0.0, 1.0)),
        ] {
            r.set_param(at::<Stereo>(s), v);
        }
        r.process(i.len(), &[i, i], &mut [ol, or], &mut NoStreams);
    }
    // The wet and dry sum reaches √2 of the input at most, and the sweep
    // bends the pitch by a few percent
    let sine_step = (std::f32::consts::TAU * 220.0 / SR as f32) * 0.5;
    for o in &out {
        let step = largest_step(o);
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
    for preset in STEREO.presets.iter().filter(|p| p.id == "classic-bbd" || p.id == "wide-clean") {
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
    let params = [("mode", 0.0), ("depth", 70.0), ("mix", 60.0), ("noise", 1.0), ("spread", 120.0)];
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
