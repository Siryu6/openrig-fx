//! OR Freeze: conformance, the bit-transparent idle path and zero
//! latency, a frozen note that keeps its pitch and level with no seam,
//! the capture before the press, attack and release, momentary and
//! latched switching, layers and their decay, click-free edges,
//! block-size independence, the spectrum stream, golden files and the LV2
//! build.
#![allow(clippy::expect_used)]

use orx_freeze::{FREEZE_INFO, Freeze, HOLD_TO_RELEASE_S, MAX_LAYERS, SPECTRUM_BINS};
use orx_plugin::Config;
use orx_plugin::process::{NoStreams, StreamSink};
use orx_plugin::runner::Runner;
use orx_test::{metrics, signal};
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;
const BLOCK: usize = 64;
const SECOND: usize = 48_000;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at(symbol: &str) -> usize {
    FREEZE_INFO.port_index(symbol).expect("port symbol")
}

fn runner(params: &[(&str, f32)]) -> Runner<Freeze> {
    let mut r = Runner::<Freeze>::new(Config { sample_rate: SR, max_block: 512 });
    for (s, v) in params {
        r.set_param(at(s), *v);
    }
    r.activate();
    r
}

fn process_with(
    r: &mut Runner<Freeze>,
    input: &[f32],
    block: usize,
    sink: &mut dyn StreamSink,
    mut before: impl FnMut(&mut Runner<Freeze>, usize),
) -> Vec<f32> {
    let mut out = vec![0.0; input.len()];
    let mut start = 0;
    while start < input.len() {
        let n = block.min(input.len() - start);
        before(r, start);
        r.process(n, &[&input[start..start + n]], &mut [&mut out[start..start + n]], sink);
        start += n;
    }
    out
}

fn process(r: &mut Runner<Freeze>, input: &[f32], before: impl FnMut(&mut Runner<Freeze>, usize)) -> Vec<f32> {
    process_with(r, input, BLOCK, &mut NoStreams, before)
}

/// The switch goes on at each time of `on` and off at each of `off`
/// (block starts)
fn switch(on: &[usize], off: &[usize]) -> impl FnMut(&mut Runner<Freeze>, usize) {
    let (on, off) = (on.to_vec(), off.to_vec());
    move |r, start| {
        if on.contains(&start) {
            r.set_param(at("freeze"), 1.0);
        }
        if off.contains(&start) {
            r.set_param(at("freeze"), 0.0);
        }
    }
}

/// A note held up to `len`, then silence until `total`
fn note_then_silence(freq: f64, amp: f32, len: usize, total: usize) -> Vec<f32> {
    let mut x = signal::sine(freq, amp, SR, len);
    x.resize(total, 0.0);
    x
}

/// RMS level in dB of `x[from..from + len]`
fn level_db(x: &[f32], from: usize, len: usize) -> f32 {
    metrics::db(metrics::rms(&x[from..from + len]))
}

/// Amplitude in dB of the sine of `freq` in `x[from..from + len]`, by
/// least squares on a sine and a cosine (exact on any length, so short
/// windows do not ripple with the phase of the sine)
fn sine_db(x: &[f32], freq: f64, from: usize, len: usize) -> f32 {
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, v) in x[from..from + len].iter().enumerate() {
        let p = std::f64::consts::TAU * freq * (from + i) as f64 / SR;
        let (s, c, v) = (p.sin(), p.cos(), f64::from(*v));
        ss += s * s;
        cc += c * c;
        sc += s * c;
        xs += v * s;
        xc += v * c;
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
    metrics::db(a.hypot(b) as f32)
}

/// Frequency from the zero crossings of `x` (upward, interpolated)
fn frequency(x: &[f32]) -> f64 {
    let mut first = None;
    let mut last = 0.0;
    let mut count = 0;
    for (i, w) in x.windows(2).enumerate() {
        if w[0] < 0.0 && w[1] >= 0.0 {
            let t = i as f64 + f64::from(-w[0] / (w[1] - w[0]));
            if first.is_none() {
                first = Some(t);
            } else {
                count += 1;
            }
            last = t;
        }
    }
    first.map_or(0.0, |f| count as f64 * SR / (last - f))
}

