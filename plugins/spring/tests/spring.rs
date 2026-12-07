//! OR Spring: conformance, decay time, chirps, springs and stereo, dwell,
//! trails, golden files, and the LV2 build of the same code.
#![allow(clippy::expect_used)]

use orx_plugin::Config;
use orx_plugin::Plugin;
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_spring::{SPRING, Spring};
use orx_test::{metrics, signal};
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at(symbol: &str) -> usize {
    Spring::INFO.port_index(symbol).expect("port symbol")
}

fn runner(params: &[(&str, f32)]) -> Runner<Spring> {
    let mut r = Runner::<Spring>::new(Config { sample_rate: SR, max_block: 512 });
    for (s, v) in params {
        r.set_param(at(s), *v);
    }
    r.activate();
    r
}

/// Process `inputs` (left, right) in blocks of `block`, calling `before`
/// ahead of each block with its index
fn process(
    r: &mut Runner<Spring>,
    inputs: &[Vec<f32>; 2],
    block: usize,
    mut before: impl FnMut(&mut Runner<Spring>, usize),
) -> [Vec<f32>; 2] {
    let len = inputs[0].len();
    let mut outs = [vec![0.0; len], vec![0.0; len]];
    let mut start = 0;
    let mut k = 0;
    while start < len {
        let n = block.min(len - start);
        before(r, k);
        let ins: Vec<&[f32]> = inputs.iter().map(|i| &i[start..start + n]).collect();
        let [l, rr] = &mut outs;
        let mut o: [&mut [f32]; 2] = [&mut l[start..start + n], &mut rr[start..start + n]];
        r.process(n, &ins, &mut o, &mut NoStreams);
        start += n;
        k += 1;
    }
    outs
}

fn render(inputs: &[Vec<f32>; 2], params: &[(&str, f32)], block: usize) -> [Vec<f32>; 2] {
    process(&mut runner(params), inputs, block, |_, _| {})
}

fn guitar(len: usize) -> Vec<f32> {
    let a = signal::pluck(110.0, 0.6, 1.5, SR, len);
    let b = signal::pluck(164.8, 0.4, 1.2, SR, len);
    a.iter().zip(&b).map(|(x, y)| x + y).collect()
}

fn both(x: Vec<f32>) -> [Vec<f32>; 2] {
    [x.clone(), x]
}

/// Reverb only, no drip, no filters
const WET: [(&str, f32); 4] = [("mix", 100.0), ("drip", 0.0), ("low_cut", 20.0), ("high_cut", 20_000.0)];

fn wet(extra: &[(&str, f32)]) -> Vec<(&'static str, f32)> {
    let mut p: Vec<(&str, f32)> = WET.to_vec();
    for (s, v) in extra {
        // Port symbols are 'static in the description
        let symbol = Spring::INFO.ports[at(s)].symbol;
        p.retain(|(k, _)| *k != symbol);
        p.push((symbol, *v));
    }
    p
}

/// Energy decay of `x` between `t0` and `t1` seconds, dB per second
fn slope(x: &[[f32; 2]], t0: f64, t1: f64) -> f64 {
    let window = |from: f64| {
        let a = (from * SR) as usize;
        x[a..a + (0.1 * SR) as usize].iter().map(|[l, r]| f64::from(l * l + r * r)).sum::<f64>()
    };
    10.0 * (window(t1) / window(t0)).log10() / (t1 - t0)
}

fn frames(out: &[Vec<f32>; 2]) -> Vec<[f32; 2]> {
    out[0].iter().zip(&out[1]).map(|(l, r)| [*l, *r]).collect()
}

#[test]
fn conformance() {
    orx_test::conformance::check::<Spring>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&SPRING, dir().join("ports.lock"));
}

#[test]
fn output_is_block_size_independent() {
    let input = [guitar(48_000), guitar(48_000).iter().map(|x| -0.5 * x).collect()];
    let params = [("dwell", 8.0), ("drip", 70.0), ("low_cut", 150.0), ("high_cut", 7000.0), ("springs", 3.0)];
    let reference = render(&input, &params, 64);
    for block in [1, 7, 128, 500] {
        assert_eq!(render(&input, &params, block), reference, "block {block}");
    }
}

#[test]
fn zero_mix_is_transparent() {
    let input = [guitar(24_000), signal::noise(3, 0.3, 24_000)];
    let out = render(&input, &[("mix", 0.0)], 128);
    assert_eq!(out, input);
}

