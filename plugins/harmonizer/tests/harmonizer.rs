//! OR Harmonizer: conformance, diatonic intervals across scales and keys,
//! notes outside the scale, fixed intervals, the tracker's hysteresis and
//! its behaviour without a pitch, latency (none on the guitar, the
//! voices' own measured), pan and delay, click-free changes, block-size
//! independence, golden files, and the LV2 build of the same code.
#![allow(clippy::expect_used)]

use orx_dsp::scale::Scale;
use orx_harmonizer::{FADE_OUT_MS, HARMONIZER, HOLD_MS, Harmonizer};
use orx_plugin::process::NoStreams;
use orx_plugin::runner::Runner;
use orx_plugin::{Config, Plugin};
use orx_test::signal;
use std::f64::consts::TAU;
use std::path::PathBuf;

orx_test::install_rt_check!();

const SR: f64 = 48_000.0;
/// Latency of a voice at 48 kHz, samples: Tight and Quality
const TIGHT: usize = 288;
const QUALITY: usize = 672;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn at(symbol: &str) -> usize {
    HARMONIZER.port_index(symbol).expect("port symbol")
}

fn runner(params: &[(&str, f32)]) -> Runner<Harmonizer> {
    let mut r = Runner::<Harmonizer>::new(Config { sample_rate: SR, max_block: 512 });
    for (s, v) in params {
        r.set_param(at(s), *v);
    }
    r.activate();
    r
}

fn process(
    r: &mut Runner<Harmonizer>,
    input: &[f32],
    block: usize,
    mut before: impl FnMut(&mut Runner<Harmonizer>, usize),
) -> [Vec<f32>; 2] {
    let mut l = vec![0.0; input.len()];
    let mut rr = vec![0.0; input.len()];
    let mut start = 0;
    while start < input.len() {
        let n = block.min(input.len() - start);
        before(r, start);
        r.process(
            n,
            &[&input[start..start + n]],
            &mut [&mut l[start..start + n], &mut rr[start..start + n]],
            &mut NoStreams,
        );
        start += n;
    }
    [l, rr]
}

fn render(input: &[f32], params: &[(&str, f32)], block: usize) -> [Vec<f32>; 2] {
    process(&mut runner(params), input, block, |_, _| {})
}

/// The voices alone, in the centre
fn voices_only<'a>(params: &[(&'a str, f32)]) -> Vec<(&'a str, f32)> {
    let mut all = vec![("dry", 0.0), ("v1_level", 100.0), ("v1_pan", 0.0), ("v2_pan", 0.0)];
    all.extend_from_slice(params);
    all
}

fn hz(midi: f64) -> f64 {
    440.0 * ((midi - 69.0) / 12.0).exp2()
}

/// Sine notes of `seg` samples each, phase-continuous
fn melody(notes: &[i32], seg: usize, amp: f32) -> Vec<f32> {
    let mut phase = 0.0f64;
    let mut out = Vec::with_capacity(notes.len() * seg);
    for n in notes {
        let step = TAU * hz(f64::from(*n)) / SR;
        for _ in 0..seg {
            out.push(amp * phase.sin() as f32);
            phase = (phase + step) % TAU;
        }
    }
    out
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
    let coarse = scan(lo, hi, 0.5);
    let fine = scan(coarse - 0.6, coarse + 0.6, 0.02);
    scan(fine - 0.025, fine + 0.025, 0.002)
}

fn cents(f: f64, reference: f64) -> f64 {
    1200.0 * (f / reference).log2()
}

/// Largest step between samples of `x` after `from`, relative to the
/// largest step of a sine at `freq` of the peak level of `x`
fn roughness(x: &[f32], freq: f64, from: usize) -> f32 {
    let peak = x[from..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let step = x[from..].windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    step / (peak * (TAU * freq / SR) as f32)
}

/// Pitch of the voice over the second half of each note of a melody
fn pitches(out: &[f32], notes: &[i32], seg: usize, shifts: impl Fn(i32) -> i32) -> Vec<(i32, f64, f64)> {
    notes
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let want = hz(f64::from(n + shifts(*n)));
            let part = &out[k * seg + seg / 2..(k + 1) * seg];
            (*n, want, peak_frequency(part, want * 0.98, want * 1.02))
        })
        .collect()
}

