//! OR Shimmer and OR Swell: conformance, the plain decay at shimmer 0,
//! stability at the most feedback, the interval of the shifted tail,
//! the swell's rise time and sensitivity, clicks, trails, golden files,
//! and the LV2 build of the same code.
#![allow(clippy::expect_used)]

use orx_ambient::{SHIMMER, SWELL, Shimmer, Swell};
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_plugin::{Config, Plugin};
use orx_test::{metrics, signal};
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at<P: Plugin>(symbol: &str) -> usize {
    P::INFO.port_index(symbol).expect("port symbol")
}

fn runner<P: Plugin>(params: &[(&str, f32)]) -> Runner<P> {
    let mut r = Runner::<P>::new(Config { sample_rate: SR, max_block: 512 });
    for (s, v) in params {
        r.set_param(at::<P>(s), *v);
    }
    r.activate();
    r
}

/// Process `inputs` (left, right) in blocks of `block`, calling `before`
/// ahead of each block with its index
fn process<P: Plugin>(
    r: &mut Runner<P>,
    inputs: &[Vec<f32>; 2],
    block: usize,
    mut before: impl FnMut(&mut Runner<P>, usize),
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

fn render<P: Plugin>(inputs: &[Vec<f32>; 2], params: &[(&str, f32)], block: usize) -> [Vec<f32>; 2] {
    process(&mut runner::<P>(params), inputs, block, |_, _| {})
}

fn guitar(len: usize) -> Vec<f32> {
    let a = signal::pluck(110.0, 0.6, 1.5, SR, len);
    let b = signal::pluck(164.8, 0.4, 1.2, SR, len);
    a.iter().zip(&b).map(|(x, y)| x + y).collect()
}

fn both(x: Vec<f32>) -> [Vec<f32>; 2] {
    [x.clone(), x]
}

/// `x` from `from` to `to` seconds
fn span(x: &[f32], from: f64, to: f64) -> &[f32] {
    &x[(from * SR) as usize..(to * SR) as usize]
}

/// Energy decay of `out` between `t0` and `t1` seconds, dB per second
fn slope(out: &[Vec<f32>; 2], t0: f64, t1: f64) -> f64 {
    let window = |from: f64| {
        let a = (from * SR) as usize;
        (a..a + (0.1 * SR) as usize).map(|n| f64::from(out[0][n] * out[0][n] + out[1][n] * out[1][n])).sum::<f64>()
    };
    10.0 * (window(t1) / window(t0)).log10() / (t1 - t0)
}

/// Shimmer's reverb alone, without movement or filters
const WET: [(&str, f32); 5] =
    [("mix", 100.0), ("modulation", 0.0), ("low_cut", 20.0), ("predelay", 0.0), ("tone", 1.0)];

fn wet(extra: &[(&'static str, f32)]) -> Vec<(&'static str, f32)> {
    let mut p: Vec<(&str, f32)> = WET.to_vec();
    for (s, v) in extra {
        p.retain(|(k, _)| k != s);
        p.push((s, *v));
    }
    p
}

const INTERVALS: [f32; 3] = [12.0, 7.0, -12.0];

#[test]
fn conformance() {
    orx_test::conformance::check::<Shimmer>();
    orx_test::conformance::check::<Swell>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&SHIMMER, dir().join("ports-shimmer.lock"));
    orx_test::ports_lock::check(&SWELL, dir().join("ports-swell.lock"));
}

#[test]
fn output_is_block_size_independent() {
    // Two picks, so the swell starts twice
    let mut g = guitar(72_000);
    let second: Vec<f32> = guitar(36_000).iter().map(|x| 1.5 * x).collect();
    g[36_000..].iter_mut().zip(&second).for_each(|(a, b)| *a += b);
    let input = [g.clone(), g.iter().map(|x| -0.5 * x).collect()];
    let shimmer = [("shimmer", 80.0), ("modulation", 70.0), ("low_cut", 150.0), ("predelay", 33.0), ("interval", 7.0)];
    let reference = render::<Shimmer>(&input, &shimmer, 64);
    let swell = [("rise", 300.0), ("swell", 1.0), ("predelay", 12.0)];
    let reference_swell = render::<Swell>(&input, &swell, 64);
    for block in [1, 7, 128, 500] {
        assert_eq!(render::<Shimmer>(&input, &shimmer, block), reference, "shimmer, block {block}");
        assert_eq!(render::<Swell>(&input, &swell, block), reference_swell, "swell, block {block}");
    }
}

#[test]
fn zero_mix_is_transparent() {
    let input = [guitar(24_000), signal::noise(3, 0.3, 24_000)];
    assert_eq!(render::<Shimmer>(&input, &[("mix", 0.0)], 128), input);
    assert_eq!(render::<Swell>(&input, &[("mix", 0.0)], 128), input);
}

#[test]
fn without_shimmer_the_tail_decays_at_the_set_time() {
    // At 0 % the loop is the plain reverb: the energy falls at 60 dB per
    // decay time, and nothing is left long after
    for decay in [1.5f32, 5.0] {
        let d = f64::from(decay);
        let input = both(signal::impulse(0, (d * 3.0 * SR) as usize));
        let out = render::<Shimmer>(&input, &wet(&[("shimmer", 0.0), ("decay", decay)]), 128);
        let s = slope(&out, 0.3 * d, 1.2 * d);
        assert!((s + 60.0 / d).abs() < 0.05 * 60.0 / d, "{decay} s: {s} dB/s");
        let left = metrics::rms(span(&out[0], 2.8 * d, 3.0 * d));
        assert!(left < 1e-3 * metrics::rms(span(&out[0], 0.0, 0.2 * d)), "{decay} s: {left}");
    }
}

#[test]
fn the_most_feedback_stays_bounded() {
    // Shimmer at 100 %, the longest decay and bright: loud noise for 30 s
    // settles to a steady level (no runaway) under a fixed ceiling, then
    // the tail falls steadily once the input stops
    let len = (SR * 45.0) as usize;
    let mut noise = signal::noise(7, 0.9, len);
    noise[(SR * 30.0) as usize..].fill(0.0);
    let input = [noise.clone(), noise.iter().map(|x| -x).collect()];
    for interval in INTERVALS {
        let params = wet(&[("shimmer", 100.0), ("decay", 30.0), ("interval", interval), ("modulation", 100.0)]);
        let out = render::<Shimmer>(&input, &params, 128);
        for o in &out {
            assert!(o.iter().all(|x| x.is_finite()), "{interval}: not finite");
            assert!(metrics::peak(o) < 4.0, "{interval}: peak {}", metrics::peak(o));
        }
        let levels: Vec<f32> = out[0].chunks((SR * 2.5) as usize).map(|c| metrics::db(metrics::rms(c))).collect();
        let steady = &levels[4..12];
        let (lo, hi) = steady.iter().fold((f32::MAX, f32::MIN), |(a, b), l| (a.min(*l), b.max(*l)));
        assert!(hi - lo < 1.5, "{interval}: steady {steady:?}");
        for w in levels[12..].windows(2) {
            assert!(w[1] < w[0] - 3.0, "{interval}: tail {:?}", &levels[12..]);
        }
    }
}

/// Strongest frequency of `x` between 100 Hz and 4 kHz, 2 Hz steps,
/// away from `skip`
fn strongest(x: &[f32], skip: f64) -> (f64, f32) {
    (50..2000)
        .map(|k| f64::from(k) * 2.0)
        .filter(|f| (f - skip).abs() > 30.0)
        .map(|f| (f, metrics::tone_amplitude(x, f, SR)))
        .fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
}

#[test]
fn the_tail_moves_by_the_interval() {
    // A 440 Hz note into the shimmer: the tail holds a spectral peak at
    // the note moved by the interval, far above the spectrum around it,
    // that is not there at 0 %. An octave is the strongest line past the
    // source and a clean one (no metallic sidebands near it); a fifth
    // splices less cleanly and spreads a little.
    let len = (SR * 2.0) as usize;
    let mut tone = signal::sine(440.0, 0.5, SR, len);
    tone[(SR * 0.5) as usize..].fill(0.0);
    let input = both(tone);
    for interval in INTERVALS {
        let target = 440.0 * (f64::from(interval) / 12.0).exp2();
        let near = |tail: &[f32]| {
            (-4..=4)
                .map(|d| metrics::tone_amplitude(tail, target + f64::from(d) * 0.0025 * target, SR))
                .fold(0.0, f32::max)
        };
        let params = |amount: f32| wet(&[("shimmer", amount), ("decay", 6.0), ("tone", 0.5), ("interval", interval)]);
        let out = render::<Shimmer>(&input, &params(30.0), 128);
        let tail = span(&out[0], 1.0, 2.0);
        let peak = near(tail);
        let mut spectrum: Vec<f32> =
            (50..2000).map(|k| metrics::tone_amplitude(tail, f64::from(k) * 2.0, SR)).collect();
        spectrum.sort_by(f32::total_cmp);
        let median = spectrum[spectrum.len() / 2];
        assert!(peak > 100.0 * median, "{interval}: peak {peak}, median {median}");
        let plain = render::<Shimmer>(&input, &params(0.0), 128);
        let there = near(span(&plain[0], 1.0, 2.0));
        // At 0 % only the spread of the cut-off source is there
        assert!(there < 0.05 * peak, "{interval}: {there} at 0 %");
        if interval.abs() == 12.0 {
            let (f, a) = strongest(tail, 440.0);
            assert!((f - target).abs() <= 2.0, "{interval}: strongest at {f} Hz, not {target}");
            let side = [-40.0, -25.0, 25.0, 40.0].map(|d| metrics::tone_amplitude(tail, target + d, SR));
            assert!(side.iter().all(|s| *s < 0.03 * a), "{interval}: {side:?} around {a}");
        }
    }
}

#[test]
fn an_octave_up_climbs_and_does_not_alias() {
    // Higher shimmer climbs further: the second octave grows. A note so
    // high its octave would pass the Nyquist frequency folds nothing back
    // below itself: the loop band-limits what it shifts.
    let len = (SR * 2.0) as usize;
    let mut tone = signal::sine(440.0, 0.5, SR, len);
    tone[(SR * 0.5) as usize..].fill(0.0);
    let second = |amount: f32| {
        let out = render::<Shimmer>(&both(tone.clone()), &wet(&[("shimmer", amount), ("decay", 6.0)]), 128);
        let tail = span(&out[0], 1.0, 2.0);
        metrics::tone_amplitude(tail, 1760.0, SR) / metrics::rms(tail)
    };
    assert!(second(80.0) > 10.0 * second(30.0));

    let mut high = signal::sine(18_000.0, 0.5, SR, len);
    high[(SR * 0.5) as usize..].fill(0.0);
    let out = render::<Shimmer>(&both(high), &wet(&[("shimmer", 100.0), ("decay", 6.0)]), 128);
    let reverb = metrics::rms(span(&out[0], 0.1, 0.5));
    let tail = span(&out[0], 0.1, 1.6);
    // 36 kHz folds to 12 kHz, and on down the octaves
    for alias in [12_000.0, 6000.0, 3000.0] {
        let a = metrics::tone_amplitude(tail, alias, SR);
        assert!(a < 1e-3 * reverb, "{alias} Hz at {a}, reverb {reverb}");
    }
    let (f, a) = strongest(tail, 18_000.0);
    assert!(a < 1e-3 * reverb, "{f} Hz at {a}, reverb {reverb}");
}

/// Swell on everything, nothing of the reverb: the output is the input
/// times the swell's level
const SWELL_DRY: [(&str, f32); 2] = [("swell", 1.0), ("mix", 0.0)];

#[test]
fn the_swell_rises_over_the_rise_time() {
    for rise in [200.0f32, 1000.0, 3000.0] {
        let t = f64::from(rise) * 0.001;
        let start = (0.2 * SR) as usize;
        let len = start + ((t + 0.5) * SR) as usize;
        let mut note = signal::sine(220.0, 0.3, SR, len);
        note[..start].fill(0.0);
        let mut params = SWELL_DRY.to_vec();
        params.push(("rise", rise));
        let mut r = runner::<Swell>(&params);
        let out = process(&mut r, &both(note.clone()), 128, |_, _| {});
        // The level at a time after the pick, from the samples near a peak
        // of the sine
        let level = |after: f64| {
            let n = start + (after * SR) as usize;
            (n..n + 240).filter(|k| note[*k].abs() > 0.25).map(|k| out[0][k] / note[k]).sum::<f32>()
                / (n..n + 240).filter(|k| note[*k].abs() > 0.25).count() as f32
        };
        assert!(out[0][..start].iter().all(|x| *x == 0.0));
        assert!(level(0.0) < 0.01, "{rise} ms: {}", level(0.0));
        assert!((level(0.5 * t - 0.0025) - 0.5).abs() < 0.03, "{rise} ms: half {}", level(0.5 * t));
        assert!(level(0.9 * t) < 0.99, "{rise} ms: {}", level(0.9 * t));
        assert!(level(t + 0.01) > 0.999, "{rise} ms: {}", level(t));
        assert_eq!(r.meter(at::<Swell>("swell_gain")), 1.0);
    }
}

#[test]
fn sensitivity_sets_the_softest_note() {
    // A note at -45 dBFS swells in at full sensitivity, not at none
    let len = (SR * 1.0) as usize;
    let mut note = signal::sine(220.0, 10f32.powf(-45.0 / 20.0), SR, len);
    note[..4800].fill(0.0);
    for (sensitivity, swells) in [(100.0, true), (0.0, false)] {
        let mut params = SWELL_DRY.to_vec();
        params.extend([("rise", 100.0), ("sensitivity", sensitivity)]);
        let out = render::<Swell>(&both(note.clone()), &params, 128);
        let level = metrics::rms(span(&out[0], 0.5, 1.0)) / metrics::rms(span(&note, 0.5, 1.0));
        assert_eq!(level > 0.99, swells, "sensitivity {sensitivity}: {level}");
        if !swells {
            assert_eq!(level, 0.0);
        }
    }
}

#[test]
fn on_reverb_only_the_dry_note_keeps_its_attack() {
    // Swell on the reverb only: the dry pick passes untouched, the reverb
    // under it starts from nothing and comes in over the rise time
    let len = (SR * 2.0) as usize;
    let input = both(guitar(len));
    let params = [("swell", 0.0), ("mix", 50.0), ("rise", 1000.0), ("predelay", 0.0)];
    let out = render::<Swell>(&input, &params, 128);
    let reverb: Vec<f32> = out[0].iter().zip(&input[0]).map(|(o, x)| o - x).collect();
    let early = metrics::rms(span(&reverb, 0.0, 0.1));
    let later = metrics::rms(span(&reverb, 0.9, 1.1));
    assert!(early < 0.05 * later, "early {early}, later {later}");
    let plain = render::<Shimmer>(&input, &[("shimmer", 0.0), ("mix", 50.0), ("predelay", 0.0), ("decay", 6.0)], 128);
    let plain: Vec<f32> = plain[0].iter().zip(&input[0]).map(|(o, x)| o - x).collect();
    assert!(metrics::rms(span(&plain, 0.0, 0.1)) > 10.0 * early);
}

/// No sample of `out` moves faster than a sine of `hz` at the window's
/// peak could, with a margin: a click would
fn assert_smooth(name: &str, out: &[Vec<f32>; 2], hz: f32) {
    let slope = 2.0 * std::f32::consts::PI * hz / SR as f32;
    for (c, out) in out.iter().enumerate() {
        for (w, x) in out.chunks(1024).enumerate().skip(4) {
            let step = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            let peak = metrics::peak(x);
            assert!(step < 1.2 * slope * peak, "{name}, output {c}, window {w}: step {step}, peak {peak}");
        }
    }
}

#[test]
fn changes_do_not_click() {
    // A sustained 330 Hz tone while every control sweeps and the interval
    // switches: the output stays as smooth as its highest octaves allow
    let len = 48_000 * 3;
    let tone = both(signal::sine(330.0, 0.5, SR, len));
    let sweeps = [
        ("decay", 0.5, 20.0),
        ("shimmer", 0.0, 100.0),
        ("tone", 0.1, 1.0),
        ("predelay", 0.0, 200.0),
        ("modulation", 0.0, 100.0),
        ("low_cut", 20.0, 600.0),
        ("mix", 30.0, 80.0),
    ];
    let mut r = runner::<Shimmer>(&[("mix", 30.0), ("shimmer", 0.0)]);
    let interval = at::<Shimmer>("interval");
    let out = process(&mut r, &tone, 128, |r, k| {
        let t = (k as f32 / 250.0).min(1.0);
        for (s, from, to) in sweeps {
            r.set_param(at::<Shimmer>(s), from + (to - from) * t);
        }
        let choice = [12.0, 7.0, -12.0, 12.0][(k / 90).min(3)];
        r.set_param(interval, choice);
    });
    // The loop's band stops below 0.2 fs: nothing climbs higher
    assert_smooth("shimmer", &out, 0.2 * SR as f32);
    // Against the steady tone, at this level a click stands out
    assert_smooth("shimmer, steady", &render::<Shimmer>(&tone, &[("mix", 30.0)], 128), 0.2 * SR as f32);

    let sweeps = [
        ("rise", 50.0, 4000.0),
        ("decay", 0.5, 20.0),
        ("sensitivity", 0.0, 100.0),
        ("tone", 0.1, 1.0),
        ("predelay", 0.0, 200.0),
        ("low_cut", 20.0, 600.0),
        ("mix", 30.0, 80.0),
    ];
    let mut r = runner::<Swell>(&[("mix", 30.0), ("rise", 50.0)]);
    let target = at::<Swell>("swell");
    let out = process(&mut r, &tone, 128, |r, k| {
        let t = (k as f32 / 250.0).min(1.0);
        for (s, from, to) in sweeps {
            r.set_param(at::<Swell>(s), from + (to - from) * t);
        }
        r.set_param(target, if (k / 100) % 2 == 1 { 1.0 } else { 0.0 });
    });
    assert_smooth("swell", &out, 330.0);
}

#[test]
fn a_new_pick_swells_without_a_click() {
    // A pick over a ringing note: the level dips to silence in a few ms
    // and swells again, never a step
    let len = 48_000 * 2;
    let mut input = signal::sine(330.0, 0.2, SR, len);
    let pick = signal::sine(330.0, 0.6, SR, len - 48_000);
    input[48_000..].iter_mut().zip(&pick).for_each(|(a, b)| *a = *b);
    let mut params = SWELL_DRY.to_vec();
    params.push(("rise", 200.0));
    let out = render::<Swell>(&both(input.clone()), &params, 128);
    let after = span(&out[0], 1.0, 1.3);
    assert!(after.iter().take(480).any(|x| *x == 0.0), "no dip");
    assert!(metrics::rms(span(&out[0], 1.5, 2.0)) > 0.99 * metrics::rms(span(&input, 1.5, 2.0)));
    // The dip: a 3 ms fade of the note, the pick itself a step of the
    // input that the output follows no faster than the input does
    let step = out[0].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    let input_step = input.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(step <= input_step, "{step} against {input_step}");
}

fn rings_out<P: Plugin>(params: &[(&str, f32)]) {
    let len = 48_000 * 6;
    let mut input = guitar(len);
    input[24_064..].fill(0.0);
    let reference = render::<P>(&both(input.clone()), params, 128);
    let mut r = runner::<P>(params);
    let enabled = at::<P>("enabled");
    let out = process(&mut r, &both(input), 128, |r, k| {
        if k == 24_064 / 128 {
            r.set_param(enabled, 0.0);
        }
    });
    // Bypassed on silence: the tail goes on as if still on, until it is
    // silent
    let idle = out[0].iter().zip(&reference[0]).position(|(a, b)| a != b).expect("the plugin stopped");
    assert!(idle > 48_000 * 2, "{}: stopped at {idle}", P::INFO.name);
    assert!(metrics::max_diff(&out[0], &reference[0]) < 1e-5);
    assert!(metrics::rms(&out[0][36_000..48_000]) > 1e-3);
    assert!(r.is_idle());
}

#[test]
fn bypass_lets_the_reverb_ring_out() {
    rings_out::<Shimmer>(&[("decay", 1.5), ("mix", 40.0), ("shimmer", 70.0)]);
    rings_out::<Swell>(&[("decay", 1.5), ("mix", 40.0), ("rise", 100.0)]);
}

fn tail_ends<P: Plugin>(params: &[(&str, f32)]) {
    let mut r = runner::<P>(params);
    let mut input = guitar(48_000);
    input.resize(48_000 * 10, 0.0);
    let out = process(&mut r, &both(input), 256, |_, _| {});
    assert!(!r.plugin().is_ringing(), "{}", P::INFO.name);
    assert!(metrics::peak(&out[0][48_000 * 9..]) < 1e-5);
}

#[test]
fn tails_end() {
    for interval in INTERVALS {
        tail_ends::<Shimmer>(&[("decay", 2.0), ("interval", interval), ("shimmer", 90.0)]);
    }
    tail_ends::<Swell>(&[("decay", 2.0), ("rise", 100.0)]);
}

#[test]
fn sits_with_the_other_reverbs() {
    // The default reverb of a guitar chord, alone, within 3 dB of the
    // dry chord, the level of the other reverbs
    let input = both(guitar(48_000 * 2));
    let level = |out: &[Vec<f32>; 2]| metrics::db(metrics::rms(&out[0]) / metrics::rms(&input[0]));
    for amount in [0.0, 50.0] {
        let d = level(&render::<Shimmer>(&input, &[("mix", 100.0), ("shimmer", amount)], 128));
        assert!(d.abs() < 3.0, "shimmer {amount}: {d} dB");
    }
    // Swell, once open, is the same reverb: a held note through it, at
    // the level of Shimmer's plain one
    let held = both(signal::noise(5, 0.3, 48_000 * 2));
    let swell = render::<Swell>(&held, &[("mix", 100.0), ("rise", 50.0)], 128);
    let plain = render::<Shimmer>(&held, &[("mix", 100.0), ("shimmer", 0.0), ("decay", 6.0)], 128);
    let d = metrics::db(metrics::rms(span(&swell[0], 1.5, 2.0)) / metrics::rms(span(&plain[0], 1.5, 2.0)));
    assert!(d.abs() < 0.5, "swell: {d} dB from the plain reverb");
}

#[test]
fn golden_presets() {
    let mut input = guitar(48_000 * 3);
    input[48_000..].fill(0.0);
    let inputs = [input.clone(), input.iter().map(|x| x * 0.8).collect()];
    let shimmer = SHIMMER.presets.iter().map(|p| (p.id, render::<Shimmer>(&inputs, p.values, 128)));
    let swell = SWELL.presets.iter().map(|p| (p.id, render::<Swell>(&inputs, p.values, 128)));
    for (id, out) in shimmer.chain(swell) {
        let channels: Vec<&[f32]> = out.iter().map(|c| c.as_slice()).collect();
        let path = dir().join("tests/golden").join(format!("{id}.wav"));
        orx_test::golden::check(path, &channels, SR as u32, 2e-5);
    }
}

fn check_lv2<P: Plugin>(params: &[(&str, f32)]) {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<P>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of P, described by P::INFO
    let mut p = unsafe { host.instantiate(&d.raw, P::INFO, true) }.expect("instance");
    for (s, v) in params {
        p.set(at::<P>(s), *v);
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
    let reference = render::<P>(&[input.clone(), input.iter().map(|x| -x).collect()], params, 256);
    assert_eq!(out, reference, "{}", P::INFO.name);
}

#[test]
fn lv2_builds_match_the_runner() {
    check_lv2::<Shimmer>(&[("shimmer", 70.0), ("interval", 7.0), ("decay", 3.0), ("predelay", 40.0)]);
    check_lv2::<Swell>(&[("rise", 300.0), ("swell", 1.0), ("decay", 3.0)]);
}