/// Largest step between neighbouring samples
fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn conformance() {
    orx_test::conformance::check::<Freeze>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&FREEZE_INFO, dir().join("ports.lock"));
}

#[test]
fn idle_is_the_input_bit_for_bit_and_without_latency() {
    let input = signal::pluck(110.0, 0.8, 1.0, SR, SECOND);
    for preset in FREEZE_INFO.presets.iter().filter(|p| !p.values.contains(&("dry", 0.0))) {
        let mut r = runner(preset.values);
        assert_eq!(r.latency(), 0);
        let out = process(&mut r, &input, |_, _| {});
        assert_eq!(out, input, "{}", preset.id);
    }
    // After a freeze has been released and has died out, the same again
    let mut r = runner(&[("release", 100.0)]);
    let out = process(&mut r, &input, switch(&[9_600], &[19_200]));
    assert_eq!(out[19_200 + 15_000..], input[19_200 + 15_000..]);
}

#[test]
fn a_frozen_note_keeps_its_pitch_and_level_with_no_seam() {
    // A sine on a bin, one between bins, and a low E
    for freq in [468.75, 441.7, 82.41] {
        let press = 24_000;
        let input = note_then_silence(freq, 0.5, press + 4_800, press + 20 * SECOND);
        let mut r = runner(&[("texture", 0.0), ("dry", 0.0), ("attack", 20.0)]);
        let out = process(&mut r, &input, switch(&[press], &[]));
        let want = metrics::db(0.5);
        // Every 10 ms window (a fraction of a frame) from 0.2 s after the
        // press, for 20 s: a seam, a loop point or a frame-rate wobble
        // would show as a dip or a bump in one of them
        let win = 480;
        for s in (press + 9_600..out.len() - win).step_by(win) {
            let l = sine_db(&out, freq, s, win);
            assert!((l - want).abs() < 0.01, "{freq} Hz at {s}: {l} dB against {want}");
        }
        // The pitch, in each second
        for s in (press + SECOND..out.len() - SECOND).step_by(SECOND) {
            let f = frequency(&out[s..s + SECOND]);
            assert!((f - freq).abs() < 0.02, "{freq} Hz: {f} Hz at {s}");
        }
    }
}

#[test]
fn the_freeze_continues_the_note_in_time() {
    // A steady sine, frozen with the dry off: once the attack is over the
    // frozen sound is the sine itself, not a delayed or shifted copy
    let freq = 523.25;
    let press = 19_200;
    let input = signal::sine(freq, 0.5, SR, press + SECOND);
    let mut r = runner(&[("texture", 0.0), ("dry", 0.0), ("attack", 20.0)]);
    let out = process(&mut r, &input, switch(&[press], &[]));
    let from = press + 4_800;
    let null = metrics::null_db(&input[from..], &out[from..]);
    assert!(null < -60.0, "frozen against the sine: {null} dB");
}

#[test]
fn the_capture_is_the_note_before_the_press() {
    // A held A3, then a new note (E4) picked right at the press: the
    // freeze holds the A3
    let press = 24_000;
    let mut input = signal::sine(220.0, 0.5, SR, press);
    input.extend(signal::sine(329.63, 0.5, SR, 3 * SECOND));
    let mut r = runner(&[("texture", 0.0), ("dry", 0.0)]);
    let out = process(&mut r, &input, switch(&[press], &[]));
    let held = &out[press + SECOND..press + 2 * SECOND];
    let (a, e) = (metrics::tone_amplitude(held, 220.0, SR), metrics::tone_amplitude(held, 329.63, SR));
    assert!((a - 0.5).abs() < 0.01, "A3 at {a}");
    assert!(e < 1e-3, "E4 at {e}");
}

