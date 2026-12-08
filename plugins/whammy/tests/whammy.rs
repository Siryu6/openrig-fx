//! OR Whammy: conformance, the pitch along the pedal's travel (one and
//! two shifters, notes and a chord), the glide's S-curve, latency reported
//! and measured, click-free pedal sweeps and changes, block-size
//! independence, golden files, and the LV2 build of the same code.
#![allow(clippy::expect_used)]

use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_plugin::{Config, Plugin};
use orx_test::signal;
use orx_whammy::{WHAMMY, Whammy};
use std::f64::consts::TAU;
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;
/// Latency of one shifter at 48 kHz, samples: Tight and Quality
const TIGHT: u32 = 288;
const QUALITY: u32 = 672;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at(symbol: &str) -> usize {
    WHAMMY.port_index(symbol).expect("port symbol")
}

fn runner(params: &[(&str, f32)]) -> Runner<Whammy> {
    let mut r = Runner::<Whammy>::new(Config { sample_rate: SR, max_block: 512 });
    for (s, v) in params {
        r.set_param(at(s), *v);
    }
    r.activate();
    r
}

fn process(
    r: &mut Runner<Whammy>,
    input: &[f32],
    block: usize,
    mut before: impl FnMut(&mut Runner<Whammy>, usize),
) -> Vec<f32> {
    let mut out = vec![0.0; input.len()];
    let mut start = 0;
    while start < input.len() {
        let n = block.min(input.len() - start);
        before(r, start);
        r.process(n, &[&input[start..start + n]], &mut [&mut out[start..start + n]], &mut NoStreams);
        start += n;
    }
    out
}

fn render(input: &[f32], params: &[(&str, f32)], block: usize) -> Vec<f32> {
    process(&mut runner(params), input, block, |_, _| {})
}

/// A steady note at `f0` with six harmonics, the second one louder than
/// the fundamental (a low string picked near the bridge)
fn note(f0: f64, len: usize) -> Vec<f32> {
    let gains = [0.10f32, 0.14, 0.08, 0.05, 0.03, 0.02];
    let h: Vec<(f64, f32)> = gains.iter().enumerate().map(|(k, g)| (f0 * (k + 1) as f64, *g)).collect();
    signal::chord(&h, SR, len)
}

/// Equal-tempered notes, each with four harmonics falling as 1/k
fn chord(notes: &[f64], len: usize) -> Vec<f32> {
    let tones: Vec<(f64, f32)> =
        notes.iter().flat_map(|f| (1..=4).map(move |k| (f * k as f64, 0.08 / k as f32))).collect();
    signal::chord(&tones, SR, len)
}

fn semitones(n: f64) -> f64 {
    (n / 12.0).exp2()
}

/// Hann-windowed amplitude of `f` in `x`
fn amplitude(x: &[f32], f: f64) -> f64 {
    let n = x.len() as f64;
    let (step_re, step_im) = ((TAU * f / SR).cos(), -(TAU * f / SR).sin());
    let (mut c, mut s) = (1.0f64, 0.0f64);
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        re += w * f64::from(*v) * c;
        im += w * f64::from(*v) * s;
        (c, s) = (c * step_re - s * step_im, c * step_im + s * step_re);
    }
    (re * re + im * im).sqrt()
}

/// Frequency of the strongest component of `x` between `lo` and `hi`
fn peak_frequency(x: &[f32], lo: f64, hi: f64) -> f64 {
    let scan = |lo: f64, hi: f64, step: f64| {
        let mut best = (lo, 0.0);
        let mut f = lo;
        while f <= hi {
            let a = amplitude(x, f);
            if a > best.1 {
                best = (f, a);
            }
            f += step;
        }
        best.0
    };
    let coarse = scan(lo, hi, 0.25);
    let fine = scan(coarse - 0.3, coarse + 0.3, 0.02);
    scan(fine - 0.025, fine + 0.025, 0.002)
}

fn cents(f: f64, reference: f64) -> f64 {
    1200.0 * (f / reference).log2()
}