/// A quiet impulse into a clean driver: the springs alone
fn impulse_response(seconds: f32, extra: &[(&str, f32)]) -> [Vec<f32>; 2] {
    let mut x = signal::impulse(0, (f64::from(seconds) * 1.5 * SR) as usize);
    x[0] = 0.01;
    let mut p = vec![("decay", seconds), ("dwell", 0.0)];
    p.extend_from_slice(extra);
    render(&both(x), &wet(&p), 128)
}

#[test]
fn the_decay_is_the_set_reverberation_time() {
    for (decay, springs) in [(1.0f32, 1.0), (4.0, 3.0)] {
        let out = frames(&impulse_response(decay, &[("springs", springs)]));
        let d = f64::from(decay);
        let s = slope(&out, 0.3 * d, 1.2 * d);
        // Measured over the whole band: the steep low pass at the
        // transition takes a little more from the top of it
        assert!((s + 60.0 / d).abs() < 0.06 * 60.0 / d, "{decay} s: {s} dB/s");
    }
}

#[test]
fn tension_sets_the_travel_time() {
    // The first echo of a tight spring comes back sooner
    let first = |tension: f32| {
        let out = impulse_response(2.0, &[("tension", tension), ("springs", 1.0)]);
        out[0].iter().position(|x| x.abs() > 1e-5).expect("an echo")
    };
    let (loose, tight) = (first(0.0), first(100.0));
    // 58 ms against 30 ms of travel, plus the dispersion of the lows
    assert!((0.055 * SR..0.065 * SR).contains(&(loose as f64)), "loose {loose}");
    assert!((0.028 * SR..0.036 * SR).contains(&(tight as f64)), "tight {tight}");
}

#[test]
fn springs_spread_to_stereo() {
    let correlation = |springs: f32| {
        let out = render(&both(guitar(48_000)), &wet(&[("springs", springs)]), 128);
        let (l, r) = (&out[0][4800..], &out[1][4800..]);
        let dot: f64 = l.iter().zip(r).map(|(a, b)| f64::from(*a) * f64::from(*b)).sum();
        let norm = |x: &[f32]| x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
        dot / (norm(l) * norm(r))
    };
    assert!((correlation(1.0) - 1.0).abs() < 1e-9, "one spring is centred");
    let two = correlation(2.0);
    let three = correlation(3.0);
    assert!(two < 0.7 && three < 0.9 && three > two, "two {two}, three {three}");
}

#[test]
fn the_spring_count_keeps_the_level() {
    let level = |springs: f32| {
        let out = render(&both(guitar(48_000 * 2)), &wet(&[("springs", springs)]), 128);
        metrics::db(metrics::rms(&out[0]) + metrics::rms(&out[1]))
    };
    let one = level(1.0);
    for springs in [2.0, 3.0] {
        let d = level(springs) - one;
        assert!(d.abs() < 2.0, "{springs} springs: {d} dB");
    }
}

#[test]
fn dwell_pushes_the_springs_into_saturation() {
    // A loud chord: low dwell keeps it clean and quiet, high dwell is
    // louder but squashed (less than its 30 dB of drive)
    let reverb = |dwell: f32| {
        let input: Vec<f32> = guitar(48_000).iter().map(|x| 1.5 * x).collect();
        let out = render(&both(input), &wet(&[("dwell", dwell), ("springs", 1.0)]), 128);
        metrics::db(metrics::rms(&out[0]))
    };
    let (low, high) = (reverb(0.0), reverb(10.0));
    assert!(high > low + 6.0 && high < low + 15.0, "dwell 0: {low} dB, dwell 10: {high} dB");
}

#[test]
fn drip_adds_the_bright_chirps() {
    let highs = |drip: f32| {
        let out = render(&both(guitar(48_000)), &wet(&[("drip", drip)]), 128);
        let mut hp = orx_dsp::filter::svf::Svf::new(orx_dsp::filter::svf::SvfCoeffs::new(
            orx_dsp::filter::Shape::Highpass,
            SR,
            5000.0,
            0.7,
            0.0,
        ));
        let filtered: Vec<f32> = out[0].iter().map(|x| hp.process(*x)).collect();
        metrics::rms(&filtered)
    };
    let (dry, wet) = (highs(0.0), highs(100.0));
    assert!(metrics::db(wet / dry) > 6.0, "{dry} then {wet}");
}