#[test]
fn attack_and_release_follow_their_times() {
    let press = 24_000;
    let release = 2 * SECOND + 64 * 100;
    let input = signal::sine(440.0, 0.5, SR, release + 4 * SECOND);
    let attack_ms = 500.0;
    let release_ms = 1_000.0;
    let mut r = runner(&[("texture", 0.0), ("dry", 0.0), ("attack", attack_ms), ("release", release_ms)]);
    let out = process(&mut r, &input, switch(&[press], &[release]));
    let full = metrics::db(0.5);
    let at_ms = |t: f32| (t * 48.0) as usize;
    let win = 480;
    // Attack: sin(π/2·t/A), -3 dB at half the attack, full after it
    let half = sine_db(&out, 440.0, press + at_ms(attack_ms / 2.0) - win / 2, win) - full;
    assert!((half + 3.0).abs() < 0.5, "half the attack: {half} dB");
    let after = sine_db(&out, 440.0, press + at_ms(attack_ms + 100.0), win) - full;
    assert!(after.abs() < 0.01, "after the attack: {after} dB");
    // Release: 60 dB per release time, linear in dB
    for frac in [0.25, 0.5, 1.0] {
        let t = release + at_ms(frac * release_ms) - win / 2;
        let l = sine_db(&out, 440.0, t, win) - full;
        let want = -60.0 * frac;
        assert!((l - want).abs() < 2.0, "{frac} of the release: {l} dB against {want}");
    }
    // Then nothing at all, 1.5 release times on and one frame later
    let end = release + at_ms(1.5 * release_ms) + 4_096;
    assert!(out[end..].iter().all(|y| *y == 0.0), "the release ends");
}

#[test]
fn momentary_holds_while_on_and_latch_until_a_hold() {
    let press = 24_000;
    let up = press + 64 * 150; // 200 ms later
    let input = note_then_silence(330.0, 0.5, press + 2_400, 6 * SECOND);
    let quiet = |out: &[f32], s: usize| level_db(out, s, 4_800);
    let common = [("texture", 0.0), ("dry", 0.0), ("release", 100.0)];

    // Momentary: released with the switch
    let mut r = runner(&common);
    let out = process(&mut r, &input, switch(&[press], &[up]));
    assert!(quiet(&out, up - 4_800) > -10.0, "held while on");
    assert!(quiet(&out, up + 14_400) < -100.0, "released with the switch");

    // Latch: a short press keeps it after the switch goes off...
    let mut r = runner(&[common.as_slice(), &[("mode", 1.0)]].concat());
    let out = process(&mut r, &input, switch(&[press], &[up]));
    assert!(quiet(&out, 5 * SECOND) > -10.0, "latched after a tap");
    assert_eq!(r.latency(), 0);

    // ...and holding the switch half a second lets it go
    let hold = (HOLD_TO_RELEASE_S * SR) as usize;
    let mut r = runner(&[common.as_slice(), &[("mode", 1.0)]].concat());
    let off = press + hold + 64 * 40;
    let out = process(&mut r, &input, switch(&[press], &[off]));
    assert!(quiet(&out, press + hold - 6_000) > -10.0, "held until the hold time");
    assert!(quiet(&out, press + hold + 14_400) < -100.0, "released by the hold");
}

#[test]
fn layers_add_up_and_decay_by_the_layer_decay() {
    // Three notes, each frozen in Latch: each new layer lowers the ones
    // before by 6 dB
    let gap = 2 * SECOND;
    let notes = [196.0, 293.66, 440.0];
    let mut input = Vec::new();
    for f in notes {
        input.extend(signal::sine(f, 0.3, SR, gap));
    }
    input.resize(4 * gap, 0.0);
    let presses: Vec<usize> = (0..3).map(|k| k * gap + SECOND).collect();
    let releases: Vec<usize> = presses.iter().map(|p| p + 6_400).collect();
    let amps = |out: &[f32], from: usize| -> Vec<f32> {
        let w = &out[from..from + SECOND / 2];
        notes.iter().map(|f| metrics::tone_amplitude(w, *f, SR)).collect()
    };
    let base = [("mode", 1.0), ("texture", 0.0), ("dry", 0.0), ("attack", 100.0)];
    let mut r = runner(&[base.as_slice(), &[("layer_decay", 6.0)]].concat());
    let out = process(&mut r, &input, switch(&presses, &releases));
    let g = 10f32.powf(-6.0 / 20.0);
    for (k, want) in [[0.3, 0.0, 0.0], [0.3 * g, 0.3, 0.0], [0.3 * g * g, 0.3 * g, 0.3]].iter().enumerate() {
        let got = amps(&out, presses[k] + SECOND / 2);
        for (n, (a, w)) in got.iter().zip(want).enumerate() {
            assert!((a - w).abs() < 0.004, "after press {k}, note {n}: {a} against {w}");
        }
    }
    assert_eq!(r.meter(at("layers")), 3.0);
    // Held for good in Latch
    let late = amps(&out, 3 * gap + SECOND);
    assert!((late[2] - 0.3).abs() < 0.004, "{late:?}");

    // Layer off: each freeze replaces the one before
    let mut r = runner(&[base.as_slice(), &[("layer", 0.0)]].concat());
    let out = process(&mut r, &input, switch(&presses, &releases));
    let got = amps(&out, presses[2] + SECOND / 2);
    assert!(got[0] < 1e-4 && got[1] < 1e-4 && (got[2] - 0.3).abs() < 0.004, "{got:?}");
    assert_eq!(r.meter(at("layers")), 1.0);
}