/// Like `inharmonic_db`, the harmonics of several notes up to `top` Hz
fn inharmonic_multi_db(x: &[f32], notes: &[f64], top: f64) -> f64 {
    // Partials shared by two notes (an octave) fitted once
    let mut freqs: Vec<f64> = Vec::new();
    for f in notes.iter().flat_map(|f0| (1..=((top / f0) as usize).clamp(1, 24)).map(move |h| f0 * h as f64)) {
        if freqs.iter().all(|g| (g - f).abs() > 0.05) {
            freqs.push(f);
        }
    }
    let k = freqs.len();
    let m = 2 * k;
    let mut ata = vec![0.0f64; m * m];
    let mut atb = vec![0.0f64; m];
    let mut basis = vec![0.0f64; m];
    for (i, v) in x.iter().enumerate() {
        let t = i as f64 / SR;
        for (h, f) in freqs.iter().enumerate() {
            let p = TAU * f * t;
            basis[2 * h] = p.cos();
            basis[2 * h + 1] = p.sin();
        }
        for a in 0..m {
            atb[a] += basis[a] * f64::from(*v);
            for b in a..m {
                ata[a * m + b] += basis[a] * basis[b];
            }
        }
    }
    for a in 0..m {
        for b in 0..a {
            ata[a * m + b] = ata[b * m + a];
        }
    }
    // Gaussian elimination (the matrix is well conditioned: nearly
    // orthogonal sines over many periods)
    for c in 0..m {
        let p = ata[c * m + c];
        for r in c + 1..m {
            let f = ata[r * m + c] / p;
            for j in c..m {
                ata[r * m + j] -= f * ata[c * m + j];
            }
            atb[r] -= f * atb[c];
        }
    }
    let mut coef = vec![0.0f64; m];
    for c in (0..m).rev() {
        let s: f64 = (c + 1..m).map(|j| ata[c * m + j] * coef[j]).sum();
        coef[c] = (atb[c] - s) / ata[c * m + c];
    }
    let (mut total, mut rest) = (0.0, 0.0);
    for (i, v) in x.iter().enumerate() {
        let t = i as f64 / SR;
        let fit: f64 = (0..k)
            .map(|h| {
                let p = TAU * freqs[h] * t;
                coef[2 * h] * p.cos() + coef[2 * h + 1] * p.sin()
            })
            .sum();
        total += f64::from(*v).powi(2);
        rest += (f64::from(*v) - fit).powi(2);
    }
    10.0 * (rest.max(1e-30) / total).log10()
}

/// Largest step between samples of `x` after `from`, relative to the
/// largest step of a sine at `freq` of the peak level of `x`
fn roughness(x: &[f32], freq: f64, from: usize) -> f32 {
    let peak = x[from..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let step = x[from..].windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    step / (peak * (TAU * freq / SR) as f32)
}

/// Mean frequency of the strongest component near `expected`, after the
/// bend settled
fn pitch_near(out: &[f32], expected: f64) -> f64 {
    peak_frequency(&out[24_000..], expected * 0.97, expected * 1.03)
}

#[test]
fn conformance() {
    orx_test::conformance::check::<Whammy>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&WHAMMY, dir().join("ports.lock"));
}

#[test]
fn the_pitch_follows_the_pedal_in_equal_semitones() {
    // Heel at 0, toe an octave up: a quarter of the travel is three
    // semitones, and so on, to a few cents
    let f0 = 110.0;
    let input = note(f0, 72_000);
    for pedal in [0.0f32, 25.0, 50.0, 75.0, 100.0] {
        let out = render(&input, &[("pedal", pedal)], 128);
        let expected = f0 * semitones(f64::from(pedal) * 0.12);
        let f = pitch_near(&out, expected);
        assert!(cents(f, expected).abs() < 3.0, "pedal {pedal}: {f} Hz for {expected}");
        let db = inharmonic_multi_db(&out[24_000..], &[expected], 8000.0);
        assert!(db < -30.0, "pedal {pedal}: {db:.1} dB");
    }
}