#[test]
fn changes_do_not_click() {
    // A sustained tone through the springs while every control sweeps:
    // the output moves no faster than the same tone without the changes
    let len = 48_000 * 3;
    let tone = signal::sine(330.0, 0.3, SR, len);
    let params = [("mix", 50.0), ("drip", 0.0)];
    let steady = render(&both(tone.clone()), &params, 128);
    let sweeps = [
        ("decay", 0.5, 6.0),
        ("tension", 0.0, 100.0),
        ("dwell", 0.0, 10.0),
        ("low_cut", 20.0, 600.0),
        ("high_cut", 20_000.0, 1500.0),
        ("mix", 50.0, 80.0),
    ];
    let mut r = runner(&params);
    let springs = at("springs");
    let moving = process(&mut r, &both(tone), 128, |r, k| {
        let t = (k as f32 / 250.0).min(1.0);
        for (s, from, to) in sweeps {
            r.set_param(at(s), from + (to - from) * t);
        }
        // and the springs come and go
        r.set_param(springs, [3.0, 1.0, 2.0][(k / 200) % 3]);
    });
    // Only the tone's frequency (and the harmonics of the driver at high
    // dwell, below the fifth) is there: no sample moves faster than a
    // sine of five times 330 Hz at the window's peak could. A click would.
    let slope = 5.0 * 2.0 * std::f32::consts::PI * 330.0 / SR as f32;
    for (c, out) in moving.iter().chain(&steady).enumerate() {
        for (w, x) in out.chunks(1024).enumerate().skip(4) {
            let step = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            let peak = metrics::peak(x);
            assert!(step < slope * peak, "output {c}, window {w}: step {step}, peak {peak}");
        }
    }
}

#[test]
fn bypass_lets_the_reverb_ring_out() {
    let len = 48_000 * 6;
    let mut input = guitar(len);
    input[24_064..].fill(0.0);
    let params = [("decay", 1.5), ("mix", 40.0)];
    let reference = render(&both(input.clone()), &params, 128);
    let mut r = runner(&params);
    let enabled = at("enabled");
    let out = process(&mut r, &both(input), 128, |r, k| {
        if k == 24_064 / 128 {
            r.set_param(enabled, 0.0);
        }
    });
    // Bypassed on silence: the tail goes on as if still on, until less
    // than -100 dBFS is left in the springs
    let idle = out[0].iter().zip(&reference[0]).position(|(a, b)| a != b).expect("the plugin stopped");
    assert!(idle > 48_000 * 2, "stopped at {idle}");
    assert!(metrics::max_diff(&out[0], &reference[0]) < 1e-5);
    assert!(metrics::rms(&out[0][36_000..48_000]) > 1e-3);
    assert!(r.is_idle());
}

#[test]
fn tails_end() {
    let mut r = runner(&[("decay", 2.0)]);
    let mut input = guitar(48_000);
    input.resize(48_000 * 10, 0.0);
    let out = process(&mut r, &both(input), 256, |_, _| {});
    assert!(!r.plugin().is_ringing());
    assert!(metrics::peak(&out[0][48_000 * 9..]) < 1e-5);
}

#[test]
fn sits_with_the_other_reverbs() {
    // The default reverb of a guitar chord, alone, within 3 dB of the
    // dry chord: the level OR Plate has
    let input = guitar(48_000 * 2);
    let out = render(&both(input.clone()), &[("mix", 100.0)], 128);
    let d = metrics::db(metrics::rms(&out[0]) / metrics::rms(&input));
    assert!(d.abs() < 3.0, "{d} dB");
}

#[test]
fn golden_presets() {
    for preset in SPRING.presets {
        let mut input = guitar(48_000 * 3);
        input[48_000..].fill(0.0);
        let inputs = [input.clone(), input.iter().map(|x| x * 0.8).collect()];
        let out = render(&inputs, preset.values, 128);
        let channels: Vec<&[f32]> = out.iter().map(|c| c.as_slice()).collect();
        let path = dir().join("tests/golden").join(format!("{}.wav", preset.id));
        orx_test::golden::check(path, &channels, SR as u32, 2e-5);
    }
}

#[test]
fn lv2_build_matches_the_runner() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Spring>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of Spring, described by SPRING
    let mut p = unsafe { host.instantiate(&d.raw, &SPRING, true) }.expect("instance");
    let params = [("decay", 3.0), ("dwell", 7.0), ("drip", 60.0), ("springs", 3.0), ("high_cut", 8000.0)];
    for (s, v) in params {
        p.set(at(s), v);
    }
    p.activate();
    let input = guitar(256 * 60);
    let mut out = [Vec::new(), Vec::new()];
    for chunk in input.chunks(256) {
        p.input(0).copy_from_slice(chunk);
        p.input(1).iter_mut().zip(chunk).for_each(|(b, x)| *b = -x);
        orx_test::rt::no_alloc(|| p.run(256));
        for (k, o) in out.iter_mut().enumerate() {
            o.extend_from_slice(p.output(k));
        }
    }
    let reference = render(&[input.clone(), input.iter().map(|x| -x).collect()], &params, 256);
    assert_eq!(out, reference);
}