#[test]
fn presses_beyond_the_most_layers_let_the_quietest_go() {
    let input = signal::pluck(110.0, 0.8, 4.0, SR, 4 * SECOND);
    let presses: Vec<usize> = (1..=12).map(|k| k * 9_600).collect();
    let releases: Vec<usize> = presses.iter().map(|p| p + 1_920).collect();
    let mut r = runner(&[("mode", 1.0), ("layer_decay", 0.0)]);
    let out = process(&mut r, &input, switch(&presses, &releases));
    assert!(out.iter().all(|y| y.is_finite() && y.abs() < 8.0));
    assert_eq!(r.meter(at("layers")), MAX_LAYERS as f32);
}

#[test]
fn texture_moves_the_sound_but_keeps_its_level_and_pitch() {
    let press = 24_000;
    let input = note_then_silence(440.0, 0.5, press + 4_800, press + 21 * SECOND);
    let full = metrics::db(0.5 / 2f32.sqrt());
    let mut still = runner(&[("texture", 0.0), ("dry", 0.0), ("attack", 20.0)]);
    let calm = process(&mut still, &input, switch(&[press], &[]));
    for texture in [30.0, 60.0, 100.0] {
        let mut r = runner(&[("texture", texture), ("dry", 0.0), ("attack", 20.0)]);
        let out = process(&mut r, &input, switch(&[press], &[]));
        // The level over 20 s is the note's: the make-up gain matches what
        // the random phases take
        let held = &out[press + SECOND..];
        let l = metrics::db(metrics::rms(held)) - full;
        assert!(l.abs() < 0.2, "texture {texture}: level {l} dB over 20 s");
        for s in (press + SECOND..out.len() - SECOND).step_by(SECOND) {
            // Each second near the level, the partial wandering by a few
            // hertz around its pitch and no further
            let w = &out[s..s + SECOND];
            let l = metrics::db(metrics::rms(w)) - full;
            assert!(l.abs() < 1.5, "texture {texture}: level {l} dB at {s}");
            let f = frequency(w);
            assert!((f - 440.0).abs() < 5.0, "texture {texture}: {f} Hz at {s}");
            for off in [400.0, 480.0] {
                let a = metrics::tone_amplitude(w, off, SR);
                assert!(a < 0.005, "texture {texture}: {off} Hz at {a}");
            }
        }
        // ...and the sound moves away from the still freeze
        let moved = metrics::null_db(&calm[press + SECOND..], held);
        assert!(moved > -6.0, "texture {texture} changes the sound: {moved} dB");
    }
}