#[test]
fn conformance() {
    orx_test::conformance::check::<Harmonizer>();
}

#[test]
fn ports_are_locked() {
    orx_test::ports_lock::check(&HARMONIZER, dir().join("ports.lock"));
}

/// The notes of `scale` in `key` from MIDI `low` up an octave
fn scale_notes(scale: Scale, key: i32, low: i32) -> Vec<i32> {
    (low..low + 12).filter(|n| scale.contains(key, *n)).collect()
}

#[test]
fn every_scale_note_gets_its_diatonic_interval() {
    // A melody up each scale, sine notes: the voice lands on the scale
    // note the interval names, within 3 cents, in several keys and
    // scales, above and below
    let seg = 18_000;
    let cases: [(f32, i32, f32, Scale); 6] = [
        (0.0, 0, 0.0, Scale::Major),
        (7.0, 7, 0.0, Scale::Major),
        (1.0, 9, 1.0, Scale::NaturalMinor),
        (6.0, 4, 6.0, Scale::HarmonicMinor),
        (2.0, 2, 2.0, Scale::Dorian),
        (9.0, 9, 9.0, Scale::MinorPentatonic),
    ];
    for (_, key, scale_value, scale) in cases {
        let notes = scale_notes(scale, key, 52);
        let input = melody(&notes, seg, 0.3);
        for (steps, mode) in [(2, 0.0), (4, 0.0), (-5, 1.0), (-2, 0.0), (7, 0.0)] {
            let params = voices_only(&[
                ("key", key as f32),
                ("scale", scale_value),
                ("v1_interval", steps as f32),
                ("mode", mode),
            ]);
            let [out, _] = render(&input, &params, 128);
            for (n, want, f) in pitches(&out, &notes, seg, |n| scale.harmony(key, n, steps)) {
                assert!(
                    cents(f, want).abs() < 3.0,
                    "{scale:?} in {key}, {steps} steps from {n}: {f:.2} Hz for {want:.2}"
                );
            }
        }
    }
}

#[test]
fn out_of_scale_notes_follow_the_nearest_scale_note() {
    // In C major a third above: C# (between C and D) gets C's major third,
    // parallel (F), Eb gets D's minor third (Gb), F# gets F's major third
    // (A#), G# gets G's (C), Bb gets A's minor third (Db)
    let seg = 18_000;
    let notes = [61, 63, 66, 68, 70];
    let input = melody(&notes, seg, 0.3);
    let [out, _] = render(&input, &voices_only(&[]), 128);
    let expected = [4, 3, 4, 4, 3];
    for ((n, want, f), shift) in pitches(&out, &notes, seg, |n| Scale::Major.harmony(0, n, 2)).into_iter().zip(expected)
    {
        assert_eq!(Scale::Major.harmony(0, n, 2), shift, "{n}");
        assert!(cents(f, want).abs() < 3.0, "{n}: {f:.2} Hz for {want:.2}");
    }
}

#[test]
fn fixed_intervals_ignore_the_key_and_the_tracking() {
    // A fifth is always 7 semitones, even on a note outside any key, and
    // even on a chord the tracker cannot follow
    let seg = 18_000;
    let notes = [52, 58, 61, 63];
    let input = melody(&notes, seg, 0.3);
    let [out, _] = render(&input, &voices_only(&[("scale", 10.0), ("v1_interval", 4.0), ("key", 5.0)]), 128);
    for (n, want, f) in pitches(&out, &notes, seg, |_| 7) {
        assert!(cents(f, want).abs() < 3.0, "{n}: {f:.2} Hz for {want:.2}");
    }
    // Noise has no pitch, but fixed voices still sound
    let noise = signal::noise(3, 0.3, 48_000);
    let [out, _] = render(&noise, &voices_only(&[("scale", 10.0), ("v1_interval", 4.0)]), 128);
    let energy: f32 = out[24_000..].iter().map(|y| y * y).sum();
    assert!(energy > 100.0, "{energy}");
}

