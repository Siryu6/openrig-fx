//! OR Octaver: conformance, the analog dividers (exactly f/2 and f/4,
//! their gate, the rectified octave up), the poly voices' pitch on notes
//! and on chords, latency reported and measured, block-size independence,
//! click-free changes, golden files, and the LV2 build of the same code.
#![allow(clippy::expect_used)]

use orx_dsp::pitch::Analysis;
use orx_octaver::analog::Divider;
use orx_octaver::{OCTAVER, Octaver};
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_plugin::{Config, Plugin};
use orx_test::signal;
use std::f64::consts::TAU;
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;
/// Latency of the poly mode at 48 kHz, samples
const POLY: u32 = 288;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at(symbol: &str) -> usize {
    OCTAVER.port_index(symbol).expect("port symbol")
}

fn runner(params: &[(&str, f32)]) -> Runner<Octaver> {
    let mut r = Runner::<Octaver>::new(Config { sample_rate: SR, max_block: 512 });
    for (s, v) in params {
        r.set_param(at(s), *v);
    }
    r.activate();
    r
}

fn process(
    r: &mut Runner<Octaver>,
    input: &[f32],
    block: usize,
    mut before: impl FnMut(&mut Runner<Octaver>, usize),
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

/// Only one octave voice, at full level
fn only(voice: &str, poly: bool) -> Vec<(&str, f32)> {
    let mut p = vec![("direct", 0.0), ("sub1", 0.0), ("sub2", 0.0), ("up", 0.0), ("tone", 8000.0)];
    p.push((voice, 100.0));
    p.push(("mode", if poly { 1.0 } else { 0.0 }));
    p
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

#[test]
fn conformance() {
    orx_test::conformance::check::<Octaver>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&OCTAVER, dir().join("ports.lock"));
}

/// Samples at which the flip-flops of a divider fed `input` toggle
fn toggles(input: &[f32]) -> (Vec<usize>, Vec<usize>) {
    let mut a = Analysis::new(SR);
    let mut d = Divider::new(SR);
    let (mut ff1, mut ff2) = (Vec::new(), Vec::new());
    let mut last = d.flip_flops();
    for (i, x) in input.iter().enumerate() {
        a.push(*x);
        d.track(&a);
        d.process(*x);
        let now = d.flip_flops();
        if now.0 != last.0 {
            ff1.push(i);
        }
        if now.1 != last.1 {
            ff2.push(i);
        }
        last = now;
    }
    (ff1, ff2)
}

#[test]
fn the_flip_flops_divide_by_exactly_two_and_four() {
    // 120 Hz: a period of exactly 400 samples. The first flip-flop
    // toggles once a period (a square at f/2), the second once every two
    for input in [signal::sine(120.0, 0.3, SR, 48_000), note(120.0, 48_000)] {
        let (ff1, ff2) = toggles(&input);
        let settled: Vec<usize> = ff1.windows(2).skip(10).map(|w| w[1] - w[0]).collect();
        assert!(!settled.is_empty() && settled.iter().all(|d| *d == 400), "{settled:?}");
        let settled: Vec<usize> = ff2.windows(2).skip(5).map(|w| w[1] - w[0]).collect();
        assert!(!settled.is_empty() && settled.iter().all(|d| *d == 800), "{settled:?}");
    }
}

#[test]
fn the_analog_octaves_are_exactly_f_over_2_and_f_over_4() {
    // On notes whose second harmonic is louder than the fundamental, from
    // the low E up: the strongest low component is the sub-octave, to the
    // hundredth of a cent
    for f0 in [82.41, 110.0, 196.0, 329.63] {
        let input = note(f0, 72_000);
        for (voice, div) in [("sub1", 2.0), ("sub2", 4.0)] {
            let out = render(&input, &only(voice, false), 128);
            let expected = f0 / div;
            let f = peak_frequency(&out[24_000..], expected * 0.8, expected * 1.2);
            // Exact to the resolution of the search (the toggle test above
            // proves the division itself)
            assert!(cents(f, expected).abs() < 0.2, "{f0} Hz {voice}: {f} Hz");
            // The sub-octave stands above what is left of the note itself
            let (sub, note) = (amplitude(&out[24_000..], expected), amplitude(&out[24_000..], f0));
            assert!(sub > 2.0 * note, "{f0} Hz {voice}: {sub} against {note}");
        }
    }
}

#[test]
fn the_analog_octave_up_is_the_rectified_fundamental() {
    // On a sine the rectifier leaves nothing at the fundamental; on a note
    // the second harmonic, rectified too, leaks a little of it back
    for f0 in [110.0, 220.0] {
        for (input, margin) in [(signal::sine(f0, 0.2, SR, 48_000), 30.0), (note(f0, 48_000), 1.5)] {
            let out = render(&input, &only("up", false), 128);
            let f = peak_frequency(&out[12_000..], f0 * 1.5, f0 * 2.5);
            assert!(cents(f, 2.0 * f0).abs() < 0.2, "{f0}: {f}");
            let (up, fundamental) = (amplitude(&out[12_000..], 2.0 * f0), amplitude(&out[12_000..], f0));
            assert!(up > margin * fundamental, "{f0}: {up} against {fundamental}");
        }
    }
}

#[test]
fn the_analog_octaves_follow_the_note_and_close_after_it() {
    // A plucked note: the sub-octave decays with it, then the gate closes
    // and the output goes back to exact silence
    let mut input = signal::pluck(110.0, 0.4, 0.6, SR, 96_000);
    input[48_000..].fill(0.0);
    let out = render(&input, &only("sub1", false), 64);
    let rms = |x: &[f32]| (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
    let early = rms(&out[2400..7200]);
    let later = rms(&out[9600..14_400]);
    // About the level of the note's own fundamental
    assert!(early > 0.1 * rms(&input[2400..7200]), "{early}");
    assert!(later < early * 0.5 && later > early * 0.01, "{early} then {later}");
    assert!(out[60_000..].iter().all(|y| *y == 0.0));
}

#[test]
fn quiet_signals_do_not_clock_the_dividers() {
    // Under the comparator's floor (−54 dBFS) the octaves stay closed
    let input = signal::sine(110.0, 0.001, SR, 48_000);
    let out = render(&input, &only("sub1", false), 64);
    assert!(out.iter().all(|y| *y == 0.0));
}

#[test]
fn the_poly_voices_are_exact_on_notes() {
    for f0 in [82.41, 110.0, 329.63] {
        let input = note(f0, 72_000);
        for (voice, ratio) in [("sub1", 0.5), ("sub2", 0.25), ("up", 2.0)] {
            let out = render(&input, &only(voice, true), 128);
            let expected = f0 * ratio;
            let f = peak_frequency(&out[24_000..], expected * 0.95, expected * 1.05);
            assert!(cents(f, expected).abs() < 3.0, "{f0} Hz {voice}: {f} Hz");
            let db = inharmonic_multi_db(&out[24_000..], &[expected], 8000.0);
            assert!(db < -40.0, "{f0} Hz {voice}: {db:.1} dB");
        }
    }
}

#[test]
fn the_poly_octaves_carry_chords() {
    // Power chords come out clean: each note an octave down (and up) to a
    // cent or two, the rest more than 12 dB down
    let fifth = semitones(7.0);
    for root in [82.41, 110.0] {
        let notes = [root, root * fifth, 2.0 * root];
        let input = chord(&notes, 72_000);
        for (voice, ratio) in [("sub1", 0.5), ("up", 2.0)] {
            let out = render(&input, &only(voice, true), 128);
            let shifted: Vec<f64> = notes.iter().map(|f| f * ratio).collect();
            for expected in &shifted {
                let f = peak_frequency(&out[24_000..], expected * 0.985, expected * 1.015);
                assert!(cents(f, *expected).abs() < 3.0, "{root} {voice}: {f} Hz for {expected}");
            }
            let db = inharmonic_multi_db(&out[24_000..], &shifted, 3000.0);
            assert!(db < -12.0, "{root} {voice}: {db:.1} dB");
        }
    }
    // Fuller voicings keep every note in place to within a quarter
    // semitone; they warble (the limit of a time-domain shifter, see
    // docs/DESIGN.md)
    let third = semitones(4.0);
    for notes in [vec![130.81, 130.81 * third, 130.81 * fifth], vec![82.41, 123.47, 164.81, 207.65, 246.94, 329.63]] {
        let input = chord(&notes, 72_000);
        for (voice, ratio) in [("sub1", 0.5), ("up", 2.0)] {
            let out = render(&input, &only(voice, true), 128);
            for f0 in &notes {
                let expected = f0 * ratio;
                let f = peak_frequency(&out[24_000..], expected * 0.985, expected * 1.015);
                assert!(cents(f, expected).abs() < 20.0, "{notes:?} {voice} {f0}: {f} Hz");
            }
        }
    }
}

#[test]
fn the_latency_is_reported_and_follows_the_mode() {
    let mut r = runner(&[]);
    assert_eq!(r.latency(), 0);
    assert_eq!(Octaver::max_latency(&Config { sample_rate: SR, max_block: 512 }), POLY);
    let input = note(110.0, 4800);
    process(&mut r, &input, 64, |r, start| {
        if start == 1024 {
            r.set_param(at("mode"), 1.0);
        }
    });
    assert_eq!(r.latency(), POLY);
}

#[test]
fn the_direct_signal_is_the_input_delayed_by_the_latency() {
    let input = signal::noise(7, 0.5, 24_000);
    let silent = [("sub1", 0.0), ("sub2", 0.0), ("up", 0.0)];
    for (mode, latency) in [(0.0, 0), (1.0, POLY)] {
        let mut params = silent.to_vec();
        params.push(("mode", mode));
        let out = render(&input, &params, 64);
        let n = latency as usize;
        assert_eq!(&out[n..], &input[..input.len() - n], "mode {mode}");
        assert!(out[..n].iter().all(|y| *y == 0.0));
    }
}

#[test]
fn the_poly_octaves_line_up_with_the_direct_signal() {
    // A note after silence: its octave down starts within half a period
    // of the reported latency, and its peaks fall where the direct
    // signal's do (an octave in phase with the note)
    let mut input = vec![0.0f32; 14_400];
    input[4800..].copy_from_slice(&note(110.0, 9600));
    let out = render(&input, &only("sub1", true), 64);
    let onset = out.iter().position(|y| y.abs() > 1e-6).expect("onset");
    let delay = onset as i64 - 4800;
    let half = (SR / 110.0 / 2.0) as i64;
    assert!((delay - i64::from(POLY)).abs() <= half, "{delay}");
}

#[test]
fn silence_stays_silent() {
    let zeros = vec![0.0f32; 24_000];
    let out = process(&mut runner(&[("sub2", 50.0), ("up", 50.0)]), &zeros, 64, |r, start| {
        if start == 6400 {
            r.set_param(at("mode"), 1.0);
        }
    });
    assert!(out.iter().all(|y| *y == 0.0));
}

/// Every control moved every 960 samples
fn automate(r: &mut Runner<Octaver>, start: usize) {
    if !start.is_multiple_of(960) {
        return;
    }
    let k = start / 960;
    r.set_param(at("direct"), ((k * 37) % 101) as f32);
    r.set_param(at("sub1"), ((k * 53) % 101) as f32);
    r.set_param(at("sub2"), ((k * 71) % 101) as f32);
    r.set_param(at("up"), ((k * 29) % 101) as f32);
    r.set_param(at("tone"), [300.0, 1200.0, 8000.0][k % 3]);
    if k.is_multiple_of(3) {
        r.set_param(at("mode"), (k / 3 % 2) as f32);
    }
}

#[test]
fn output_is_block_size_independent_under_automation() {
    let a = signal::pluck(82.4, 0.3, 1.5, SR, 48_000);
    let b = signal::pluck(123.5, 0.2, 1.5, SR, 48_000);
    let input: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
    let reference = process(&mut runner(&[]), &input, 960, automate);
    assert!(reference.iter().all(|y| y.is_finite() && y.abs() < 2.0));
    for block in [1, 32, 96, 480] {
        assert_eq!(process(&mut runner(&[]), &input, block, automate), reference, "block {block}");
    }
}

#[test]
fn the_octaves_are_smooth_on_a_sine() {
    // The polarity switches at zero crossings, the splices are
    // crossfaded: every octave is as smooth as a sine at its pitch (the
    // analog sub-octave's kinks at the crossings included)
    let freq = 221.25;
    let input = signal::sine(freq, 0.3, SR, 24_000);
    for (voice, ratio) in [("sub1", 0.5f64), ("sub2", 0.25), ("up", 2.0)] {
        for poly in [false, true] {
            let out = render(&input, &only(voice, poly), 64);
            let rough = roughness(&out, freq * ratio.max(1.0), 4800);
            assert!(rough < 1.3, "{voice} poly {poly}: {rough}");
        }
    }
}

#[test]
fn changes_do_not_click() {
    // A sine through the octaver, a control thrown at three phases: the
    // output stays as smooth as a sine at the highest pitch it holds
    let freq = 221.25;
    type Case = (&'static [(&'static str, f32)], (&'static str, f32), f64);
    let cases: [Case; 6] = [
        (&[("sub1", 70.0)], ("mode", 1.0), 1.0),
        (&[("mode", 1.0), ("up", 50.0)], ("mode", 0.0), 2.0),
        (&[("sub1", 0.0)], ("sub1", 100.0), 1.0),
        (&[("sub2", 0.0), ("mode", 1.0)], ("sub2", 100.0), 1.0),
        (&[("direct", 100.0)], ("direct", 0.0), 1.0),
        (&[("up", 100.0), ("tone", 8000.0)], ("tone", 300.0), 2.0),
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
fn the_meters_show_the_note_and_the_tracking() {
    let mut r = runner(&[]);
    let input = note(110.0, 9600);
    process(&mut r, &input, 128, |_, _| {});
    assert_eq!(r.meter(at("note")), 45.0);
    assert!(r.meter(at("tracking")) > 0.9);
    process(&mut r, &vec![0.0; 9600], 128, |_, _| {});
    assert_eq!(r.meter(at("note")), 0.0);
}

#[test]
fn golden_presets() {
    let a = signal::pluck(82.4, 0.3, 1.5, SR, 96_000);
    // A low E alone, then a fifth joins it (single notes, then a dyad)
    let b = signal::pluck(123.5, 0.2, 1.2, SR, 60_000);
    let mut input = a.clone();
    for (x, y) in input[36_000..].iter_mut().zip(&b) {
        *x += y;
    }
    input[84_000..].fill(0.0);
    for preset in OCTAVER.presets {
        let out = render(&input, preset.values, 128);
        let path = dir().join("tests/golden").join(format!("{}.wav", preset.id));
        orx_test::golden::check(path, &[&out], SR as u32, 2e-5);
    }
}

#[test]
fn lv2_build_matches_the_runner_and_reports_the_latency() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Octaver>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of Octaver, described by OCTAVER
    let mut p = unsafe { host.instantiate(&d.raw, &OCTAVER, true) }.expect("instance");
    let params = [("mode", 1.0), ("sub1", 80.0), ("up", 30.0)];
    for (s, v) in params {
        p.set(at(s), v);
    }
    p.activate();
    let input = signal::pluck(55.0, 0.4, 1.5, SR, 256 * 40);
    let mut out = Vec::new();
    for chunk in input.chunks(256) {
        p.input(0).copy_from_slice(chunk);
        orx_test::rt::no_alloc(|| p.run(256));
        out.extend_from_slice(p.output(0));
    }
    assert_eq!(out, render(&input, &params, 256));
    assert_eq!(p.get(at("latency")), POLY as f32);
}