#[test]
fn tone_darkens_and_thins() {
    let press = 24_000;
    let input = signal::chord(&[(110.0, 0.2), (3_520.0, 0.2)], SR, press + 2 * SECOND);
    let amps = |tone: f32| {
        let mut r = runner(&[("texture", 0.0), ("dry", 0.0), ("tone", tone)]);
        let out = process(&mut r, &input, switch(&[press], &[]));
        let w = &out[press + SECOND..press + 2 * SECOND];
        (metrics::tone_amplitude(w, 110.0, SR), metrics::tone_amplitude(w, 3_520.0, SR))
    };
    let (lo, hi) = amps(0.0);
    assert!((lo - 0.2).abs() < 0.003 && (hi - 0.2).abs() < 0.003, "flat: {lo} {hi}");
    // Twelve dB per octave from 400 Hz (darkest) or 800 Hz (thinnest)
    let low_pass = |f: f32, fc: f32| metrics::db(1.0 / (1.0 + (f / fc).powi(4)).sqrt());
    let (lo, hi) = amps(-100.0);
    let (want_lo, want_hi) = (low_pass(110.0, 400.0), low_pass(3_520.0, 400.0));
    let (got_lo, got_hi) = (metrics::db(lo / 0.2), metrics::db(hi / 0.2));
    assert!((got_lo - want_lo).abs() < 0.1 && (got_hi - want_hi).abs() < 0.5, "dark: {got_lo} {got_hi} dB");
    let (lo, hi) = amps(100.0);
    let (want_lo, want_hi) = (low_pass(800.0, 110.0), low_pass(800.0, 3_520.0));
    let (got_lo, got_hi) = (metrics::db(lo / 0.2), metrics::db(hi / 0.2));
    assert!((got_lo - want_lo).abs() < 0.5 && (got_hi - want_hi).abs() < 0.1, "thin: {got_lo} {got_hi} dB");
}