#[test]
fn two_voices_play_their_own_intervals() {
    // G major, a third and a fifth above B3: D4 and F#4
    let input = melody(&[59], 48_000, 0.3);
    let params = voices_only(&[("key", 7.0), ("voices", 2.0), ("v2_level", 100.0)]);
    let [out, _] = render(&input, &params, 128);
    for want in [hz(62.0), hz(66.0)] {
        let f = peak_frequency(&out[24_000..], want * 0.98, want * 1.02);
        assert!(cents(f, want).abs() < 3.0, "{f:.2} Hz for {want:.2}");
    }
    // Back to one voice: the fifth fades away
    let mut r = runner(&params);
    let [out, _] = process(&mut r, &input, 128, |r, start| {
        if start == 24_064 {
            r.set_param(at("voices"), 1.0);
        }
    });
    let late = &out[36_000..];
    assert!(amplitude(late, hz(66.0)) < 1e-3 * amplitude(late, hz(62.0)));
}

/// A sine following the pitch `midi(i)` (fractional MIDI) at sample `i`,
/// phase-continuous
fn glissando(len: usize, midi: impl Fn(f64) -> f64) -> Vec<f32> {
    let mut phase = 0.0f64;
    (0..len)
        .map(|i| {
            phase = (phase + TAU * hz(midi(i as f64)) / SR) % TAU;
            0.3 * phase.sin() as f32
        })
        .collect()
}

/// The note meter every block of 128 after the first `skip` samples
fn notes_played(input: &[f32], params: &[(&str, f32)], skip: usize) -> Vec<f32> {
    let mut r = runner(params);
    let mut seen = Vec::new();
    process(&mut r, input, 128, |r, start| {
        if start > skip {
            seen.push(r.meter(at("note")));
        }
    });
    seen
}

#[test]
fn vibrato_and_a_sharp_string_do_not_flip_the_note() {
    // E4 in tune for half a second, then over 100 ms into ±40 cents of
    // vibrato, or pushed 55 cents sharp (closer to F) with ±10 cents: the
    // voices stay on E's interval
    for (offset, depth) in [(0.0, 0.4), (0.55, 0.1)] {
        let input = glissando(120_000, |i| {
            let t = ((i - 24_000.0) / 4800.0).clamp(0.0, 1.0);
            64.0 + t * (offset + depth * (TAU * 6.0 * i / SR).sin())
        });
        let seen = notes_played(&input, &voices_only(&[]), 9600);
        assert!(seen.iter().all(|n| *n == 64.0), "offset {offset} depth {depth}: {seen:?}");
    }
    // A slow bend from D4 to E4 changes the note once per semitone, never
    // back
    let len = 96_000;
    let bend = glissando(len, |i| 62.0 + 2.0 * i / len as f64);
    let seen = notes_played(&bend, &voices_only(&[]), 4800);
    let mut changes = seen.windows(2).filter(|w| w[0] != w[1]).map(|w| w[1]).collect::<Vec<_>>();
    changes.dedup();
    assert!(changes.len() <= 2 && seen.windows(2).all(|w| w[1] >= w[0]), "{changes:?}");
    assert_eq!(seen.last().copied(), Some(64.0));
}