#[test]
fn every_interval_lands_at_the_toe() {
    // Toe down: two octaves up (two shifters in series), a fifth, a
    // fourth, octave down, two down; heel down on a harmony interval
    let f0 = 110.0;
    let input = note(f0, 72_000);
    for (toe, heel, pedal, expected) in [
        (24.0f32, 0.0f32, 100.0f32, 24.0),
        (7.0, 0.0, 100.0, 7.0),
        (5.0, 0.0, 100.0, 5.0),
        (-12.0, 0.0, 100.0, -12.0),
        (-24.0, 0.0, 100.0, -24.0),
        (4.0, 3.0, 0.0, 3.0),
        (24.0, -12.0, 50.0, 6.0),
    ] {
        for mode in [0.0, 1.0] {
            let out = render(&input, &[("toe", toe), ("heel", heel), ("pedal", pedal), ("mode", mode)], 128);
            let want = f0 * semitones(expected);
            let f = pitch_near(&out, want);
            assert!(cents(f, want).abs() < 3.0, "toe {toe} heel {heel} pedal {pedal} mode {mode}: {f} Hz for {want}");
        }
    }
}

#[test]
fn the_detune_is_a_few_cents_at_the_toe() {
    let f0 = 220.0;
    let input = note(f0, 72_000);
    for detune in [-25.0f32, 8.0, 50.0] {
        let out = render(&input, &[("toe", 0.0), ("detune", detune), ("pedal", 100.0)], 128);
        let f = pitch_near(&out, f0);
        assert!((cents(f, f0) - f64::from(detune)).abs() < 1.0, "{detune}: {f} Hz");
    }
}

#[test]
fn a_power_chord_bends_whole() {
    let fifth = semitones(7.0);
    let notes = [82.41, 82.41 * fifth, 164.82];
    let input = chord(&notes, 72_000);
    for toe in [12.0f32, -12.0, 7.0] {
        let out = render(&input, &[("toe", toe), ("pedal", 100.0)], 128);
        for f0 in notes {
            let want = f0 * semitones(f64::from(toe));
            let f = peak_frequency(&out[24_000..], want * 0.985, want * 1.015);
            assert!(cents(f, want).abs() < 5.0, "toe {toe}, {f0}: {f} Hz for {want}");
        }
    }
}

#[test]
fn at_the_heel_the_output_is_the_input_delayed_by_the_latency() {
    // No bend: the shifters are plain delays, bit for bit, and the delay
    // is the latency reported, whatever the layout (Tight, Quality, one
    // or two shifters); with the mix at 0 the same holds while bending
    let input = signal::noise(7, 0.5, 24_000);
    for (toe, mode, latency) in
        [(12.0, 0.0, TIGHT), (12.0, 1.0, QUALITY), (24.0, 0.0, 2 * TIGHT), (24.0, 1.0, 2 * QUALITY)]
    {
        for params in [vec![("pedal", 0.0)], vec![("pedal", 70.0), ("mix", 0.0)]] {
            let mut all = params.clone();
            all.extend([("toe", toe), ("mode", mode)]);
            let mut r = runner(&all);
            let out = process(&mut r, &input, 64, |_, _| {});
            assert_eq!(r.latency(), latency);
            let n = latency as usize;
            assert_eq!(&out[n..], &input[..input.len() - n], "toe {toe} mode {mode} {params:?}");
            assert!(out[..n].iter().all(|y| *y == 0.0));
        }
    }
    assert_eq!(Whammy::max_latency(&Config { sample_rate: SR, max_block: 512 }), 2 * QUALITY);
}

#[test]
fn the_bent_note_lines_up_with_the_dry_one() {
    // A note after silence, an octave up: it starts within a period of
    // the reported latency
    let mut input = vec![0.0f32; 14_400];
    input[4800..].copy_from_slice(&note(110.0, 9600));
    for (toe, latency) in [(12.0, TIGHT), (24.0, 2 * TIGHT), (-12.0, TIGHT)] {
        let out = render(&input, &[("toe", toe), ("pedal", 100.0)], 64);
        let onset = out.iter().position(|y| y.abs() > 1e-6).expect("onset") as i64 - 4800;
        let period = (SR / 110.0) as i64;
        assert!((onset - i64::from(latency)).abs() <= period, "toe {toe}: {onset}");
    }
}