#[test]
fn no_clicks_on_engage_release_or_controls() {
    let freq = 220.0;
    let input = signal::sine(freq, 0.5, SR, 8 * SECOND);
    let slope = max_step(&input);
    type Case = (&'static str, &'static [(&'static str, f32)], &'static [(usize, &'static str, f32)]);
    let cases: [Case; 5] = [
        ("fast engage and release", &[("attack", 20.0), ("release", 50.0), ("dry", 0.0)], &[]),
        ("with the dry", &[("attack", 20.0), ("release", 50.0)], &[]),
        (
            "level, tone and texture jumps",
            &[("dry", 0.0), ("texture", 0.0)],
            &[
                (2 * SECOND, "level", 150.0),
                (2 * SECOND + 9_600, "level", 20.0),
                (3 * SECOND, "tone", -100.0),
                (3 * SECOND + 9_600, "tone", 100.0),
                (4 * SECOND, "texture", 100.0),
            ],
        ),
        ("dry jump", &[("dry", 100.0)], &[(2 * SECOND, "dry", 0.0), (3 * SECOND, "dry", 100.0)]),
        ("layer over layer", &[("mode", 1.0), ("layer", 0.0), ("attack", 20.0), ("dry", 0.0)], &[]),
    ];
    for (name, params, jumps) in cases {
        let mut r = runner(params);
        let presses = [SECOND, 5 * SECOND];
        let out = process(&mut r, &input, |r, s| {
            switch(&presses, &[5 * SECOND - 9_600, 6 * SECOND])(r, s);
            for (t, sym, v) in jumps {
                if *t == s {
                    r.set_param(at(sym), *v);
                }
            }
        });
        // Frozen and dry add up in phase: twice the slope at most, and
        // the level control goes to 150 %
        let bound = if name == "with the dry" || name.starts_with("dry") {
            2.0
        } else if name.starts_with("level") {
            1.5
        } else {
            1.0
        };
        let step = max_step(&out);
        assert!(step < 1.1 * bound * slope, "{name}: step {step} against {slope}");
    }
}

#[test]
fn block_size_does_not_change_anything() {
    let input = signal::pluck(146.8, 0.7, 2.0, SR, 3 * SECOND);
    // Switch times on every block size's grid (7 · 512 = 3584)
    let g = 3_584;
    for params in [&[("texture", 35.0)][..], &[("mode", 1.0), ("tone", -40.0)][..]] {
        let mut outs = Vec::new();
        for block in [1, 7, 64, 512] {
            let mut r = runner(params);
            outs.push(process_with(
                &mut r,
                &input,
                block,
                &mut NoStreams,
                switch(&[3 * g, 9 * g, 20 * g], &[6 * g, 12 * g]),
            ));
        }
        for o in &outs[1..] {
            let d = metrics::max_diff(&outs[0], o);
            assert!(d < 1e-6, "{params:?}: {d:e}");
        }
    }
}

/// Records the frames of the spectrum stream
struct Frames {
    frames: Vec<Vec<f32>>,
}

impl StreamSink for Frames {
    fn connected(&self, _index: usize) -> bool {
        true
    }

    fn send(&mut self, _index: usize, _frame: u32, channels: u32, _position: f32, values: &[f32]) -> bool {
        assert_eq!(channels, 1);
        self.frames.push(values.to_vec());
        true
    }
}

#[test]
fn the_stream_shows_the_frozen_spectrum() {
    let press = 24_000;
    let input = note_then_silence(1_000.0, 0.5, press + 2_400, press + SECOND);
    let mut r = runner(&[("texture", 0.0)]);
    let mut sink = Frames { frames: Vec::new() };
    let out = process_with(&mut r, &input, BLOCK, &mut sink, switch(&[press], &[]));
    assert_eq!(out.len(), input.len());
    // 15 frames a second at most
    assert!((15..=23).contains(&sink.frames.len()), "{}", sink.frames.len());
    let last = sink.frames.last().expect("a frame");
    assert_eq!(last.len(), SPECTRUM_BINS);
    // 1 kHz is in band 21 of 64 (20 Hz · 1000^(b/64)); a sine of 0.5
    // reads -6 dBFS
    let (peak, db) = last.iter().enumerate().fold((0, f32::MIN), |m, (b, v)| if *v > m.1 { (b, *v) } else { m });
    assert_eq!(peak, 36, "{last:?}");
    assert!((db + 6.02).abs() < 0.2, "{db} dBFS");
    // Nothing held before the press
    assert!(sink.frames[0].iter().all(|v| *v == -120.0));
}

#[test]
fn golden_presets() {
    // A strummed chord, then a new chord at the press, and the riff goes
    // on over the freeze
    let len = 4 * SECOND;
    let mut input = vec![0.0f32; len];
    for (k, chord) in
        [[82.4, 123.5, 164.8], [110.0, 164.8, 220.0], [98.0, 146.8, 196.0], [73.4, 110.0, 146.8]].iter().enumerate()
    {
        for (j, f) in chord.iter().enumerate() {
            let note = signal::pluck(*f, 0.25, 2.5, SR, SECOND);
            for (o, x) in input[k * SECOND + j * 480..].iter_mut().zip(note) {
                *o += x;
            }
        }
    }
    let press = SECOND / 2;
    let presses = [press, 2 * SECOND + press];
    let releases = [press + 9_600, 3 * SECOND + press];
    for preset in FREEZE_INFO.presets {
        let mut r = runner(preset.values);
        let out = process(&mut r, &input, switch(&presses, &releases));
        assert!(metrics::max_diff(&out, &input) > 0.02, "{} does nothing", preset.id);
        let path = dir().join("tests/golden").join(format!("{}.wav", preset.id));
        orx_test::golden::check(path, &[&out], SR as u32, 2e-5);
    }
}

#[test]
fn lv2_build_matches_the_runner_and_streams_the_spectrum() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Freeze>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of Freeze, described by FREEZE_INFO
    let mut p = unsafe { host.instantiate(&d.raw, &FREEZE_INFO, true) }.expect("instance");
    let params = [("texture", 40.0), ("tone", -30.0), ("mode", 1.0)];
    for (s, v) in params {
        p.set(at(s), v);
    }
    p.activate();
    let input = signal::pluck(196.0, 0.7, 2.0, SR, 256 * 400);
    let on = |k: usize| (100..110).contains(&k) || (250..260).contains(&k);
    let mut out = Vec::new();
    let mut frames = 0;
    for (k, chunk) in input.chunks(256).enumerate() {
        p.set(at("freeze"), if on(k) { 1.0 } else { 0.0 });
        p.input(0).copy_from_slice(chunk);
        orx_test::rt::no_alloc(|| p.run(256));
        out.extend_from_slice(p.output(0));
        frames += p.frames(at("spectrum")).len();
    }
    let mut r = runner(&params);
    let reference = process_with(&mut r, &input, 256, &mut NoStreams, |r, s| {
        r.set_param(at("freeze"), if on(s / 256) { 1.0 } else { 0.0 });
    });
    assert_eq!(out, reference);
    assert!(frames > 0, "no spectrum frame");
}