#[test]
fn without_a_pitch_the_voices_hold_then_fade_out() {
    // A note, then noise: the voices keep the note's interval for the
    // hold time, then fade out, and the output is the guitar alone, bit
    // for bit, on both sides
    let note = melody(&[57], 24_000, 0.3);
    let noise = signal::noise(5, 0.3, 48_000);
    let input: Vec<f32> = note.iter().chain(&noise).copied().collect();
    let mut r = runner(&[("v1_pan", 0.0)]);
    let mut gates = Vec::new();
    let [l, rr] = process(&mut r, &input, 128, |r, start| {
        if start >= 24_000 {
            gates.push((start, r.meter(at("note"))));
        }
    });
    let hold = (HOLD_MS * SR / 1000.0) as usize;
    let fade = (FADE_OUT_MS * SR / 1000.0) as usize;
    // Still harmonising the A over the hold
    assert!(gates.iter().filter(|(s, _)| *s < 24_000 + hold).all(|(_, n)| *n == 57.0), "{gates:?}");
    // Then the guitar alone (the detector's window takes up to 33 ms to
    // be clear of the note)
    let quiet = 24_000 + hold + fade + 1600 + 256;
    assert_eq!(&l[quiet..], &input[quiet..]);
    assert_eq!(&rr[quiet..], &input[quiet..]);
    assert_eq!(r.meter(at("note")), 0.0);
    // And the next note brings them back
    let again: Vec<f32> = input.iter().chain(&melody(&[60], 24_000, 0.3)).copied().collect();
    let [out, _] = render(&again, &voices_only(&[]), 128);
    let want = hz(64.0);
    let f = peak_frequency(&out[again.len() - 12_000..], want * 0.98, want * 1.02);
    assert!(cents(f, want).abs() < 3.0, "{f}");
}

#[test]
fn the_guitar_is_never_delayed() {
    // No latency reported, and with the voices down the output is the
    // input on both sides, bit for bit
    let input = signal::noise(7, 0.5, 24_000);
    for mode in [0.0, 1.0] {
        let mut r = runner(&[("v1_level", 0.0), ("mode", mode), ("voices", 2.0), ("v2_level", 0.0)]);
        let [l, rr] = process(&mut r, &input, 64, |_, _| {});
        assert_eq!(r.latency(), 0);
        assert_eq!(l, input);
        assert_eq!(rr, input);
    }
    assert_eq!(Harmonizer::max_latency(&Config { sample_rate: SR, max_block: 512 }), 0);
}

#[test]
fn the_voice_comes_at_its_measured_latency() {
    // Fixed unison (no tracking needed): the voice is the input delayed
    // by the shifter's latency, plus the voice's own delay, bit for bit
    let input = signal::noise(9, 0.5, 24_000);
    for (mode, latency) in [(0.0, TIGHT), (1.0, QUALITY)] {
        for delay_ms in [0.0f32, 10.0, 37.5] {
            let params = voices_only(&[("scale", 10.0), ("v1_interval", 0.0), ("mode", mode), ("v1_delay", delay_ms)]);
            let [out, _] = render(&input, &params, 64);
            let total = latency + (f64::from(delay_ms) * SR / 1000.0) as usize;
            let g = std::f32::consts::FRAC_1_SQRT_2;
            let expected: Vec<f32> = input[..input.len() - total].iter().map(|x| x * g).collect();
            let close = out[total..].iter().zip(&expected).all(|(y, e)| (y - e).abs() <= 1e-6);
            assert!(close, "mode {mode} delay {delay_ms}");
            assert!(out[..total].iter().all(|y| *y == 0.0));
        }
    }
}

#[test]
fn a_harmony_starts_soon_after_the_note() {
    // A note after silence: its harmony comes in within 30 ms of the
    // shifter's latency (two detections and the fade in)
    let mut input = vec![0.0f32; 9600];
    input.extend(melody(&[57], 19_200, 0.3));
    for (mode, latency) in [(0.0, TIGHT), (1.0, QUALITY)] {
        let [out, _] = render(&input, &voices_only(&[("mode", mode)]), 64);
        let onset = out.iter().position(|y| y.abs() > 0.05).expect("onset") - 9600;
        assert!(onset >= latency && onset <= latency + 1440, "mode {mode}: {onset}");
    }
}