#[test]
fn the_glide_bends_on_an_s_curve() {
    // The pedal thrown from heel to toe: the bend follows two lags of the
    // glide time in series, 12·(1 − e^(−t/τ)·(1 + t/τ)) semitones, with
    // no overshoot
    for glide in [10.0f32, 40.0, 200.0] {
        let mut r = runner(&[("glide", glide)]);
        let block = 48;
        let input = vec![0.0f32; block];
        let mut out = vec![0.0f32; block];
        r.process(block, &[&input], &mut [&mut out], &mut NoStreams);
        r.set_param(at("pedal"), 100.0);
        let tau = f64::from(glide) * 0.001 * SR;
        let mut last = 0.0;
        for k in 1..=(10.0 * tau / block as f64) as usize {
            r.process(block, &[&input], &mut [&mut out], &mut NoStreams);
            let t = (k * block) as f64 / tau;
            let expected = 12.0 * (1.0 - (-t).exp() * (1.0 + t));
            let bend = f64::from(r.meter(at("bend")));
            assert!((bend - expected).abs() < 0.02, "glide {glide}, {t:.2} τ: {bend} for {expected}");
            assert!(bend >= last && bend <= 12.0);
            last = bend;
        }
    }
}

#[test]
fn a_pedal_sweep_does_not_click() {
    // A sine under the 128 steps of a MIDI pedal, heel to toe and back
    // over a second: as smooth as a sine at the highest pitch reached
    let freq = 221.25;
    let input = signal::sine(freq, 0.3, SR, 72_000);
    for (toe, most) in [(12.0f32, 2.0), (24.0, 4.0), (-24.0, 1.0)] {
        let mut r = runner(&[("toe", toe)]);
        let out = process(&mut r, &input, 64, |r, start| {
            let t = (start as f64 / 48_000.0).min(1.0);
            let p = 1.0 - (2.0 * t - 1.0).abs();
            r.set_param(at("pedal"), ((p * 127.0).round() / 127.0 * 100.0) as f32);
        });
        let rough = roughness(&out, freq * most, 4800);
        assert!(rough < 1.3, "toe {toe}: {rough}");
    }
}

#[test]
fn changes_do_not_click() {
    let freq = 221.25;
    type Case = (&'static [(&'static str, f32)], (&'static str, f32), f64);
    let cases: [Case; 7] = [
        (&[("pedal", 100.0)], ("toe", 24.0), 4.0),
        (&[("pedal", 100.0), ("toe", 24.0)], ("toe", 7.0), 4.0),
        (&[("pedal", 50.0)], ("mode", 1.0), 2.0),
        (&[("pedal", 100.0)], ("mix", 0.0), 2.0),
        (&[("pedal", 0.0), ("heel", 0.0)], ("heel", 7.0), 2.0),
        (&[("pedal", 100.0), ("toe", 0.0), ("mix", 50.0)], ("detune", 50.0), 1.0),
        (&[("pedal", 100.0), ("glide", 5.0)], ("pedal", 0.0), 2.0),
    ];
    for (before, (symbol, value), most) in cases {
        for at_sample in [9600, 9618, 9636] {
            let input = signal::sine(freq, 0.3, SR, 24_000);
            let out = process(&mut runner(before), &input, 6, |r, start| {
                if start == at_sample {
                    r.set_param(at(symbol), value);
                }
            });
            let rough = roughness(&out, freq * most, 4800);
            assert!(rough < 1.3, "{symbol} to {value} at {at_sample}: {rough}");
        }
    }
}

#[test]
fn silence_stays_silent() {
    let zeros = vec![0.0f32; 24_000];
    let out = process(&mut runner(&[("toe", 24.0), ("mix", 50.0)]), &zeros, 64, |r, start| {
        r.set_param(at("pedal"), ((start / 64) % 101) as f32);
        if start == 6400 {
            r.set_param(at("mode"), 1.0);
        }
    });
    assert!(out.iter().all(|y| *y == 0.0));
}