#[test]
fn pan_places_each_voice() {
    // Hard left: nothing of the voice on the right, which is the guitar
    // alone; the left has it at full level
    let input = melody(&[60], 24_000, 0.3);
    let [l, r] = render(&input, &[("v1_pan", -100.0), ("v1_level", 100.0)], 128);
    assert_eq!(r, input);
    let voice: Vec<f32> = l.iter().zip(&input).map(|(a, b)| a - b).collect();
    let a = amplitude(&voice[12_000..], hz(64.0));
    let reference = amplitude(&input[12_000..], hz(60.0));
    assert!((a / reference - 1.0).abs() < 0.05, "{}", a / reference);
}

#[test]
fn changes_do_not_click() {
    // A held note while every control jumps, key and scale included, at
    // three phases: as smooth as a sine at the highest pitch present
    let freq = hz(57.0);
    type Case = (&'static [(&'static str, f32)], (&'static str, f32), f64);
    let cases: [Case; 13] = [
        (&[], ("key", 7.0), 2.0),
        (&[], ("scale", 1.0), 2.0),
        (&[("key", 5.0)], ("scale", 6.0), 2.0),
        (&[], ("v1_interval", -5.0), 2.0),
        (&[], ("v1_interval", 7.0), 2.0),
        (&[], ("scale", 10.0), 2.0),
        (&[], ("voices", 2.0), 2.0),
        (&[("voices", 2.0)], ("voices", 1.0), 2.0),
        (&[], ("v1_delay", 30.0), 2.0),
        (&[], ("mode", 1.0), 2.0),
        (&[], ("v1_pan", 100.0), 2.0),
        (&[("dry", 50.0)], ("v1_level", 0.0), 2.0),
        (&[], ("v1_detune", 50.0), 2.0),
    ];
    for (before, (symbol, value), most) in cases {
        for at_sample in [19_200, 19_218, 19_236] {
            let input = signal::sine(freq, 0.3, SR, 38_400);
            let mut r = runner(before);
            let [l, rr] = process(&mut r, &input, 6, |r, start| {
                if start == at_sample {
                    r.set_param(at(symbol), value);
                }
            });
            for (side, out) in [("left", l), ("right", rr)] {
                let rough = roughness(&out, freq * most, 9600);
                assert!(rough < 1.3, "{symbol} to {value} at {at_sample}, {side}: {rough}");
            }
        }
    }
}

#[test]
fn silence_stays_silent() {
    let zeros = vec![0.0f32; 24_000];
    let [l, r] = process(&mut runner(&[("voices", 2.0), ("scale", 10.0)]), &zeros, 64, |r, start| {
        r.set_param(at("key"), ((start / 640) % 12) as f32);
        if start == 6400 {
            r.set_param(at("mode"), 1.0);
            r.set_param(at("scale"), 3.0);
        }
    });
    assert!(l.iter().chain(&r).all(|y| *y == 0.0));
}

/// Every control moved every 960 samples
fn automate(r: &mut Runner<Harmonizer>, start: usize) {
    if !start.is_multiple_of(960) {
        return;
    }
    let k = start / 960;
    r.set_param(at("key"), (k * 5 % 12) as f32);
    r.set_param(at("scale"), (k * 3 % 11) as f32);
    r.set_param(at("voices"), (1 + k % 2) as f32);
    r.set_param(at("v1_interval"), (k * 4 % 15) as f32 - 7.0);
    r.set_param(at("v2_interval"), (k * 6 % 15) as f32 - 7.0);
    r.set_param(at("v1_level"), ((k * 37) % 101) as f32);
    r.set_param(at("v2_pan"), ((k * 41) % 201) as f32 - 100.0);
    r.set_param(at("v1_detune"), ((k * 13) % 101) as f32 - 50.0);
    r.set_param(at("v2_delay"), ((k * 7) % 51) as f32);
    r.set_param(at("dry"), ((k * 29) % 101) as f32);
    r.set_param(at("glide"), [2.0, 15.0, 120.0][k % 3]);
    if k.is_multiple_of(4) {
        r.set_param(at("mode"), (k / 4 % 2) as f32);
    }
}

#[test]
fn output_is_block_size_independent_under_automation() {
    let a = signal::pluck(110.0, 0.3, 1.5, SR, 48_000);
    let b = melody(&[60, 62, 64, 65, 67], 9600, 0.2);
    let input: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
    let reference = process(&mut runner(&[]), &input, 96, automate);
    assert!(reference.iter().flatten().all(|y| y.is_finite() && y.abs() < 4.0));
    for block in [1, 32, 48, 96] {
        assert_eq!(process(&mut runner(&[]), &input, block, automate), reference, "block {block}");
    }
}

#[test]
fn the_meters_show_the_note_cents_tracking_and_shifts() {
    // A4 10 cents sharp in C major, a third and a fifth above
    let mut r = runner(&[("voices", 2.0), ("v1_detune", 5.0)]);
    process(&mut r, &signal::sine(hz(69.1), 0.3, SR, 24_000), 128, |_, _| {});
    assert_eq!(r.meter(at("note")), 69.0);
    assert!((r.meter(at("cents")) - 10.0).abs() < 2.0, "{}", r.meter(at("cents")));
    assert!(r.meter(at("tracking")) > 0.9);
    assert!((r.meter(at("v1_shift")) - 3.05).abs() < 1e-4, "{}", r.meter(at("v1_shift")));
    assert!((r.meter(at("v2_shift")) - 7.0).abs() < 1e-4);
    process(&mut r, &vec![0.0; 24_000], 128, |_, _| {});
    assert_eq!(r.meter(at("note")), 0.0);
    assert_eq!(r.meter(at("cents")), 0.0);
}

#[test]
fn golden_presets() {
    // A plucked line up G major, a pause, then a chord (two seconds)
    let notes = [55, 57, 59, 60, 62, 64, 66, 67];
    let seg = 7200;
    let mut input = vec![0.0f32; 96_000];
    for (k, n) in notes.iter().enumerate() {
        let p = signal::pluck(hz(f64::from(*n)), 0.4, 0.8, SR, seg);
        input[k * seg..(k + 1) * seg].copy_from_slice(&p);
    }
    let chord_at = notes.len() * seg + 4800;
    for f in [hz(43.0), hz(50.0), hz(55.0)] {
        let p = signal::pluck(f, 0.2, 1.0, SR, 96_000 - chord_at);
        for (x, y) in input[chord_at..].iter_mut().zip(&p) {
            *x += y;
        }
    }
    for preset in HARMONIZER.presets {
        let [l, r] = render(&input, preset.values, 128);
        let path = dir().join("tests/golden").join(format!("{}.wav", preset.id));
        orx_test::golden::check(path, &[&l, &r], SR as u32, 2e-5);
    }
}

#[test]
fn lv2_build_matches_the_runner() {
    use orx_lv2::host::Host;
    let d = orx_lv2::descriptor::<Harmonizer>();
    let host = Host::new(SR, 256);
    // SAFETY: the descriptor of Harmonizer, described by HARMONIZER
    let mut p = unsafe { host.instantiate(&d.raw, &HARMONIZER, true) }.expect("instance");
    let params = [("key", 7.0), ("voices", 2.0), ("v2_interval", -5.0), ("v1_delay", 12.0), ("mode", 1.0)];
    for (s, v) in params {
        p.set(at(s), v);
    }
    p.activate();
    let input = melody(&[55, 59, 62, 61, 67], 2048, 0.3);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    for chunk in input.chunks(256) {
        p.input(0).copy_from_slice(chunk);
        orx_test::rt::no_alloc(|| p.run(256));
        l.extend_from_slice(p.output(0));
        r.extend_from_slice(p.output(1));
    }
    assert_eq!([l, r], render(&input, &params, 256));
}