/// Every control moved every 960 samples, the pedal every 96
fn automate(r: &mut Runner<Whammy>, start: usize) {
    if start.is_multiple_of(96) {
        r.set_param(at("pedal"), ((start / 96 * 7) % 101) as f32);
    }
    if !start.is_multiple_of(960) {
        return;
    }
    let k = start / 960;
    r.set_param(at("toe"), [12.0, 24.0, -12.0, 7.0, -24.0][k % 5]);
    r.set_param(at("heel"), [0.0, 3.0, -5.0][k % 3]);
    r.set_param(at("mix"), ((k * 37) % 101) as f32);
    r.set_param(at("detune"), ((k * 13) % 101) as f32 - 50.0);
    r.set_param(at("glide"), [5.0, 40.0, 300.0][k % 3]);
    if k.is_multiple_of(4) {
        r.set_param(at("mode"), (k / 4 % 2) as f32);
    }
}

#[test]
fn output_is_block_size_independent_under_automation() {
    let a = signal::pluck(82.4, 0.3, 1.5, SR, 48_000);
    let b = signal::pluck(123.5, 0.2, 1.5, SR, 48_000);
    let input: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
    let reference = process(&mut runner(&[]), &input, 96, automate);
    assert!(reference.iter().all(|y| y.is_finite() && y.abs() < 2.0));
    for block in [1, 32, 48, 96] {
        assert_eq!(process(&mut runner(&[]), &input, block, automate), reference, "block {block}");
    }
}

#[test]
fn the_meters_show_the_bend_the_note_and_the_tracking() {
    let mut r = runner(&[("pedal", 50.0), ("toe", 7.0), ("heel", -5.0)]);
    process(&mut r, &note(110.0, 9600), 128, |_, _| {});
    assert_eq!(r.meter(at("bend")), 1.0);
    assert_eq!(r.meter(at("note")), 45.0);
    assert!(r.meter(at("tracking")) > 0.9);
    process(&mut r, &vec![0.0; 9600], 128, |_, _| {});
    assert_eq!(r.meter(at("note")), 0.0);
}

/// The pedal rocked heel to toe and back over the golden render
fn rock(r: &mut Runner<Whammy>, start: usize) {
    let t = start as f64 / 96_000.0;
    let p = 0.5 - 0.5 * (TAU * 1.5 * t).cos();
    r.set_param(at("pedal"), (100.0 * p) as f32);
}

#[test]
fn golden_presets() {
    let a = signal::pluck(82.4, 0.3, 1.5, SR, 96_000);
    let b = signal::pluck(123.5, 0.2, 1.2, SR, 60_000);
    let mut input = a.clone();
    for (x, y) in input[36_000..].iter_mut().zip(&b) {
        *x += y;
    }
    input[84_000..].fill(0.0);
    for preset in WHAMMY.presets {
        let out = process(&mut runner(preset.values), &input, 128, rock);
        let path = dir().join("tests/golden").join(format!("{}.wav", preset.id));
        orx_test::golden::check(path, &[&out], SR as u32, 2e-5);
    }
}

#[test]
fn lv2_build_matches_the_runner_and_reports_the_latency() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Whammy>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of Whammy, described by WHAMMY
    let mut p = unsafe { host.instantiate(&d.raw, &WHAMMY, true) }.expect("instance");
    let params = [("toe", 24.0), ("pedal", 60.0), ("mix", 70.0)];
    for (s, v) in params {
        p.set(at(s), v);
    }
    p.activate();
    let input = signal::pluck(110.0, 0.4, 1.5, SR, 256 * 40);
    let mut out = Vec::new();
    for chunk in input.chunks(256) {
        p.input(0).copy_from_slice(chunk);
        orx_test::rt::no_alloc(|| p.run(256));
        out.extend_from_slice(p.output(0));
    }
    assert_eq!(out, render(&input, &params, 256));
    assert_eq!(p.get(at("latency")), (2 * TIGHT) as f32);
}
